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
pub mod video;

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

/// Apply embedded edits to `bytes`, returning the new file contents and
/// per-field outcomes. Fails hard only when the container can't be rewritten
/// at all.
pub fn apply_embedded(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    match kind {
        FileKind::Jpeg | FileKind::Png | FileKind::WebP | FileKind::Tiff => {
            exif::apply_image(kind, bytes, edits)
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
    }
}

pub fn unsupported_field(key: &str, kind: FileKind) -> MetaError {
    MetaError::new(
        ErrorCode::FieldNotWritable,
        format!("field {key:?} is not writable for {} files", kind.as_str()),
    )
}
