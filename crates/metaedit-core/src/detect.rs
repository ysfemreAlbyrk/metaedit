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
    // audio
    Mp3,
    Flac,
    Ogg,
    M4a,
    Wav,
    // video
    Mp4,
    Mkv,
    Avi,
    // office / containers
    Office,
    Epub,
    Zip,
    Rar,
    SevenZ,
    // misc binary
    Exe,
    Font,
    Svg,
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
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Avi => "avi",
            Self::Office => "office",
            Self::Epub => "epub",
            Self::Zip => "zip",
            Self::Rar => "rar",
            Self::SevenZ => "7z",
            Self::Exe => "exe",
            Self::Font => "font",
            Self::Svg => "svg",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }

    /// Whether an embedded-metadata provider exists for this kind.
    /// `fs.*` fields are writable for every kind regardless.
    pub fn has_provider(self) -> bool {
        !matches!(self, Self::Other | Self::Unknown)
    }
}

/// Kinds backed by ZIP containers — they share the structure parser.
pub fn is_zip_based(kind: FileKind) -> bool {
    matches!(kind, FileKind::Zip | FileKind::Office | FileKind::Epub)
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
    // RIFF family — discriminated by the form type at offset 8
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" {
        return match &bytes[8..12] {
            b"WEBP" => Some(FileKind::WebP),
            b"WAVE" => Some(FileKind::Wav),
            b"AVI " => Some(FileKind::Avi),
            _ => None,
        };
    }
    // ZIP family — epub/odf/docx are distinguished by inner members
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return Some(detect_zip_flavor(bytes));
    }
    // audio
    if bytes.starts_with(b"ID3") {
        return Some(FileKind::Mp3);
    }
    if bytes.starts_with(b"fLaC") {
        return Some(FileKind::Flac);
    }
    if bytes.starts_with(b"OggS") {
        return Some(FileKind::Ogg);
    }
    if bytes.len() >= 2
        && bytes[0] == 0xFF
        && (bytes[1] & 0xE0) == 0xE0
        && (bytes[1] & 0x18) != 0x08 // version != reserved
        && (bytes[1] & 0x06) != 0x00 // layer != reserved
    {
        return Some(FileKind::Mp3);
    }
    // ISOBMFF — brand at 8..12 picks audio vs video (avif/heic fall through)
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        return match &bytes[8..12] {
            b"M4A " | b"M4B " | b"M4P " | b"M4A" => Some(FileKind::M4a),
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"avif" => Some(FileKind::Other),
            _ => Some(FileKind::Mp4),
        };
    }
    if bytes.starts_with(b"\x1A\x45\xDF\xA3") {
        return Some(FileKind::Mkv); // webm shares EBML magic
    }
    // archives
    if bytes.starts_with(b"Rar!\x1A\x07") {
        return Some(FileKind::Rar);
    }
    if bytes.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return Some(FileKind::SevenZ);
    }
    // PE executables: MZ + PE\0\0 at e_lfanew
    if bytes.len() >= 0x44 && &bytes[0..2] == b"MZ" {
        let pe_off = u32::from_le_bytes(bytes[0x3C..0x40].try_into().unwrap()) as usize;
        if pe_off + 4 <= bytes.len() && &bytes[pe_off..pe_off + 4] == b"PE\0\0" {
            return Some(FileKind::Exe);
        }
        return Some(FileKind::Exe); // MZ without PE — still a dos/win exe
    }
    // fonts
    if bytes.starts_with(b"\x00\x01\x00\x00")
        || bytes.starts_with(b"OTTO")
        || bytes.starts_with(b"ttcf")
        || bytes.starts_with(b"true")
    {
        return Some(FileKind::Font);
    }
    // svg: text container holding <svg — guard against html embedding one
    if bytes.len() >= 16 {
        let head_len = bytes.len().min(4096);
        let head = &bytes[..head_len];
        if !head.contains(&0)
            && contains_ci(head, b"<svg")
            && !contains_ci(head, b"<html")
        {
            return Some(FileKind::Svg);
        }
    }
    None
}

fn contains_ci(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

/// ZIP-based flavors: ODF and EPUB put an uncompressed `mimetype` member
/// first (per spec); Office documents carry `[Content_Types].xml` and
/// `docProps/`. Anything else is a plain archive.
fn detect_zip_flavor(bytes: &[u8]) -> FileKind {
    // first local file header: name_len @26, name @30, data right after
    if bytes.len() >= 30 {
        let name_len = u16::from_le_bytes([bytes[26], bytes[27]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[28], bytes[29]]) as usize;
        let name_end = 30 + name_len;
        if name_end <= bytes.len() && &bytes[30..name_end] == b"mimetype" {
            let data = &bytes[name_end + extra_len..];
            if data.starts_with(b"application/epub+zip") {
                return FileKind::Epub;
            }
            if data.starts_with(b"application/vnd.oasis.opendocument") {
                return FileKind::Office;
            }
        }
    }
    let scan = &bytes[..bytes.len().min(8192)];
    if scan
        .windows(b"[Content_Types].xml".len())
        .any(|w| w == b"[Content_Types].xml")
        || scan.windows(b"docProps/".len()).any(|w| w == b"docProps/")
    {
        return FileKind::Office;
    }
    FileKind::Zip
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
        Some("mp3") => FileKind::Mp3,
        Some("flac") => FileKind::Flac,
        Some("ogg" | "oga" | "opus" | "spx") => FileKind::Ogg,
        Some("m4a" | "m4b" | "m4p" | "aac") => FileKind::M4a,
        Some("wav" | "wave" | "bwf") => FileKind::Wav,
        Some("mp4" | "m4v" | "mov" | "qt" | "3gp" | "3g2") => FileKind::Mp4,
        Some("mkv" | "webm" | "mka") => FileKind::Mkv,
        Some("avi" | "divx") => FileKind::Avi,
        Some(
            "docx" | "xlsx" | "pptx" | "docm" | "xlsm" | "pptm" | "odt" | "ods" | "odp" | "ott",
        ) => FileKind::Office,
        Some("epub") => FileKind::Epub,
        Some("zip" | "jar" | "apk" | "vsix" | "nupkg" | "cbz" | "war") => FileKind::Zip,
        Some("rar") => FileKind::Rar,
        Some("7z" | "7zip") => FileKind::SevenZ,
        Some("exe" | "dll" | "sys" | "ocx" | "scr" | "cpl" | "efi") => FileKind::Exe,
        Some("ttf" | "otf" | "ttc" | "otc" | "dfont") => FileKind::Font,
        Some("svg" | "svgz") => FileKind::Svg,
        Some(_) => FileKind::Other,
        None => FileKind::Unknown,
    }
}
