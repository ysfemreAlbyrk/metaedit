pub mod archive;
pub mod audio;
pub mod epub;
pub mod exif;
pub mod fileinfo;
pub mod font;
pub mod fsmeta;
pub mod office;
pub mod pdf;
pub mod pe;
pub mod png;
pub mod svg;
pub mod sysops;
pub mod video;
pub mod xmp;

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, MetaField};

/// Read all embedded metadata fields for `kind` from `bytes`.
/// Filesystem fields are handled by the engine, not here.
pub fn read_embedded(kind: FileKind, path: &std::path::Path) -> Result<EmbeddedRead> {
    match kind {
        FileKind::Jpeg | FileKind::Png | FileKind::WebP | FileKind::Tiff => {
            exif::read_image(path).map(EmbeddedRead::Image)
        }
        FileKind::Pdf => pdf::read(path).map(EmbeddedRead::Fields),
        FileKind::Mp3 | FileKind::Flac | FileKind::Ogg | FileKind::M4a | FileKind::Wav => {
            audio::read(path).map(EmbeddedRead::Fields)
        }
        FileKind::Mp4 | FileKind::Mkv | FileKind::Avi => {
            video::read(path).map(EmbeddedRead::Fields)
        }
        FileKind::Office => office::read(path).map(EmbeddedRead::Fields),
        FileKind::Epub => epub::read(path).map(EmbeddedRead::Fields),
        FileKind::Zip | FileKind::Rar | FileKind::SevenZ => {
            archive::read(path).map(EmbeddedRead::Fields)
        }
        FileKind::Exe => pe::read(path).map(EmbeddedRead::Fields),
        FileKind::Font => font::read(path).map(EmbeddedRead::Fields),
        FileKind::Svg => svg::read(path).map(EmbeddedRead::Fields),
        _ => Ok(EmbeddedRead::Fields(Vec::new())),
    }
}

/// Result of reading a file's embedded metadata.
pub enum EmbeddedRead {
    /// Full image read: EXIF-derived fields + extra fields (e.g. PNG text
    /// chunks) + warnings.
    Image(exif::ImageRead),
    /// Just fields.
    Fields(Vec<MetaField>),
}

/// Apply embedded edits to `bytes`, returning the new file contents,
/// per-field outcomes and — when a `file.mime_type`/`file.type` edit
/// transcoded the file — the new kind. Fails hard only when the
/// container can't be rewritten at all.
pub fn apply_embedded(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
    mode: crate::model::EditMode,
) -> Result<(Vec<u8>, Vec<FieldOutcome>, Option<FileKind>)> {
    // Stage 0 — format transcode first: a changed `kind` decides which
    // provider handles the remaining edits (PNG→JPEG puts exif.* on the
    // JPEG path, etc). In patch mode there's nothing stored to poke —
    // the kind is sniffed from real bytes.
    let (fmt_edits, rest): (Vec<_>, Vec<_>) = edits
        .iter()
        .cloned()
        .partition(|e| matches!(e.key.as_str(), "file.mime_type" | "file.type"));
    let orig_kind = kind;
    let mut kind = kind;
    let mut bytes_out;
    let mut outcomes = Vec::new();
    if fmt_edits.is_empty() {
        bytes_out = bytes.to_vec();
    } else if mode == crate::model::EditMode::Patch {
        bytes_out = bytes.to_vec();
        for e in &fmt_edits {
            outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: crate::model::FieldStatus::Failed,
                old: None,
                new: e.value.clone(),
                message: Some(
                    "mime type isn't a stored field — it's sniffed from the actual bytes; \
                     nothing to patch (content mode re-encodes instead)"
                        .into(),
                ),
            });
        }
    } else {
        let (b, o, nk) = fileinfo::apply_format_edits(kind, bytes, &fmt_edits)?;
        bytes_out = b;
        outcomes.extend(o);
        if let Some(nk) = nk {
            kind = nk;
        }
    }
    let edits = &rest[..];
    let bytes = &bytes_out[..];
    let (b, o) = match kind {
        FileKind::Jpeg | FileKind::Png | FileKind::WebP | FileKind::Tiff | FileKind::Gif => {
            // Container-level transforms first (pixel resize re-encodes
            // and drops embedded data), then XMP packet injection, then
            // the regular metadata providers on the resulting bytes.
            let (img_edits, rest): (Vec<_>, Vec<_>) = edits
                .iter()
                .cloned()
                .partition(|e| e.key.starts_with("image."));
            // file.size* on images re-encodes toward the target byte
            // count — runs with the container transforms, before embedded
            // metadata is re-attached.
            let (size_edits, rest): (Vec<_>, Vec<_>) = rest
                .into_iter()
                .partition(|e| matches!(e.key.as_str(), "file.size" | "file.size_bytes"));
            // xmp.packet for JPEG/WebP is segment/chunk surgery; PNG's
            // packet flows into apply_image's text-chunk path, TIFF's
            // fails as unwritable there.
            let (xmp_edits, rest): (Vec<_>, Vec<_>) = rest
                .into_iter()
                .partition(|e| e.key == "xmp.packet" && matches!(kind, FileKind::Jpeg | FileKind::WebP));

            let mut bytes2 = bytes.to_vec();
            let mut outcomes2 = Vec::new();
            if !img_edits.is_empty() {
                let (b, o) = fileinfo::transform_image(kind, &bytes2, &img_edits, mode);
                bytes2 = b;
                outcomes2.extend(o);
            }
            if !size_edits.is_empty() && mode == crate::model::EditMode::Patch {
                // Byte count is the filesystem's own accounting — there
                // is no field inside the file that declares it.
                for e in &size_edits {
                    outcomes2.push(FieldOutcome {
                        key: e.key.clone(),
                        status: crate::model::FieldStatus::Failed,
                        old: None,
                        new: e.value.clone(),
                        message: Some(
                            "file size isn't stored inside the file — the OS reports the real \
                             byte count, so it can't be declared falsely (content mode re-encodes \
                             toward the target instead)"
                                .into(),
                        ),
                    });
                }
            } else if !size_edits.is_empty() {
                // Metadata providers attach their chunks *after* the fit
                // (re-encoding drops them) — measure their byte weight on
                // a scratch copy so the fit leaves that much headroom.
                let reserve = if !xmp_edits.is_empty() || !rest.is_empty() {
                    let mut scratch = bytes2.clone();
                    for e in &xmp_edits {
                        if let Ok((b, _)) =
                            xmp::apply_image_xmp(kind, &scratch, e.value.as_deref())
                        {
                            scratch = b;
                        }
                    }
                    if kind != FileKind::Gif && !rest.is_empty() {
                        if let Ok((b, _)) = exif::apply_image(kind, &scratch, &rest) {
                            scratch = b;
                        }
                    }
                    scratch.len().saturating_sub(bytes2.len()) as u64
                } else {
                    0
                };
                let (b, o) = fileinfo::apply_size_edit(kind, &bytes2, &size_edits, reserve);
                bytes2 = b;
                outcomes2.extend(o);
            }
            for e in &xmp_edits {
                match xmp::apply_image_xmp(kind, &bytes2, e.value.as_deref()) {
                    Ok((b, note)) => {
                        bytes2 = b;
                        outcomes2.push(FieldOutcome {
                            key: e.key.clone(),
                            status: crate::model::FieldStatus::Applied,
                            old: None,
                            new: e.value.clone(),
                            message: Some(note),
                        });
                    }
                    Err(err) => outcomes2.push(FieldOutcome {
                        key: e.key.clone(),
                        status: crate::model::FieldStatus::Failed,
                        old: None,
                        new: e.value.clone(),
                        message: Some(err.message),
                    }),
                }
            }
            if kind == FileKind::Gif {
                for e in &rest {
                    outcomes2.push(FieldOutcome {
                        key: e.key.clone(),
                        status: crate::model::FieldStatus::Failed,
                        old: None,
                        new: e.value.clone(),
                        message: Some("field is not writable for GIF files".into()),
                    });
                }
            } else if !rest.is_empty() {
                let (b, o) = exif::apply_image(kind, &bytes2, &rest)?;
                bytes2 = b;
                outcomes2.extend(o);
            }
            Ok((bytes2, outcomes2))
        }
        FileKind::Pdf => pdf::apply(bytes, edits),
        FileKind::Mp3 | FileKind::Flac | FileKind::Ogg | FileKind::M4a | FileKind::Wav => {
            audio::apply(kind, bytes, edits)
        }
        FileKind::Mp4 | FileKind::Mkv | FileKind::Avi => video::apply(kind, bytes, edits),
        FileKind::Office => office::apply(bytes, edits),
        FileKind::Epub => epub::apply(bytes, edits),
        FileKind::Zip | FileKind::Rar | FileKind::SevenZ => {
            archive::apply(kind, bytes, edits)
        }
        FileKind::Exe => pe::apply(bytes, edits),
        FileKind::Font => font::apply(bytes, edits),
        FileKind::Svg => svg::apply(bytes, edits),
        _ => {
            let outcomes = edits
                .iter()
                .map(|e| FieldOutcome {
                    key: e.key.clone(),
                    status: crate::model::FieldStatus::Failed,
                    old: None,
                    new: e.value.clone(),
                    message: Some(format!("no metadata provider for {} files", kind.as_str())),
                })
                .collect();
            Ok((bytes.to_vec(), outcomes))
        }
    }?;
    bytes_out = b;
    outcomes.extend(o);
    Ok((
        bytes_out,
        outcomes,
        if kind == orig_kind { None } else { Some(kind) },
    ))
}

pub fn unsupported_field(key: &str, kind: FileKind) -> MetaError {
    MetaError::new(
        ErrorCode::FieldNotWritable,
        format!("field {key:?} is not writable for {} files", kind.as_str()),
    )
}
