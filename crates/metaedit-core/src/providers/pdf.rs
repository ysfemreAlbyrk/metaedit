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
            if let Ok((_, obj)) = doc.dereference(meta_ref) {
                if let Object::Stream(stream) = obj {
                    let content = stream
                        .decompressed_content()
                        .unwrap_or_else(|_| stream.content.clone());
                    {
                        let xml = String::from_utf8_lossy(&content).to_string();
                        fields.push(MetaField {
                            key: "xmp.packet".into(),
                            namespace: "xmp".into(),
                            label: "XMP Packet".into(),
                            value: Some(xml.clone()),
                            raw: None,
                            writable: false,
                            value_kind: ValueKind::Raw,
                            description: Some(
                                "Raw XMP metadata stream (read-only for now).".into(),
                            ),
                            example: None,
                            exif_ifd: None,
                        });
                    }
                }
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
    fields.push(MetaField {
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
    });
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

    for edit in edits {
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
    Ok((out, outcomes))
}
