//! PDF metadata: Info dictionary read/write, XMP stream read-only.

use lopdf::{Document, Object, StringFormat};
use std::path::Path;

use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField, ValueKind};
use crate::schema::{self, format_pdf_datetime, parse_datetime};

fn info_key_for_field(key: &str) -> Option<&'static str> {
    Some(match key {
        "pdf.title" => "Title",
        "pdf.author" => "Author",
        "pdf.subject" => "Subject",
        "pdf.keywords" => "Keywords",
        "pdf.creator" => "Creator",
        "pdf.producer" => "Producer",
        "pdf.creation_date" => "CreationDate",
        "pdf.mod_date" => "ModDate",
        "pdf.trapped" => "Trapped",
        _ => return None,
    })
}

fn field_key_for_info(name: &str) -> String {
    schema::all_fields()
        .iter()
        .find(|s| s.key.starts_with("pdf.") && info_key_for_field(s.key) == Some(name))
        .map(|s| s.key.to_string())
        .unwrap_or_else(|| format!("pdf.{}", name.to_ascii_lowercase()))
}

/// PDFDocEncoding-ish decode: UTF-16BE when a BOM is present, else
/// byte-wise latin-1 (close enough for the ASCII-dominated corpus).
fn decode_pdf_string(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        bytes.iter().map(|&b| b as char).collect()
    }
}

fn encode_pdf_string(s: &str) -> Object {
    if s.is_ascii() {
        Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(bytes, StringFormat::Hexadecimal)
    }
}

fn normalize_pdf_date(raw: &str) -> Option<String> {
    parse_datetime(raw)
        .ok()
        .map(|dt| schema::format_display_datetime(&dt))
}

fn load(bytes: &[u8]) -> Result<Document> {
    Document::load_mem(bytes).map_err(|e| {
        MetaError::new(ErrorCode::CorruptFile, format!("cannot parse PDF: {e}"))
            .with_hint("the file may be corrupt, or password-protected PDFs are not supported yet")
    })
}

fn info_object_id(doc: &Document) -> Option<lopdf::ObjectId> {
    match doc.trailer.get(b"Info").ok()? {
        Object::Reference(id) => Some(*id),
        _ => None,
    }
}

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let doc = load(&bytes)?;
    let mut fields = Vec::new();

    // -- Info dictionary -----------------------------------------------------
    if let Some(id) = info_object_id(&doc) {
        if let Ok(Object::Dictionary(dict)) = doc.get_object(id) {
            for (name, obj) in dict.iter() {
                let name_str = String::from_utf8_lossy(name).to_string();
                let key = field_key_for_info(&name_str);
                let spec = schema::field_spec(&key);
                let value = match obj {
                    Object::String(b, _) => Some(decode_pdf_string(b)),
                    Object::Name(n) => Some(String::from_utf8_lossy(n).to_string()),
                    other => Some(format!("{other:?}")),
                };
                let value = value.map(|v| {
                    if matches!(name_str.as_str(), "CreationDate" | "ModDate") {
                        normalize_pdf_date(&v).unwrap_or(v)
                    } else {
                        v
                    }
                });
                fields.push(MetaField {
                    key: key.clone(),
                    namespace: "pdf".into(),
                    label: spec.map(|s| s.label.to_string()).unwrap_or(name_str),
                    value,
                    raw: None,
                    writable: spec.map(|s| s.writable).unwrap_or(false),
                    value_kind: spec.map(|s| s.value_kind).unwrap_or(ValueKind::Raw),
                    description: spec.map(|s| s.description.to_string()),
                    example: spec.and_then(|s| s.example.map(|e| e.to_string())),
                    exif_ifd: None,
                });
            }
        }
    }

    // -- XMP packet (read-only) ----------------------------------------------
    if let Ok(catalog) = doc.catalog() {
        if let Ok(meta_ref) = catalog.get(b"Metadata") {
            if let Ok((_, Object::Stream(stream))) = doc.dereference(meta_ref) {
                let content = stream
                    .decompressed_content()
                    .unwrap_or_else(|_| stream.content.clone());
                let xml = String::from_utf8_lossy(&content).to_string();
                let spec = schema::field_spec("xmp.packet");
                fields.push(MetaField {
                    key: "xmp.packet".into(),
                    namespace: "xmp".into(),
                    label: "XMP Packet".into(),
                    value: Some(xml.clone()),
                    raw: None,
                    writable: spec.map(|s| s.writable).unwrap_or(false),
                    value_kind: ValueKind::Raw,
                    description: spec.map(|s| s.description.to_string()),
                    example: spec.and_then(|s| s.example.map(|e| e.to_string())),
                    exif_ifd: None,
                });
            }
        }
    }

    // -- Structural facts -----------------------------------------------------
    fields.push(MetaField {
        key: "pdf.page_count".into(),
        namespace: "pdf".into(),
        label: "Page Count".into(),
        value: Some(doc.get_pages().len().to_string()),
        raw: None,
        writable: false,
        value_kind: ValueKind::Integer,
        description: Some("Number of pages.".into()),
        example: None,
        exif_ifd: None,
    });
    let mut version_field = MetaField {
        key: "pdf.version".into(),
        namespace: "pdf".into(),
        label: "PDF Version".into(),
        value: Some(doc.version.clone()),
        raw: None,
        writable: false,
        value_kind: ValueKind::Text,
        description: Some("PDF specification version.".into()),
        example: None,
        exif_ifd: None,
    };
    if let Some(spec) = schema::field_spec("pdf.version") {
        version_field.writable = spec.writable;
        version_field.description = Some(spec.description.into());
    }
    fields.push(version_field);
    fields.push(MetaField {
        key: "pdf.encrypted".into(),
        namespace: "pdf".into(),
        label: "Encrypted".into(),
        value: Some(doc.encryption_state.is_some().to_string()),
        raw: None,
        writable: false,
        value_kind: ValueKind::Boolean,
        description: Some("Whether the document is encrypted.".into()),
        example: None,
        exif_ifd: None,
    });

    for spec in schema::fields_for_kind(crate::detect::FileKind::Pdf) {
        if spec.key.starts_with("pdf.")
            && !fields.iter().any(|f| f.key == spec.key)
        {
            fields.push(MetaField::absent(spec));
        }
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(fields)
}

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut doc = load(bytes)?;
    let mut outcomes = Vec::new();

    // Snapshot old values.
    let old_info = info_object_id(&doc)
        .and_then(|id| doc.get_object(id).ok().cloned());

    let old_value = |key: &str| -> Option<String> {
        let name = info_key_for_field(key)?;
        if let Some(Object::Dictionary(dict)) = &old_info {
            let obj = dict.get(name.as_bytes()).ok()?;
            return match obj {
                Object::String(b, _) => {
                    let s = decode_pdf_string(b);
                    if matches!(name, "CreationDate" | "ModDate") {
                        normalize_pdf_date(&s).or(Some(s))
                    } else {
                        Some(s)
                    }
                }
                Object::Name(n) => Some(String::from_utf8_lossy(n).to_string()),
                other => Some(format!("{other:?}")),
            };
        }
        None
    };

    // Ensure an Info dictionary exists before mutation.
    let info_id = match info_object_id(&doc) {
        Some(id) => Some(id),
        None => {
            let id = doc.new_object_id();
            doc.objects.insert(id, Object::Dictionary(lopdf::Dictionary::new()));
            doc.trailer.set("Info", Object::Reference(id));
            Some(id)
        }
    };

    let mut patched_version: Option<String> = None;
    for edit in edits {
        // The XMP packet lives in the catalog's Metadata stream, not in
        // the Info dictionary — handle it separately.
        if edit.key == "xmp.packet" {
            outcomes.push(apply_xmp(&mut doc, edit));
            continue;
        }
        // The declared PDF version lives in the %PDF-x.y header, not in
        // Info. Collected here; patched into the bytes after save.
        if edit.key == "pdf.version" {
            let (o, v) = apply_version(&doc, edit);
            if matches!(o.status, FieldStatus::Applied) {
                patched_version = v;
            }
            outcomes.push(o);
            continue;
        }
        let Some(name) = info_key_for_field(&edit.key) else {
            outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: edit.value.clone(),
                message: Some("not a writable PDF info field".into()),
            });
            continue;
        };
        let old = old_value(&edit.key);

        let new_obj: Option<Object> = match edit.value.as_deref() {
            None => None,
            Some(raw) => {
                if matches!(name, "CreationDate" | "ModDate") {
                    match parse_datetime(raw).map(|dt| format_pdf_datetime(&dt)) {
                        Ok(s) => Some(Object::String(
                            s.into_bytes(),
                            StringFormat::Literal,
                        )),
                        Err(e) => {
                            outcomes.push(FieldOutcome {
                                key: edit.key.clone(),
                                status: FieldStatus::Failed,
                                old,
                                new: edit.value.clone(),
                                message: Some(e.message),
                            });
                            continue;
                        }
                    }
                } else if name == "Trapped" {
                    let v = raw.trim();
                    if !matches!(v, "True" | "False" | "Unknown") {
                        outcomes.push(FieldOutcome {
                            key: edit.key.clone(),
                            status: FieldStatus::Failed,
                            old,
                            new: edit.value.clone(),
                            message: Some(
                                "Trapped must be one of: True, False, Unknown".into(),
                            ),
                        });
                        continue;
                    }
                    Some(Object::Name(v.as_bytes().to_vec()))
                } else {
                    Some(encode_pdf_string(raw))
                }
            }
        };

        if let Some(id) = info_id {
            if let Ok(Object::Dictionary(dict)) = doc.get_object_mut(id) {
                if let Some(o) = &new_obj {
                    dict.set(name, o.clone());
                } else {
                    dict.remove(name.as_bytes());
                }
            }
        }

        outcomes.push(FieldOutcome {
            key: edit.key.clone(),
            status: if edit.value.is_none() {
                FieldStatus::Removed
            } else if old == edit.value {
                FieldStatus::Unchanged
            } else {
                FieldStatus::Applied
            },
            old,
            new: edit.value.clone(),
            message: None,
        });
    }

    let mut out = Vec::new();
    doc.save_modern(&mut out).map_err(|e| {
        MetaError::new(ErrorCode::WriteFailed, format!("cannot serialize PDF: {e}"))
    })?;
    if let Some(v) = patched_version {
        patch_header_version(&mut out, &v);
    }
    Ok((out, outcomes))
}

/// `pdf.version` → the `%PDF-x.y` header. Returns the outcome plus the
/// validated version string to byte-patch into the output (lopdf's
/// `save_modern` force-bumps the declared version to ≥1.5 because it emits
/// object streams, so we patch the header after serialization instead).
fn apply_version(doc: &lopdf::Document, edit: &FieldEdit) -> (FieldOutcome, Option<String>) {
    let old = Some(doc.version.clone());
    let fail = |msg: &str, new: Option<String>| {
        (
            FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old: old.clone(),
                new,
                message: Some(msg.to_string()),
            },
            None,
        )
    };
    let Some(v) = edit.value.as_deref() else {
        return fail("pdf.version cannot be removed", None);
    };
    let v = v.trim().strip_prefix("%PDF-").unwrap_or(v.trim());
    if !matches!(v, "1.0" | "1.1" | "1.2" | "1.3" | "1.4" | "1.5" | "1.6" | "1.7" | "2.0") {
        return fail("version must be one of 1.0–1.7 or 2.0", edit.value.clone());
    }
    let status = if v == doc.version {
        FieldStatus::Unchanged
    } else {
        FieldStatus::Applied
    };
    (
        FieldOutcome {
            key: edit.key.clone(),
            status,
            old,
            new: Some(v.to_string()),
            message: None,
        },
        Some(v.to_string()),
    )
}

/// Rewrite the `%PDF-x.y` header line in-place (the version is always
/// `digit.digit`, fixed-width).
fn patch_header_version(out: &mut [u8], version: &str) {
    if !out.starts_with(b"%PDF-") {
        return;
    }
    let mut i = 5;
    while i < out.len() && !matches!(out[i], b'\r' | b'\n' | b' ') {
        i += 1;
    }
    // Header version is 3 bytes ("1.7", "2.0"); only patch same-width.
    if i - 5 == version.len() {
        out[5..i].copy_from_slice(version.as_bytes());
    }
}

/// Replace, create or remove the catalog's XMP `/Metadata` stream.
fn apply_xmp(doc: &mut lopdf::Document, edit: &FieldEdit) -> FieldOutcome {
    // Locate the existing Metadata stream object.
    let existing = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Metadata").ok())
        .and_then(|o| match o {
            Object::Reference(id) => Some(*id),
            Object::Stream(_) => None, // inline stream — replaced below via dictionary path
            _ => None,
        });

    let old = existing
        .and_then(|id| doc.get_object(id).ok())
        .and_then(|o| match o {
            Object::Stream(s) => Some(
                String::from_utf8_lossy(
                    &s.decompressed_content().unwrap_or_else(|_| s.content.clone()),
                )
                .to_string(),
            ),
            _ => None,
        });

    match &edit.value {
        Some(xml) => {
            let mut dict = lopdf::Dictionary::new();
            dict.set("Type", Object::Name(b"Metadata".to_vec()));
            dict.set("Subtype", Object::Name(b"XML".to_vec()));
            let stream = lopdf::Stream::new(dict, xml.clone().into_bytes());
            let id = match existing {
                Some(id) => {
                    doc.objects.insert(id, Object::Stream(stream));
                    id
                }
                None => {
                    let id = doc.new_object_id();
                    doc.objects.insert(id, Object::Stream(stream));
                    if let Ok(catalog) = doc.catalog_mut() {
                        catalog.set("Metadata", Object::Reference(id));
                    }
                    id
                }
            };
            let _ = id;
            FieldOutcome {
                key: edit.key.clone(),
                status: if old.as_deref() == Some(xml.as_str()) {
                    FieldStatus::Unchanged
                } else {
                    FieldStatus::Applied
                },
                old,
                new: edit.value.clone(),
                message: None,
            }
        }
        None => {
            if let Ok(catalog) = doc.catalog_mut() {
                catalog.remove(b"Metadata");
            }
            FieldOutcome {
                key: edit.key.clone(),
                status: if old.is_some() {
                    FieldStatus::Removed
                } else {
                    FieldStatus::Unchanged
                },
                old,
                new: None,
                message: None,
            }
        }
    }
}
