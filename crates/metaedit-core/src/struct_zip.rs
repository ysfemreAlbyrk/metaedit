//! Raw ZIP container walk, shared by FileKind::{Zip, Office, Epub}.
//! Emits local file headers, data descriptors, central directory entries,
//! EOCD (+ZIP64 records), the archive comment and trailing bytes.

use std::collections::HashMap;

use crate::structure::{Segment, StructureReport};

const LFH_SIG: &[u8; 4] = b"PK\x03\x04";
const DD_SIG: &[u8; 4] = b"PK\x07\x08";
const CD_SIG: &[u8; 4] = b"PK\x01\x02";
const DSIG_SIG: &[u8; 4] = b"PK\x05\x05";
const EOCD_SIG: &[u8; 4] = b"PK\x05\x06";
const ZIP64_EOCD_SIG: &[u8; 4] = b"PK\x06\x06";
const ZIP64_LOC_SIG: &[u8; 4] = b"PK\x06\x07";

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

fn method_name(m: u16) -> String {
    match m {
        0 => "store".into(),
        1 => "shrink".into(),
        2..=5 => format!("reduce-{m}"),
        6 => "implode".into(),
        7 => "tokenize".into(),
        8 => "deflate".into(),
        9 => "deflate64".into(),
        10 => "pkware-implode".into(),
        12 => "bzip2".into(),
        14 => "lzma".into(),
        18 => "terse".into(),
        19 => "lz77".into(),
        20 => "zstd (deprecated)".into(),
        93 => "zstd".into(),
        94 => "mp3".into(),
        95 => "xz".into(),
        96 => "jpeg".into(),
        97 => "wavpack".into(),
        98 => "ppmd".into(),
        99 => "aes".into(),
        _ => format!("method-{m}"),
    }
}

/// `critical` = the container (or its metadata payload) depends on this entry.
fn critical_member(index: usize, name: &str) -> bool {
    index == 0
        || matches!(
            name,
            "mimetype" | "[Content_Types].xml" | "META-INF/container.xml"
        )
}

/// One parsed central-directory record.
struct CdEntry {
    name: String,
    offset: usize,
    length: usize,
    method: u16,
    csize: u64,
    usize_: u64,
    lfh_offset: u64,
    flags: u16,
}

/// Locate the EOCD record by scanning backwards (comment may be up to 64KiB).
fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let lower = bytes.len().saturating_sub(22 + 65_535);
    let mut o = bytes.len() - 22;
    loop {
        if &bytes[o..o + 4] == EOCD_SIG {
            let comment_len = u16le(bytes, o + 20) as usize;
            if o + 22 + comment_len <= bytes.len() {
                return Some(o);
            }
        }
        if o == lower {
            return None;
        }
        o -= 1;
    }
}

/// For streamed entries (flag bit 3) the sizes live in the data descriptor
/// after the payload; we recover the compressed size from the central
/// directory, else scan forward for the descriptor signature.
fn find_data_end(
    bytes: &[u8],
    data_off: usize,
    cd: &HashMap<u64, usize>,
    entries: &[CdEntry],
    lfh_off: usize,
) -> Option<(u64, u64)> {
    // (compressed_size, descriptor_len)
    if let Some(&i) = cd.get(&(lfh_off as u64)) {
        let e = &entries[i];
        let zip64 = e.csize >= u32::MAX as u64 || e.usize_ >= u32::MAX as u64;
        let dd_len = descriptor_len(bytes, data_off.saturating_add(e.csize as usize), zip64);
        return Some((e.csize, dd_len));
    }
    // No central directory match — scan for a descriptor or next header.
    let mut o = data_off;
    while o + 4 <= bytes.len() {
        if &bytes[o..o + 4] == DD_SIG {
            let dd_len = descriptor_len(bytes, o, false);
            return Some(((o - data_off) as u64, dd_len));
        }
        if &bytes[o..o + 4] == LFH_SIG || &bytes[o..o + 4] == CD_SIG || &bytes[o..o + 4] == EOCD_SIG {
            // No descriptor signature — treat everything up to the next
            // record as payload (a signature-less descriptor cannot be
            // told apart from data here).
            return Some(((o - data_off) as u64, 0));
        }
        o += 1;
    }
    None
}

/// Length of a data descriptor starting at `o` (0 when none).
fn descriptor_len(bytes: &[u8], o: usize, zip64: bool) -> u64 {
    if o + 4 > bytes.len() {
        return 0;
    }
    if &bytes[o..o + 4] == DD_SIG {
        return if zip64 { 24 } else { 16 };
    }
    if zip64 {
        20
    } else {
        12
    }
}

fn seg(offset: u64, length: u64, kind: &str, description: String, critical: bool, preview: Option<String>) -> Segment {
    Segment {
        offset,
        length,
        kind: kind.into(),
        description,
        critical,
        crc_ok: None,
        preview,
    }
}

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    if bytes.len() < 4 || !bytes.starts_with(b"PK") {
        // Maybe a self-extracting archive: look for the first LFH.
        match bytes.windows(4).position(|w| w == LFH_SIG) {
            Some(p) => {
                r.segments.push(seg(
                    0,
                    p as u64,
                    "PREAMBLE",
                    format!("{p} byte(s) before the first local header (self-extracting?)"),
                    false,
                    None,
                ));
                r.warnings.push(format!(
                    "{p} byte(s) of preamble before the first local header (self-extracting?)"
                ));
            }
            None => {
                r.warnings.push("not a ZIP container (no PK\\x03\\x04 record)".into());
                return;
            }
        }
    }

    // ---- EOCD / central directory (parsed first: locals need their sizes) ---
    let mut entries: Vec<CdEntry> = Vec::new();
    let mut eocd_at: Option<usize> = None;
    let mut cd_start: Option<usize> = None;
    let mut expected_count: u64 = 0;
    let mut zip64 = false;

    if let Some(pos) = find_eocd(bytes) {
        eocd_at = Some(pos);
        let mut entries_total = u16le(bytes, pos + 10) as u64;
        let mut cd_off = u32le(bytes, pos + 16) as u64;

        // ZIP64 locator sits immediately before the EOCD.
        if pos >= 20 && &bytes[pos - 20..pos - 16] == ZIP64_LOC_SIG {
            let z64_off = u64le(bytes, pos - 12) as usize;
            zip64 = true;
            if z64_off + 56 <= bytes.len() && &bytes[z64_off..z64_off + 4] == ZIP64_EOCD_SIG {
                if entries_total == 0xFFFF {
                    entries_total = u64le(bytes, z64_off + 32);
                }
                if cd_off == u32::MAX as u64 {
                    cd_off = u64le(bytes, z64_off + 48);
                }
            }
        }
        expected_count = entries_total;

        let cd_begin = cd_off as usize;
        cd_start = Some(cd_begin);
        if cd_begin >= bytes.len() {
            r.warnings.push(format!(
                "central directory offset {cd_begin} is past end of file"
            ));
        } else {
            let mut o = cd_begin;
            for i in 0..entries_total.min(100_000) {
                if o + 46 > bytes.len() || &bytes[o..o + 4] != CD_SIG {
                    r.warnings.push(format!(
                        "central directory truncated at entry {i} (expected {entries_total})"
                    ));
                    break;
                }
                let flags = u16le(bytes, o + 8);
                let method = u16le(bytes, o + 10);
                let mut csize = u32le(bytes, o + 20) as u64;
                let mut usize_ = u32le(bytes, o + 24) as u64;
                let name_len = u16le(bytes, o + 28) as usize;
                let extra_len = u16le(bytes, o + 30) as usize;
                let comment_len2 = u16le(bytes, o + 32) as usize;
                let mut lfh_offset = u32le(bytes, o + 42) as u64;
                let name_end = (o + 46 + name_len).min(bytes.len());
                let name =
                    String::from_utf8_lossy(&bytes[o + 46..name_end]).into_owned();
                // ZIP64 extra field (0x0001) fills in 0xFF…-sentinel fields.
                let extra_end = (o + 46 + name_len + extra_len).min(bytes.len());
                if zip64 && extra_len >= 4 {
                    let mut x = o + 46 + name_len;
                    while x + 4 <= extra_end {
                        let tag = u16le(bytes, x);
                        let len = u16le(bytes, x + 2) as usize;
                        if tag == 0x0001 {
                            let mut p = x + 4;
                            if usize_ == u32::MAX as u64 && p + 8 <= extra_end {
                                usize_ = u64le(bytes, p);
                                p += 8;
                            }
                            if csize == u32::MAX as u64 && p + 8 <= extra_end {
                                csize = u64le(bytes, p);
                                p += 8;
                            }
                            if lfh_offset == u32::MAX as u64 && p + 8 <= extra_end {
                                lfh_offset = u64le(bytes, p);
                            }
                            break;
                        }
                        x += 4 + len;
                    }
                }
                let length = 46 + name_len + extra_len + comment_len2;
                entries.push(CdEntry {
                    name,
                    offset: o,
                    length,
                    method,
                    csize,
                    usize_,
                    lfh_offset,
                    flags,
                });
                o += length;
            }
        }
    } else {
        r.warnings
            .push("no end-of-central-directory record (truncated archive?)".into());
    }

    // offset -> central entry index (locals recover streamed sizes from it)
    let by_lfh_offset: HashMap<u64, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.lfh_offset, i))
        .collect();

    // ---- Walk local file headers -------------------------------------------
    let mut o = match bytes.windows(4).position(|w| w == LFH_SIG) {
        Some(p) => p,
        None => bytes.len(),
    };
    let mut local_count = 0usize;
    let mut idx = 0usize;
    while o + 4 <= bytes.len() {
        if &bytes[o..o + 4] == CD_SIG || &bytes[o..o + 4] == EOCD_SIG {
            break;
        }
        if &bytes[o..o + 4] != LFH_SIG {
            // Unrecognized bytes — find the next plausible record.
            let mut next = None;
            let mut s = o + 1;
            while s + 4 <= bytes.len() {
                let w = &bytes[s..s + 4];
                if w == LFH_SIG || w == CD_SIG || w == EOCD_SIG || w == DSIG_SIG {
                    next = Some(s);
                    break;
                }
                s += 1;
            }
            match next {
                Some(n) => {
                    r.segments.push(seg(
                        o as u64,
                        (n - o) as u64,
                        "GAP",
                        format!("{} unrecognized byte(s) between zip records", n - o),
                        false,
                        None,
                    ));
                    r.warnings.push(format!(
                        "{} unrecognized byte(s) at offset {o}",
                        n - o
                    ));
                    o = n;
                }
                None => break,
            }
            continue;
        }
        if o + 30 > bytes.len() {
            r.warnings.push(format!("local file header at {o} truncated"));
            break;
        }
        let flags = u16le(bytes, o + 6);
        let method = u16le(bytes, o + 8);
        let crc = u32le(bytes, o + 14);
        let mut csize = u32le(bytes, o + 18) as u64;
        let mut usize_ = u32le(bytes, o + 22) as u64;
        let name_len = u16le(bytes, o + 26) as usize;
        let extra_len = u16le(bytes, o + 28) as usize;
        let name_end = (o + 30 + name_len).min(bytes.len());
        let name = String::from_utf8_lossy(&bytes[o + 30..name_end]).into_owned();
        let data_off = o + 30 + name_len + extra_len;

        let streamed = flags & 0x08 != 0;
        let encrypted = flags & 0x01 != 0;
        let mut dd_len = 0u64;
        if streamed {
            match find_data_end(bytes, data_off.min(bytes.len()), &by_lfh_offset, &entries, o) {
                Some((cs, dl)) => {
                    csize = cs;
                    dd_len = dl;
                    usize_ = by_lfh_offset
                        .get(&(o as u64))
                        .map(|&i| entries[i].usize_)
                        .unwrap_or(usize_);
                }
                None => {
                    r.warnings.push(format!(
                        "entry {name:?} uses a data descriptor but its extent cannot be determined"
                    ));
                    csize = 0;
                }
            }
        }
        let data_end = data_off.saturating_add(csize as usize).min(bytes.len());
        if data_off + csize as usize > bytes.len() {
            r.warnings
                .push(format!("entry {name:?} data runs past end of file"));
        }
        let mut desc = format!(
            "local file \"{name}\" — {}, {csize} → {usize_} bytes",
            method_name(method)
        );
        if streamed {
            desc.push_str(" (sizes in data descriptor)");
        }
        if encrypted {
            desc.push_str(" [encrypted]");
        }
        r.segments.push(seg(
            o as u64,
            (data_end - o) as u64,
            "LOCAL",
            desc,
            critical_member(idx, &name),
            None,
        ));
        if streamed && dd_len > 0 {
            let dd_off = data_end.min(bytes.len());
            if dd_off + 4 <= bytes.len() && &bytes[dd_off..dd_off + 4] == DD_SIG {
                let dsz = dd_len.min((bytes.len() - dd_off) as u64);
                let dcrc = u32le(bytes, dd_off + 4);
                let note = if dcrc == crc && crc != 0 {
                    "matches"
                } else {
                    "differs from header"
                };
                r.segments.push(seg(
                    dd_off as u64,
                    dsz,
                    "DESCRIPTOR",
                    format!("data descriptor for \"{name}\" (crc {note})"),
                    false,
                    None,
                ));
            } else {
                r.segments.push(seg(
                    dd_off as u64,
                    dd_len,
                    "DESCRIPTOR",
                    format!("data descriptor for \"{name}\" (no signature)"),
                    false,
                    None,
                ));
            }
        }
        local_count += 1;
        idx += 1;
        o = data_end + dd_len as usize;
    }

    // ---- Central directory segments ----------------------------------------
    if cd_start.is_some() {
        for e in &entries {
            let mut desc = format!(
                "central dir \"{}\" — {}, local header @{}",
                e.name,
                method_name(e.method),
                e.lfh_offset
            );
            if e.flags & 0x01 != 0 {
                desc.push_str(" [encrypted]");
            }
            let valid_target = (e.lfh_offset as usize) + 4 <= bytes.len()
                && &bytes[e.lfh_offset as usize..e.lfh_offset as usize + 4] == LFH_SIG;
            if !valid_target {
                r.warnings.push(format!(
                    "central entry {:?} points to offset {} which is not a local file header",
                    e.name, e.lfh_offset
                ));
            }
            r.segments.push(seg(
                e.offset as u64,
                e.length as u64,
                "CENTRAL",
                desc,
                true,
                None,
            ));
        }
    }

    if (expected_count != 0 || local_count != 0)
        && expected_count as usize != local_count {
            r.warnings.push(format!(
                "central directory lists {expected_count} entries but {local_count} local header(s) found"
            ));
        }

    // ---- ZIP64 EOCD + locator, digital signature, EOCD ----------------------
    if let Some(pos) = eocd_at {
        // ZIP64 locator sits immediately before the EOCD.
        if pos >= 20 && &bytes[pos - 20..pos - 16] == ZIP64_LOC_SIG {
            let z64_off = u64le(bytes, pos - 12) as usize;
            if z64_off + 56 <= bytes.len() && &bytes[z64_off..z64_off + 4] == ZIP64_EOCD_SIG {
                let total = 12 + u64le(bytes, z64_off + 4);
                r.segments.push(seg(
                    z64_off as u64,
                    total.min(bytes.len() as u64 - z64_off as u64),
                    "ZIP64_EOCD",
                    format!(
                        "ZIP64 end of central directory ({} entries)",
                        u64le(bytes, z64_off + 32)
                    ),
                    true,
                    None,
                ));
            }
            r.segments.push(seg(
                (pos - 20) as u64,
                20,
                "ZIP64_LOCATOR",
                "ZIP64 EOCD locator".into(),
                true,
                None,
            ));
        }
        // Check the bytes just before the EOCD for a digital signature.
        if pos >= 6 {
            let mut back = pos;
            if back >= 20 && &bytes[back - 20..back - 16] == ZIP64_LOC_SIG {
                back -= 20;
            }
            if back >= 6 && &bytes[back - 6..back - 2] == DSIG_SIG {
                let size = u16le(bytes, back - 2) as usize;
                r.segments.push(seg(
                    (back - 6) as u64,
                    (6 + size) as u64,
                    "DSIG",
                    "archive digital signature".into(),
                    false,
                    None,
                ));
            }
        }
        let comment_len = u16le(bytes, pos + 20) as usize;
        let comment = String::from_utf8_lossy(
            &bytes[pos + 22..(pos + 22 + comment_len).min(bytes.len())],
        )
        .into_owned();
        if comment_len > 0 {
            r.warnings
                .push(format!("archive has a {comment_len}-byte comment"));
        }
        let total = 22 + comment_len;
        let preview = if comment.is_empty() {
            None
        } else {
            Some(comment.chars().take(80).collect())
        };
        r.segments.push(seg(
            pos as u64,
            total as u64,
            "EOCD",
            format!("end of central directory ({expected_count} entries)"),
            true,
            preview,
        ));
        let end = pos + total;
        if end < bytes.len() {
            r.trailing_bytes = (bytes.len() - end) as u64;
            r.warnings.push(format!(
                "{} byte(s) after the end-of-central-directory record — invisible to normal readers",
                bytes.len() - end
            ));
        }
    }
}
