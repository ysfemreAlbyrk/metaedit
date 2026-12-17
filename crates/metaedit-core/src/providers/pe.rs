//! PE (exe/dll/sys) metadata: VERSIONINFO strings plus structural facts
//! from the COFF and optional headers. Writes are IN-PLACE patches —
//! machine/subsystem header fields are poked directly; VERSIONINFO
//! strings are rewritten inside their existing node capacity (the node
//! keeps its declared length, so nothing in the file shifts and no
//! .rsrc relayout is needed — the tradeoff: a new value can never be
//! longer than the old one). Any patch invalidates Authenticode.

use std::path::Path;

use pelite::resources::version_info::VersionInfo;

use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::schema;

/// VERSIONINFO StringFileInfo key → schema key.
fn version_string_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "FileDescription" => "pe.file_description",
        "ProductName" => "pe.product_name",
        "CompanyName" => "pe.company_name",
        "FileVersion" => "pe.file_version",
        "ProductVersion" => "pe.product_version",
        "OriginalFilename" => "pe.original_filename",
        "InternalName" => "pe.internal_name",
        "LegalCopyright" => "pe.legal_copyright",
        _ => return None,
    })
}

fn machine_name(machine: u16) -> String {
    match machine {
        0x014C => "x86".into(),
        0x0200 => "IA64".into(),
        0x01C0 | 0x01C2 | 0x01C4 => "ARM".into(),
        0x8664 => "x86_64".into(),
        0xAA64 => "ARM64".into(),
        0x0184 => "Alpha".into(),
        0x01F0 | 0x01F2 => "PowerPC".into(),
        0x01A2 | 0x01A6 => "SH".into(),
        0x0162 | 0x0166 | 0x0168 | 0x0169 => "MIPS".into(),
        0x5064 | 0x5128 => "RISC-V".into(),
        other => format!("0x{other:04X}"),
    }
}

fn subsystem_name(subsystem: u16) -> String {
    match subsystem {
        1 => "native".into(),
        2 => "Windows GUI".into(),
        3 => "console".into(),
        5 => "OS/2 console".into(),
        7 => "POSIX console".into(),
        8 => "native Windows".into(),
        9 => "Windows CE GUI".into(),
        10 => "EFI application".into(),
        11 => "EFI boot service driver".into(),
        12 => "EFI runtime driver".into(),
        13 => "EFI ROM".into(),
        14 => "Xbox".into(),
        16 => "Windows boot application".into(),
        other => format!("unknown ({other})"),
    }
}

fn push(fields: &mut Vec<MetaField>, key: &str, value: Option<String>) {
    if let Some(spec) = schema::field_spec(key) {
        let mut f = MetaField::absent(spec);
        f.value = value;
        fields.push(f);
    }
}

/// Copy the VERSIONINFO resource into a 4-byte-aligned buffer —
/// `VersionInfo::try_from` requires alignment that a raw resource slice
/// into an arbitrary file offset does not guarantee.
fn aligned_version_info<'a>(
    resources: &pelite::resources::Resources<'_>,
    buf: &'a mut Vec<u64>,
) -> Option<VersionInfo<'a>> {
    let raw = resources
        .find_resource(&[pelite::resources::Name::VERSION, pelite::resources::Name::Id(1)])
        .ok()?;
    if raw.is_empty() {
        return None;
    }
    buf.clear();
    buf.resize(raw.len() / 8 + 1, 0u64);
    let byte_buf =
        unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8) };
    byte_buf[..raw.len()].copy_from_slice(raw);
    VersionInfo::try_from(&byte_buf[..raw.len()]).ok()
}

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let file = pelite::PeFile::from_bytes(&bytes).map_err(|e| {
        MetaError::new(
            ErrorCode::CorruptFile,
            format!("cannot parse PE image: {}", e.to_str()),
        )
        .with_hint("the file may be corrupt, a 16-bit DOS binary, or not a PE at all")
    })?;

    let mut fields: Vec<MetaField> = Vec::new();

    // -- Structural facts from the headers ------------------------------------
    let fh = file.file_header();
    push(&mut fields, "pe.machine", Some(machine_name(fh.Machine)));

    let (magic, subsystem) = match file.optional_header() {
        pelite::Wrap::T32(oh) => (oh.Magic, oh.Subsystem),
        pelite::Wrap::T64(oh) => (oh.Magic, oh.Subsystem),
    };
    push(&mut fields, "pe.subsystem", Some(subsystem_name(subsystem)));

    let flavor = match magic {
        0x10B => "PE32",
        0x20B => "PE32+",
        0x107 => "ROM",
        _ => "unknown",
    };
    let role = if fh.Characteristics & pelite::image::IMAGE_FILE_DLL != 0 {
        "DLL"
    } else {
        "executable"
    };
    push(
        &mut fields,
        "pe.image_type",
        Some(format!("{flavor} {role}")),
    );

    // -- VERSIONINFO strings ----------------------------------------------------
    let mut values: std::collections::HashMap<&'static str, String> =
        std::collections::HashMap::new();
    if let Ok(resources) = file.resources() {
        let mut buf: Vec<u64> = Vec::new();
        if let Some(vi) = aligned_version_info(&resources, &mut buf) {
            let info = vi.file_info();
            // Prefer the declared translation languages in order, then any
            // remaining string table that happens to hold the key.
            let mut langs: Vec<pelite::resources::version_info::Language> =
                info.langs.to_vec();
            for lang in info.strings.keys() {
                if !langs.contains(lang) {
                    langs.push(*lang);
                }
            }
            for lang in langs {
                let Some(table) = info.strings.get(&lang) else { continue };
                for (name, value) in table {
                    if let Some(key) = version_string_key(name) {
                        values.entry(key).or_insert_with(|| value.clone());
                    }
                }
            }
        }
    }
    for (key, value) in values {
        push(&mut fields, key, Some(value));
    }

    // -- Absent-spec fill -------------------------------------------------------
    for spec in schema::fields_for_kind(crate::detect::FileKind::Exe) {
        if spec.key.starts_with("pe.") && !fields.iter().any(|f| f.key == spec.key) {
            fields.push(MetaField::absent(spec));
        }
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(fields)
}

fn le_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn wr_u16(b: &mut [u8], o: usize, v: u16) {
    b[o] = (v & 0xFF) as u8;
    b[o + 1] = (v >> 8) as u8;
}

fn machine_from_name(s: &str) -> Option<u16> {
    let l = s.trim().to_ascii_lowercase();
    Some(match l.as_str() {
        "x86" | "i386" | "386" => 0x014C,
        "x86_64" | "amd64" | "x64" => 0x8664,
        "arm64" | "aarch64" => 0xAA64,
        "arm" => 0x01C0,
        "ia64" | "itanium" => 0x0200,
        "alpha" => 0x0184,
        "powerpc" | "ppc" => 0x01F0,
        "mips" => 0x0166,
        "riscv" => 0x5064,
        _ => {
            if let Some(h) = l.strip_prefix("0x") {
                u16::from_str_radix(h, 16).ok()?
            } else {
                l.parse::<u16>().ok()?
            }
        }
    })
}

fn subsystem_from_name(s: &str) -> Option<u16> {
    let l = s.trim().to_ascii_lowercase();
    Some(match l.as_str() {
        "native" => 1,
        "windows gui" | "gui" | "windows_gui" => 2,
        "console" | "windows console" => 3,
        "os/2 console" => 5,
        "posix console" => 7,
        "native windows" => 8,
        "windows ce gui" | "ce gui" => 9,
        "efi application" | "efi" => 10,
        "efi boot service driver" | "efi boot" => 11,
        "efi runtime driver" | "efi runtime" => 12,
        "efi rom" => 13,
        "xbox" => 14,
        "windows boot application" | "boot" => 16,
        _ => {
            if let Some(h) = l.strip_prefix("0x") {
                u16::from_str_radix(h, 16).ok()?
            } else {
                l.parse::<u16>().ok()?
            }
        }
    })
}

/// File offset + length of the VERSIONINFO resource, via pelite's
/// resource tree (the slice's pointer arithmetic gives the offset).
fn version_resource_range(bytes: &[u8]) -> Option<(usize, usize)> {
    let file = pelite::PeFile::from_bytes(bytes).ok()?;
    let resources = file.resources().ok()?;
    let raw = resources
        .find_resource(&[pelite::resources::Name::VERSION, pelite::resources::Name::Id(1)])
        .ok()?;
    if raw.is_empty() {
        return None;
    }
    let off = raw.as_ptr() as usize - bytes.as_ptr() as usize;
    (off + raw.len() <= bytes.len()).then_some((off, raw.len()))
}

/// One String node's patch target inside VERSIONINFO.
struct VerString {
    value_off: usize,
    len_off: usize,
    cap_words: usize,
}

/// Child node offsets of a VERSIONINFO node. Layout: wLength/u16,
/// wValueLength/u16, wType/u16, szKey UTF-16Z, pad→4, Value, pad→4,
/// children — all 4-aligned relative to the resource base.
fn vni_children(b: &[u8], base: usize, node: usize, end: usize) -> Vec<usize> {
    let align = |x: usize| base + ((x - base + 3) & !3);
    // key: UTF-16 units until the null terminator
    let mut ku = 0usize;
    while node + 6 + (ku + 1) * 2 <= end && le_u16(b, node + 6 + ku * 2) != 0 {
        ku += 1;
    }
    ku += 1; // the null itself
    let wvl = le_u16(b, node + 2) as usize;
    let value_off = align(node + 6 + ku * 2);
    let node_end = node + le_u16(b, node) as usize;
    let valid_child = |cur: usize| -> bool {
        let clen = le_u16(b, cur) as usize;
        let ty = le_u16(b, cur + 4);
        clen >= 6
            && cur + clen <= node_end.min(end)
            && ty <= 1
            && !vni_key(b, cur, cur + clen.min(40)).is_empty()
            && vni_key(b, cur, cur + clen.min(40)).is_ascii()
    };
    // wValueLength is in WORDS by spec — but the root VS_VERSION_INFO node
    // commonly stores sizeof(VS_FIXEDFILEINFO) in *bytes* (0x34). Try the
    // spec interpretation first, fall back to bytes if it yields no children.
    for mult in [2, 1] {
        let mut cur = align(value_off + wvl * mult);
        let mut out = Vec::new();
        while cur + 6 <= node_end.min(end) && valid_child(cur) {
            out.push(cur);
            cur = align(cur + le_u16(b, cur) as usize);
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

fn vni_key(b: &[u8], node: usize, end: usize) -> String {
    let mut units = Vec::new();
    let mut o = node + 6;
    while o + 2 <= end && le_u16(b, o) != 0 {
        units.push(le_u16(b, o));
        o += 2;
    }
    String::from_utf16_lossy(&units)
}

/// Walk StringFileInfo → lang tables → String nodes; collect a patch
/// target for every occurrence of each name (multiple language tables
/// may carry the same key — all get patched).
fn vni_strings(b: &[u8], base: usize, end: usize) -> Vec<(String, VerString)> {
    let mut out = Vec::new();
    for sfi in vni_children(b, base, base, end) {
        if vni_key(b, sfi, end) != "StringFileInfo" {
            continue;
        }
        for table in vni_children(b, base, sfi, end) {
            for s in vni_children(b, base, table, end) {
                // skip non-text / zero-capacity nodes
                let wvl = le_u16(b, s + 2) as usize;
                let mut ku = 0usize;
                while s + 6 + (ku + 1) * 2 <= end && le_u16(b, s + 6 + ku * 2) != 0 {
                    ku += 1;
                }
                ku += 1;
                let value_off = base + ((s + 6 + ku * 2 - base + 3) & !3);
                if wvl == 0 || value_off + wvl * 2 > end {
                    continue;
                }
                out.push((
                    vni_key(b, s, end),
                    VerString {
                        value_off,
                        len_off: s + 2,
                        cap_words: wvl,
                    },
                ));
            }
        }
    }
    out
}

/// Rewrite a String node's value in place. The node keeps its declared
/// wLength; wValueLength shrinks/grows within the old capacity, the
/// leftover words are zeroed. Returns Err when the new value is longer
/// than the old capacity.
fn patch_vni_string(b: &mut [u8], v: &VerString, new: &str) -> std::result::Result<(), String> {
    let units: Vec<u16> = new.encode_utf16().collect();
    // Old convention: if wValueLength covered a trailing null, keep it.
    let cur_wvl = v.cap_words;
    let mut cur_len = 0usize;
    while cur_len < cur_wvl && le_u16(b, v.value_off + cur_len * 2) != 0 {
        cur_len += 1;
    }
    let need = units.len() + usize::from(cur_wvl > cur_len);
    if need > cur_wvl {
        return Err(format!(
            "value too long — {} UTF-16 units available, {need} needed (in-place patch can't grow the node)",
            cur_wvl
        ));
    }
    for (i, u) in units.iter().enumerate() {
        wr_u16(b, v.value_off + i * 2, *u);
    }
    for i in units.len()..cur_wvl {
        wr_u16(b, v.value_off + i * 2, 0);
    }
    wr_u16(b, v.len_off, need as u16);
    Ok(())
}

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut out = bytes.to_vec();
    let is_pe = bytes.len() > 0x40 && &bytes[..2] == b"MZ";
    let pe_off = if is_pe { le_u32(bytes, 0x3C) as usize } else { 0 };
    let coff = pe_off + 4;
    let opt = coff + 20;
    let opt_size = if coff + 20 <= bytes.len() {
        le_u16(bytes, coff + 16) as usize
    } else {
        0
    };
    let ver_range = version_resource_range(bytes);
    let strings: Vec<(String, VerString)> = ver_range
        .map(|(base, len)| vni_strings(&out, base, base + len))
        .unwrap_or_default();

    let mut outcomes = Vec::with_capacity(edits.len());
    for e in edits {
        let Some(new) = e.value.clone() else {
            outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: None,
                message: Some("pe.* fields can't be removed".into()),
            });
            continue;
        };
        let res: std::result::Result<Option<String>, String> = match e.key.as_str() {
            "pe.machine" => (|| {
                let v = machine_from_name(&new)
                    .ok_or_else(|| format!("unknown machine {new:?}"))?;
                if coff + 2 > out.len() {
                    return Err("file too small for COFF header".into());
                }
                let old = le_u16(&out, coff);
                wr_u16(&mut out, coff, v);
                Ok(Some(machine_name(old)))
            })(),
            "pe.subsystem" => (|| {
                let v = subsystem_from_name(&new)
                    .ok_or_else(|| format!("unknown subsystem {new:?}"))?;
                if opt_size < 70 || opt + 70 > out.len() {
                    return Err("no optional header subsystem field".into());
                }
                let old = le_u16(&out, opt + 68);
                wr_u16(&mut out, opt + 68, v);
                Ok(Some(subsystem_name(old)))
            })(),
            k if version_string_key_for_write(k).is_some() => (|| {
                let name = version_string_key_for_write(k).unwrap();
                if ver_range.is_none() {
                    return Err("no VERSIONINFO resource".into());
                }
                let mut patched = 0usize;
                let mut last_err = String::new();
                for (key, v) in &strings {
                    if key == name {
                        match patch_vni_string(&mut out, v, &new) {
                            Ok(()) => patched += 1,
                            Err(m) => last_err = m,
                        }
                    }
                }
                if patched == 0 {
                    Err(if last_err.is_empty() {
                        format!("{name} not found in VERSIONINFO strings")
                    } else {
                        last_err
                    })
                } else {
                    Ok(None) // old value already reported by inspection
                }
            })(),
            _ => Err(format!("{} is not a writable pe field", e.key)),
        };
        match res {
            Ok(old) => outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Applied,
                old,
                new: Some(new),
                message: Some("in-place patch (invalidates Authenticode signature)".into()),
            }),
            Err(m) => outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: Some(new),
                message: Some(m),
            }),
        }
    }
    Ok((out, outcomes))
}

/// Schema key → VERSIONINFO string name (write side).
fn version_string_key_for_write(key: &str) -> Option<&'static str> {
    Some(match key {
        "pe.file_description" => "FileDescription",
        "pe.product_name" => "ProductName",
        "pe.company_name" => "CompanyName",
        "pe.file_version" => "FileVersion",
        "pe.product_version" => "ProductVersion",
        "pe.original_filename" => "OriginalFilename",
        "pe.internal_name" => "InternalName",
        "pe.legal_copyright" => "LegalCopyright",
        _ => return None,
    })
}
