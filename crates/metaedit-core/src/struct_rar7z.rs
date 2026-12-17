//! Raw structure walking for RAR (v4/v5) and 7z archives.

use crate::providers::archive::{rar4_blocks, rar5_headers, Rar4Block, RAR4_SIG, RAR5_SIG, SEVENZ_SIG};
use crate::structure::{Segment, StructureReport};

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    if bytes.starts_with(RAR4_SIG) {
        rar4_segments(bytes, r);
    } else if bytes.starts_with(RAR5_SIG) {
        rar5_segments(bytes, r);
    } else if bytes.starts_with(SEVENZ_SIG) {
        sevenz_segments(bytes, r);
    } else {
        r.warnings
            .push("unrecognized archive signature (expected RAR or 7z)".into());
    }
}

// ---------------------------------------------------------------------------
// RAR v4
// ---------------------------------------------------------------------------

fn rar4_kind(t: u8) -> String {
    match t {
        0x72 => "MARK_HEAD".into(),
        0x73 => "MAIN_HEAD".into(),
        0x74 => "FILE_HEAD".into(),
        0x75 => "COMM_HEAD".into(),
        0x76 => "AV_HEAD".into(),
        0x77 => "NEWSUB_HEAD".into(),
        0x78 => "PROTECT_HEAD".into(),
        0x79 => "SIGN_HEAD".into(),
        0x7A => "SUB_HEAD".into(),
        0x7B => "ENDARC_HEAD".into(),
        other => format!("0x{other:02X}"),
    }
}

fn rar4_desc(b: &Rar4Block) -> (String, bool) {
    match b.type_id {
        0x72 => ("archive signature marker block".into(), true),
        0x73 => {
            let mut d = "main archive header".to_string();
            if b.flags & 0x0002 != 0 {
                d.push_str(" [declares an archive comment]");
            }
            if b.flags & 0x0080 != 0 {
                d.push_str(" [headers encrypted]");
            }
            (d, true)
        }
        0x74 => (
            format!(
                "file entry \"{}\" — {} bytes packed, {} unpacked",
                b.name.as_deref().unwrap_or("<unnamed>"),
                b.pack_size,
                b.unp_size
            ),
            true,
        ),
        0x75 => ("archive comment block".into(), false),
        0x76 => ("authenticity verification record".into(), false),
        0x77 => ("subblock (extension) record".into(), false),
        0x78 => ("recovery record".into(), false),
        0x79 => ("archive signature block".into(), false),
        0x7A => (
            format!(
                "service block \"{}\"",
                b.name.as_deref().unwrap_or("?")
            ),
            false,
        ),
        0x7B => ("end of archive".into(), true),
        _ => ("unrecognized block type".into(), false),
    }
}

fn rar4_segments(bytes: &[u8], r: &mut StructureReport) {
    let blocks = rar4_blocks(bytes);
    if blocks.is_empty() {
        r.warnings.push("no complete RAR blocks found".into());
        return;
    }
    let mut end = 0usize;
    let mut saw_endarc = false;
    for b in &blocks {
        let kind = rar4_kind(b.type_id);
        let (mut desc, critical) = rar4_desc(b);
        let truncated = b.head_len < 7
            || b.offset + b.head_len > bytes.len()
            || b.offset + b.total_len > bytes.len();
        if truncated {
            r.warnings
                .push(format!("{kind} @ {}: truncated header/data", b.offset));
            desc = format!("{desc} [TRUNCATED]");
        }
        // Preview the payload of comment-bearing blocks.
        let preview = if matches!(b.type_id, 0x75) || (b.type_id == 0x7A && b.name.as_deref() == Some("CMT")) {
            let s = (b.offset + b.head_len).min(bytes.len());
            let e = (b.offset + b.total_len).min(bytes.len());
            (e > s).then(|| {
                String::from_utf8_lossy(&bytes[s..e])
                    .trim_matches('\0')
                    .chars()
                    .take(60)
                    .collect()
            })
        } else {
            b.name.clone()
        };
        r.segments.push(Segment {
            offset: b.offset as u64,
            length: b.total_len as u64,
            kind,
            description: desc,
            critical,
            crc_ok: None,
            preview,
        });
        end = b.offset + b.total_len;
        if b.type_id == 0x7B {
            saw_endarc = true;
        }
    }
    if !saw_endarc {
        r.warnings
            .push("no ENDARC_HEAD found — archive may be truncated".into());
    }
    if end < bytes.len() {
        r.trailing_bytes = (bytes.len() - end) as u64;
        r.warnings.push(format!(
            "{} byte(s) after the last archive block — trailing data is invisible to normal readers",
            bytes.len() - end
        ));
    }
}

// ---------------------------------------------------------------------------
// RAR v5
// ---------------------------------------------------------------------------

fn rar5_kind(t: u64) -> String {
    match t {
        1 => "MAIN".into(),
        2 => "FILE".into(),
        3 => "SERVICE".into(),
        4 => "ENCRYPTION".into(),
        5 => "END".into(),
        other => format!("0x{other:02X}"),
    }
}

fn rar5_segments(bytes: &[u8], r: &mut StructureReport) {
    r.segments.push(Segment {
        offset: 0,
        length: RAR5_SIG.len() as u64,
        kind: "SIGNATURE".into(),
        description: "RAR5 signature".into(),
        critical: true,
        crc_ok: None,
        preview: None,
    });
    let headers = rar5_headers(bytes);
    let mut end = RAR5_SIG.len();
    let mut saw_end = false;
    for h in &headers {
        let (mut desc, critical) = match h.type_id {
            1 => ("main archive header".to_string(), true),
            2 => (
                format!(
                    "file entry \"{}\"",
                    h.name.as_deref().unwrap_or("<unnamed>")
                ),
                true,
            ),
            3 => (
                format!(
                    "service record \"{}\"",
                    h.name.as_deref().unwrap_or("?")
                ),
                false,
            ),
            4 => ("encryption information".to_string(), true),
            5 => ("end of archive".to_string(), true),
            _ => ("unrecognized header type".to_string(), false),
        };
        if h.flags & 1 != 0 {
            desc.push_str(" [extra area]");
        }
        let preview = match (h.unp_size, h.data_size > 0) {
            (Some(u), true) => Some(format!("{u} bytes unpacked, {} packed", h.data_size)),
            (Some(u), _) => Some(format!("{u} bytes unpacked")),
            _ => None,
        };
        r.segments.push(Segment {
            offset: h.offset as u64,
            length: h.total_len as u64,
            kind: rar5_kind(h.type_id),
            description: desc,
            critical,
            crc_ok: None,
            preview,
        });
        end = h.offset + h.total_len;
        if h.type_id == 5 {
            saw_end = true;
        }
    }
    if !saw_end {
        r.warnings
            .push("no END header found — archive may be truncated".into());
    }
    if end < bytes.len() {
        r.trailing_bytes = (bytes.len() - end) as u64;
        r.warnings.push(format!(
            "{} byte(s) after the last archive header",
            bytes.len() - end
        ));
    }
}

// ---------------------------------------------------------------------------
// 7z — signature header + next-header pointer
// ---------------------------------------------------------------------------

fn sevenz_segments(bytes: &[u8], r: &mut StructureReport) {
    const HDR: usize = 32;
    if bytes.len() < HDR {
        r.warnings
            .push("truncated 7z signature header (need 32 bytes)".into());
        return;
    }
    // Signature header: magic(6) version(2) start_crc(4) next_off(8)
    // next_size(8) next_crc(4). The CRC covers the last 20 bytes.
    let stored_crc = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&bytes[12..32]);
    let crc_ok = hasher.finalize() == stored_crc;
    if !crc_ok {
        r.warnings
            .push("signature header CRC mismatch — next-header pointer may be corrupt".into());
    }
    let (major, minor) = (bytes[6], bytes[7]);
    let next_off = u64::from_le_bytes(bytes[12..20].try_into().unwrap());
    let next_size = u64::from_le_bytes(bytes[20..28].try_into().unwrap());
    let next_crc = u32::from_le_bytes(bytes[28..32].try_into().unwrap());
    r.segments.push(Segment {
        offset: 0,
        length: HDR as u64,
        kind: "SIGNATURE".into(),
        description: format!("7z signature header, format version {major}.{minor}"),
        critical: true,
        crc_ok: Some(crc_ok),
        preview: Some(format!("next header @ +{next_off}, {next_size} bytes")),
    });

    let nh = (HDR as u64).saturating_add(next_off);
    let nh_end = nh.saturating_add(next_size);
    if next_size == 0 {
        r.warnings.push("empty next header".into());
        r.trailing_bytes = (bytes.len() - HDR) as u64;
        return;
    }
    if nh_end > bytes.len() as u64 {
        r.warnings.push(format!(
            "next header @ {nh} size {next_size} runs past end of file"
        ));
        r.trailing_bytes = (bytes.len() - HDR) as u64;
        return;
    }
    let blob = &bytes[nh as usize..nh_end as usize];
    let mut h2 = crc32fast::Hasher::new();
    h2.update(blob);
    let nh_crc_ok = h2.finalize() == next_crc;
    if !nh_crc_ok {
        r.warnings.push("next header CRC mismatch".into());
    }
    r.segments.push(Segment {
        offset: nh,
        length: next_size,
        kind: "NEXT_HEADER".into(),
        description:
            "packed header stream — the file table is usually compressed/encoded and needs a decompressor to decode"
                .into(),
        critical: true,
        crc_ok: Some(nh_crc_ok),
        preview: None,
    });
    if nh_end < bytes.len() as u64 {
        r.trailing_bytes = bytes.len() as u64 - nh_end;
        r.warnings.push(format!(
            "{} byte(s) after the next header",
            bytes.len() as u64 - nh_end
        ));
    }
}
