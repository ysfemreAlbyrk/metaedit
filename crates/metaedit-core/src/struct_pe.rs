//! PE/COFF container structure walk: DOS stub, PE signature, COFF header,
//! optional header, section table and overlay data.

use crate::structure::{Segment, StructureReport};

fn machine_name(machine: u16) -> &'static str {
    match machine {
        0x014C => "x86",
        0x0200 => "IA64",
        0x01C0 | 0x01C2 | 0x01C4 => "ARM",
        0x8664 => "x86_64",
        0xAA64 => "ARM64",
        _ => "unknown",
    }
}

fn subsystem_name(subsystem: u16) -> &'static str {
    match subsystem {
        1 => "native",
        2 => "Windows GUI",
        3 => "console",
        7 => "POSIX console",
        9 => "Windows CE GUI",
        10 => "EFI application",
        11 => "EFI boot service driver",
        12 => "EFI runtime driver",
        13 => "EFI ROM",
        14 => "Xbox",
        16 => "Windows boot application",
        _ => "unknown",
    }
}

fn le_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn seg(offset: u64, length: u64, kind: &str, description: String, critical: bool) -> Segment {
    Segment {
        offset,
        length,
        kind: kind.into(),
        description,
        critical,
        crc_ok: None,
        preview: None,
    }
}

const IMAGE_FILE_DLL: u16 = 0x2000;
const SCN_MEM_EXECUTE: u32 = 0x2000_0000;
const SCN_MEM_READ: u32 = 0x4000_0000;
const SCN_MEM_WRITE: u32 = 0x8000_0000;

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    if bytes.len() < 2 || &bytes[..2] != b"MZ" {
        r.warnings.push("no MZ signature — not a DOS/PE executable".into());
        return;
    }
    // e_lfanew: file offset of the PE signature, at 0x3C in the DOS header.
    if bytes.len() < 0x40 {
        r.segments.push(seg(
            0,
            bytes.len() as u64,
            "DOS_STUB",
            "DOS header (truncated — no room for e_lfanew)".into(),
            true,
        ));
        r.warnings.push("file ends inside the DOS header".into());
        return;
    }
    let pe_off = le_u32(bytes, 0x3C) as usize;
    let stub_len = if pe_off < bytes.len() { pe_off } else { bytes.len() };
    r.segments.push(seg(
        0,
        stub_len as u64,
        "DOS_STUB",
        format!("DOS header + stub program (e_lfanew = 0x{pe_off:X})"),
        true,
    ));
    if pe_off == 0 || pe_off + 4 > bytes.len() {
        r.warnings.push(format!(
            "bad e_lfanew 0x{pe_off:X} — PE signature not reachable"
        ));
        return;
    }
    if pe_off < 0x40 {
        r.warnings.push(format!(
            "e_lfanew 0x{pe_off:X} overlaps the DOS header"
        ));
    }

    // PE signature -----------------------------------------------------------
    if &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        r.segments.push(seg(
            pe_off as u64,
            4,
            "PE_SIG",
            "PE signature (INVALID — expected \"PE\\0\\0\")".into(),
            true,
        ));
        r.warnings.push("invalid PE signature".into());
        return;
    }
    r.segments.push(seg(
        pe_off as u64,
        4,
        "PE_SIG",
        "PE signature".into(),
        true,
    ));

    // COFF header -------------------------------------------------------------
    let coff = pe_off + 4;
    if coff + 20 > bytes.len() {
        r.warnings.push("file ends inside the COFF header".into());
        return;
    }
    let machine = le_u16(bytes, coff);
    let num_sections = le_u16(bytes, coff + 2) as usize;
    let timestamp = le_u32(bytes, coff + 4);
    let opt_size = le_u16(bytes, coff + 16) as usize;
    let characteristics = le_u16(bytes, coff + 18);
    let kind_str = if characteristics & IMAGE_FILE_DLL != 0 {
        "DLL"
    } else {
        "executable"
    };
    r.segments.push(seg(
        coff as u64,
        20,
        "COFF",
        format!(
            "COFF header: {}, {num_sections} section(s), {kind_str}, timestamp 0x{timestamp:08X}",
            machine_name(machine)
        ),
        true,
    ));
    if num_sections == 0 {
        r.warnings.push("COFF header declares zero sections".into());
    }
    if num_sections > 96 {
        r.warnings.push(format!(
            "COFF header declares {num_sections} sections (suspiciously high)"
        ));
    }

    // Optional header -----------------------------------------------------------
    let opt = coff + 20;
    let opt_end = opt + opt_size;
    let mut cert_file_range: Option<(u64, u64)> = None;
    if opt_size == 0 {
        r.warnings.push("no optional header (object file or ROM image?)".into());
    } else if opt_end > bytes.len() {
        r.warnings.push("optional header runs past EOF".into());
    } else {
        let magic = if opt_size >= 2 { le_u16(bytes, opt) } else { 0 };
        let flavor = match magic {
            0x10B => "PE32",
            0x20B => "PE32+",
            0x107 => "ROM",
            _ => "unknown magic",
        };
        // AddressOfEntryPoint @+16, Subsystem @+68 in BOTH PE32 and PE32+
        // (all width changes happen after that field).
        let entry = if opt_size >= 20 { le_u32(bytes, opt + 16) } else { 0 };
        let subsystem = if opt_size >= 70 { le_u16(bytes, opt + 68) } else { 0 };
        // NumberOfRvaAndSizes @+92 (PE32) / @+108 (PE32+); used to spot the
        // security (certificate) directory in the overlay below.
        let dd_count_rel = if magic == 0x20B { 108 } else { 92 };
        if opt_size >= dd_count_rel + 4 {
            let num_dirs = le_u32(bytes, opt + dd_count_rel);
            let cert_rel = dd_count_rel + 4 + 4 * 8; // dir[4] = security
            if num_dirs > 4 && opt_size >= cert_rel + 8 {
                let va = le_u32(bytes, opt + cert_rel);
                let sz = le_u32(bytes, opt + cert_rel + 4);
                if va != 0 && sz != 0 {
                    cert_file_range = Some((va as u64, sz as u64));
                }
            }
        }
        r.segments.push(seg(
            opt as u64,
            opt_size as u64,
            "OPT_HDR",
            format!(
                "optional header: {flavor}, {} subsystem, entry point 0x{entry:X}",
                subsystem_name(subsystem)
            ),
            true,
        ));
        if magic != 0x10B && magic != 0x20B && magic != 0x107 {
            r.warnings.push(format!("optional header magic 0x{magic:04X} is not PE32/PE32+"));
        }
    }

    // Section table -------------------------------------------------------------
    let table = opt + opt_size;
    let mut max_end = table.max(pe_off + 24);
    // (raw_start, raw_end, name, executable) — also emitted as body segments
    let mut raw_ranges: Vec<(usize, usize, String, bool)> = Vec::new();
    for i in 0..num_sections {
        let off = table + i * 40;
        if off + 40 > bytes.len() {
            r.warnings.push(format!(
                "section table truncated — {i} of {num_sections} headers fit"
            ));
            break;
        }
        let name_raw = &bytes[off..off + 8];
        let end = name_raw.iter().position(|&b| b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&name_raw[..end]).to_string();
        let name = if name.is_empty() {
            format!("section{i}")
        } else {
            name
        };
        let vsize = le_u32(bytes, off + 8);
        let vaddr = le_u32(bytes, off + 12);
        let raw_size = le_u32(bytes, off + 16) as usize;
        let raw_ptr = le_u32(bytes, off + 20) as usize;
        let chars = le_u32(bytes, off + 36);

        let mut perms = String::new();
        if chars & SCN_MEM_READ != 0 {
            perms.push('R');
        }
        if chars & SCN_MEM_WRITE != 0 {
            perms.push('W');
        }
        if chars & SCN_MEM_EXECUTE != 0 {
            perms.push('X');
        }
        if chars & SCN_MEM_WRITE != 0 && chars & SCN_MEM_EXECUTE != 0 {
            r.warnings.push(format!("{name}: section is writable AND executable (RWX)"));
        }

        if raw_size > 0 && raw_ptr > 0 {
            if raw_ptr + raw_size > bytes.len() {
                r.warnings.push(format!(
                    "{name}: raw data ({} bytes at 0x{raw_ptr:X}) runs past EOF",
                    raw_size
                ));
                max_end = max_end.max(bytes.len());
            } else {
                raw_ranges.push((
                    raw_ptr,
                    raw_ptr + raw_size,
                    name.clone(),
                    chars & SCN_MEM_EXECUTE != 0,
                ));
                max_end = max_end.max(raw_ptr + raw_size);
            }
        }
        r.segments.push(Segment {
            offset: off as u64,
            length: 40,
            kind: "SECTION".into(),
            description: format!(
                "{name}: vaddr 0x{vaddr:X}, vsize {vsize} B, raw {raw_size} B @ 0x{raw_ptr:X} [{perms}]"
            ),
            critical: true,
            crc_ok: None,
            preview: None,
        });
    }
    // Section bodies — one segment per raw data range, so the byte map
    // reflects real coverage instead of only the header table.
    let mut bodies = raw_ranges.clone();
    bodies.sort_by_key(|(start, _, _, _)| *start);
    for (start, end, name, exec) in &bodies {
        r.segments.push(seg(
            *start as u64,
            (end - start) as u64,
            name,
            format!("{name} section body: {} B raw{}", end - start, if *exec { " [X]" } else { "" }),
            *exec,
        ));
    }

    // Overlapping raw ranges — a classic sign of a hand-crafted/packed file.
    for w in bodies.windows(2) {
        if w[0].1 > w[1].0 {
            r.warnings.push(format!(
                "sections {} and {} have overlapping raw data",
                w[0].2, w[1].2
            ));
        }
    }

    // A security directory pointing outside the overlay is odd — surface it.
    let cert_is_overlay = matches!(cert_file_range, Some((va, _)) if va as usize >= max_end);
    if let Some((va, sz)) = cert_file_range {
        if !cert_is_overlay && va + sz <= bytes.len() as u64 {
            r.segments.push(seg(
                va,
                sz,
                "CERT",
                "attribute certificate table (Authenticode signature)".into(),
                false,
            ));
        }
    }

    // Overlay — anything after the last section's raw data.
    if max_end < bytes.len() {
        let trailing = bytes.len() - max_end;
        r.trailing_bytes = trailing as u64;
        // IMAGE_DIRECTORY_ENTRY_SECURITY is a file offset, not an RVA — the
        // certificate table is a legitimate overlay, not smuggled data.
        let (kind, desc) = if cert_is_overlay {
            (
                "CERT",
                "attribute certificate table (Authenticode signature) + any data after it".to_string(),
            )
        } else {
            (
                "OVERLAY",
                "overlay data after the last section (self-extractors, signatures, hidden data)"
                    .to_string(),
            )
        };
        r.segments.push(seg(max_end as u64, trailing as u64, kind, desc, false));
        if !cert_is_overlay {
            r.warnings.push(format!(
                "{trailing} byte(s) of overlay data after the last section — invisible to the loader"
            ));
        }
    }
}
