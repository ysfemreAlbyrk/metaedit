//! EXIF metadata for JPEG / PNG / WebP / TIFF via kamadak-exif + img-parts.

use std::path::Path;

use exif::experimental::Writer;
use exif::{Exif, Field, In, Reader, Tag, Value};
use img_parts::jpeg::Jpeg;
use img_parts::png::Png;
use img_parts::webp::WebP;
use img_parts::{Bytes, ImageEXIF};

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField, ValueKind};
use crate::schema::{self, FieldSpec};
use crate::providers::png as png_text;

pub struct ImageRead {
    pub fields: Vec<MetaField>,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------
// key <-> tag mapping
// ---------------------------------------------------------------------------

fn tag_for_key(key: &str) -> Option<Tag> {
    Some(match key {
        "exif.image_description" => Tag::ImageDescription,
        "exif.make" => Tag::Make,
        "exif.model" => Tag::Model,
        "exif.software" => Tag::Software,
        "exif.artist" => Tag::Artist,
        "exif.copyright" => Tag::Copyright,
        "exif.user_comment" => Tag::UserComment,
        "exif.datetime" => Tag::DateTime,
        "exif.datetime_original" => Tag::DateTimeOriginal,
        "exif.datetime_digitized" => Tag::DateTimeDigitized,
        "exif.orientation" => Tag::Orientation,
        "exif.x_resolution" => Tag::XResolution,
        "exif.y_resolution" => Tag::YResolution,
        "exif.resolution_unit" => Tag::ResolutionUnit,
        "exif.exposure_time" => Tag::ExposureTime,
        "exif.f_number" => Tag::FNumber,
        "exif.iso" => Tag::PhotographicSensitivity,
        "exif.focal_length" => Tag::FocalLength,
        "exif.lens_model" => Tag::LensModel,
        _ => return None,
    })
}

fn key_for_tag(tag: Tag) -> Option<&'static str> {
    match tag {
        Tag::GPSLatitude => Some("exif.gps_latitude"),
        Tag::GPSLongitude => Some("exif.gps_longitude"),
        Tag::GPSAltitude => Some("exif.gps_altitude"),
        t => schema::all_fields()
            .iter()
            .find(|s| s.key.starts_with("exif.") && tag_for_key(s.key) == Some(t))
            .map(|s| s.key),
    }
}

/// Tags that must be dropped when a composite key is replaced/removed.
fn drop_tags_for_key(key: &str) -> Vec<Tag> {
    match key {
        "exif.gps_latitude" => vec![Tag::GPSLatitude, Tag::GPSLatitudeRef],
        "exif.gps_longitude" => vec![Tag::GPSLongitude, Tag::GPSLongitudeRef],
        "exif.gps_altitude" => vec![Tag::GPSAltitude, Tag::GPSAltitudeRef],
        k => tag_for_key(k).into_iter().collect(),
    }
}

fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::with_capacity(name.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).map(|n| n.is_ascii_lowercase()).unwrap_or(false);
            if prev.is_ascii_lowercase() || prev.is_ascii_digit() || (prev.is_ascii_uppercase() && next_lower) {
                out.push('_');
            }
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn ifd_label(ifd: In) -> &'static str {
    if ifd == In::PRIMARY {
        "primary"
    } else if ifd == In::THUMBNAIL {
        "thumbnail"
    } else {
        "other"
    }
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

fn exif_bytes(kind: FileKind, bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    let b = Bytes::from(bytes.to_vec());
    let exif = match kind {
        FileKind::Jpeg => Jpeg::from_bytes(b).map_err(corrupt)?.exif(),
        FileKind::Png => Png::from_bytes(b).map_err(corrupt)?.exif(),
        FileKind::WebP => WebP::from_bytes(b).map_err(corrupt)?.exif(),
        FileKind::Tiff => Some(b),
        _ => None,
    };
    Ok(exif.map(|b| b.to_vec()))
}

fn corrupt(e: img_parts::Error) -> MetaError {
    MetaError::new(
        ErrorCode::CorruptFile,
        format!("image container is corrupt or truncated: {e}"),
    )
    .with_hint("the file signature matched but its structure is invalid")
}

fn parse_exif(raw: Vec<u8>) -> (Option<Exif>, Vec<String>) {
    let mut warnings: Vec<String> = Vec::new();
    let exif = match Reader::new().continue_on_error(true).read_raw(raw) {
        Ok(e) => Some(e),
        Err(e) => e
            .distill_partial_result(|errs| {
                warnings = errs.iter().map(|w| format!("{w}")).collect();
            })
            .ok(),
    };
    (exif, warnings)
}

/// Normalize the value shown to users.
fn field_value(f: &Field, exif: &Exif, spec: Option<&FieldSpec>) -> Option<String> {
    match f.tag {
        Tag::GPSLatitude => return gps_composite(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef),
        Tag::GPSLongitude => return gps_composite(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef),
        Tag::GPSAltitude => return gps_altitude(exif),
        Tag::UserComment => return user_comment(f),
        _ => {}
    }
    if let Some(spec) = spec {
        match spec.value_kind {
            ValueKind::Integer | ValueKind::Boolean => {
                return f.value.get_uint(0).map(|v| v.to_string());
            }
            ValueKind::Rational | ValueKind::Decimal => {
                if let Value::Rational(rs) = &f.value {
                    if let Some(r) = rs.first() {
                        let v = r.to_f64();
                        return Some(if r.denom == 1 || r.denom % 10 == 0 {
                            let s = format!("{v:.6}");
                            s.trim_end_matches('0').trim_end_matches('.').to_string()
                        } else {
                            format!("{}/{}", r.num, r.denom)
                        });
                    }
                }
            }
            _ => {}
        }
    }
    match f.tag {
        Tag::DateTime | Tag::DateTimeOriginal | Tag::DateTimeDigitized => {
            ascii_value(f).map(|s| {
                // "2026:03:15 10:30:00" -> "2026-03-15 10:30:00"
                let mut c: Vec<char> = s.chars().collect();
                if c.len() >= 10 && c[4] == ':' && c[7] == ':' {
                    c[4] = '-';
                    c[7] = '-';
                }
                c.into_iter().collect()
            })
        }
        _ => match &f.value {
            Value::Ascii(_) => ascii_value(f).or_else(|| Some(format!("{}", f.display_value()))),
            _ => Some(format!("{}", f.display_value())),
        },
    }
}

fn ascii_value(f: &Field) -> Option<String> {
    match &f.value {
        Value::Ascii(vv) => vv.first().map(|s| {
            let trimmed: Vec<u8> = s
                .iter()
                .cloned()
                .take_while(|&b| b != 0)
                .collect();
            String::from_utf8_lossy(&trimmed).to_string()
        }),
        _ => None,
    }
}

fn user_comment(f: &Field) -> Option<String> {
    match &f.value {
        Value::Undefined(data, _) => {
            // Skip the 8-byte character-code prefix ("ASCII\0\0\0" etc.)
            let body = if data.len() >= 8 { &data[8..] } else { &data[..] };
            Some(String::from_utf8_lossy(body).trim_end_matches('\0').to_string())
        }
        Value::Ascii(_) => ascii_value(f),
        _ => Some(format!("{}", f.display_value())),
    }
}

fn gps_composite(exif: &Exif, coord: Tag, reff: Tag) -> Option<String> {
    let f = exif.get_field(coord, In::PRIMARY)?;
    let rationals = match &f.value {
        Value::Rational(rs) if rs.len() >= 3 => rs,
        _ => return Some(format!("{}", f.display_value())),
    };
    let ref_str = exif
        .get_field(reff, In::PRIMARY)
        .and_then(ascii_value)
        .unwrap_or_default();
    let dms: Vec<(u32, u32)> = rationals[..3]
        .iter()
        .map(|r| (r.num, r.denom))
        .collect();
    Some(format!("{:.6}", schema::dms_to_decimal(&dms, &ref_str)))
}

fn gps_altitude(exif: &Exif) -> Option<String> {
    let f = exif.get_field(Tag::GPSAltitude, In::PRIMARY)?;
    match &f.value {
        Value::Rational(rs) if !rs.is_empty() => {
            let below = matches!(
                exif.get_field(Tag::GPSAltitudeRef, In::PRIMARY).map(|r| &r.value),
                Some(Value::Byte(b)) if !b.is_empty() && b[0] == 1
            );
            let v = rs[0].to_f64();
            Some(format!("{}", if below { -v } else { v }))
        }
        _ => Some(format!("{}", f.display_value())),
    }
}

fn field_to_meta(f: &Field, exif: &Exif) -> Option<MetaField> {
    // Ref fields are merged into their composite key.
    match f.tag {
        Tag::GPSLatitudeRef | Tag::GPSLongitudeRef | Tag::GPSAltitudeRef => return None,
        _ => {}
    }
    let key = key_for_tag(f.tag)
        .map(|k| k.to_string())
        .unwrap_or_else(|| format!("exif.{}", snake(&f.tag.to_string())));
    let spec: Option<&FieldSpec> = schema::field_spec(&key);
    let value = field_value(f, exif, spec);
    Some(MetaField {
        namespace: "exif".into(),
        label: spec.map(|s| s.label.to_string()).unwrap_or_else(|| f.tag.to_string()),
        value,
        raw: Some(format!("{}", f.display_value())),
        writable: spec.map(|s| s.writable).unwrap_or(false),
        value_kind: spec.map(|s| s.value_kind).unwrap_or(ValueKind::Raw),
        description: spec.map(|s| s.description.to_string()),
        example: spec.and_then(|s| s.example.map(|e| e.to_string())),
        exif_ifd: Some(ifd_label(f.ifd_num).into()),
        key,
    })
}

pub fn image_dimensions(kind: FileKind, bytes: &[u8]) -> Option<(u64, u64)> {
    let b = Bytes::from(bytes.to_vec());
    match kind {
        FileKind::Jpeg => Jpeg::from_bytes(b).ok()?.dimensions().map(|(w, h)| (w as u64, h as u64)),
        FileKind::Png => Png::from_bytes(b).ok()?.dimensions().map(|(w, h)| (w as u64, h as u64)),
        _ => None,
    }
}

pub fn read_image(path: &Path) -> Result<ImageRead> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let kind = crate::detect::detect_kind(path);
    let mut fields = Vec::new();
    let mut warnings = Vec::new();

    if let Ok(Some(raw)) = exif_bytes(kind, &bytes) {
        let (exif, w) = parse_exif(raw);
        warnings.extend(w);
        if let Some(exif) = exif {
            let mut exif_fields: Vec<MetaField> =
                exif.fields().filter_map(|f| field_to_meta(f, &exif)).collect();
            fields.append(&mut exif_fields);
        }
    }

    if kind == FileKind::Png {
        if let Ok(png) = Png::from_bytes(Bytes::from(bytes.clone())) {
            fields.extend(png_text::read_text(&png));
        }
    }

    // XMP packet for JPEG (APP1) and WebP (XMP chunk). PNG's packet
    // arrives through read_text via the XML:com.adobe.xmp keyword.
    if let Some(f) = crate::providers::xmp::read_image_xmp(kind, &bytes) {
        fields.push(f);
    }

    // Fill in absent-but-writable schema fields so the UI/CLI can show them.
    // Only fields this provider owns — file./image./fs. come from elsewhere.
    for spec in schema::fields_for_kind(kind) {
        if !(spec.key.starts_with("exif.") || spec.key.starts_with("png.")) {
            continue;
        }
        if !fields.iter().any(|f| f.key == spec.key) {
            fields.push(MetaField::absent(spec));
        }
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(ImageRead { fields, warnings })
}

// ---------------------------------------------------------------------------
// Writing
// ---------------------------------------------------------------------------

fn ascii_field(tag: Tag, s: &str) -> Field {
    Field {
        tag,
        ifd_num: In::PRIMARY,
        value: Value::Ascii(vec![s.as_bytes().to_vec()]),
    }
}

fn build_new_fields(edit: &FieldEdit, spec: &FieldSpec) -> Result<Vec<Field>> {
    let raw = edit.value.as_deref().unwrap_or_default();
    match spec.value_kind {
        ValueKind::Text | ValueKind::TextList => {
            let tag = tag_for_key(edit.key.as_str()).unwrap();
            if spec.key == "exif.user_comment" {
                return Ok(vec![Field {
                    tag,
                    ifd_num: In::PRIMARY,
                    value: Value::Undefined(
                        [b"ASCII\0\0\0".as_ref(), raw.as_bytes()].concat(),
                        0,
                    ),
                }]);
            }
            Ok(vec![ascii_field(tag, raw)])
        }
        ValueKind::DateTime => {
            let dt = schema::parse_datetime(raw)?;
            Ok(vec![ascii_field(
                tag_for_key(&edit.key).unwrap(),
                &schema::format_exif_datetime(&dt),
            )])
        }
        ValueKind::Integer => {
            let v: i64 = raw.trim().parse().map_err(|_| {
                MetaError::new(ErrorCode::InvalidValue, format!("expected integer, got {raw:?}"))
            })?;
            let tag = tag_for_key(&edit.key).unwrap();
            let value = if (0..=u16::MAX as i64).contains(&v) {
                Value::Short(vec![v as u16])
            } else if (i32::MIN as i64..=i32::MAX as i64).contains(&v) && v < 0 {
                Value::SLong(vec![v as i32])
            } else {
                Value::Long(vec![v as u32])
            };
            Ok(vec![Field {
                tag,
                ifd_num: In::PRIMARY,
                value,
            }])
        }
        ValueKind::Rational => {
            let (num, den) = schema::parse_rational(raw)?;
            Ok(vec![Field {
                tag: tag_for_key(&edit.key).unwrap(),
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![exif::Rational { num, denom: den }]),
            }])
        }
        ValueKind::Decimal => {
            let (num, den) = schema::parse_rational(raw)?;
            Ok(vec![Field {
                tag: tag_for_key(&edit.key).unwrap(),
                ifd_num: In::PRIMARY,
                value: Value::Rational(vec![exif::Rational { num, denom: den }]),
            }])
        }
        ValueKind::GpsCoord => {
            let deg: f64 = raw.trim().parse().map_err(|_| {
                MetaError::new(
                    ErrorCode::InvalidValue,
                    format!("expected decimal degrees, got {raw:?}"),
                )
                .with_hint("example: '41.0082' (negative for south/west)")
            })?;
            let lat = edit.key == "exif.gps_latitude";
            let (reference, dms) = schema::decimal_to_dms(deg, lat);
            let (coord_tag, ref_tag) = if lat {
                (Tag::GPSLatitude, Tag::GPSLatitudeRef)
            } else {
                (Tag::GPSLongitude, Tag::GPSLongitudeRef)
            };
            Ok(vec![
                Field {
                    tag: coord_tag,
                    ifd_num: In::PRIMARY,
                    value: Value::Rational(
                        dms.iter()
                            .map(|&(num, denom)| exif::Rational { num, denom })
                            .collect(),
                    ),
                },
                Field {
                    tag: ref_tag,
                    ifd_num: In::PRIMARY,
                    value: Value::Ascii(vec![reference.to_vec()]),
                },
            ])
        }
        ValueKind::GpsAltitude => {
            let meters: f64 = raw.trim().parse().map_err(|_| {
                MetaError::new(ErrorCode::InvalidValue, format!("expected meters, got {raw:?}"))
            })?;
            let (num, den) = schema::parse_rational(&meters.abs().to_string())?;
            Ok(vec![
                Field {
                    tag: Tag::GPSAltitude,
                    ifd_num: In::PRIMARY,
                    value: Value::Rational(vec![exif::Rational { num, denom: den }]),
                },
                Field {
                    tag: Tag::GPSAltitudeRef,
                    ifd_num: In::PRIMARY,
                    value: Value::Byte(vec![if meters < 0.0 { 1 } else { 0 }]),
                },
            ])
        }
        _ => Err(MetaError::new(
            ErrorCode::InvalidValue,
            format!("field {:?} does not accept plain values", edit.key),
        )),
    }
}

fn detect_endianness(raw: &[u8]) -> bool {
    // returns little_endian flag; default little
    !raw.starts_with(b"MM")
}

fn apply_exif_to_bytes(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    // Collect current values for old/new diff.
    let raw_old = exif_bytes(kind, bytes)?.unwrap_or_default();
    let (exif_old, _) = if raw_old.is_empty() {
        (None, Vec::new())
    } else {
        parse_exif(raw_old.clone())
    };

    let old_value = |edit: &FieldEdit| -> Option<String> {
        let exif = exif_old.as_ref()?;
        match edit.key.as_str() {
            "exif.gps_latitude" => gps_composite(exif, Tag::GPSLatitude, Tag::GPSLatitudeRef),
            "exif.gps_longitude" => gps_composite(exif, Tag::GPSLongitude, Tag::GPSLongitudeRef),
            "exif.gps_altitude" => gps_altitude(exif),
            k => tag_for_key(k).and_then(|t| {
                let spec = schema::field_spec(k);
                // search all IFDs
                let mut found = None;
                for f in exif.fields() {
                    if f.tag == t {
                        found = field_value(f, exif, spec);
                        break;
                    }
                }
                found
            }),
        }
    };

    let mut outcomes = Vec::new();
    let mut drop_set: Vec<Tag> = Vec::new();
    let mut new_fields: Vec<Field> = Vec::new();
    let mut valid_edits: Vec<(usize, &FieldEdit)> = Vec::new();

    for (i, edit) in edits.iter().enumerate() {
        let spec = schema::field_spec(&edit.key);
        match edit.value.as_deref() {
            None => {
                if spec.is_none() || tag_for_key(&edit.key).is_none() && !edit.key.starts_with("exif.gps_")
                {
                    outcomes.push(FieldOutcome {
                        key: edit.key.clone(),
                        status: FieldStatus::Failed,
                        old: old_value(edit),
                        new: None,
                        message: Some("not a removable EXIF field".into()),
                    });
                    continue;
                }
                drop_set.extend(drop_tags_for_key(&edit.key));
                valid_edits.push((i, edit));
            }
            Some(_) => {
                let spec = match spec {
                    Some(s) if s.writable && s.key.starts_with("exif.") => s,
                    _ => {
                        outcomes.push(FieldOutcome {
                            key: edit.key.clone(),
                            status: FieldStatus::Failed,
                            old: old_value(edit),
                            new: edit.value.clone(),
                            message: Some("not a writable EXIF field".into()),
                        });
                        continue;
                    }
                };
                match build_new_fields(edit, spec) {
                    Ok(fs) => {
                        drop_set.extend(drop_tags_for_key(&edit.key));
                        new_fields.extend(fs);
                        valid_edits.push((i, edit));
                    }
                    Err(e) => outcomes.push(FieldOutcome {
                        key: edit.key.clone(),
                        status: FieldStatus::Failed,
                        old: old_value(edit),
                        new: edit.value.clone(),
                        message: Some(format!("{}: {}", e.code.as_str(), e.message)),
                    }),
                }
            }
        }
    }

    // Keep existing fields whose tags aren't being replaced/removed.
    let mut kept: Vec<Field> = Vec::new();
    if let Some(exif) = exif_old.as_ref() {
        for f in exif.fields() {
            if !drop_set.contains(&f.tag) {
                kept.push(f.clone());
            }
        }
    }

    // If nothing survives and nothing was added, the result is "no EXIF".
    let exif_out: Option<Bytes> = if !kept.is_empty() || !new_fields.is_empty() {
        // Collect pixel payloads before creating the writer: it borrows them
        // for as long as it lives.
        let tiff_data = if kind == FileKind::Tiff {
            collect_tiff_image_data(exif_old.as_ref(), bytes)
        } else {
            TiffImageData::default()
        };
        // `refs` views must outlive `writer`, so they live in their own store.
        let strip_refs: Vec<Vec<&[u8]>> = tiff_data
            .strips
            .iter()
            .map(|(_, strips)| strips.iter().map(|s| s.as_slice()).collect())
            .collect();
        let tile_refs: Vec<Vec<&[u8]>> = tiff_data
            .tiles
            .iter()
            .map(|(_, tiles)| tiles.iter().map(|s| s.as_slice()).collect())
            .collect();

        let mut writer = Writer::new();
        for f in kept.iter().chain(new_fields.iter()) {
            writer.push_field(f);
        }
        for ((ifd, _), refs) in tiff_data.strips.iter().zip(strip_refs.iter()) {
            writer.set_strips(refs, *ifd);
        }
        for ((ifd, _), refs) in tiff_data.tiles.iter().zip(tile_refs.iter()) {
            writer.set_tiles(refs, *ifd);
        }
        if !tiff_data.thumbnail_jpeg.is_empty() {
            writer.set_jpeg(&tiff_data.thumbnail_jpeg, In::THUMBNAIL);
        }

        let mut encoded = std::io::Cursor::new(Vec::new());
        writer
            .write(&mut encoded, detect_endianness(&raw_old))
            .map_err(|e| MetaError::new(ErrorCode::ProviderFailed, format!("exif encode: {e}")))?;
        Some(Bytes::from(encoded.into_inner()))
    } else {
        None
    };

    let out_bytes = match kind {
        FileKind::Jpeg => {
            let mut img = Jpeg::from_bytes(Bytes::from(bytes.to_vec())).map_err(corrupt)?;
            img.set_exif(exif_out);
            let mut out = Vec::new();
            img.encoder().write_to(&mut out).map_err(enc_err)?;
            out
        }
        FileKind::Png => {
            let mut img = Png::from_bytes(Bytes::from(bytes.to_vec())).map_err(corrupt)?;
            img.set_exif(exif_out);
            let mut out = Vec::new();
            img.encoder().write_to(&mut out).map_err(enc_err)?;
            out
        }
        FileKind::WebP => {
            let mut img = WebP::from_bytes(Bytes::from(bytes.to_vec())).map_err(corrupt)?;
            img.set_exif(exif_out);
            let mut out = Vec::new();
            img.encoder().write_to(&mut out).map_err(enc_err)?;
            out
        }
        FileKind::Tiff => exif_out.map(|b| b.to_vec()).unwrap_or_else(|| {
            // minimal empty TIFF: header + zero IFD entries
            vec![0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00]
        }),
        _ => return Err(MetaError::new(ErrorCode::UnsupportedFileType, "not an image container")),
    };

    for (i, edit) in valid_edits {
        let old = old_value(edit);
        let new_display = match edit.key.as_str() {
            "exif.gps_latitude" | "exif.gps_longitude" | "exif.gps_altitude" => {
                edit.value.clone()
            }
            _ => edit.value.clone(),
        };
        let _ = i;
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
            new: new_display,
            message: None,
        });
    }
    Ok((out_bytes, outcomes))
}

fn enc_err(e: std::io::Error) -> MetaError {
    MetaError::new(ErrorCode::WriteFailed, format!("image encode: {e}"))
}

/// Pixel payloads (strips / tiles / JPEG thumbnail) that must be carried over
/// when rewriting a TIFF — the writer regenerates their offsets.
#[derive(Default)]
struct TiffImageData {
    strips: Vec<(In, Vec<Vec<u8>>)>,
    tiles: Vec<(In, Vec<Vec<u8>>)>,
    thumbnail_jpeg: Vec<u8>,
}

fn collect_tiff_image_data(old: Option<&Exif>, bytes: &[u8]) -> TiffImageData {
    let mut data = TiffImageData::default();
    let Some(exif) = old else { return data };

    // group fields by IFD
    let mut ifds: Vec<In> = Vec::new();
    for f in exif.fields() {
        if !ifds.contains(&f.ifd_num) {
            ifds.push(f.ifd_num);
        }
    }

    for ifd in ifds {
        let get_uints = |tag: Tag| -> Option<Vec<u32>> {
            exif.get_field(tag, ifd).and_then(|f| match &f.value {
                Value::Short(v) => Some(v.iter().map(|&x| x as u32).collect()),
                Value::Long(v) => Some(v.clone()),
                _ => None,
            })
        };
        if let (Some(offsets), Some(counts)) =
            (get_uints(Tag::StripOffsets), get_uints(Tag::StripByteCounts))
        {
            let strips: Vec<Vec<u8>> = offsets
                .iter()
                .zip(counts.iter())
                .filter_map(|(&o, &c)| {
                    let (o, c) = (o as usize, c as usize);
                    bytes.get(o..o + c).map(|s| s.to_vec())
                })
                .collect();
            if !strips.is_empty() {
                data.strips.push((ifd, strips));
            }
        }
        if let (Some(offsets), Some(counts)) =
            (get_uints(Tag::TileOffsets), get_uints(Tag::TileByteCounts))
        {
            let tiles: Vec<Vec<u8>> = offsets
                .iter()
                .zip(counts.iter())
                .filter_map(|(&o, &c)| {
                    let (o, c) = (o as usize, c as usize);
                    bytes.get(o..o + c).map(|s| s.to_vec())
                })
                .collect();
            if !tiles.is_empty() {
                data.tiles.push((ifd, tiles));
            }
        }
        if let (Some(offsets), Some(counts)) = (
            get_uints(Tag::JPEGInterchangeFormat),
            get_uints(Tag::JPEGInterchangeFormatLength),
        ) {
            if let (Some(&o), Some(&c)) = (offsets.first(), counts.first()) {
                let (o, c) = (o as usize, c as usize);
                if let Some(d) = bytes.get(o..o + c) {
                    data.thumbnail_jpeg = d.to_vec();
                }
            }
        }
    }
    data
}

// ---------------------------------------------------------------------------
// Dispatch (splits exif.* vs png.* for PNG)
// ---------------------------------------------------------------------------

pub fn apply_image(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    if kind == FileKind::Png {
        let (exif_edits, text_edits): (Vec<_>, Vec<_>) = edits
            .iter()
            .cloned()
            .partition(|e| e.key.starts_with("exif."));

        let mut all_outcomes = Vec::new();
        let mut current = bytes.to_vec();

        if !exif_edits.is_empty() {
            let (b, o) = apply_exif_to_bytes(kind, &current, &exif_edits)?;
            current = b;
            all_outcomes.extend(o);
        }
        if !text_edits.is_empty() {
            let mut img = Png::from_bytes(Bytes::from(current)).map_err(corrupt)?;
            let o = png_text::apply_text(&mut img, &text_edits);
            let mut out = Vec::new();
            img.encoder().write_to(&mut out).map_err(enc_err)?;
            current = out;
            all_outcomes.extend(o);
        }
        Ok((current, all_outcomes))
    } else {
        let (exif_edits, other): (Vec<_>, Vec<_>) =
            edits.iter().cloned().partition(|e| e.key.starts_with("exif."));
        let mut outcomes = Vec::new();
        let mut current = bytes.to_vec();
        if !exif_edits.is_empty() {
            let (b, o) = apply_exif_to_bytes(kind, &current, &exif_edits)?;
            current = b;
            outcomes.extend(o);
        }
        for e in other {
            outcomes.push(FieldOutcome {
                key: e.key,
                status: FieldStatus::Failed,
                old: None,
                new: e.value,
                message: Some(format!("field is not writable for {} files", kind.as_str())),
            });
        }
        Ok((current, outcomes))
    }
}
