use serde::Serialize;
use std::path::Path;

/// Detected container type. Detection prefers magic bytes and falls back to
/// the file extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    Jpeg,
    Png,
    WebP,
    Tiff,
    Gif,
    Pdf,
    /// Extension recognized but no embedded-metadata provider yet.
    Other,
    Unknown,
}

impl FileKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Tiff => "tiff",
            Self::Gif => "gif",
            Self::Pdf => "pdf",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    /// Whether an embedded-metadata provider exists for this kind.
    /// `fs.*` fields are writable for every kind regardless.
    pub fn has_provider(self) -> bool {
        matches!(self, Self::Jpeg | Self::Png | Self::WebP | Self::Tiff | Self::Pdf)
    }
}

pub fn detect_kind(path: &Path) -> FileKind {
    if let Ok(bytes) = std::fs::read(path) {
        if let Some(kind) = detect_magic(&bytes) {
            return kind;
        }
    }
    detect_extension(path)
}

pub fn detect_magic(bytes: &[u8]) -> Option<FileKind> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(FileKind::Jpeg);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(FileKind::Png);
    }
    if bytes.starts_with(b"%PDF") {
        return Some(FileKind::Pdf);
    }
    if bytes.starts_with(b"II*\x00") || bytes.starts_with(b"MM\x00*") {
        return Some(FileKind::Tiff);
    }
    if bytes.starts_with(b"GIF8") {
        return Some(FileKind::Gif);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(FileKind::WebP);
    }
    None
}

fn detect_extension(path: &Path) -> FileKind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg" | "jfif" | "pjpeg" | "pjp") => FileKind::Jpeg,
        Some("png") => FileKind::Png,
        Some("webp") => FileKind::WebP,
        Some("tif" | "tiff") => FileKind::Tiff,
        Some("gif") => FileKind::Gif,
        Some("pdf") => FileKind::Pdf,
        Some(_) => FileKind::Other,
        None => FileKind::Unknown,
    }
}
