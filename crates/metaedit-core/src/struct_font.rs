//! sfnt (TrueType/OpenType/TTC) container structure walk: offset table,
//! table directory entries, table checksums and anomaly detection.

use crate::structure::{Segment, StructureReport};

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

fn seg(offset: u64, length: u64, kind: String, description: String, critical: bool) -> Segment {
    Segment {
        offset,
        length,
        kind,
        description,
        critical,
        crc_ok: None,
        preview: None,
    }
}

fn scaler_name(tag: &[u8; 4]) -> &'static str {
    match tag {
        b"\x00\x01\x00\x00" => "TrueType",
        b"true" => "TrueType (Apple 'true')",
        b"OTTO" => "OpenType (CFF outlines)",
        b"typ1" => "PostScript Type 1 (sfnt)",
        _ => "unknown scaler",
    }
}

/// sfnt table checksum: sum of big-endian u32 words over the table padded to
/// a 4-byte boundary; `head.checkSumAdjustment` (+8..12) counts as zero.
fn table_checksum(bytes: &[u8], offset: usize, length: usize, is_head: bool) -> Option<u32> {
    let end = offset.checked_add(length)?;
    if end > bytes.len() {
        return None;
    }
    let data = &bytes[offset..end];
    let mut sum: u32 = 0;
    for (i, chunk) in data.chunks(4).enumerate() {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        // checkSumAdjustment lives at byte 8 of `head` → word index 2.
        if !(is_head && i == 2) {
            sum = sum.wrapping_add(u32::from_be_bytes(word));
        }
    }
    Some(sum)
}

/// Checksum of the whole font padded to 4 bytes — for a well-formed single
/// font this equals 0xB1B0AFBA.
fn font_checksum(bytes: &[u8]) -> u32 {
    let mut sum: u32 = 0;
    for chunk in bytes.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

struct DirEntry {
    tag: [u8; 4],
    checksum: u32,
    offset: usize,
    length: usize,
}

fn walk_font_dir(
    bytes: &[u8],
    base: usize,
    font_index: usize,
    total_fonts: usize,
    r: &mut StructureReport,
    ranges: &mut Vec<(usize, usize, String, usize)>,
    max_end: &mut usize,
) {
    let label = if total_fonts > 1 {
        format!("font {font_index}: ")
    } else {
        String::new()
    };
    let Some(scaler) = bytes.get(base..base + 4) else {
        r.warnings
            .push(format!("{label}offset table at 0x{base:X} runs past EOF"));
        return;
    };
    let scaler: [u8; 4] = scaler.try_into().unwrap();
    let num_tables = be_u16(bytes, base + 4).unwrap_or(0) as usize;
    let dir = base + 12;
    r.segments.push(seg(
        base as u64,
        12,
        if total_fonts > 1 {
            format!("FONT{font_index}")
        } else {
            "SFNT".into()
        },
        format!(
            "{label}offset table: {}, {num_tables} tables",
            scaler_name(&scaler)
        ),
        true,
    ));
    if num_tables > 256 {
        r.warnings
            .push(format!("{label}{num_tables} tables declared — implausible"));
        return;
    }
    if dir + num_tables * 16 > bytes.len() {
        r.warnings
            .push(format!("{label}table directory runs past EOF"));
        return;
    }
    r.segments.push(seg(
        dir as u64,
        (num_tables * 16) as u64,
        if total_fonts > 1 {
            format!("DIR{font_index}")
        } else {
            "DIR".into()
        },
        format!("{label}table directory ({num_tables} × 16-byte entries)"),
        true,
    ));

    let mut entries = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let e = dir + i * 16;
        entries.push(DirEntry {
            tag: bytes[e..e + 4].try_into().unwrap(),
            checksum: be_u32(bytes, e + 4).unwrap_or(0),
            offset: be_u32(bytes, e + 8).unwrap_or(0) as usize,
            length: be_u32(bytes, e + 12).unwrap_or(0) as usize,
        });
    }
    entries.sort_by_key(|t| t.offset);

    let mut table_segs = Vec::new();
    for t in &entries {
        let tag = String::from_utf8_lossy(&t.tag).to_string();
        let end = t.offset.saturating_add(t.length);
        if end > bytes.len() {
            r.warnings.push(format!(
                "{label}table {tag:?}: {} bytes at 0x{:X} run past EOF",
                t.length, t.offset
            ));
            table_segs.push(seg(
                t.offset.min(bytes.len()) as u64,
                (bytes.len().saturating_sub(t.offset.min(bytes.len()))) as u64,
                tag,
                format!("{label}TRUNCATED table (declared {} bytes)", t.length),
                true,
            ));
            continue;
        }
        let sum = table_checksum(bytes, t.offset, t.length, &t.tag == b"head");
        let ok = sum == Some(t.checksum);
        if !ok {
            r.warnings.push(format!(
                "{label}table {tag:?}: checksum mismatch (stored 0x{:08X}, computed {})",
                t.checksum,
                sum.map(|s| format!("0x{s:08X}")).unwrap_or_else(|| "n/a".into())
            ));
        }
        ranges.push((t.offset, end, tag.clone(), font_index));
        *max_end = (*max_end).max(end);
        let desc = known_table_desc(&t.tag);
        table_segs.push(Segment {
            offset: t.offset as u64,
            length: t.length as u64,
            kind: tag.clone(),
            description: format!("{label}{desc}, {} bytes", t.length),
            critical: matches!(&t.tag, b"head" | b"hhea" | b"maxp" | b"loca" | b"glyf" | b"CFF "),
            crc_ok: Some(ok),
            preview: None,
        });
    }
    // Emit the directory-entry order (sorted by data offset) after the dir.
    r.segments.extend(table_segs);
}

fn known_table_desc(tag: &[u8; 4]) -> &'static str {
    match tag {
        b"head" => "font header (global metrics)",
        b"hhea" => "horizontal header",
        b"maxp" => "maximum profile (glyph count)",
        b"loca" => "glyph location index",
        b"glyf" => "glyph outlines",
        b"CFF " => "CFF outlines (PostScript)",
        b"cmap" => "character map",
        b"name" => "naming table (metadata)",
        b"post" => "PostScript info",
        b"hmtx" => "horizontal metrics",
        b"kern" => "kerning",
        b"OS/2" => "OS/2 + Windows metrics",
        b"cvt " => "control value table",
        b"fpgm" => "font program (hinting)",
        b"prep" => "prep program (hinting)",
        b"gasb" => "grid-fitting ranges",
        b"GSUB" => "glyph substitution",
        b"GPOS" => "glyph positioning",
        b"GDEF" => "glyph definitions",
        b"BASE" => "baseline data",
        b"DSIG" => "digital signature",
        b"EBDT" | b"CBDT" => "embedded bitmaps",
        b"EBLC" | b"CBLC" => "bitmap location",
        b"COLR" => "color layers",
        b"CPAL" => "color palette",
        b"SVG " => "SVG document outlines",
        b"fvar" => "variable font axes",
        b"gvar" => "glyph variations",
        b"STAT" => "style attributes",
        b"vhea" => "vertical header",
        b"vmtx" => "vertical metrics",
        b"hdmx" => "horizontal device metrics",
        b"VDMX" => "vertical device metrics",
        b"PCLT" => "PCL 5 data",
        _ => "font table",
    }
}

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    if bytes.len() < 4 {
        r.warnings.push("file too small for an sfnt header".into());
        return;
    }
    let mut ranges: Vec<(usize, usize, String, usize)> = Vec::new();
    let mut max_end = 0usize;

    if &bytes[..4] == b"ttcf" {
        // TrueType/OpenType collection: shared table pool, per-member dirs.
        let num_fonts = be_u32(bytes, 8).unwrap_or(0) as usize;
        r.segments.push(seg(
            0,
            12,
            "TTC".into(),
            format!("TrueType Collection header, {num_fonts} font(s)"),
            true,
        ));
        if num_fonts == 0 || num_fonts > 64 {
            r.warnings.push(format!(
                "TTC declares {num_fonts} fonts — implausible"
            ));
            return;
        }
        if 12 + num_fonts * 4 > bytes.len() {
            r.warnings.push("TTC offset list runs past EOF".into());
            return;
        }
        r.segments.push(seg(
            12,
            (num_fonts * 4) as u64,
            "TTC_OFFSETS".into(),
            "member directory offsets".into(),
            true,
        ));
        for i in 0..num_fonts {
            let off = be_u32(bytes, 12 + i * 4).unwrap_or(0) as usize;
            if off + 12 > bytes.len() {
                r.warnings
                    .push(format!("font {i}: directory offset 0x{off:X} out of bounds"));
                continue;
            }
            walk_font_dir(bytes, off, i, num_fonts, r, &mut ranges, &mut max_end);
        }
    } else if matches!(&bytes[..4], b"\x00\x01\x00\x00" | b"true" | b"typ1" | b"OTTO") {
        walk_font_dir(bytes, 0, 0, 1, r, &mut ranges, &mut max_end);
        // Whole-font checksum (head.checkSumAdjustment targets 0xB1B0AFBA).
        if font_checksum(bytes) != 0xB1B0AFBA {
            r.warnings.push(
                "whole-font checksum is not 0xB1B0AFBA — checkSumAdjustment unset or file modified"
                    .into(),
            );
        }
    } else {
        r.warnings.push(format!(
            "unknown sfnt magic 0x{:02X}{:02X}{:02X}{:02X} — expected 00010000/OTTO/true/ttcf",
            bytes[0], bytes[1], bytes[2], bytes[3]
        ));
        return;
    }

    // Overlap detection: exact duplicate ranges are shared tables (normal in
    // TTCs); partial overlaps are suspicious.
    let mut sorted = ranges.clone();
    sorted.sort_by_key(|(s, e, _, _)| (*s, *e));
    for w in sorted.windows(2) {
        let (s0, e0, t0, f0) = &w[0];
        let (s1, e1, t1, f1) = &w[1];
        if s1 < e0 && !(s0 == s1 && e0 == e1) {
            r.warnings.push(format!(
                "tables {t0:?} (font {f0}) and {t1:?} (font {f1}) overlap in the file"
            ));
        }
    }

    // Sort all segments by offset for a readable file-order view.
    r.segments.sort_by_key(|s| s.offset);

    if max_end < bytes.len() && max_end > 0 {
        r.trailing_bytes = (bytes.len() - max_end) as u64;
        r.warnings.push(format!(
            "{} byte(s) after the last table — padding or hidden data",
            bytes.len() - max_end
        ));
    }
}
