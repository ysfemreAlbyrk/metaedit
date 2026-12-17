//! Raw container layout for video formats:
//! - **MP4 / M4A / MOV** — ISOBMFF box walk (size+fourcc, largesize, to-EOF).
//! - **MKV / WebM** — EBML element walk (varint ids + sizes, unknown sizes).
//! - **AVI** — RIFF chunk walk (fourcc + u32 size, even-padded; LIST nesting).

use crate::detect::FileKind;
use crate::providers::video as v;
use crate::structure::{Segment, StructureReport};

const MAX_DEPTH: u8 = 8;

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    match r.kind {
        FileKind::Mp4 | FileKind::M4a => mp4_segments(bytes, r),
        FileKind::Mkv => mkv_segments(bytes, r),
        FileKind::Avi => avi_segments(bytes, r),
        _ => {}
    }
}

fn seg(offset: usize, length: usize, kind: impl Into<String>, desc: impl Into<String>, critical: bool, preview: Option<String>) -> Segment {
    Segment {
        offset: offset as u64,
        length: length as u64,
        kind: kind.into(),
        description: desc.into(),
        critical,
        crc_ok: None,
        preview,
    }
}

/// FourCC display — bytes as latin-1 chars so `©nam` shows the © sign
/// (a bare `from_utf8_lossy` would produce U+FFFD for 0xA9).
fn fcc_name(fcc: &[u8; 4]) -> String {
    fcc.iter().map(|&b| b as char).collect()
}

// ===========================================================================
// MP4 / ISOBMFF
// ===========================================================================

fn mp4_box_desc(fcc: &[u8; 4]) -> &'static str {
    match fcc {
        b"ftyp" => "file type box (major brand + compatible brands)",
        b"styp" => "segment type (brand info for a segment)",
        b"pdin" => "progressive download info",
        b"moov" => "movie container — all metadata",
        b"mvhd" => "movie header (timescale, overall duration)",
        b"trak" => "track",
        b"tkhd" => "track header (id, dimensions, duration)",
        b"edts" => "edit list container",
        b"elst" => "edit list (timeline offsets)",
        b"mdia" => "media container",
        b"mdhd" => "media header (media timescale, duration, language)",
        b"hdlr" => "handler (track type: vide/soun/…)",
        b"minf" => "media information",
        b"vmhd" => "video media header",
        b"smhd" => "sound media header",
        b"hmhd" => "hint media header",
        b"nmhd" => "null media header",
        b"dinf" => "data information",
        b"dref" => "data references",
        b"stbl" => "sample table",
        b"stsd" => "sample descriptions (codec entries)",
        b"stts" => "time-to-sample table",
        b"stss" => "sync sample (keyframe) table",
        b"stsc" => "sample-to-chunk table",
        b"stsz" | b"stz2" => "sample sizes",
        b"stco" => "chunk offsets (32-bit)",
        b"co64" => "chunk offsets (64-bit)",
        b"ctts" => "composition-time offsets",
        b"sdtp" => "sample dependency flags",
        b"sbgp" | b"sgpd" => "sample grouping",
        b"mdat" => "media data (encoded samples)",
        b"free" | b"skip" => "free space (padding)",
        b"wide" => "reserved space",
        b"udta" => "user data",
        b"meta" => "metadata container",
        b"ilst" => "item list (iTunes-style metadata atoms)",
        b"keys" => "metadata key table",
        b"data" => "tag value payload",
        b"mean" => "freeform tag namespace",
        b"name" => "freeform tag name",
        b"----" => "freeform (custom) tag item",
        b"uuid" => "vendor-specific extension box",
        b"iods" => "object descriptors",
        b"mvex" => "movie extends (fragmented playback)",
        b"mehd" => "movie extends header",
        b"trex" => "track extends defaults",
        b"moof" => "movie fragment",
        b"mfhd" => "movie fragment header",
        b"traf" => "track fragment",
        b"tfhd" => "track fragment header",
        b"trun" => "track fragment run",
        b"mfra" => "movie fragment random access",
        b"tfra" => "track fragment random access",
        b"mfro" => "mfra offset",
        b"sidx" => "segment index",
        b"ssix" => "subsegment index",
        b"prft" => "producer reference time",
        b"emsg" => "event message",
        b"chpl" => "chapter list",
        b"tref" => "track references",
        b"clip" => "clip region",
        b"matt" => "track matte",
        b"rmra" => "reference movie",
        // ilst item atoms
        b"\xA9nam" => "title",
        b"\xA9ART" => "artist",
        b"aART" => "album artist",
        b"\xA9alb" => "album",
        b"\xA9gen" => "genre",
        b"gnre" => "genre (numeric ID3 code)",
        b"\xA9day" => "year / release date",
        b"\xA9cmt" => "comment",
        b"desc" => "description",
        b"ldes" => "long description",
        b"cprt" => "copyright",
        b"\xA9too" => "encoder",
        b"\xA9wrt" => "composer",
        b"\xA9grp" => "grouping",
        b"\xA9lyr" => "lyrics",
        b"trkn" => "track number (pair)",
        b"disk" => "disc number (pair)",
        b"tmpo" => "BPM",
        b"covr" => "cover artwork",
        b"cpil" => "compilation flag",
        b"stik" => "media type",
        b"rtng" => "rating",
        b"catg" => "category",
        b"keyw" => "keywords",
        b"purd" => "purchase date",
        b"sonm" => "title sort order",
        b"soal" => "album sort order",
        b"soar" => "artist sort order",
        b"soco" => "composer sort order",
        b"sosn" => "show sort order",
        b"tvsh" => "TV show name",
        b"tven" => "TV episode id",
        b"tvnn" => "TV network",
        b"tves" => "TV episode number",
        b"tvsn" => "TV season",
        _ => "unknown box",
    }
}

fn mp4_critical(fcc: &[u8; 4]) -> bool {
    matches!(
        fcc,
        b"moov" | b"mvhd" | b"trak" | b"tkhd" | b"mdia" | b"mdhd" | b"hdlr"
            | b"minf" | b"stbl" | b"stsd" | b"stts" | b"stsc" | b"stsz" | b"stz2"
            | b"stco" | b"co64" | b"mdat" | b"moof" | b"traf" | b"dinf"
    )
}

fn mp4_preview(bytes: &[u8], b: &v::Mp4Box, limit: usize, in_ilst: bool) -> Option<String> {
    let c = b.content(bytes, limit);
    match &b.fourcc {
        b"ftyp" => {
            if c.len() >= 8 {
                let major = fcc_name(c[0..4].try_into().ok()?);
                let compat: Vec<String> = c[8..]
                    .chunks_exact(4)
                    .map(|b| fcc_name(b.try_into().unwrap()))
                    .collect();
                Some(format!("{major} (compatible: {})", compat.join(", ")))
            } else {
                None
            }
        }
        b"mvhd" | b"mdhd" => {
            v::parse_mvhd_like(c).map(|(ts, dur)| {
                if ts > 0 {
                    format!("{:.3}s (timescale {}, duration {})", dur as f64 / ts as f64, ts, dur)
                } else {
                    format!("timescale {ts}, duration {dur}")
                }
            })
        }
        b"tkhd" => {
            if c.len() >= 8 {
                // track id @ +12 (v0) / +20 (v1); dims are the last 8 bytes.
                let id = match c[0] {
                    0 => u32::from_be_bytes(c.get(12..16)?.try_into().ok()?),
                    _ => u32::from_be_bytes(c.get(20..24)?.try_into().ok()?),
                };
                let w = u32::from_be_bytes(c[c.len() - 8..c.len() - 4].try_into().unwrap()) >> 16;
                let h = u32::from_be_bytes(c[c.len() - 4..].try_into().unwrap()) >> 16;
                Some(format!("track {id}, {w}x{h}"))
            } else {
                None
            }
        }
        b"hdlr" => {
            let t = c.get(8..12)?;
            Some(format!("handler type: {}", fcc_name(t.try_into().ok()?)))
        }
        b"stsd" => {
            let n = u32::from_be_bytes(c.get(4..8)?.try_into().ok()?);
            Some(format!("{n} sample entr{}", if n == 1 { "y" } else { "ies" }))
        }
        b"data" if in_ilst => {
            // type flags(4) + locale(4) + payload; low 24 bits 1/2 = text
            if c.len() < 8 {
                return None;
            }
            let ty = u32::from_be_bytes(c[0..4].try_into().unwrap()) & 0x00FF_FFFF;
            if matches!(ty, 1 | 2) {
                let t: String = c[8..].iter().take(60).map(|&b| b as char).collect();
                Some(format!("= {t:?}"))
            } else {
                Some(format!("typed payload, {} bytes (type 0x{ty:X})", c.len() - 8))
            }
        }
        b"mean" | b"name" => {
            let t: String = c.iter().skip(4).take(40).map(|&b| b as char).collect();
            (!t.trim().is_empty()).then(|| format!("= {t:?}"))
        }
        b"avc1" | b"hvc1" | b"hev1" | b"mp4v" | b"vp09" | b"vp08" | b"av01"
        | b"jpeg" | b"mp4a" | b"alac" | b"ac-3" | b"ec-3" | b"Opus" | b"fLaC" => {
            // sample entry: codec name + dims for video entries
            if c.len() >= 28 {
                let w = u16::from_be_bytes(c.get(24..26)?.try_into().ok()?);
                let h = u16::from_be_bytes(c.get(26..28)?.try_into().ok()?);
                if w > 0 {
                    return Some(format!("{}, {w}x{h}", v::codec_name(&b.fourcc)));
                }
            }
            Some(v::codec_name(&b.fourcc))
        }
        _ => None,
    }
}

fn mp4_walk(bytes: &[u8], boxes: &[v::Mp4Box], end: usize, depth: u8, in_ilst: bool, r: &mut StructureReport) {
    for b in boxes {
        let truncated = b.truncated(end);
        let mut desc = mp4_box_desc(&b.fourcc).to_string();
        if truncated {
            desc = format!("TRUNCATED {desc} (declared {} bytes)", b.declared);
        }
        r.segments.push(seg(
            b.offset,
            b.size as usize,
            fcc_name(&b.fourcc),
            desc,
            mp4_critical(&b.fourcc),
            mp4_preview(bytes, b, end, in_ilst),
        ));
        if truncated {
            r.warnings.push(format!(
                "{} @ {} declares {} bytes but parent ends at {}",
                fcc_name(&b.fourcc),
                b.offset,
                b.declared,
                end
            ));
            continue;
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        // Recurse into containers; ilst items are containers too (they hold
        // `data`/`mean`/`name` atoms), but `data` itself is a payload leaf.
        if v::is_mp4_container(&b.fourcc) || &b.fourcc == b"meta" || in_ilst {
            let kids = v::mp4_children(bytes, b, end);
            mp4_walk(bytes, &kids, b.end(end), depth + 1, in_ilst || &b.fourcc == b"ilst", r);
        } else if &b.fourcc == b"stsd" {
            // sample entries are boxes after ver/flags(4) + count(4)
            let c = b.content(bytes, end);
            if c.len() >= 8 {
                let mut o = 8usize;
                while o + 8 <= c.len() {
                    let esize = u32::from_be_bytes(c[o..o + 4].try_into().unwrap()) as usize;
                    if esize < 8 {
                        break;
                    }
                    let efcc: [u8; 4] = c[o + 4..o + 8].try_into().unwrap();
                    let entry = v::Mp4Box {
                        offset: b.offset + b.header + o,
                        size: esize.min(c.len() - o) as u64,
                        declared: esize as u64,
                        header: 8,
                        fourcc: efcc,
                    };
                    r.segments.push(seg(
                        entry.offset,
                        entry.size as usize,
                        fcc_name(&efcc),
                        format!("sample description entry ({})", v::codec_name(&efcc)),
                        true,
                        mp4_preview(bytes, &entry, end, false),
                    ));
                    o += esize;
                    if esize == 0 {
                        break;
                    }
                }
            }
        }
    }
}

fn mp4_segments(bytes: &[u8], r: &mut StructureReport) {
    if bytes.len() < 8 {
        r.warnings.push("file too small to be an ISO-BMFF/MP4 file".into());
        return;
    }
    let top = v::walk_mp4_boxes(bytes, 0, bytes.len());
    if top.first().map(|b| &b.fourcc) != Some(b"ftyp") {
        r.warnings.push("first box is not ftyp — unusual for MP4".into());
    }
    mp4_walk(bytes, &top, bytes.len(), 0, false, r);
    let covered = top.iter().map(|b| b.end(bytes.len())).max().unwrap_or(0);
    if covered < bytes.len() {
        r.trailing_bytes = (bytes.len() - covered) as u64;
        r.warnings.push(format!(
            "{} byte(s) after the last box — invisible to players",
            bytes.len() - covered
        ));
    }
}

// ===========================================================================
// MKV / WebM (EBML)
// ===========================================================================

/// (kind label, description, critical)
fn ebml_info(id: u64) -> (&'static str, &'static str, bool) {
    match id {
        0x1A45DFA3 => ("EBML", "EBML header (doc type, layout limits)", true),
        0x4286 => ("EBMLVersion", "EBML spec version", false),
        0x42F7 => ("EBMLReadVersion", "minimum EBML reader version", false),
        0x42F2 => ("EBMLMaxIDLength", "max element id length", false),
        0x42F3 => ("EBMLMaxSizeLength", "max size field length", false),
        0x4282 => ("DocType", "document type (matroska/webm)", false),
        0x4287 => ("DocTypeVersion", "doc type version", false),
        0x4285 => ("DocTypeReadVersion", "min doc type version", false),
        v::E_SEGMENT => ("Segment", "segment — all media content", true),
        0x114D9B74 => ("SeekHead", "seek index (positions of top elements)", false),
        0x4DBB => ("Seek", "seek entry", false),
        0x53AB => ("SeekID", "seek target element id", false),
        0x53AC => ("SeekPosition", "seek target offset", false),
        v::E_INFO => ("Info", "segment info (duration, title, apps)", true),
        v::E_TIMESCALE => ("TimecodeScale", "nanoseconds per tick", true),
        v::E_DURATION => ("Duration", "segment duration (float, in ticks)", false),
        v::E_TITLE => ("Title", "segment title", false),
        v::E_MUXINGAPP => ("MuxingApp", "muxing library", false),
        v::E_WRITINGAPP => ("WritingApp", "writing application", false),
        0x4461 => ("DateUTC", "production date", false),
        0x7BA8 => ("SegmentUUID", "segment UUID", false),
        v::E_TRACKS => ("Tracks", "track list", true),
        v::E_TRACK_ENTRY => ("TrackEntry", "one track", true),
        0xD7 => ("TrackNumber", "track number", true),
        0x73C5 => ("TrackUID", "track uid", false),
        v::E_TRACK_TYPE => ("TrackType", "1=video 2=audio 3=complex", true),
        v::E_CODEC_ID => ("CodecID", "codec identifier string", true),
        v::E_CODEC_PRIVATE => ("CodecPrivate", "codec init data", true),
        0x536E => ("Name", "track name", false),
        0x22B59C => ("Language", "track language", false),
        0xE1 => ("Audio", "audio settings", false),
        0xB5 => ("SamplingFrequency", "sample rate", false),
        0x9F => ("Channels", "channel count", false),
        v::E_VIDEO => ("Video", "video settings", true),
        v::E_PIXEL_WIDTH => ("PixelWidth", "video width", true),
        v::E_PIXEL_HEIGHT => ("PixelHeight", "video height", true),
        v::E_DEFAULT_DURATION => ("DefaultDuration", "frame duration (ns) → fps", false),
        0x1F43B675 => ("Cluster", "frame cluster (block data)", true),
        0xE7 => ("Timestamp", "cluster timestamp (ticks)", true),
        0xA3 => ("SimpleBlock", "one encoded frame", true),
        0xA0 => ("BlockGroup", "block group", true),
        0xA1 => ("Block", "encoded frame", true),
        v::E_TAGS => ("Tags", "metadata tags", false),
        v::E_TAG => ("Tag", "one tag (targets + simple tags)", false),
        0x63C0 => ("Targets", "what the tag applies to", false),
        v::E_SIMPLETAG => ("SimpleTag", "name/value tag", false),
        v::E_TAG_NAME => ("TagName", "tag name", false),
        v::E_TAG_STRING => ("TagString", "tag value", false),
        0x4485 => ("TagBinary", "binary tag value", false),
        0x447A => ("TagLanguage", "tag language", false),
        0x1C53BB6B => ("Cues", "cue (seek) points", false),
        0xBB => ("CuePoint", "one cue point", false),
        0x1941A469 => ("Attachments", "attached files", false),
        0x61A7 => ("AttachedFile", "attached file", false),
        0x1043A770 => ("Chapters", "edition + chapter atoms", false),
        0x45B9 => ("EditionEntry", "chapter edition", false),
        0xB6 => ("ChapterAtom", "chapter", false),
        0xEC => ("Void", "padding", false),
        0xBF => ("CRC-32", "crc for parent element", false),
        _ => ("?", "unknown element", false),
    }
}

fn ebml_preview(bytes: &[u8], el: &v::EbmlElement, end: usize) -> Option<String> {
    let d = el.content(bytes, end);
    match el.id {
        v::E_TITLE | v::E_MUXINGAPP | v::E_WRITINGAPP | 0x4282 | v::E_CODEC_ID
        | v::E_TAG_NAME | v::E_TAG_STRING | 0x536E | 0x22B59C => {
            v::ebml_text(d).map(|t| format!("= {t:?}"))
        }
        v::E_TIMESCALE | v::E_PIXEL_WIDTH | v::E_PIXEL_HEIGHT | 0xD7 | 0x83 | 0xE7 => {
            v::ebml_uint(d).map(|n| format!("= {n}"))
        }
        v::E_DEFAULT_DURATION => {
            v::ebml_uint(d).map(|ns| format!("= {ns} ns/frame ({:.3} fps)", 1e9 / ns.max(1) as f64))
        }
        v::E_DURATION | 0xB5 => v::ebml_float(d).map(|f| format!("= {f:.3}")),
        v::E_SIMPLETAG => {
            // surface "NAME = value" for convenience
            let el_end = el.offset + el.total_len(end);
            let mut name = None;
            let mut value = None;
            for sub in v::walk_ebml(bytes, el.offset + el.header_len, el_end) {
                match sub.id {
                    v::E_TAG_NAME => name = v::ebml_text(sub.content(bytes, el_end)),
                    v::E_TAG_STRING => value = v::ebml_text(sub.content(bytes, el_end)),
                    _ => {}
                }
            }
            match (name, value) {
                (Some(n), Some(vv)) => Some(format!("{n} = {vv:?}")),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Master elements worth recursing into. Cluster is capped — a long movie
/// would otherwise produce one segment per frame.
const EBML_MASTERS: &[u64] = &[
    0x1A45DFA3, // EBML header
    v::E_SEGMENT,
    v::E_INFO,
    v::E_TRACKS,
    v::E_TRACK_ENTRY,
    v::E_VIDEO,
    0xE1, // Audio
    v::E_TAGS,
    v::E_TAG,
    v::E_SIMPLETAG,
    0x114D9B74, // SeekHead
    0x1043A770, // Chapters
    0x45B9,     // EditionEntry
    0xB6,       // ChapterAtom
];
const CLUSTER_MAX_CHILDREN: usize = 32;
const CLUSTER: u64 = 0x1F43B675;

fn ebml_walk(bytes: &[u8], start: usize, end: usize, depth: u8, r: &mut StructureReport) {
    let els = v::walk_ebml(bytes, start, end);
    for el in &els {
        let total = el.total_len(end);
        let el_end = el.offset + total;
        let (kind, desc, critical) = ebml_info(el.id);
        let kind = if kind == "?" { format!("0x{:X}", el.id) } else { kind.to_string() };
        let desc = if el.data_len == u64::MAX {
            format!("{desc} (unknown size — runs to end)")
        } else {
            desc.to_string()
        };
        r.segments.push(seg(el.offset, total, kind, desc, critical, ebml_preview(bytes, el, end)));
        if depth >= MAX_DEPTH {
            continue;
        }
        if EBML_MASTERS.contains(&el.id) {
            ebml_walk(bytes, el.offset + el.header_len, el_end, depth + 1, r);
        } else if el.id == CLUSTER {
            // Name the Timestamp + first few blocks, then summarize.
            let kids = v::walk_ebml(bytes, el.offset + el.header_len, el_end);
            let shown = CLUSTER_MAX_CHILDREN.min(kids.len());
            for k in &kids[..shown] {
                let (kk, kd, kc) = ebml_info(k.id);
                let kk = if kk == "?" { format!("0x{:X}", k.id) } else { kk.to_string() };
                r.segments.push(seg(
                    k.offset,
                    k.total_len(el_end),
                    kk,
                    kd,
                    kc,
                    ebml_preview(bytes, k, el_end),
                ));
            }
            if kids.len() > shown {
                r.warnings.push(format!(
                    "Cluster @ {}: {} more child elements omitted",
                    el.offset,
                    kids.len() - shown
                ));
            }
        }
    }
}

fn mkv_segments(bytes: &[u8], r: &mut StructureReport) {
    if !bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        r.warnings.push("file does not start with the EBML magic".into());
    }
    ebml_walk(bytes, 0, bytes.len(), 0, r);
    // find Segment end → trailing junk check
    let top = v::walk_ebml(bytes, 0, bytes.len());
    if let Some(seg_el) = top.iter().find(|e| e.id == v::E_SEGMENT) {
        let end = seg_el.offset + seg_el.total_len(bytes.len());
        if end < bytes.len() {
            r.trailing_bytes = (bytes.len() - end) as u64;
            r.warnings.push(format!(
                "{} byte(s) after Segment end — invisible to players",
                bytes.len() - end
            ));
        }
    } else {
        r.warnings.push("no Segment element found — file is incomplete".into());
    }
}

// ===========================================================================
// AVI (RIFF)
// ===========================================================================

fn avi_chunk_desc(fcc: &[u8; 4]) -> &'static str {
    match fcc {
        b"avih" => "AVI main header (fps, frames, dims)",
        b"strh" => "stream header (type + codec fourcc, rate)",
        b"strf" => "stream format (BITMAPINFOHEADER / WAVEFORMAT)",
        b"strn" => "stream name",
        b"strd" => "stream data (codec config)",
        b"JUNK" => "padding",
        b"idx1" => "legacy index",
        b"indx" => "OpenDML index",
        b"odml" => "OpenDML header list",
        b"dmlh" => "OpenDML header",
        b"vprp" => "video properties",
        b"IDIT" => "digitization time",
        b"ISFT" => "producing software",
        b"INAM" => "title",
        b"IART" => "artist",
        b"ICMT" => "comment",
        b"IGNR" => "genre",
        b"ICRD" => "creation date",
        b"ICOP" => "copyright",
        b"IPRD" => "product (album)",
        b"ISBJ" => "subject",
        b"ITCH" => "technician",
        b"IENG" => "engineer",
        b"IKEY" => "keywords",
        b"IWRI" => "writer",
        b"IPRO" => "producer",
        b"ISRC" => "source",
        b"ISRF" => "source form",
        b"ILGT" => "lightness",
        b"IMED" => "medium",
        b"IPLT" => "palette",
        b"ILYC" => "lyricist",
        b"IMUS" => "music by",
        b"IDPI" => "dots per inch",
        b"IARL" => "archive location",
        b"ICMS" => "commissioned",
        b"ICNT" => "country",
        b"ICNM" => "cinematographer",
        b"ILNG" => "language",
        b"ITRK" => "track number",
        _ => "chunk",
    }
}

fn avi_list_desc(kind: &[u8; 4]) -> &'static str {
    match kind {
        b"hdrl" => "header list (avih + stream definitions)",
        b"movi" => "interleaved audio/video data",
        b"INFO" => "INFO metadata list",
        b"strl" => "stream list (one track: strh + strf)",
        b"odml" => "OpenDML list",
        b"adrl" => "associated data list",
        b"rec " => "record list (AVIX)",
        _ => "list",
    }
}

fn avi_preview(bytes: &[u8], c: &v::RiffChunk, limit: usize) -> Option<String> {
    let d = c.data(bytes, limit);
    match &c.fourcc {
        b"avih" => {
            if d.len() >= 40 {
                let us = u32::from_le_bytes(d[0..4].try_into().unwrap());
                let frames = u32::from_le_bytes(d[16..20].try_into().unwrap());
                let w = u32::from_le_bytes(d[32..36].try_into().unwrap());
                let h = u32::from_le_bytes(d[36..40].try_into().unwrap());
                Some(format!("{:.3} fps, {frames} frames, {w}x{h}", 1e6 / us.max(1) as f64))
            } else {
                None
            }
        }
        b"strh" => {
            if d.len() >= 8 {
                let ty = fcc_name(d[0..4].try_into().unwrap());
                let codec = v::avi_codec_name(d[4..8].try_into().unwrap());
                Some(format!("{ty} stream, codec {codec}"))
            } else {
                None
            }
        }
        b"strf" => {
            if d.len() >= 12 {
                let w = i32::from_le_bytes(d[4..8].try_into().unwrap());
                let h = i32::from_le_bytes(d[8..12].try_into().unwrap());
                if w > 0 {
                    return Some(format!("{w}x{}", h.abs()));
                }
            }
            None
        }
        _ => {
            // INFO-style text chunk? show the value.
            if !d.is_empty()
                && d.iter().take(40).all(|&b| b.is_ascii_graphic() || b == b' ' || b == 0)
            {
                let t = v::decode_info_text(d);
                if !t.is_empty() {
                    return Some(format!("= {t:?}"));
                }
            }
            None
        }
    }
}

/// '00dc'-style movi chunk: NN + stream data type.
fn avi_movi_desc(fcc: &[u8; 4]) -> String {
    let s = fcc_name(fcc);
    let mut it = s.chars();
    if let (Some(a), Some(b)) = (it.next(), it.next()) {
        if a.is_ascii_digit() && b.is_ascii_digit() {
            let kind = match &fcc[2..4] {
                b"dc" | b"db" => "video frame",
                b"wb" => "audio data",
                b"pc" => "palette change",
                b"tx" => "text",
                _ => "stream data",
            };
            return format!("stream {a}{b} — {kind}");
        }
    }
    "stream data".to_string()
}

const MOVI_MAX_CHILDREN: usize = 64;

/// Unified RIFF walk: handles both top-level chunks and LIST children.
/// `in_movi` switches chunk descriptions to the "##dc/##wb" interpretation
/// and caps the flood of frame chunks.
fn avi_walk(bytes: &[u8], start: usize, end: usize, depth: u8, in_movi: bool, r: &mut StructureReport) {
    let chunks = v::walk_riff_chunks(bytes, start, end);
    for (i, c) in chunks.iter().enumerate() {
        if in_movi && i >= MOVI_MAX_CHILDREN {
            r.segments.push(seg(
                c.offset,
                end.saturating_sub(c.offset),
                "…",
                format!("{} more movi chunks omitted", chunks.len() - i),
                false,
                None,
            ));
            break;
        }
        let truncated = c.offset + c.total_len() > end;
        if &c.fourcc == b"LIST" && depth < MAX_DEPTH {
            let dr = c.data_range(end);
            if dr.len() >= 4 {
                let kind: [u8; 4] = bytes[dr.start..dr.start + 4].try_into().unwrap();
                let kn = fcc_name(&kind);
                let mut desc = format!("LIST '{kn}' — {}", avi_list_desc(&kind));
                if truncated {
                    desc = format!("TRUNCATED {desc} (declared {} bytes)", c.size);
                }
                // movi carries the actual A/V data → critical; INFO is expendable
                r.segments.push(seg(c.offset, c.total_len().min(end.saturating_sub(c.offset)), "LIST", desc, &kind != b"INFO", None));
                avi_walk(bytes, dr.start + 4, dr.end, depth + 1, &kind == b"movi", r);
                continue;
            }
        }
        let mut desc = if in_movi {
            avi_movi_desc(&c.fourcc)
        } else {
            avi_chunk_desc(&c.fourcc).to_string()
        };
        if truncated {
            desc = format!("TRUNCATED {desc} (declared {} bytes)", c.size);
        }
        let preview = if in_movi { None } else { avi_preview(bytes, c, end) };
        r.segments.push(seg(
            c.offset,
            c.total_len().min(end.saturating_sub(c.offset)),
            fcc_name(&c.fourcc),
            desc,
            !in_movi || !matches!(&c.fourcc, b"JUNK"),
            preview,
        ));
        if truncated {
            r.warnings.push(format!(
                "{} @ {} declares {} bytes past parent end",
                fcc_name(&c.fourcc),
                c.offset,
                c.size
            ));
            break;
        }
    }
}

fn avi_segments(bytes: &[u8], r: &mut StructureReport) {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"AVI " {
        r.warnings.push("not a RIFF/AVI file".into());
        return;
    }
    let declared = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize + 8;
    if declared != bytes.len() {
        r.warnings.push(format!(
            "RIFF declares {} bytes but file is {}",
            declared,
            bytes.len()
        ));
    }
    r.segments.push(seg(0, 12, "RIFF", "RIFF container header (form 'AVI ')", true, None));

    let riff_end = declared.min(bytes.len());
    avi_walk(bytes, 12, riff_end, 0, false, r);

    // OpenDML files chain RIFF AVIX chunks after the first RIFF.
    let mut o = riff_end;
    while o + 12 <= bytes.len() && &bytes[o..o + 4] == b"RIFF" {
        let avix_size = u32::from_le_bytes(bytes[o + 4..o + 8].try_into().unwrap()) as usize;
        let form = fcc_name(bytes[o + 8..o + 12].try_into().unwrap());
        let avix_end = (o + 8 + avix_size).min(bytes.len());
        r.segments.push(seg(o, avix_end - o, "RIFF", format!("RIFF extension '{form}' (OpenDML)"), true, None));
        avi_walk(bytes, o + 12, avix_end, 0, false, r);
        o = avix_end;
    }
    if o < bytes.len() {
        r.trailing_bytes = (bytes.len() - o) as u64;
        r.warnings.push(format!(
            "{} byte(s) after RIFF end — invisible to players",
            bytes.len() - o
        ));
    }
}
