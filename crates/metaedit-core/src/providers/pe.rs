//! PE (exe/dll/sys) metadata: VERSIONINFO strings plus structural facts
//! from the COFF and optional headers. Read-only — rewriting VERSIONINFO
//! would invalidate signatures and require resource section relayout.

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

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    // PE VERSIONINFO lives inside a signed/relocated resource section —
    // this provider is strictly read-only.
    let outcomes = edits
        .iter()
        .map(|e| FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: None,
            new: e.value.clone(),
            message: Some("pe.* fields are read-only (VERSIONINFO rewriting is not supported)".into()),
        })
        .collect();
    Ok((bytes.to_vec(), outcomes))
}
