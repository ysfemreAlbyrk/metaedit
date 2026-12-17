//! Video metadata.
//!
//! - **MP4 / MOV / M4V** — `ilst` tags via `mp4ameta` (read + write in-memory
//!   through `Cursor<Vec<u8>>`, which implements `StorageFile`), plus duration /
//!   dimensions / codec / fps parsed out of `moov` with the shared box walker.
//! - **MKV / WebM** — read-only. A small EBML walker reads `Segment` → `Info`,
//!   `Tracks` and `Tags` (SimpleTag). Writes report per-field `Failed`.
//! - **AVI** — RIFF `AVI `. `avih`/`strh`/`strf` give fps, duration, size and
//!   codec; `LIST`/`INFO` carries the writable tags. Writing rebuilds the RIFF
//!   (always correct, at the cost of one full copy).

use std::collections::BTreeMap;
use std::io::Cursor;
use std::ops::Range;
use std::path::Path;

use crate::detect::{detect_kind, FileKind};
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField, ValueKind};
use crate::schema;

// ---------------------------------------------------------------------------
// field map
// ---------------------------------------------------------------------------

/// How one schema field maps into each container's tag store.
struct FieldDef {
    key: &'static str,
    mp4: Mp4Slot,
    /// RIFF INFO fourcc (AVI).
    avi: Option<&'static [u8; 4]>,
    /// Matroska SimpleTag names (first match wins); `Info`/`Tracks` handled
    /// separately.
    mkv: &'static [&'static str],
}

#[derive(Clone, Copy)]
enum Mp4Slot {
    Title,
    Artist,
    Album,
    Genre,
    Year,
    Comment,
    Description,
    Copyright,
    Encoder,
}

const FIELD_MAP: &[FieldDef] = &[
    FieldDef { key: "video.title",       mp4: Mp4Slot::Title,       avi: Some(b"INAM"), mkv: &["TITLE"] },
    FieldDef { key: "video.artist",      mp4: Mp4Slot::Artist,      avi: Some(b"IART"), mkv: &["ARTIST"] },
    FieldDef { key: "video.album",       mp4: Mp4Slot::Album,       avi: Some(b"IPRD"), mkv: &["ALBUM", "ALBUM_TITLE"] },
    FieldDef { key: "video.genre",       mp4: Mp4Slot::Genre,       avi: Some(b"IGNR"), mkv: &["GENRE"] },
    FieldDef { key: "video.year",        mp4: Mp4Slot::Year,        avi: Some(b"ICRD"), mkv: &["DATE_RELEASED", "DATE_RECORDED", "YEAR"] },
    FieldDef { key: "video.comment",     mp4: Mp4Slot::Comment,     avi: Some(b"ICMT"), mkv: &["COMMENT"] },
    FieldDef { key: "video.description", mp4: Mp4Slot::Description, avi: Some(b"ISBJ"), mkv: &["DESCRIPTION", "SYNOPSIS", "SUMMARY"] },
    FieldDef { key: "video.copyright",   mp4: Mp4Slot::Copyright,   avi: Some(b"ICOP"), mkv: &["COPYRIGHT"] },
    FieldDef { key: "video.encoder",     mp4: Mp4Slot::Encoder,     avi: Some(b"ISFT"), mkv: &["ENCODED_BY", "ENCODER"] },
];

fn field_def(key: &str) -> Option<&'static FieldDef> {
    FIELD_MAP.iter().find(|f| f.key == key)
}

fn field(key: &str, value: Option<String>) -> MetaField {
    let spec = schema::field_spec(key);
    MetaField {
        key: key.to_string(),
        namespace: spec.map(|s| s.namespace().to_string()).unwrap_or_else(|| "video".into()),
        label: spec.map(|s| s.label.to_string()).unwrap_or_else(|| key.to_string()),
        value,
        raw: None,
        writable: spec.map(|s| s.writable).unwrap_or(false),
        value_kind: spec.map(|s| s.value_kind).unwrap_or(ValueKind::Raw),
        description: spec.map(|s| s.description.to_string()),
        example: spec.and_then(|s| s.example.map(|e| e.to_string())),
        exif_ifd: None,
    }
}

/// Emit every `video.*` schema field, valued where we have data.
fn collect(vals: BTreeMap<&'static str, Option<String>>) -> Vec<MetaField> {
    let mut out: Vec<MetaField> = schema::all_fields()
        .iter()
        .filter(|s| s.key.starts_with("video."))
        .map(|s| field(s.key, vals.get(s.key).cloned().flatten()))
        .collect();
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// Does the vals map hold a non-None value for `key`?
fn has_val(vals: &BTreeMap<&'static str, Option<String>>, key: &str) -> bool {
    matches!(vals.get(key), Some(Some(_)))
}

fn get_val(vals: &BTreeMap<&'static str, Option<String>>, key: &str) -> Option<String> {
    vals.get(key).cloned().flatten()
}

fn fmt_hms(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    format!("{}:{:02}:{:02}", total / 3600, (total / 60) % 60, total % 60)
}

fn fmt_secs(secs: f64) -> String {
    if secs.fract() == 0.0 {
        format!("{secs:.0}")
    } else {
        format!("{secs:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn fmt_fps(fps: f64) -> String {
    format!("{fps:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
}

fn outcome(edit: &FieldEdit, status: FieldStatus, old: Option<String>, message: Option<String>) -> FieldOutcome {
    FieldOutcome {
        key: edit.key.clone(),
        status,
        old,
        new: edit.value.clone(),
        message,
    }
}

/// `video.year` is declared Integer in the schema; enforce it here since
/// the engine only validates keys, not values.
fn valid_year(v: &str) -> bool {
    let v = v.trim();
    !v.is_empty() && v.chars().all(|c| c.is_ascii_digit())
}

/// Status like the pdf provider: Removed / Unchanged / Applied.
fn edit_status(old: &Option<String>, edit: &FieldEdit) -> FieldStatus {
    match &edit.value {
        None => {
            if old.is_none() {
                FieldStatus::Unchanged
            } else {
                FieldStatus::Removed
            }
        }
        Some(v) if old.as_deref() == Some(v.as_str()) => FieldStatus::Unchanged,
        Some(_) => FieldStatus::Applied,
    }
}

// ===========================================================================
// ISOBMFF (MP4) box walker — shared with struct_video.rs
// ===========================================================================

#[derive(Clone)]
pub(crate) struct Mp4Box {
    /// Offset of the box header.
    pub offset: usize,
    /// Total size including header, clamped to the parent range.
    pub size: u64,
    /// Declared size before clamping (for truncation warnings).
    pub declared: u64,
    /// Header length: 8, or 16 when largesize is used.
    pub header: usize,
    pub fourcc: [u8; 4],
}

impl Mp4Box {
    /// Offset just past the box (clamped to `limit`).
    pub fn end(&self, limit: usize) -> usize {
        (self.offset as u64 + self.size).min(limit as u64) as usize
    }
    /// True when the declared size ran past its parent's end.
    pub fn truncated(&self, parent_end: usize) -> bool {
        self.declared < self.header as u64
            || self.offset as u64 + self.declared > parent_end as u64
    }
    pub fn content_range(&self, limit: usize) -> Range<usize> {
        let start = (self.offset + self.header).min(limit);
        let end = self.end(limit);
        start..end.max(start)
    }
    pub fn content<'a>(&self, bytes: &'a [u8], limit: usize) -> &'a [u8] {
        let r = self.content_range(limit.min(bytes.len()));
        &bytes[r]
    }
}

/// Walk one level of boxes inside `bytes[start..end]`.
/// A truncated/garbage box is emitted (clamped) as the last entry, then the
/// walk stops — callers can flag it via `Mp4Box::truncated`.
pub(crate) fn walk_mp4_boxes(bytes: &[u8], start: usize, end: usize) -> Vec<Mp4Box> {
    let mut out = Vec::new();
    let end = end.min(bytes.len());
    let mut o = start;
    while o + 8 <= end {
        let size32 = u32::from_be_bytes(bytes[o..o + 4].try_into().unwrap()) as u64;
        let fourcc: [u8; 4] = bytes[o + 4..o + 8].try_into().unwrap();
        let (declared, header) = match size32 {
            1 => {
                if o + 16 > end {
                    break; // truncated largesize header
                }
                (u64::from_be_bytes(bytes[o + 8..o + 16].try_into().unwrap()), 16)
            }
            // size 0 = "extends to EOF" — normalize to the parent's end.
            0 => ((end - o) as u64, 8),
            s => (s, 8),
        };
        let truncated = declared < header as u64 || o as u64 + declared > end as u64;
        let size = if truncated { (end - o) as u64 } else { declared };
        out.push(Mp4Box { offset: o, size, declared, header, fourcc });
        o += size as usize;
        if truncated {
            break;
        }
    }
    out
}

/// Is `bytes[at..]` the plausible start of a box? Used to detect ISO `meta`'s
/// 4-byte fullbox preamble vs. QuickTime-style bare children.
fn plausible_box_at(bytes: &[u8], at: usize, end: usize) -> bool {
    if at + 8 > end || at + 8 > bytes.len() {
        return false;
    }
    let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as u64;
    let fcc = &bytes[at + 4..at + 8];
    let fcc_ok = fcc.iter().all(|&b| b == 0xA9 || (0x20..=0x7E).contains(&b));
    fcc_ok && (size == 0 || size == 1 || (size >= 8 && at as u64 + size <= end as u64))
}

/// Boxes whose content is a list of boxes. (`meta` handled separately.)
pub(crate) fn is_mp4_container(fourcc: &[u8; 4]) -> bool {
    matches!(
        fourcc,
        b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"udta" | b"ilst"
            | b"dinf" | b"edts" | b"tref" | b"mvex" | b"moof" | b"traf" | b"mfra"
            | b"clip" | b"matt" | b"gmhd"
    )
}

/// Children of a container box. Handles `meta`'s 4-byte version/flags word
/// with a QuickTime-style fallback.
pub(crate) fn mp4_children(bytes: &[u8], b: &Mp4Box, limit: usize) -> Vec<Mp4Box> {
    let r = b.content_range(limit.min(bytes.len()));
    let kids = |s: usize| {
        if s + 8 > r.end {
            Vec::new()
        } else {
            walk_mp4_boxes(bytes, s, r.end)
        }
    };
    if &b.fourcc == b"meta" && plausible_box_at(bytes, r.start + 4, r.end) {
        return kids(r.start + 4);
    }
    kids(r.start)
}

/// First box with `fourcc` in an already-walked sibling list.
pub(crate) fn find_box<'a>(boxes: &'a [Mp4Box], fourcc: &[u8; 4]) -> Option<&'a Mp4Box> {
    boxes.iter().find(|b| &b.fourcc == fourcc)
}

/// Find the box at `moov ▸ path[0] ▸ path[1] …` (path applies to top level).
fn mp4_find(bytes: &[u8], path: &[&[u8; 4]], limit: usize) -> Option<Mp4Box> {
    let mut boxes = walk_mp4_boxes(bytes, 0, limit);
    let mut found: Option<Mp4Box> = None;
    for want in path {
        let b = boxes.iter().find(|b| &b.fourcc == *want)?.clone();
        boxes = mp4_children(bytes, &b, limit);
        found = Some(b);
    }
    found
}

fn u32be(b: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?))
}

#[derive(Default, Clone)]
pub(crate) struct Mp4Facts {
    pub duration_seconds: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub codec: Option<String>,
    pub has_ilst: bool,
}

pub(crate) fn codec_name(fourcc: &[u8; 4]) -> String {
    match fourcc {
        b"avc1" | b"avc3" => "h264".into(),
        b"hvc1" | b"hev1" => "hevc".into(),
        b"vvc1" | b"vvi1" => "vvc".into(),
        b"mp4v" => "mpeg4".into(),
        b"vp08" => "vp8".into(),
        b"vp09" => "vp9".into(),
        b"av01" => "av1".into(),
        b"jpeg" | b"mjpa" | b"mjpb" => "mjpeg".into(),
        b"dvc " | b"dvcp" => "dv".into(),
        b"apch" | b"apcn" | b"apcs" | b"apco" | b"ap4h" => "prores".into(),
        b"rle " => "qtrle".into(),
        b"s263" | b"d263" => "h263".into(),
        b"mp4a" => "aac".into(),
        b"alac" => "alac".into(),
        b"ac-3" | b"ac-4" => "ac3".into(),
        b"ec-3" => "eac3".into(),
        b"Opus" => "opus".into(),
        b"fLaC" => "flac".into(),
        b"twos" | b"sowt" | b"lpcm" => "pcm".into(),
        b"tx3g" => "mov_text".into(),
        other => String::from_utf8_lossy(other).trim().to_lowercase(),
    }
}

/// Parse `mvhd`/`mdhd` (v0 or v1) → (timescale, duration in timescale units).
pub(crate) fn parse_mvhd_like(data: &[u8]) -> Option<(u32, u64)> {
    match *data.first()? {
        1 => Some((
            u32be(data.get(20..)?)?,
            u64::from_be_bytes(data.get(24..32)?.try_into().ok()?),
        )),
        0 => Some((u32be(data.get(12..)?)?, u32be(data.get(16..)?)? as u64)),
        _ => None,
    }
}

/// Structural facts from the `moov` subtree.
pub(crate) fn mp4_facts(bytes: &[u8]) -> Mp4Facts {
    let limit = bytes.len();
    let mut facts = Mp4Facts::default();
    let top = walk_mp4_boxes(bytes, 0, limit);
    let Some(moov) = find_box(&top, b"moov") else {
        return facts;
    };
    let moov_kids = mp4_children(bytes, moov, limit);

    if let Some(mvhd) = find_box(&moov_kids, b"mvhd") {
        if let Some((ts, dur)) = parse_mvhd_like(mvhd.content(bytes, limit)) {
            if ts > 0 {
                facts.duration_seconds = Some(dur as f64 / ts as f64);
            }
        }
    }
    facts.has_ilst = box_contains(bytes, moov, limit, b"ilst", 6);

    // Pick the first video track (hdlr == 'vide'); else first trak.
    let mut chosen: Option<(&Mp4Box, bool)> = None;
    for trak in moov_kids.iter().filter(|b| &b.fourcc == b"trak") {
        let kids = mp4_children(bytes, trak, limit);
        let is_video = find_box(&kids, b"mdia")
            .and_then(|mdia| {
                let mk = mp4_children(bytes, mdia, limit);
                find_box(&mk, b"hdlr")
                    .map(|h| h.content(bytes, limit).get(8..12) == Some(&b"vide"[..]))
            })
            .unwrap_or(false);
        if chosen.is_none() || is_video {
            chosen = Some((trak, is_video));
        }
        if is_video {
            break;
        }
    }
    let Some((trak, is_video)) = chosen else {
        return facts;
    };

    let tk = mp4_children(bytes, trak, limit);
    if is_video {
        if let Some(tkhd) = find_box(&tk, b"tkhd") {
            let c = tkhd.content(bytes, limit);
            if c.len() >= 8 {
                // width/height are the last 8 bytes, 16.16 fixed point.
                let w = u32be(&c[c.len() - 8..]).unwrap_or(0) >> 16;
                let h = u32be(&c[c.len() - 4..]).unwrap_or(0) >> 16;
                if w > 0 {
                    facts.width = Some(w);
                }
                if h > 0 {
                    facts.height = Some(h);
                }
            }
        }
    }

    if let Some(mdia) = find_box(&tk, b"mdia") {
        let md = mp4_children(bytes, mdia, limit);
        let media_secs = find_box(&md, b"mdhd")
            .and_then(|m| parse_mvhd_like(m.content(bytes, limit)))
            .and_then(|(ts, dur)| (ts > 0).then(|| dur as f64 / ts as f64));
        if let Some(minf) = find_box(&md, b"minf") {
            let mf = mp4_children(bytes, minf, limit);
            if let Some(stbl) = find_box(&mf, b"stbl") {
                let st = mp4_children(bytes, stbl, limit);
                if let Some(stsd) = find_box(&st, b"stsd") {
                    let c = stsd.content(bytes, limit);
                    // ver/flags(4) + entry_count(4) + entries(size+type+body)
                    if c.len() >= 16 {
                        let esize = u32be(&c[8..]).unwrap_or(0) as usize;
                        if esize >= 16 && 8 + esize <= c.len() {
                            let entry = &c[8..8 + esize];
                            let fcc: [u8; 4] = entry[4..8].try_into().unwrap_or_default();
                            facts.codec = Some(codec_name(&fcc));
                            // VisualSampleEntry: width @ +24, height @ +26.
                            if is_video && entry.len() >= 28 {
                                let w = u16::from_be_bytes([entry[24], entry[25]]) as u32;
                                let h = u16::from_be_bytes([entry[26], entry[27]]) as u32;
                                if facts.width.is_none() && w > 0 {
                                    facts.width = Some(w);
                                }
                                if facts.height.is_none() && h > 0 {
                                    facts.height = Some(h);
                                }
                            }
                        }
                    }
                }
                // stts: total samples / media duration → average fps.
                let dur = media_secs.or(facts.duration_seconds);
                if let (Some(stts), Some(dur)) = (find_box(&st, b"stts"), dur) {
                    let c = stts.content(bytes, limit);
                    if c.len() >= 8 && dur > 0.0 {
                        let count = u32be(&c[4..]).unwrap_or(0) as usize;
                        let mut samples = 0u64;
                        for i in 0..count.min(c.len().saturating_sub(8) / 8) {
                            if let Some(n) = u32be(c.get(8 + i * 8..).unwrap_or(&[])) {
                                samples += n as u64;
                            }
                        }
                        if samples > 0 {
                            facts.fps = Some(samples as f64 / dur);
                        }
                    }
                }
            }
        }
    }
    facts
}

/// True when `fourcc` occurs somewhere inside box `b` (bounded depth).
fn box_contains(bytes: &[u8], b: &Mp4Box, limit: usize, fourcc: &[u8; 4], depth: u8) -> bool {
    if depth == 0 {
        return false;
    }
    for c in mp4_children(bytes, b, limit) {
        if &c.fourcc == fourcc {
            return true;
        }
        if (is_mp4_container(&c.fourcc) || &c.fourcc == b"meta")
            && box_contains(bytes, &c, limit, fourcc, depth - 1)
        {
            return true;
        }
    }
    false
}

/// Raw `ilst` item text values: item fourcc → first UTF-8 `data` payload.
/// Used for atoms mp4ameta doesn't expose (`ldes` long description).
fn mp4_ilst_strings(bytes: &[u8]) -> Vec<([u8; 4], String)> {
    let mut out = Vec::new();
    let limit = bytes.len();
    let Some(ilst) = mp4_find(bytes, &[b"moov", b"udta", b"meta", b"ilst"], limit)
        .or_else(|| mp4_find(bytes, &[b"moov", b"meta", b"ilst"], limit))
    else {
        return out;
    };
    for item in mp4_children(bytes, &ilst, limit) {
        for sub in mp4_children(bytes, &item, limit) {
            if &sub.fourcc != b"data" {
                continue;
            }
            let c = sub.content(bytes, limit);
            if c.len() < 8 {
                continue;
            }
            // 4 bytes type flags + 4 bytes locale; type low 24 bits 1/2 = text.
            let type_flags = u32be(c).unwrap_or(0) & 0x00FF_FFFF;
            if matches!(type_flags, 1 | 2) {
                out.push((item.fourcc, String::from_utf8_lossy(&c[8..]).to_string()));
            }
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// MP4 read / write
// ---------------------------------------------------------------------------

fn mp4_get(tag: &mp4ameta::Tag, slot: Mp4Slot) -> Option<String> {
    let s: Option<&str> = match slot {
        Mp4Slot::Title => tag.title(),
        Mp4Slot::Artist => tag.artist(),
        Mp4Slot::Album => tag.album(),
        Mp4Slot::Genre => tag.genre(),
        Mp4Slot::Year => tag.year(),
        Mp4Slot::Comment => tag.comment(),
        Mp4Slot::Description => tag.description(),
        Mp4Slot::Copyright => tag.copyright(),
        Mp4Slot::Encoder => tag.encoder(),
    };
    s.map(|v| v.to_string()).filter(|v| !v.is_empty())
}

fn mp4_set(tag: &mut mp4ameta::Tag, slot: Mp4Slot, value: Option<&str>) {
    match (slot, value) {
        (Mp4Slot::Title, Some(v)) => tag.set_title(v),
        (Mp4Slot::Title, None) => tag.remove_title(),
        (Mp4Slot::Artist, Some(v)) => tag.set_artist(v),
        (Mp4Slot::Artist, None) => tag.remove_artists(),
        (Mp4Slot::Album, Some(v)) => tag.set_album(v),
        (Mp4Slot::Album, None) => tag.remove_album(),
        (Mp4Slot::Genre, Some(v)) => tag.set_genre(v),
        (Mp4Slot::Genre, None) => tag.remove_genres(),
        (Mp4Slot::Year, Some(v)) => tag.set_year(v),
        (Mp4Slot::Year, None) => tag.remove_year(),
        (Mp4Slot::Comment, Some(v)) => tag.set_comment(v),
        (Mp4Slot::Comment, None) => tag.remove_comments(),
        (Mp4Slot::Description, Some(v)) => tag.set_description(v),
        (Mp4Slot::Description, None) => tag.remove_descriptions(),
        (Mp4Slot::Copyright, Some(v)) => tag.set_copyright(v),
        (Mp4Slot::Copyright, None) => tag.remove_copyright(),
        (Mp4Slot::Encoder, Some(v)) => tag.set_encoder(v),
        (Mp4Slot::Encoder, None) => tag.remove_encoder(),
    }
}

fn read_mp4(bytes: &[u8]) -> Result<Vec<MetaField>> {
    let mut vals: BTreeMap<&'static str, Option<String>> = BTreeMap::new();

    let mut cur = Cursor::new(bytes);
    let tag = mp4ameta::Tag::read_from(&mut cur).ok();
    if let Some(tag) = &tag {
        for def in FIELD_MAP {
            vals.insert(def.key, mp4_get(tag, def.mp4));
        }
        // mp4ameta only maps `desc`; fall back to `ldes` (long description).
        if !has_val(&vals, "video.description") {
            let items = mp4_ilst_strings(bytes);
            if let Some((_, v)) = items.iter().find(|(fcc, _)| fcc == b"ldes") {
                vals.insert("video.description", Some(v.clone()));
            }
        }
        let secs = tag.info.duration.as_secs_f64();
        if secs > 0.0 {
            vals.insert("video.duration_seconds", Some(fmt_secs(secs)));
            vals.insert("video.duration", Some(fmt_hms(secs)));
        }
    }

    let facts = mp4_facts(bytes);
    if let Some(secs) = facts.duration_seconds {
        if !has_val(&vals, "video.duration_seconds") {
            vals.insert("video.duration_seconds", Some(fmt_secs(secs)));
            vals.insert("video.duration", Some(fmt_hms(secs)));
        }
    }
    if let Some(w) = facts.width {
        vals.insert("video.width", Some(w.to_string()));
    }
    if let Some(h) = facts.height {
        vals.insert("video.height", Some(h.to_string()));
    }
    if let Some(f) = facts.fps {
        vals.insert("video.fps", Some(fmt_fps(f)));
    }
    if let Some(c) = facts.codec {
        vals.insert("video.codec", Some(c));
    }
    vals.insert(
        "video.tag_type",
        Some(if facts.has_ilst { "MP4 ilst".into() } else { "none (no ilst atom)".into() }),
    );

    Ok(collect(vals))
}

fn apply_mp4(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut cur = Cursor::new(bytes.to_vec());
    let mut tag = mp4ameta::Tag::read_from(&mut cur).map_err(|e| {
        MetaError::new(
            ErrorCode::CorruptFile,
            format!("cannot parse MP4 tag structure: {e}"),
        )
        .with_hint("the file needs ftyp + moov + mdat atoms; it may be truncated")
    })?;

    let mut outcomes = Vec::new();
    for edit in edits {
        let Some(def) = field_def(&edit.key) else {
            outcomes.push(outcome(
                edit,
                FieldStatus::Failed,
                None,
                Some("not a writable video field".into()),
            ));
            continue;
        };
        let old = mp4_get(&tag, def.mp4);
        if edit.key == "video.year" {
            if let Some(v) = &edit.value {
                if !valid_year(v) {
                    outcomes.push(outcome(
                        edit,
                        FieldStatus::Failed,
                        old,
                        Some(format!("video.year expects an integer year, got {v:?}")),
                    ));
                    continue;
                }
            }
        }
        mp4_set(&mut tag, def.mp4, edit.value.as_deref());
        outcomes.push(outcome(edit, edit_status(&old, edit), old, None));
    }

    cur.set_position(0);
    tag.write_to(&mut cur).map_err(|e| {
        MetaError::new(ErrorCode::WriteFailed, format!("cannot write MP4 tag: {e}"))
            .with_hint("mp4ameta needs ftyp + moov + mdat atoms to rewrite tags")
    })?;
    Ok((cur.into_inner(), outcomes))
}

// ===========================================================================
// EBML (Matroska / WebM)
// ===========================================================================

#[derive(Clone)]
pub(crate) struct EbmlElement {
    /// Element ID including the length-marker bits (e.g. 0x1A45DFA3).
    pub id: u64,
    /// Bytes occupied by id + size varints.
    pub header_len: usize,
    /// Absolute offset of the element header.
    pub offset: usize,
    /// Content length; `u64::MAX` = unknown (runs to end of parent).
    pub data_len: u64,
}

impl EbmlElement {
    /// Header + content, clamped by the parent's end for unknown sizes.
    pub fn total_len(&self, parent_end: usize) -> usize {
        if self.data_len == u64::MAX {
            parent_end.saturating_sub(self.offset)
        } else {
            self.header_len + self.data_len as usize
        }
    }
    pub fn content<'a>(&self, bytes: &'a [u8], parent_end: usize) -> &'a [u8] {
        let start = self.offset + self.header_len;
        let end = if self.data_len == u64::MAX {
            parent_end
        } else {
            (start + self.data_len as usize).min(parent_end)
        };
        let end = end.min(bytes.len());
        if start >= end {
            &[]
        } else {
            &bytes[start..end]
        }
    }
}

/// Read an EBML variable-length integer. `keep_marker` keeps the length
/// prefix bits (element IDs); sizes strip them. Returns (value, byte_len).
pub(crate) fn ebml_vint(bytes: &[u8], pos: usize, keep_marker: bool) -> Option<(u64, usize)> {
    let first = *bytes.get(pos)?;
    if first == 0 {
        return None;
    }
    // Length = position of the first set bit (1..=8 for u8 values).
    let len = first.leading_zeros() as usize + 1;
    if pos + len > bytes.len() {
        return None;
    }
    let mut val: u64 = if keep_marker {
        first as u64
    } else {
        (first & (0xFFu8 >> len)) as u64
    };
    for i in 1..len {
        val = (val << 8) | bytes[pos + i] as u64;
    }
    Some((val, len))
}

/// Walk one level of EBML elements inside `bytes[start..end]`.
pub(crate) fn walk_ebml(bytes: &[u8], start: usize, end: usize) -> Vec<EbmlElement> {
    let mut out = Vec::new();
    let mut o = start;
    while o < end && o < bytes.len() {
        let Some((id, id_len)) = ebml_vint(bytes, o, true) else { break };
        let Some((size, size_len)) = ebml_vint(bytes, o + id_len, false) else { break };
        // All data bits set = "unknown size" (streams until parent ends).
        let unknown = size == (1u64 << (7 * size_len)) - 1;
        let data_len = if unknown { u64::MAX } else { size };
        let el = EbmlElement { id, header_len: id_len + size_len, offset: o, data_len };
        let total = el.total_len(end);
        out.push(el);
        if total == 0 {
            break;
        }
        o += total;
    }
    out
}

pub(crate) fn ebml_uint(data: &[u8]) -> Option<u64> {
    if data.is_empty() || data.len() > 8 {
        return None;
    }
    Some(data.iter().fold(0u64, |v, &b| (v << 8) | b as u64))
}

pub(crate) fn ebml_float(data: &[u8]) -> Option<f64> {
    match data.len() {
        4 => Some(f32::from_be_bytes(data.try_into().ok()?) as f64),
        8 => Some(f64::from_be_bytes(data.try_into().ok()?)),
        _ => None,
    }
}

pub(crate) fn ebml_text(data: &[u8]) -> Option<String> {
    let s = String::from_utf8_lossy(data);
    let s = s.trim_end_matches('\0').to_string();
    (!s.is_empty()).then_some(s)
}

// element ids we care about (pub(crate) for struct_video's element naming)
pub(crate) const E_SEGMENT: u64 = 0x18538067;
pub(crate) const E_INFO: u64 = 0x1549A966;
pub(crate) const E_TRACKS: u64 = 0x1654AE6B;
pub(crate) const E_TRACK_ENTRY: u64 = 0xAE;
pub(crate) const E_TAGS: u64 = 0x1254C367;
pub(crate) const E_TAG: u64 = 0x7373;
pub(crate) const E_SIMPLETAG: u64 = 0x67C8;
pub(crate) const E_TAG_NAME: u64 = 0x45A3;
pub(crate) const E_TAG_STRING: u64 = 0x4487;
pub(crate) const E_TITLE: u64 = 0x7BA9;
pub(crate) const E_MUXINGAPP: u64 = 0x4D80;
pub(crate) const E_WRITINGAPP: u64 = 0x5741;
pub(crate) const E_DURATION: u64 = 0x4489;
pub(crate) const E_TIMESCALE: u64 = 0x2AD7B1;
pub(crate) const E_TRACK_TYPE: u64 = 0x83;
pub(crate) const E_CODEC_ID: u64 = 0x86;
pub(crate) const E_CODEC_PRIVATE: u64 = 0x63A2;
pub(crate) const E_VIDEO: u64 = 0xE0;
pub(crate) const E_PIXEL_WIDTH: u64 = 0xB0;
pub(crate) const E_PIXEL_HEIGHT: u64 = 0xBA;
pub(crate) const E_DEFAULT_DURATION: u64 = 0x23E383;

fn mkv_codec_name(codec_id: &str, codec_private: &[u8]) -> String {
    match codec_id {
        "V_MS/VFW/FOURCC" => {
            // CodecPrivate is a BITMAPINFOHEADER; biCompression @ +16.
            if codec_private.len() >= 20 {
                return String::from_utf8_lossy(&codec_private[16..20]).trim().to_lowercase();
            }
            "vfw fourcc".into()
        }
        "V_MPEG4/ISO/AVC" => "h264".into(),
        "V_MPEGH/ISO/HEVC" => "hevc".into(),
        "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP" => "mpeg4".into(),
        "V_MPEG4/MS/V3" => "msmpeg4v3".into(),
        "V_MPEG1" => "mpeg1".into(),
        "V_MPEG2" => "mpeg2".into(),
        "V_VP8" => "vp8".into(),
        "V_VP9" => "vp9".into(),
        "V_AV1" => "av1".into(),
        "V_THEORA" => "theora".into(),
        "V_PRORES" => "prores".into(),
        "V_REAL/RV40" => "rv40".into(),
        "V_UNCOMPRESSED" => "raw".into(),
        other => other.to_ascii_lowercase(),
    }
}

/// Collect `TagName`/`TagString` pairs from a SimpleTag, recursing into
/// nested SimpleTags.
fn mkv_simple_tags(bytes: &[u8], simple: &EbmlElement, end: usize, out: &mut Vec<(String, String)>) {
    let el_end = simple.offset + simple.total_len(end);
    let mut name = None;
    let mut value = None;
    for sub in walk_ebml(bytes, simple.offset + simple.header_len, el_end) {
        match sub.id {
            E_TAG_NAME => name = ebml_text(sub.content(bytes, el_end)),
            E_TAG_STRING => value = ebml_text(sub.content(bytes, el_end)),
            E_SIMPLETAG => mkv_simple_tags(bytes, &sub, el_end, out),
            _ => {}
        }
    }
    if let (Some(n), Some(v)) = (name, value) {
        out.push((n, v));
    }
}

/// Parsed Matroska facts: field values + structural facts.
fn read_mkv_bytes(bytes: &[u8]) -> BTreeMap<&'static str, Option<String>> {
    let mut vals: BTreeMap<&'static str, Option<String>> = BTreeMap::new();
    let end = bytes.len();
    let top = walk_ebml(bytes, 0, end);
    let Some(segment) = top.iter().find(|e| e.id == E_SEGMENT) else {
        return vals;
    };
    let seg_end = segment.offset + segment.total_len(end);

    let mut tags: Vec<(String, String)> = Vec::new();
    let mut writing_app = None;
    let mut muxing_app = None;
    let mut info_title = None;
    let mut timecode_scale = 1_000_000u64;
    let mut duration_val = None;
    let mut saw_tags_elem = false;

    for el in walk_ebml(bytes, segment.offset + segment.header_len, seg_end) {
        let el_end = el.offset + el.total_len(end);
        match el.id {
            E_INFO => {
                for sub in walk_ebml(bytes, el.offset + el.header_len, el_end) {
                    let d = sub.content(bytes, el_end);
                    match sub.id {
                        E_TITLE => info_title = ebml_text(d),
                        E_WRITINGAPP => writing_app = ebml_text(d),
                        E_MUXINGAPP => muxing_app = ebml_text(d),
                        E_TIMESCALE => timecode_scale = ebml_uint(d).unwrap_or(1_000_000),
                        E_DURATION => duration_val = ebml_float(d),
                        _ => {}
                    }
                }
            }
            E_TRACKS => {
                for entry in walk_ebml(bytes, el.offset + el.header_len, el_end) {
                    if entry.id != E_TRACK_ENTRY {
                        continue;
                    }
                    let e_end = entry.offset + entry.total_len(end);
                    let mut track_type = None;
                    let mut codec_id = None;
                    let mut codec_private: &[u8] = &[];
                    let mut w = None;
                    let mut h = None;
                    let mut frame_ns = None;
                    for sub in walk_ebml(bytes, entry.offset + entry.header_len, e_end) {
                        let d = sub.content(bytes, e_end);
                        match sub.id {
                            E_TRACK_TYPE => track_type = ebml_uint(d),
                            E_CODEC_ID => codec_id = ebml_text(d),
                            E_CODEC_PRIVATE => codec_private = d,
                            E_DEFAULT_DURATION => frame_ns = ebml_uint(d),
                            E_VIDEO => {
                                let v_end = sub.offset + sub.total_len(e_end);
                                for vel in walk_ebml(bytes, sub.offset + sub.header_len, v_end) {
                                    let vd = vel.content(bytes, v_end);
                                    match vel.id {
                                        E_PIXEL_WIDTH => w = ebml_uint(vd),
                                        E_PIXEL_HEIGHT => h = ebml_uint(vd),
                                        _ => {}
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    // TrackType 1 = video; first video track wins.
                    if track_type == Some(1) && !has_val(&vals, "video.codec") {
                        if let Some(id) = codec_id {
                            vals.insert("video.codec", Some(mkv_codec_name(&id, codec_private)));
                        }
                        if let Some(w) = w {
                            vals.insert("video.width", Some(w.to_string()));
                        }
                        if let Some(h) = h {
                            vals.insert("video.height", Some(h.to_string()));
                        }
                        if let Some(ns) = frame_ns {
                            if ns > 0 {
                                vals.insert("video.fps", Some(fmt_fps(1e9 / ns as f64)));
                            }
                        }
                    }
                }
            }
            E_TAGS => {
                saw_tags_elem = true;
                for t in walk_ebml(bytes, el.offset + el.header_len, el_end) {
                    if t.id == E_TAG {
                        let t_end = t.offset + t.total_len(end);
                        for st in walk_ebml(bytes, t.offset + t.header_len, t_end) {
                            if st.id == E_SIMPLETAG {
                                mkv_simple_tags(bytes, &st, t_end, &mut tags);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(d) = duration_val {
        let secs = d * timecode_scale as f64 / 1e9;
        vals.insert("video.duration_seconds", Some(fmt_secs(secs)));
        vals.insert("video.duration", Some(fmt_hms(secs)));
    }
    // SimpleTags win over Info values.
    for def in FIELD_MAP {
        if let Some((_, v)) = tags.iter().find(|(n, _)| def.mkv.iter().any(|m| m.eq_ignore_ascii_case(n))) {
            vals.insert(def.key, Some(v.clone()));
        }
    }
    if !has_val(&vals, "video.title") {
        vals.insert("video.title", info_title);
    }
    if !has_val(&vals, "video.encoder") {
        vals.insert("video.encoder", writing_app.or(muxing_app));
    }
    vals.insert(
        "video.tag_type",
        Some(if saw_tags_elem { "EBML Tags".into() } else { "EBML (no Tags element)".into() }),
    );
    vals
}

fn read_mkv(bytes: &[u8]) -> Result<Vec<MetaField>> {
    Ok(collect(read_mkv_bytes(bytes)))
}

// ===========================================================================
// AVI (RIFF)
// ===========================================================================

#[derive(Clone)]
pub(crate) struct RiffChunk {
    /// Offset of the 8-byte chunk header.
    pub offset: usize,
    /// Declared content size (excludes pad byte).
    pub size: u32,
    pub fourcc: [u8; 4],
}

impl RiffChunk {
    /// Header + data + pad byte.
    pub fn total_len(&self) -> usize {
        8 + self.size as usize + (self.size as usize & 1)
    }
    pub fn data_range(&self, limit: usize) -> Range<usize> {
        let start = (self.offset + 8).min(limit);
        let end = (self.offset + 8 + self.size as usize).min(limit);
        start..end.max(start)
    }
    pub fn data<'a>(&self, bytes: &'a [u8], limit: usize) -> &'a [u8] {
        let r = self.data_range(limit.min(bytes.len()));
        &bytes[r]
    }
}

/// Walk RIFF chunks inside `bytes[start..end]`.
pub(crate) fn walk_riff_chunks(bytes: &[u8], start: usize, end: usize) -> Vec<RiffChunk> {
    let mut out = Vec::new();
    let end = end.min(bytes.len());
    let mut o = start;
    while o + 8 <= end {
        let fourcc: [u8; 4] = bytes[o..o + 4].try_into().unwrap();
        let size = u32::from_le_bytes(bytes[o + 4..o + 8].try_into().unwrap());
        out.push(RiffChunk { offset: o, size, fourcc });
        o += 8 + size as usize + (size as usize & 1);
    }
    out
}

/// A LIST's contents: list type fourcc + child chunks.
pub(crate) fn riff_list_children(bytes: &[u8], list: &RiffChunk, limit: usize) -> Option<([u8; 4], Vec<RiffChunk>)> {
    let r = list.data_range(limit.min(bytes.len()));
    if r.len() < 4 {
        return None;
    }
    let kind: [u8; 4] = bytes[r.start..r.start + 4].try_into().unwrap();
    Some((kind, walk_riff_chunks(bytes, r.start + 4, r.end)))
}

pub(crate) fn decode_info_text(raw: &[u8]) -> String {
    let trimmed = match raw.iter().position(|&b| b == 0) {
        Some(i) => &raw[..i],
        None => raw,
    };
    match std::str::from_utf8(trimmed) {
        Ok(s) => s.to_string(),
        Err(_) => trimmed.iter().map(|&b| b as char).collect(), // latin-1-ish
    }
}

fn info_fourcc_to_key(fourcc: &[u8; 4]) -> Option<&'static str> {
    FIELD_MAP
        .iter()
        .find(|d| d.avi == Some(fourcc))
        .map(|d| d.key)
}

fn avi_year(raw: &str) -> String {
    // ICRD often holds a full date; surface just the year.
    raw.split(|c: char| !c.is_ascii_digit())
        .find(|s| s.len() == 4)
        .map(|s| s.to_string())
        .unwrap_or_else(|| raw.to_string())
}

pub(crate) fn avi_codec_name(fcc: &[u8; 4]) -> String {
    let upper: Vec<u8> = fcc.iter().map(|b| b.to_ascii_uppercase()).collect();
    match upper.as_slice() {
        b"XVID" => "xvid".into(),
        b"DIVX" | b"DX50" => "divx".into(),
        b"FMP4" => "mpeg4".into(),
        b"H264" | b"X264" | b"AVC1" => "h264".into(),
        b"HEVC" | b"HVC1" => "hevc".into(),
        b"MJPG" | b"MJPA" | b"MJPB" => "mjpeg".into(),
        b"DVSD" | b"DV25" | b"DV50" => "dv".into(),
        b"WMV1" | b"WMV2" | b"WMV3" => "wmv".into(),
        b"VP80" => "vp8".into(),
        b"VP90" => "vp9".into(),
        b"AV01" => "av1".into(),
        b"DIB " | b"RGB " | b"RAW " | b"\0\0\0\0" => "raw (uncompressed)".into(),
        b"YUY2" | b"UYVY" | b"I420" | b"YV12" => "raw yuv".into(),
        _ => String::from_utf8_lossy(fcc).trim().to_lowercase(),
    }
}

fn avih_fields(d: &[u8], vals: &mut BTreeMap<&'static str, Option<String>>) -> Option<(u32, u32)> {
    let usec_per_frame = u32::from_le_bytes(d.get(0..4)?.try_into().ok()?);
    let total_frames = u32::from_le_bytes(d.get(16..20)?.try_into().ok()?);
    if let Some(w) = d.get(32..36).map(|b| u32::from_le_bytes(b.try_into().unwrap())) {
        if w > 0 {
            vals.insert("video.width", Some(w.to_string()));
        }
    }
    if let Some(h) = d.get(36..40).map(|b| u32::from_le_bytes(b.try_into().unwrap())) {
        if h > 0 {
            vals.insert("video.height", Some(h.to_string()));
        }
    }
    Some((usec_per_frame, total_frames))
}

/// Pull codec fourcc + dims + fps hints out of a `strl` (stream) list.
fn parse_avi_strl(
    bytes: &[u8],
    kids: &[RiffChunk],
    limit: usize,
    vals: &mut BTreeMap<&'static str, Option<String>>,
) {
    let mut is_video = false;
    let mut codec = None;
    let mut rate_scale = None;
    for k in kids {
        match &k.fourcc {
            b"strh" => {
                let d = k.data(bytes, limit);
                if d.len() >= 8 {
                    is_video = &d[0..4] == b"vids";
                    if is_video {
                        let fcc: [u8; 4] = d[4..8].try_into().unwrap_or_default();
                        codec = Some(avi_codec_name(&fcc));
                    }
                    // dwScale @ +20, dwRate @ +24 → fps = rate/scale
                    if d.len() >= 28 {
                        let scale = u32::from_le_bytes(d[20..24].try_into().unwrap_or_default());
                        let rate = u32::from_le_bytes(d[24..28].try_into().unwrap_or_default());
                        if scale > 0 {
                            rate_scale = Some(rate as f64 / scale as f64);
                        }
                    }
                }
            }
            b"strf" if is_video => {
                let d = k.data(bytes, limit);
                // BITMAPINFOHEADER: biSize(4) biWidth(4) biHeight(4)…
                if d.len() >= 12 {
                    let w = i32::from_le_bytes(d[4..8].try_into().unwrap_or_default());
                    let h = i32::from_le_bytes(d[8..12].try_into().unwrap_or_default());
                    if w > 0 {
                        vals.entry("video.width").or_insert_with(|| Some(w.to_string()));
                    }
                    if h != 0 {
                        vals.entry("video.height").or_insert_with(|| Some(h.unsigned_abs().to_string()));
                    }
                }
            }
            _ => {}
        }
    }
    if is_video {
        if let Some(c) = codec {
            vals.entry("video.codec").or_insert(Some(c));
        }
        if let Some(fps) = rate_scale {
            vals.entry("video.fps").or_insert_with(|| Some(fmt_fps(fps)));
        }
    }
}

/// Field values plus INFO entries that have no schema mapping (kept verbatim).
type AviValues = (BTreeMap<&'static str, Option<String>>, Vec<([u8; 4], String)>);

/// Returns (field values, unmapped INFO entries).
fn read_avi_bytes(bytes: &[u8]) -> AviValues {
    let mut vals: BTreeMap<&'static str, Option<String>> = BTreeMap::new();
    let mut extra: Vec<([u8; 4], String)> = Vec::new();
    let end = bytes.len();
    if end < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"AVI " {
        return (vals, extra);
    }
    let riff_end = ((u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize) + 8).min(end);
    let chunks = walk_riff_chunks(bytes, 12, riff_end);

    let mut usec_per_frame = None;
    let mut total_frames = None;
    let mut info_seen = false;

    for c in &chunks {
        match &c.fourcc {
            b"avih" => {
                if let Some((us, frames)) = avih_fields(c.data(bytes, riff_end), &mut vals) {
                    usec_per_frame = Some(us);
                    total_frames = Some(frames);
                }
            }
            b"LIST" => {
                let Some((list_type, kids)) = riff_list_children(bytes, c, riff_end) else {
                    continue;
                };
                match &list_type {
                    b"INFO" => {
                        info_seen = true;
                        for k in &kids {
                            let text = decode_info_text(k.data(bytes, riff_end));
                            match info_fourcc_to_key(&k.fourcc) {
                                Some(key) => {
                                    let v = if key == "video.year" { avi_year(&text) } else { text };
                                    vals.entry(key).or_insert(Some(v));
                                }
                                None => extra.push((k.fourcc, text)),
                            }
                        }
                    }
                    b"hdrl" => {
                        for k in &kids {
                            match &k.fourcc {
                                b"avih" => {
                                    if let Some((us, frames)) = avih_fields(k.data(bytes, riff_end), &mut vals) {
                                        usec_per_frame = Some(us);
                                        total_frames = Some(frames);
                                    }
                                }
                                b"LIST" => {
                                    if let Some((kind, strl_kids)) = riff_list_children(bytes, k, riff_end) {
                                        if &kind == b"strl" {
                                            parse_avi_strl(bytes, &strl_kids, riff_end, &mut vals);
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    if let (Some(us), true) = (usec_per_frame, usec_per_frame.map(|u| u > 0).unwrap_or(false)) {
        let fps = 1_000_000.0 / us as f64;
        vals.insert("video.fps", Some(fmt_fps(fps)));
        if let Some(frames) = total_frames {
            let secs = frames as f64 * us as f64 / 1_000_000.0;
            vals.insert("video.duration_seconds", Some(fmt_secs(secs)));
            vals.insert("video.duration", Some(fmt_hms(secs)));
        }
    }
    vals.insert(
        "video.tag_type",
        Some(if info_seen { "AVI INFO".into() } else { "AVI (no INFO list)".into() }),
    );
    (vals, extra)
}

fn read_avi(bytes: &[u8]) -> Result<Vec<MetaField>> {
    let (vals, extra) = read_avi_bytes(bytes);
    let mut fields = collect(vals);
    // Unmapped INFO entries are surfaced read-only so nothing is hidden.
    for (fcc, text) in extra {
        if text.is_empty() {
            continue;
        }
        let name = String::from_utf8_lossy(&fcc).to_string();
        fields.push(MetaField {
            key: format!("video.info_{name}"),
            namespace: "video".into(),
            label: format!("AVI INFO {name}"),
            value: Some(text),
            raw: None,
            writable: false,
            value_kind: ValueKind::Text,
            description: Some("Unmapped AVI INFO entry (read-only).".into()),
            example: None,
            exif_ifd: None,
        });
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(fields)
}

// ---------------------------------------------------------------------------
// AVI write — rebuild the RIFF, preserving every other chunk verbatim.
// ---------------------------------------------------------------------------

fn apply_avi(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"AVI " {
        return Err(MetaError::new(
            ErrorCode::CorruptFile,
            "not a RIFF AVI file (expected 'RIFF....AVI ')",
        ));
    }
    let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let riff_end = (riff_size + 8).min(bytes.len());
    let chunks = walk_riff_chunks(bytes, 12, riff_end);

    // The canonical INFO list is a top-level LIST INFO inside RIFF AVI.
    let info_idx = chunks.iter().position(|c| {
        &c.fourcc == b"LIST"
            && riff_list_children(bytes, c, riff_end)
                .map(|(t, _)| &t == b"INFO")
                .unwrap_or(false)
    });

    // Existing INFO entries in order, preserving unmapped keys verbatim.
    let mut entries: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    if let Some(i) = info_idx {
        if let Some((_, kids)) = riff_list_children(bytes, &chunks[i], riff_end) {
            for k in &kids {
                entries.push((k.fourcc, k.data(bytes, riff_end).to_vec()));
            }
        }
    }

    let old_of = |key: &str| -> Option<String> {
        let fcc = field_def(key)?.avi?;
        entries.iter().find(|(f, _)| f == fcc).map(|(_, v)| {
            let t = decode_info_text(v);
            if key == "video.year" { avi_year(&t) } else { t }
        })
    };

    let mut outcomes = Vec::with_capacity(edits.len());
    let mut pending: Vec<(&'static [u8; 4], Option<Vec<u8>>)> = Vec::new();
    for edit in edits {
        let Some(def) = field_def(&edit.key) else {
            outcomes.push(outcome(edit, FieldStatus::Failed, None, Some("not a writable video field".into())));
            continue;
        };
        let Some(fcc) = def.avi else {
            outcomes.push(outcome(edit, FieldStatus::Failed, None, Some("no AVI INFO mapping".into())));
            continue;
        };
        let old = old_of(&edit.key);
        if let Some(v) = &edit.value {
            if edit.key == "video.year" && !valid_year(v) {
                outcomes.push(outcome(
                    edit,
                    FieldStatus::Failed,
                    old,
                    Some(format!("video.year expects an integer year, got {v:?}")),
                ));
                continue;
            }
        }
        pending.push((fcc, edit.value.as_ref().map(|v| v.as_bytes().to_vec())));
        outcomes.push(outcome(edit, edit_status(&old, edit), old, None));
    }

    // Apply mutations to the ordered entries (replace in place or append).
    for (fcc, new_val) in pending {
        match new_val {
            Some(v) => {
                if let Some(slot) = entries.iter_mut().find(|(f, _)| f == fcc) {
                    slot.1 = v;
                } else {
                    entries.push((*fcc, v));
                }
            }
            None => entries.retain(|(f, _)| f != fcc),
        }
    }

    // Serialize the new LIST INFO (None = drop the list entirely).
    let info_list: Option<Vec<u8>> = if entries.is_empty() {
        None
    } else {
        let mut body = b"INFO".to_vec();
        for (fcc, v) in &entries {
            let mut data = v.clone();
            if !data.ends_with(&[0]) {
                data.push(0); // NUL-terminated by convention
            }
            body.extend_from_slice(fcc);
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(&data);
            if data.len() & 1 == 1 {
                body.push(0);
            }
        }
        let mut list = b"LIST".to_vec();
        list.extend_from_slice(&(body.len() as u32).to_le_bytes());
        list.extend_from_slice(&body);
        if body.len() & 1 == 1 {
            list.push(0);
        }
        Some(list)
    };

    // Rebuild the RIFF body: copy non-INFO chunks verbatim, splice the new
    // INFO list where the old one was (or append at the end).
    let mut body = b"AVI ".to_vec();
    let mut inserted = false;
    for (i, c) in chunks.iter().enumerate() {
        if Some(i) == info_idx {
            if let Some(list) = &info_list {
                body.extend_from_slice(list);
            }
            inserted = true;
            continue;
        }
        let end = (c.offset + c.total_len()).min(riff_end);
        body.extend_from_slice(&bytes[c.offset..end]);
    }
    if !inserted {
        if let Some(list) = &info_list {
            body.extend_from_slice(list);
        }
    }

    let mut out = Vec::with_capacity(body.len() + 8 + (bytes.len() - riff_end));
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&0u32.to_le_bytes()); // patched below
    out.extend_from_slice(&body);
    // Anything past the first RIFF's declared end (RIFF AVIX chunks, junk)
    // belongs to the next RIFF, not this one — preserve verbatim.
    out.extend_from_slice(&bytes[riff_end..]);
    // RIFF size = everything after the size field; `body` already starts
    // with the "AVI " form type.
    let riff_size = body.len() as u32;
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    Ok((out, outcomes))
}

// ===========================================================================
// Stored-declaration patches — durations, frame timing, display dims
// ===========================================================================

const TIMING_KEYS: &[&str] = &[
    "video.duration",
    "video.duration_seconds",
    "video.fps",
    "video.width",
    "video.height",
    "audio.duration",
    "audio.duration_seconds",
];

fn is_timing_key(key: &str) -> bool {
    TIMING_KEYS.contains(&key)
}

/// Parse a seconds value: "90", "90.5", "1:30", "1:30:20.5".
fn parse_duration_secs(v: &str) -> Option<f64> {
    let s = v.trim();
    if s.contains(':') {
        let mut it = s.split(':').collect::<Vec<_>>();
        if it.len() > 3 {
            return None;
        }
        let mut secs: f64 = it.pop()?.trim().parse().ok()?;
        if let Some(m) = it.pop() {
            secs += m.trim().parse::<f64>().ok()? * 60.0;
        }
        if let Some(h) = it.pop() {
            secs += h.trim().parse::<f64>().ok()? * 3600.0;
        }
        Some(secs)
    } else {
        s.parse().ok()
    }
}

/// Poke an mvhd/mdhd-style fullbox: `timescale` at +12 (v0) / +20 (v1),
/// `duration` at +16 u32 (v0) / +24 u64 (v1). Absolute `content` offset.
fn poke_mvhd_like(out: &mut [u8], content: usize, end: usize, secs: f64) -> bool {
    let Some(&version) = out.get(content) else { return false };
    let (ts_at, dur_at, wide) = match version {
        0 => (content + 12, content + 16, 4usize),
        1 => (content + 20, content + 24, 8usize),
        _ => return false,
    };
    if dur_at + wide > end || dur_at + wide > out.len() {
        return false;
    }
    let ts = u32::from_be_bytes(out.get(ts_at..ts_at + 4).unwrap().try_into().unwrap());
    if ts == 0 {
        return false;
    }
    let units = (secs * ts as f64).round().max(0.0) as u64;
    match wide {
        4 => out[dur_at..dur_at + 4]
            .copy_from_slice(&(units.min(u32::MAX as u64) as u32).to_be_bytes()),
        _ => out[dur_at..dur_at + 8].copy_from_slice(&units.to_be_bytes()),
    }
    true
}

/// `video.duration`/`duration_seconds`/`width`/`height` on MP4/M4A:
/// mvhd (movie duration) + every trak's tkhd (track duration and the
/// 16.16 fixed-point display dims) + mdhd (media duration) — all
/// same-length field writes, the mdat bitstream is never touched.
fn patch_mp4_timing(
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut out = bytes.to_vec();
    let limit = bytes.len();
    let top = walk_mp4_boxes(bytes, 0, limit);
    let mut outcomes = Vec::with_capacity(edits.len());
    let Some(moov) = find_box(&top, b"moov").cloned() else {
        for e in edits {
            outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("no moov atom — nothing stored to patch".into()),
            ));
        }
        return Ok((out, outcomes));
    };
    let moov_end = moov.end(limit);
    let moov_kids = mp4_children(bytes, &moov, limit);

    // Gather poke targets before touching `out`.
    struct DurTarget {
        content: usize,
        end: usize,
    }
    let mut dur_targets: Vec<DurTarget> = Vec::new();
    if let Some(mvhd) = find_box(&moov_kids, b"mvhd") {
        dur_targets.push(DurTarget {
            content: mvhd.offset + mvhd.header,
            end: moov_end,
        });
    }
    let mut tkhd_boxes = Vec::new();
    for trak in moov_kids.iter().filter(|b| &b.fourcc == b"trak") {
        let tk = mp4_children(bytes, trak, limit);
        if let Some(tkhd) = find_box(&tk, b"tkhd") {
            tkhd_boxes.push(tkhd.clone());
        }
        if let Some(mdia) = find_box(&tk, b"mdia") {
            let md = mp4_children(bytes, mdia, limit);
            if let Some(mdhd) = find_box(&md, b"mdhd") {
                dur_targets.push(DurTarget {
                    content: mdhd.offset + mdhd.header,
                    end: moov_end,
                });
            }
        }
    }

    for e in edits {
        let Some(v) = e.value.as_deref() else {
            outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("cannot remove a stored declaration".into()),
            ));
            continue;
        };
        match e.key.as_str() {
            "video.duration" | "video.duration_seconds" | "audio.duration"
            | "audio.duration_seconds" => match parse_duration_secs(v) {
                Some(secs) if secs >= 0.0 => {
                    let mut n = 0;
                    for t in &dur_targets {
                        n += poke_mvhd_like(&mut out, t.content, t.end, secs) as usize;
                    }
                    // tkhd duration offsets differ from mvhd: v0 +20 u32,
                    // v1 +28 u64 (after creation/modification/trackid/reserved).
                    for tkhd in &tkhd_boxes {
                        let c = tkhd.offset + tkhd.header;
                        let Some(&ver) = out.get(c) else { continue };
                        let (dur_at, wide) = match ver {
                            0 => (c + 20, 4usize),
                            1 => (c + 28, 8usize),
                            _ => continue,
                        };
                        // track duration lives in *movie* timescale units —
                        // recover it from mvhd.
                        if let Some(mvhd) = find_box(&moov_kids, b"mvhd") {
                            let mc = mvhd.offset + mvhd.header;
                            let mv = out.get(mc).copied().unwrap_or(0);
                            let ts_at = if mv == 1 { mc + 20 } else { mc + 12 };
                            let Some(tsb) = out.get(ts_at..ts_at + 4) else { continue };
                            let ts = u32::from_be_bytes(tsb.try_into().unwrap());
                            if ts == 0 {
                                continue;
                            }
                            let units = (secs * ts as f64).round().max(0.0) as u64;
                            if dur_at + wide <= out.len() {
                                if wide == 4 {
                                    out[dur_at..dur_at + 4].copy_from_slice(
                                        &(units.min(u32::MAX as u64) as u32).to_be_bytes(),
                                    );
                                } else {
                                    out[dur_at..dur_at + 8]
                                        .copy_from_slice(&units.to_be_bytes());
                                }
                                n += 1;
                            }
                        }
                    }
                    if n == 0 {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Failed,
                            None,
                            Some("mvhd/tkhd atoms not found".into()),
                        ));
                    } else {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Applied,
                            None,
                            Some(format!(
                                "duration declaration patched in {n} atom(s) — stream \
                                 untouched; players report {v}"
                            )),
                        ));
                    }
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected seconds or h:mm:ss(.s)".into()),
                )),
            },
            "video.width" | "video.height" => match v.trim().parse::<u32>() {
                Ok(n) if (1..65536).contains(&n) => {
                    let fixed = n << 16;
                    let mut n_poked = 0;
                    for tkhd in &tkhd_boxes {
                        // tkhd: w/h are the last 8 bytes (16.16 fixed point).
                        let box_end = tkhd.end(limit);
                        let at = if e.key == "video.width" {
                            box_end - 8
                        } else {
                            box_end - 4
                        };
                        if at + 4 <= out.len() {
                            out[at..at + 4].copy_from_slice(&fixed.to_be_bytes());
                            n_poked += 1;
                        }
                    }
                    if n_poked == 0 {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Failed,
                            None,
                            Some("no tkhd display dims to patch".into()),
                        ));
                    } else {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Applied,
                            None,
                            Some(
                                "tkhd display dims patched — coded dims in stsd unchanged; \
                                 players may show either"
                                    .into(),
                            ),
                        ));
                    }
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected an integer 1..=65535".into()),
                )),
            },
            "video.fps" => outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some(
                    "MP4 frame timing lives in stts tables — patching it re-times \
                     playback, not just the reported value"
                        .into(),
                ),
            )),
            _ => outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("not a patchable video field".into()),
            )),
        }
    }
    Ok((out, outcomes))
}

/// AVI stored-field pokes: `avih` (µs/frame, total frames, display dims)
/// + `strh` dwLength + `strf` BITMAPINFOHEADER dims.
fn patch_avi_timing(
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"AVI " {
        return Err(MetaError::new(
            ErrorCode::CorruptFile,
            "not a RIFF AVI file (expected 'RIFF....AVI ')",
        ));
    }
    let mut out = bytes.to_vec();
    let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let riff_end = (riff_size + 8).min(bytes.len());
    let chunks = walk_riff_chunks(bytes, 12, riff_end);

    // Collect poke offsets: avih data, strh data, strf data.
    let mut avih_data: Option<usize> = None;
    let mut strh_data: Vec<usize> = Vec::new();
    let mut strf_data: Vec<usize> = Vec::new();
    for c in &chunks {
        if &c.fourcc == b"LIST" {
            if let Some((t, kids)) = riff_list_children(bytes, c, riff_end) {
                if &t == b"hdrl" {
                    for k in &kids {
                        match &k.fourcc {
                            b"avih" => avih_data = Some(k.data_range(riff_end).start),
                            b"LIST" => {
                                if let Some((st, skids)) =
                                    riff_list_children(bytes, k, riff_end)
                                {
                                    if &st == b"strl" {
                                        for sk in &skids {
                                            match &sk.fourcc {
                                                b"strh" => strh_data
                                                    .push(sk.data_range(riff_end).start),
                                                b"strf" => strf_data
                                                    .push(sk.data_range(riff_end).start),
                                                _ => {}
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    // Fallback: some files keep avih at top level.
    if avih_data.is_none() {
        if let Some(c) = chunks.iter().find(|c| &c.fourcc == b"avih") {
            avih_data = Some(c.data_range(riff_end).start);
        }
    }
    let Some(ah) = avih_data else {
        let outcomes = edits
            .iter()
            .map(|e| outcome(e, FieldStatus::Failed, None, Some("no avih chunk".into())))
            .collect();
        return Ok((out, outcomes));
    };

    fn rd32(buf: &[u8], at: usize) -> Option<u32> {
        buf.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }

    let mut outcomes = Vec::with_capacity(edits.len());
    for e in edits {
        let Some(v) = e.value.as_deref() else {
            outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("cannot remove a stored declaration".into()),
            ));
            continue;
        };
        match e.key.as_str() {
            "video.fps" => match v.trim().parse::<f64>() {
                Ok(fps) if fps > 0.0 => {
                    let us = (1e6 / fps).round().max(1.0) as u32;
                    out[ah..ah + 4].copy_from_slice(&us.to_le_bytes());
                    // keep strh dwScale/dwRate consistent: rate = fps × scale
                    for sh in &strh_data {
                        if let Some(scale) = rd32(&out, sh + 20) {
                            if scale > 0 {
                                let rate = (fps * scale as f64).round() as u32;
                                out[sh + 24..sh + 28].copy_from_slice(&rate.to_le_bytes());
                            }
                        }
                    }
                    outcomes.push(outcome(
                        e,
                        FieldStatus::Applied,
                        rd32(&out, ah).map(|u| fmt_fps(1e6 / u as f64)),
                        Some(
                            "avih frame timing patched — frame data untouched; reported \
                             fps is now the declared value"
                                .into(),
                        ),
                    ));
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected a positive number".into()),
                )),
            },
            "video.duration" | "video.duration_seconds" => match parse_duration_secs(v) {
                Some(secs) if secs >= 0.0 => {
                    let us = rd32(&out, ah).unwrap_or(40000).max(1);
                    let frames = (secs * 1e6 / us as f64).round().max(0.0) as u32;
                    out[ah + 16..ah + 20].copy_from_slice(&frames.to_le_bytes());
                    for sh in &strh_data {
                        // dwLength is in *stream* units: frames = secs × rate/scale
                        if let (Some(scale), Some(rate)) = (rd32(&out, sh + 20), rd32(&out, sh + 24)) {
                            if scale > 0 {
                                let len = (secs * rate as f64 / scale as f64).round() as u32;
                                out[sh + 32..sh + 36].copy_from_slice(&len.to_le_bytes());
                            }
                        }
                    }
                    outcomes.push(outcome(
                        e,
                        FieldStatus::Applied,
                        rd32(&out, ah + 16).map(|f| fmt_secs(f as f64 * us as f64 / 1e6)),
                        Some(
                            "avih total-frames patched — stream untouched; players report \
                             the declared duration"
                                .into(),
                        ),
                    ));
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected seconds or h:mm:ss(.s)".into()),
                )),
            },
            "video.width" | "video.height" => match v.trim().parse::<u32>() {
                Ok(n) if n >= 1 => {
                    let at = if e.key == "video.width" { ah + 32 } else { ah + 36 };
                    out[at..at + 4].copy_from_slice(&n.to_le_bytes());
                    for sf in &strf_data {
                        // BITMAPINFOHEADER: biSize(4), biWidth(4), biHeight(4)
                        let fat = if e.key == "video.width" { sf + 4 } else { sf + 8 };
                        if fat + 4 <= out.len() {
                            out[fat..fat + 4]
                                .copy_from_slice(&(n as i32).to_le_bytes());
                        }
                    }
                    outcomes.push(outcome(
                        e,
                        FieldStatus::Applied,
                        rd32(&out, at).map(|x| x.to_string()),
                        Some(
                            "avih/strf dims patched — frame data untouched; readers trusting \
                             the header report the declared size"
                                .into(),
                        ),
                    ));
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected a positive integer".into()),
                )),
            },
            _ => outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("not a patchable video field".into()),
            )),
        }
    }
    Ok((out, outcomes))
}

/// Write `val` big-endian into `len` bytes — EBML uint/float pokes keep
/// the element's byte length so nothing downstream shifts.
fn ebml_poke_uint(out: &mut [u8], at: usize, len: usize, val: u64) -> bool {
    if len == 0 || len > 8 || at + len > out.len() {
        return false;
    }
    // All-ones is the "unknown" sentinel — can't be a real value.
    if val >= (1u64 << (8 * len)) - 1 && len < 8 {
        return false;
    }
    let be = val.to_be_bytes();
    out[at..at + len].copy_from_slice(&be[8 - len..]);
    true
}

/// MKV/WebM pokes: Info→Duration (float), TrackEntry→DefaultDuration
/// (ns/frame → fps), Video→PixelWidth/Height.
fn patch_mkv_timing(
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut out = bytes.to_vec();
    let end = bytes.len();
    let top = walk_ebml(bytes, 0, end);
    let mut outcomes = Vec::with_capacity(edits.len());
    let Some(segment) = top.iter().find(|e| e.id == E_SEGMENT).cloned() else {
        for e in edits {
            outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("no EBML Segment — nothing stored to patch".into()),
            ));
        }
        return Ok((out, outcomes));
    };
    let seg_end = segment.offset + segment.total_len(end);

    // Locate: Info/Duration + Timescale, TrackEntries (DefaultDuration,
    // PixelWidth/Height offsets).
    let mut dur_el: Option<EbmlElement> = None;
    let mut timescale = 1_000_000u64;
    let mut default_durs: Vec<EbmlElement> = Vec::new();
    let mut pixel_dims: Vec<(EbmlElement, EbmlElement)> = Vec::new();
    for el in walk_ebml(bytes, segment.offset + segment.header_len, seg_end) {
        let el_end = el.offset + el.total_len(end);
        match el.id {
            E_INFO => {
                for sub in walk_ebml(bytes, el.offset + el.header_len, el_end) {
                    match sub.id {
                        E_TIMESCALE => {
                            timescale = ebml_uint(sub.content(bytes, el_end))
                                .unwrap_or(1_000_000)
                        }
                        E_DURATION => dur_el = Some(sub.clone()),
                        _ => {}
                    }
                }
            }
            E_TRACKS => {
                for entry in walk_ebml(bytes, el.offset + el.header_len, el_end) {
                    if entry.id != E_TRACK_ENTRY {
                        continue;
                    }
                    let e_end = entry.offset + entry.total_len(end);
                    let mut def_dur = None;
                    let (mut pw, mut ph) = (None, None);
                    for sub in walk_ebml(bytes, entry.offset + entry.header_len, e_end) {
                        match sub.id {
                            E_DEFAULT_DURATION => def_dur = Some(sub.clone()),
                            E_VIDEO => {
                                let v_end = sub.offset + sub.total_len(e_end);
                                for vel in
                                    walk_ebml(bytes, sub.offset + sub.header_len, v_end)
                                {
                                    match vel.id {
                                        E_PIXEL_WIDTH => pw = Some(vel.clone()),
                                        E_PIXEL_HEIGHT => ph = Some(vel.clone()),
                                        _ => {}
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    if let Some(d) = def_dur {
                        default_durs.push(d);
                    }
                    if let (Some(a), Some(b)) = (pw, ph) {
                        pixel_dims.push((a, b));
                    }
                }
            }
            _ => {}
        }
    }

    for e in edits {
        let Some(v) = e.value.as_deref() else {
            outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("cannot remove a stored declaration".into()),
            ));
            continue;
        };
        match e.key.as_str() {
            "video.duration" | "video.duration_seconds" => match parse_duration_secs(v) {
                Some(secs) if secs >= 0.0 => {
                    let units = secs * 1e9 / timescale.max(1) as f64;
                    match &dur_el {
                        Some(d) => {
                            let at = d.offset + d.header_len;
                            let ok = match d.data_len {
                                4 => {
                                    let b = (units as f32).to_be_bytes();
                                    if at + 4 <= out.len() {
                                        out[at..at + 4].copy_from_slice(&b);
                                        true
                                    } else {
                                        false
                                    }
                                }
                                8 => {
                                    let b = units.to_be_bytes();
                                    if at + 8 <= out.len() {
                                        out[at..at + 8].copy_from_slice(&b);
                                        true
                                    } else {
                                        false
                                    }
                                }
                                _ => false,
                            };
                            if ok {
                                outcomes.push(outcome(
                                    e,
                                    FieldStatus::Applied,
                                    None,
                                    Some(
                                        "Segment Duration patched — stream untouched; \
                                         players report the declared length"
                                            .into(),
                                    ),
                                ));
                            } else {
                                outcomes.push(outcome(
                                    e,
                                    FieldStatus::Failed,
                                    None,
                                    Some("Duration element write out of bounds".into()),
                                ));
                            }
                        }
                        None => outcomes.push(outcome(
                            e,
                            FieldStatus::Failed,
                            None,
                            Some("Segment has no stored Duration element".into()),
                        )),
                    }
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected seconds or h:mm:ss(.s)".into()),
                )),
            },
            "video.fps" => match v.trim().parse::<f64>() {
                Ok(fps) if fps > 0.0 => {
                    let ns = (1e9 / fps).round().max(1.0) as u64;
                    let mut n = 0;
                    for d in &default_durs {
                        n += ebml_poke_uint(
                            &mut out,
                            d.offset + d.header_len,
                            d.data_len as usize,
                            ns,
                        ) as usize;
                    }
                    if n == 0 {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Failed,
                            None,
                            Some(if default_durs.is_empty() {
                                "no DefaultDuration element — fps isn't declared".into()
                            } else {
                                "value doesn't fit the stored element's byte length".into()
                            }),
                        ));
                    } else {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Applied,
                            None,
                            Some(
                                "DefaultDuration patched — frame timing declaration only"
                                    .into(),
                            ),
                        ));
                    }
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected a positive number".into()),
                )),
            },
            "video.width" | "video.height" => match v.trim().parse::<u64>() {
                Ok(n) if n >= 1 => {
                    let mut n_poked = 0;
                    let mut too_small = false;
                    for (pw, ph) in &pixel_dims {
                        let el = if e.key == "video.width" { pw } else { ph };
                        if ebml_poke_uint(
                            &mut out,
                            el.offset + el.header_len,
                            el.data_len as usize,
                            n,
                        ) {
                            n_poked += 1;
                        } else {
                            too_small = true;
                        }
                    }
                    if n_poked == 0 {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Failed,
                            None,
                            Some(if pixel_dims.is_empty() {
                                "no PixelWidth/Height elements declared".into()
                            } else if too_small {
                                "value doesn't fit the stored element's byte length".into()
                            } else {
                                "dims poke failed".into()
                            }),
                        ));
                    } else {
                        outcomes.push(outcome(
                            e,
                            FieldStatus::Applied,
                            None,
                            Some(
                                "pixel dims patched — coded frames untouched; players may \
                                 show either"
                                    .into(),
                            ),
                        ));
                    }
                }
                _ => outcomes.push(outcome(
                    e,
                    FieldStatus::Failed,
                    None,
                    Some("expected a positive integer".into()),
                )),
            },
            _ => outcomes.push(outcome(
                e,
                FieldStatus::Failed,
                None,
                Some("not a patchable video field".into()),
            )),
        }
    }
    Ok((out, outcomes))
}

/// `audio.duration`/`audio.duration_seconds` on M4a — it's an MP4
/// container, so the mvhd patch path applies.
pub(crate) fn patch_m4a_duration(
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    patch_mp4_timing(bytes, edits)
}

// ===========================================================================
// public API
// ===========================================================================

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    match detect_kind(path) {
        FileKind::Mp4 | FileKind::M4a => read_mp4(&bytes),
        FileKind::Mkv => read_mkv(&bytes),
        FileKind::Avi => read_avi(&bytes),
        _ => Ok(Vec::new()),
    }
}

pub fn apply(kind: FileKind, bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    // Timing/dims are stored declarations — they patch regardless of
    // edit mode (there is no content transform for video streams).
    let (timing, tags): (Vec<_>, Vec<_>) = edits
        .iter()
        .cloned()
        .partition(|e| is_timing_key(&e.key));
    let mut outcomes = Vec::new();
    let mut bytes = bytes.to_vec();
    if !timing.is_empty() {
        let (b, o) = match kind {
            FileKind::Mp4 | FileKind::M4a => patch_mp4_timing(&bytes, &timing)?,
            FileKind::Avi => patch_avi_timing(&bytes, &timing)?,
            FileKind::Mkv => patch_mkv_timing(&bytes, &timing)?,
            _ => (
                bytes.clone(),
                timing
                    .iter()
                    .map(|e| {
                        outcome(
                            e,
                            FieldStatus::Failed,
                            None,
                            Some(format!("no stored declaration in {} files", kind.as_str())),
                        )
                    })
                    .collect(),
            ),
        };
        bytes = b;
        outcomes.extend(o);
    }
    if tags.is_empty() {
        return Ok((bytes, outcomes));
    }
    let (b, o) = match kind {
        FileKind::Mp4 | FileKind::M4a => apply_mp4(&bytes, &tags)?,
        FileKind::Mkv => {
            // Matroska tag writing isn't implemented; report per-field.
            let olds = read_mkv_bytes(&bytes);
            let outcomes = tags
                .iter()
                .map(|e| {
                    let old = field_def(&e.key).and_then(|d| get_val(&olds, d.key));
                    outcome(e, FieldStatus::Failed, old, Some("mkv tag writing not supported".into()))
                })
                .collect();
            (bytes.clone(), outcomes)
        }
        FileKind::Avi => apply_avi(&bytes, &tags)?,
        other => {
            let outcomes = tags
                .iter()
                .map(|e| {
                    outcome(
                        e,
                        FieldStatus::Failed,
                        None,
                        Some(format!("no video provider for {} files", other.as_str())),
                    )
                })
                .collect();
            (bytes.clone(), outcomes)
        }
    };
    bytes = b;
    outcomes.extend(o);
    Ok((bytes, outcomes))
}
