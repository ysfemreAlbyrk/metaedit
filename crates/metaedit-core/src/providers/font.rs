//! Font (ttf/otf/ttc) metadata: sfnt `name` table strings plus `head`
//! units-per-em. Read-only — rewriting the name table requires checksum
//! recomputation (head.checkSumAdjustment) and table re-layout.

use std::path::Path;

use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::schema;

// ---------------------------------------------------------------------------
// tiny sfnt reader
// ---------------------------------------------------------------------------

fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(off)?, *b.get(off + 1)?]))
}
fn be_u32(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(off)?,
        *b.get(off + 1)?,
        *b.get(off + 2)?,
        *b.get(off + 3)?,
    ]))
}

#[derive(Clone)]
struct Table {
    tag: [u8; 4],
    offset: usize,
    length: usize,
}

/// One font inside an sfnt container: the scaler tag plus its table directory.
struct Sfnt {
    scaler: [u8; 4],
    tables: Vec<Table>,
}

fn parse_table_dir(bytes: &[u8], base: usize) -> Result<Sfnt> {
    let scaler: [u8; 4] = bytes
        .get(base..base + 4)
        .ok_or_else(|| MetaError::new(ErrorCode::CorruptFile, "font ends inside the offset table"))?
        .try_into()
        .unwrap();
    let num_tables = be_u16(bytes, base + 4)
        .ok_or_else(|| MetaError::new(ErrorCode::CorruptFile, "font ends inside the offset table"))?
        as usize;
    if num_tables > 256 {
        return Err(MetaError::new(
            ErrorCode::CorruptFile,
            format!("sfnt declares {num_tables} tables — implausible"),
        ));
    }
    let dir = base + 12;
    if dir + num_tables * 16 > bytes.len() {
        return Err(MetaError::new(
            ErrorCode::CorruptFile,
            "table directory runs past EOF",
        ));
    }
    let mut tables = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let e = dir + i * 16;
        tables.push(Table {
            tag: bytes[e..e + 4].try_into().unwrap(),
            offset: be_u32(bytes, e + 8).unwrap() as usize,
            length: be_u32(bytes, e + 12).unwrap() as usize,
        });
    }
    Ok(Sfnt { scaler, tables })
}

/// Locate the "primary" font's directory: the file itself, or member 0 of a TTC.
fn open_sfnt(bytes: &[u8]) -> Result<Sfnt> {
    if bytes.len() < 4 {
        return Err(MetaError::new(
            ErrorCode::CorruptFile,
            "file too small for an sfnt header",
        ));
    }
    if &bytes[..4] == b"ttcf" {
        let num_fonts = be_u32(bytes, 8)
            .ok_or_else(|| MetaError::new(ErrorCode::CorruptFile, "TTC header truncated"))?;
        if num_fonts == 0 {
            return Err(MetaError::new(ErrorCode::CorruptFile, "TTC contains no fonts"));
        }
        let first = be_u32(bytes, 12)
            .ok_or_else(|| MetaError::new(ErrorCode::CorruptFile, "TTC header truncated"))?
            as usize;
        return parse_table_dir(bytes, first);
    }
    match &bytes[..4] {
        b"\x00\x01\x00\x00" | b"true" | b"typ1" | b"OTTO" => parse_table_dir(bytes, 0),
        _ => Err(MetaError::new(
            ErrorCode::CorruptFile,
            "not an sfnt font (expected 0x00010000 / OTTO / true / ttcf)",
        )),
    }
}

impl Sfnt {
    fn table(&self, tag: &[u8; 4]) -> Option<&Table> {
        self.tables.iter().find(|t| &t.tag == tag)
    }

    fn format_name(&self, is_ttc: bool) -> String {
        let inner = match &self.scaler {
            b"\x00\x01\x00\x00" | b"true" => "TrueType",
            b"OTTO" => "OpenType (CFF)",
            b"typ1" => "PostScript Type 1 (sfnt)",
            _ => "unknown sfnt",
        };
        if is_ttc {
            format!("{inner} Collection")
        } else {
            inner.to_string()
        }
    }
}

// ---------------------------------------------------------------------------
// `name` table decoding
// ---------------------------------------------------------------------------

/// Decode a name record's payload. Platform 3/0 are UTF-16BE; platform 1 is
/// MacRoman (approximated — ASCII is exact, high bytes follow the classic
/// Mac OS Roman table); platform 2 is ISO-8859-1.
fn decode_string(platform: u16, bytes: &[u8]) -> Option<String> {
    match platform {
        0 | 3 => {
            if !bytes.len().is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            let s = String::from_utf16_lossy(&units);
            Some(s)
        }
        1 => Some(bytes.iter().map(|&b| mac_roman(b)).collect()),
        2 => Some(bytes.iter().map(|&b| b as char).collect()),
        _ => None,
    }
}

/// Mac OS Roman for the bytes that differ from latin-1. ASCII passes through;
/// the high range is mapped to the usual codepoints (enough for names like
/// "Licença" or "München"); anything unmappable collapses to '?'.
fn mac_roman(b: u8) -> char {
    const HIGH: [char; 128] = [
        'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è',
        'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü',
        '†', '°', '¢', '£', '§', '•', '¶', 'ß', '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø',
        '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø',
        '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{00A0}', 'À', 'Ã', 'Õ', 'Œ', 'œ',
        '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄', '€', '‹', '›', 'ﬁ', 'ﬂ',
        '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô',
        '\u{F8FF}', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ',
    ];
    if b < 0x80 {
        b as char
    } else {
        HIGH[(b - 0x80) as usize]
    }
}

/// Score a name record for selection: prefer Windows (platform 3) en-US
/// Unicode, then other Windows languages, then Unicode platform, then Mac
/// English, then anything else.
fn record_score(platform: u16, encoding: u16, language: u16) -> i32 {
    match platform {
        3 => {
            let mut s = 100;
            if language == 0x0409 {
                s += 20;
            } else if language & 0x3FF == 0x09 {
                s += 10; // other English
            }
            if matches!(encoding, 1 | 10) {
                s += 5;
            }
            s
        }
        0 => 60,
        1 => 40 + if language == 0 { 20 } else { 0 } + if encoding == 0 { 5 } else { 0 },
        2 => 30,
        _ => 0,
    }
}

/// name ID → schema key for the one-to-one mappings. Family/subfamily are
/// handled separately since the typographic IDs (16/17) override the legacy
/// ones (1/2) rather than both mapping to the same key.
fn name_targets() -> [(u16, &'static str); 7] {
    [
        (0, "font.copyright"),
        (4, "font.full_name"),
        (5, "font.version"),
        (6, "font.postscript_name"),
        (8, "font.vendor"),
        (9, "font.designer"),
        (10, "font.description"),
    ]
}

fn read_name_strings(bytes: &[u8], table: &Table) -> Vec<(u16, i32, String)> {
    let start = table.offset;
    let Some(hdr_end) = start.checked_add(6) else { return Vec::new() };
    if start >= bytes.len() || hdr_end > bytes.len() || table.offset + table.length > bytes.len() {
        return Vec::new();
    }
    let count = be_u16(bytes, start + 2).unwrap_or(0) as usize;
    let storage = start + be_u16(bytes, start + 4).unwrap_or(0) as usize;
    let mut out = Vec::new();
    for i in 0..count {
        let rec = start + 6 + i * 12;
        if rec + 12 > start + table.length || rec + 12 > bytes.len() {
            break;
        }
        let platform = be_u16(bytes, rec).unwrap();
        let encoding = be_u16(bytes, rec + 2).unwrap();
        let language = be_u16(bytes, rec + 4).unwrap();
        let name_id = be_u16(bytes, rec + 6).unwrap();
        let len = be_u16(bytes, rec + 8).unwrap() as usize;
        let off = be_u16(bytes, rec + 10).unwrap() as usize;
        let Some(str_start) = storage.checked_add(off) else { continue };
        let Some(str_end) = str_start.checked_add(len) else { continue };
        if str_end > start + table.length || str_end > bytes.len() {
            continue;
        }
        if let Some(s) = decode_string(platform, &bytes[str_start..str_end]) {
            let s = s.trim_end_matches('\0').trim().to_string();
            if !s.is_empty() {
                out.push((name_id, record_score(platform, encoding, language), s));
            }
        }
    }
    out
}

fn push(fields: &mut Vec<MetaField>, key: &str, value: Option<String>) {
    if let Some(spec) = schema::field_spec(key) {
        let mut f = MetaField::absent(spec);
        f.value = value;
        fields.push(f);
    }
}

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let is_ttc = bytes.starts_with(b"ttcf");
    let font = open_sfnt(&bytes)?;

    let mut fields: Vec<MetaField> = Vec::new();
    push(&mut fields, "font.format", Some(font.format_name(is_ttc)));

    // -- name table -----------------------------------------------------------
    if let Some(name_tbl) = font.table(b"name") {
        let records = read_name_strings(&bytes, name_tbl);
        // best (highest score) record per name ID
        let mut best: std::collections::HashMap<u16, (i32, String)> =
            std::collections::HashMap::new();
        for (id, score, s) in records {
            let replace = best.get(&id).map(|(sc, _)| score > *sc).unwrap_or(true);
            if replace {
                best.insert(id, (score, s));
            }
        }
        for (id, key) in name_targets() {
            if let Some((_, s)) = best.get(&id) {
                push(&mut fields, key, Some(s.clone()));
            }
        }
        // Typographic family/subfamily (16/17) win over the legacy IDs (1/2).
        if let Some((_, s)) = best.get(&16).or_else(|| best.get(&1)) {
            push(&mut fields, "font.family", Some(s.clone()));
        }
        if let Some((_, s)) = best.get(&17).or_else(|| best.get(&2)) {
            push(&mut fields, "font.subfamily", Some(s.clone()));
        }
    }

    // -- head table: units per em ------------------------------------------------
    if let Some(head) = font.table(b"head") {
        if head.offset + 20 <= bytes.len() && head.length >= 20 {
            if let Some(upem) = be_u16(&bytes, head.offset + 18) {
                push(&mut fields, "font.units_per_em", Some(upem.to_string()));
            }
        }
    }

    // -- Absent-spec fill --------------------------------------------------------
    for spec in schema::fields_for_kind(crate::detect::FileKind::Font) {
        if spec.key.starts_with("font.") && !fields.iter().any(|f| f.key == spec.key) {
            fields.push(MetaField::absent(spec));
        }
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(fields)
}

// ---------------------------------------------------------------------------
// `name` table rewriting
// ---------------------------------------------------------------------------

/// A fully-decoded name record (platform/encoding/language/name_id + raw
/// string payload as stored).
struct NameRec {
    platform: u16,
    encoding: u16,
    language: u16,
    name_id: u16,
    data: Vec<u8>,
}

fn read_name_records(bytes: &[u8], table: &Table) -> Vec<NameRec> {
    let start = table.offset;
    if start + 6 > bytes.len() || start + table.length > bytes.len() {
        return Vec::new();
    }
    let count = be_u16(bytes, start + 2).unwrap_or(0) as usize;
    let storage = start + be_u16(bytes, start + 4).unwrap_or(0) as usize;
    let mut out = Vec::new();
    for i in 0..count {
        let rec = start + 6 + i * 12;
        if rec + 12 > start + table.length || rec + 12 > bytes.len() {
            break;
        }
        let len = be_u16(bytes, rec + 8).unwrap() as usize;
        let off = be_u16(bytes, rec + 10).unwrap() as usize;
        let Some(s0) = storage.checked_add(off) else { continue };
        let Some(s1) = s0.checked_add(len) else { continue };
        if s1 > start + table.length || s1 > bytes.len() {
            continue;
        }
        out.push(NameRec {
            platform: be_u16(bytes, rec).unwrap(),
            encoding: be_u16(bytes, rec + 2).unwrap(),
            language: be_u16(bytes, rec + 4).unwrap(),
            name_id: be_u16(bytes, rec + 6).unwrap(),
            data: bytes[s0..s1].to_vec(),
        });
    }
    out
}

/// field key → name IDs it controls (writes hit every matching record so
/// typographic and legacy IDs stay in sync).
fn name_ids_for(key: &str) -> Option<&'static [u16]> {
    Some(match key {
        "font.copyright" => &[0],
        "font.family" => &[16, 1],
        "font.subfamily" => &[17, 2],
        "font.full_name" => &[4],
        "font.version" => &[5],
        "font.postscript_name" => &[6],
        "font.vendor" => &[8],
        "font.designer" => &[9],
        "font.description" => &[10],
        _ => return None,
    })
}

/// The ID to create when the font has no record for the field at all
/// (legacy IDs for family/subfamily — the most broadly read).
fn primary_name_id(key: &str) -> u16 {
    match key {
        "font.family" => 1,
        "font.subfamily" => 2,
        _ => name_ids_for(key).map(|ids| ids[0]).unwrap_or(0),
    }
}

fn utf16be(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
}

/// Encode a string for an existing record's platform.
fn encode_for_platform(platform: u16, s: &str) -> Vec<u8> {
    match platform {
        0 | 3 => utf16be(s),
        1 => s
            .chars()
            .map(|c| if (c as u32) < 0x80 { c as u8 } else { b'?' })
            .collect(),
        2 => s
            .chars()
            .map(|c| if (c as u32) <= 0xFF { c as u8 } else { b'?' })
            .collect(),
        _ => utf16be(s),
    }
}

/// Serialize a `name` table from records (format 0).
fn build_name_table(recs: &[NameRec]) -> Vec<u8> {
    let count = recs.len() as u16;
    let storage_off = 6 + recs.len() * 12;
    let mut out = Vec::with_capacity(storage_off + 64);
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&(storage_off as u16).to_be_bytes());
    let mut storage = Vec::new();
    for r in recs {
        out.extend_from_slice(&r.platform.to_be_bytes());
        out.extend_from_slice(&r.encoding.to_be_bytes());
        out.extend_from_slice(&r.language.to_be_bytes());
        out.extend_from_slice(&r.name_id.to_be_bytes());
        out.extend_from_slice(&(r.data.len() as u16).to_be_bytes());
        out.extend_from_slice(&(storage.len() as u16).to_be_bytes());
        storage.extend_from_slice(&r.data);
    }
    out.extend_from_slice(&storage);
    out
}

fn padded4(n: usize) -> usize {
    (n + 3) & !3
}

/// sfnt table checksum: sum of big-endian u32 words, zero-padded to 4.
fn table_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut w = [0u8; 4];
        w[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(w));
    }
    sum
}

/// Rebuild the whole sfnt with a replacement `name` table: re-lays out
/// table data, recomputes directory checksums and head.checkSumAdjustment.
/// `upem` (when Some) rewrites head.unitsPerEm first so the checksums
/// stay consistent.
fn rebuild_sfnt(
    src: &[u8],
    font: &Sfnt,
    name_table: &[u8],
    upem: Option<u16>,
) -> Result<Vec<u8>> {
    // (tag, data) pairs — copy each table's declared bytes verbatim.
    let mut tabs: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(font.tables.len() + 1);
    for t in &font.tables {
        let end = t.offset.checked_add(t.length).ok_or_else(|| {
            MetaError::new(ErrorCode::CorruptFile, "table extent overflows")
        })?;
        let data = src
            .get(t.offset..end)
            .ok_or_else(|| {
                MetaError::new(ErrorCode::CorruptFile, "table runs past EOF")
            })?
            .to_vec();
        tabs.push((t.tag, data));
    }
    match tabs.iter().position(|(tag, _)| tag == b"name") {
        Some(i) => tabs[i].1 = name_table.to_vec(),
        None => {
            tabs.push((*b"name", name_table.to_vec()));
            tabs.sort_by_key(|(tag, _)| *tag);
        }
    }

    let num = tabs.len();
    let mut pow2 = 1usize;
    let mut entry_selector = 0u16;
    while pow2 * 2 <= num {
        pow2 *= 2;
        entry_selector += 1;
    }
    let search_range = (16 * pow2) as u16;
    let range_shift = (16 * num) as u16 - search_range;

    let dir_len = 12 + 16 * num;
    let mut offset = dir_len;
    let mut offsets = Vec::with_capacity(num);
    for (_, data) in &tabs {
        offsets.push(offset);
        offset += padded4(data.len());
    }

    let mut out = Vec::with_capacity(offset + 4);
    out.extend_from_slice(&font.scaler);
    out.extend_from_slice(&(num as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    // Directory — head's checkSumAdjustment must read 0 during checksumming.
    let head_idx = tabs.iter().position(|(tag, _)| tag == b"head");
    if let Some(i) = head_idx {
        let d = &mut tabs[i].1;
        if let Some(u) = upem {
            if d.len() >= 20 {
                d[18..20].copy_from_slice(&u.to_be_bytes());
            }
        }
        if d.len() >= 12 {
            d[8..12].copy_from_slice(&0u32.to_be_bytes());
        }
    }
    for ((tag, data), off) in tabs.iter().zip(&offsets) {
        out.extend_from_slice(tag);
        out.extend_from_slice(&table_checksum(data).to_be_bytes());
        out.extend_from_slice(&(*off as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }
    for (_, data) in &tabs {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }

    // checkSumAdjustment = 0xB1B0AFBA − checksum(entire font with adj=0).
    if let Some(i) = head_idx {
        let adj_at = offsets[i] + 8;
        let file_sum = table_checksum(&out);
        let adj = 0xB1B0AFBAu32.wrapping_sub(file_sum);
        out[adj_at..adj_at + 4].copy_from_slice(&adj.to_be_bytes());
    }
    Ok(out)
}

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut outcomes = Vec::with_capacity(edits.len());
    if bytes.starts_with(b"ttcf") {
        for e in edits {
            outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: e.value.clone(),
                message: Some(
                    "font collections (.ttc) share tables — edit the member font instead".into(),
                ),
            });
        }
        return Ok((bytes.to_vec(), outcomes));
    }
    let font = open_sfnt(bytes)?;
    let name_tbl = font.table(b"name").cloned();
    let mut recs: Vec<NameRec> = name_tbl
        .as_ref()
        .map(|t| read_name_records(bytes, t))
        .unwrap_or_default();

    // `font.units_per_em` lives in `head` — a stored declaration we poke
    // alongside the name rebuild so checksums stay consistent.
    let (upem_edits, name_edits): (Vec<_>, Vec<_>) = edits
        .iter()
        .partition(|e| e.key == "font.units_per_em");
    let mut upem: Option<u16> = None;
    for e in &upem_edits {
        let old = font
            .table(b"head")
            .and_then(|h| be_u16(bytes, h.offset + 18))
            .map(|u| u.to_string());
        let (status, msg) = match e.value.as_deref() {
            None => (
                FieldStatus::Failed,
                Some("cannot remove units_per_em — it's a required header field".to_string()),
            ),
            Some(v) => match v.trim().parse::<u16>() {
                Ok(n) if (16..=16384).contains(&n) => {
                    upem = Some(n);
                    if old.as_deref() == Some(v.trim()) {
                        (FieldStatus::Unchanged, None)
                    } else {
                        (
                            FieldStatus::Applied,
                            Some(
                                "head.unitsPerEm patched — glyph outlines untouched; \
                                 rasterizers will rescale to the declared grid"
                                    .to_string(),
                            ),
                        )
                    }
                }
                _ => (
                    FieldStatus::Failed,
                    Some("units_per_em must be an integer in 16..=16384".to_string()),
                ),
            },
        };
        outcomes.push(FieldOutcome {
            key: e.key.clone(),
            status,
            old,
            new: e.value.clone(),
            message: msg,
        });
    }
    let edits = &name_edits[..];

    // Best-per-id values for outcome reporting (same scoring as `read`).
    let mut best: std::collections::HashMap<u16, (i32, String)> =
        std::collections::HashMap::new();
    for r in &recs {
        if let Some(s) = decode_string(r.platform, &r.data) {
            let s = s.trim_end_matches('\0').trim().to_string();
            if s.is_empty() {
                continue;
            }
            let score = record_score(r.platform, r.encoding, r.language);
            if best.get(&r.name_id).map(|(sc, _)| score > *sc).unwrap_or(true) {
                best.insert(r.name_id, (score, s));
            }
        }
    }

    for edit in edits {
        let Some(ids) = name_ids_for(&edit.key) else {
            outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: edit.value.clone(),
                message: Some("not a writable font field".into()),
            });
            continue;
        };
        let old = ids
            .iter()
            .filter_map(|id| best.get(id))
            .max_by_key(|(score, _)| *score)
            .map(|(_, s)| s.clone());
        let status = match &edit.value {
            None => {
                if recs.iter().any(|r| ids.contains(&r.name_id)) {
                    recs.retain(|r| !ids.contains(&r.name_id));
                    FieldStatus::Removed
                } else {
                    FieldStatus::Unchanged
                }
            }
            Some(v) => {
                let mut touched = false;
                for r in recs.iter_mut().filter(|r| ids.contains(&r.name_id)) {
                    r.data = encode_for_platform(r.platform, v);
                    touched = true;
                }
                if !touched {
                    recs.push(NameRec {
                        platform: 3,
                        encoding: 1,
                        language: 0x0409,
                        name_id: primary_name_id(&edit.key),
                        data: utf16be(v),
                    });
                }
                if old.as_deref() == Some(v.as_str()) {
                    FieldStatus::Unchanged
                } else {
                    FieldStatus::Applied
                }
            }
        };
        outcomes.push(FieldOutcome {
            key: edit.key.clone(),
            status,
            old,
            new: edit.value.clone(),
            message: None,
        });
    }

    let name_table = build_name_table(&recs);
    let out = rebuild_sfnt(bytes, &font, &name_table, upem)?;
    Ok((out, outcomes))
}
