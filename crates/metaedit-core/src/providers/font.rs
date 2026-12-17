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

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    // Rewriting `name` means re-laying out the storage area, patching the
    // directory offsets and fixing head.checkSumAdjustment — read-only for now.
    let outcomes = edits
        .iter()
        .map(|e| FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: None,
            new: e.value.clone(),
            message: Some(
                "font.* fields are read-only (name table rewriting is not supported)".into(),
            ),
        })
        .collect();
    Ok((bytes.to_vec(), outcomes))
}
