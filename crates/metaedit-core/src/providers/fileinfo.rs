//! Computed, read-only facts: `file.*` for every kind and `image.*`
//! structural fields for pixel formats (JPEG, PNG, WebP, TIFF, GIF).
//!
//! These fields are parsed straight from container headers — they never
//! depend on embedded metadata being present.

use std::path::Path;

use crate::detect::FileKind;
use crate::model::{MetaField, ValueKind};
use crate::schema;

/// Structural facts extracted from an image's headers.
#[derive(Default)]
struct ImageFacts {
    width: Option<u64>,
    height: Option<u64>,
    bit_depth: Option<String>,
    color_type: Option<String>,
    interlace: Option<String>,
    compression: Option<String>,
}

fn fact(key: &str, value: Option<String>) -> MetaField {
    let spec = schema::field_spec(key);
    MetaField {
        key: key.to_string(),
        namespace: spec.map(|s| s.namespace().to_string()).unwrap_or_else(|| "meta".into()),
        label: spec.map(|s| s.label.to_string()).unwrap_or_else(|| key.to_string()),
        value,
        raw: None,
        writable: spec.map(|s| s.writable).unwrap_or(false),
        value_kind: spec.map(|s| s.value_kind).unwrap_or(ValueKind::Raw),
        description: spec.map(|s| s.description.to_string()),
        example: spec.and_then(|s| s.example.map(|e| e.to_string())),
        exif_ifd: None,
    }
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let rounded = (v * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{} {}", rounded as u64, UNITS[unit])
    } else {
        format!("{rounded:.1} {}", UNITS[unit])
    }
}

/// Canonical file extension for a kind — the engine uses it to rename
/// after a format transcode.
pub fn canonical_extension(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Jpeg => "jpg",
        FileKind::Png => "png",
        FileKind::WebP => "webp",
        FileKind::Tiff => "tif",
        FileKind::Gif => "gif",
        FileKind::Pdf => "pdf",
        FileKind::Mp3 => "mp3",
        FileKind::Flac => "flac",
        FileKind::Ogg => "ogg",
        FileKind::M4a => "m4a",
        FileKind::Wav => "wav",
        FileKind::Mp4 => "mp4",
        FileKind::Mkv => "mkv",
        FileKind::Avi => "avi",
        FileKind::Office => "docx",
        FileKind::Epub => "epub",
        FileKind::Zip => "zip",
        FileKind::Rar => "rar",
        FileKind::SevenZ => "7z",
        FileKind::Exe => "exe",
        FileKind::Font => "ttf",
        FileKind::Svg => "svg",
        FileKind::Other | FileKind::Unknown => "bin",
    }
}

fn type_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Jpeg => "JPEG",
        FileKind::Png => "PNG",
        FileKind::WebP => "WebP",
        FileKind::Tiff => "TIFF",
        FileKind::Gif => "GIF",
        FileKind::Pdf => "PDF",
        FileKind::Mp3 => "MP3 audio",
        FileKind::Flac => "FLAC audio",
        FileKind::Ogg => "OGG audio",
        FileKind::M4a => "M4A audio",
        FileKind::Wav => "WAV audio",
        FileKind::Mp4 => "MP4 video",
        FileKind::Mkv => "Matroska video",
        FileKind::Avi => "AVI video",
        FileKind::Office => "Office document",
        FileKind::Epub => "EPUB ebook",
        FileKind::Zip => "ZIP archive",
        FileKind::Rar => "RAR archive",
        FileKind::SevenZ => "7z archive",
        FileKind::Exe => "PE executable",
        FileKind::Font => "Font",
        FileKind::Svg => "SVG image",
        FileKind::Other => "other",
        FileKind::Unknown => "unknown",
    }
}

/// Kind-level MIME; the office/zip family is refined per-extension by
/// `mime_for_zip_kind` since one FileKind covers several real MIME types.
fn mime_type(kind: FileKind, ext: &str) -> &'static str {
    match kind {
        FileKind::Jpeg => "image/jpeg",
        FileKind::Png => "image/png",
        FileKind::WebP => "image/webp",
        FileKind::Tiff => "image/tiff",
        FileKind::Gif => "image/gif",
        FileKind::Pdf => "application/pdf",
        FileKind::Mp3 => "audio/mpeg",
        FileKind::Flac => "audio/flac",
        FileKind::Ogg => "audio/ogg",
        FileKind::M4a => "audio/mp4",
        FileKind::Wav => "audio/wav",
        FileKind::Mp4 => "video/mp4",
        FileKind::Mkv => "video/x-matroska",
        FileKind::Avi => "video/x-msvideo",
        FileKind::Office | FileKind::Zip | FileKind::Epub => mime_for_zip_kind(ext),
        FileKind::Rar => "application/vnd.rar",
        FileKind::SevenZ => "application/x-7z-compressed",
        FileKind::Exe => "application/vnd.microsoft.portable-executable",
        FileKind::Font => "font/ttf",
        FileKind::Svg => "image/svg+xml",
        FileKind::Other | FileKind::Unknown => "application/octet-stream",
    }
}

fn mime_for_zip_kind(ext: &str) -> &'static str {
    match ext {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "epub" => "application/epub+zip",
        "jar" => "application/java-archive",
        "apk" => "application/vnd.android.package-archive",
        _ => "application/zip",
    }
}

/// Human-readable attribute string — reused by sysops for `old` values.
#[cfg(windows)]
pub fn permissions_string_pub(md: &std::fs::Metadata) -> String {
    permissions_string(md)
}

#[cfg(windows)]
fn permissions_string(md: &std::fs::Metadata) -> String {
    use std::os::windows::fs::MetadataExt;
    let attrs = md.file_attributes();
    let mut parts = vec![if md.permissions().readonly() {
        "Read-only"
    } else {
        "Read & Write"
    }];
    const FLAGS: &[(u32, &str)] = &[
        (0x0002, "hidden"),
        (0x0004, "system"),
        (0x0020, "archive"),
        (0x0100, "temporary"),
        (0x0400, "reparse point"),
        (0x0800, "compressed"),
        (0x2000, "not content indexed"),
        (0x4000, "encrypted"),
    ];
    for (bit, name) in FLAGS {
        if attrs & bit != 0 {
            parts.push(name);
        }
    }
    parts.join(", ")
}

#[cfg(unix)]
fn permissions_string(md: &std::fs::Metadata) -> String {
    use std::os::unix::fs::PermissionsExt;
    format!("{:04o}", md.permissions().mode() & 0o7777)
}

#[cfg(not(any(windows, unix)))]
fn permissions_string(md: &std::fs::Metadata) -> String {
    if md.permissions().readonly() {
        "Read-only".into()
    } else {
        "Read & Write".into()
    }
}

// ---------------------------------------------------------------------------
// image.* header parsers
// ---------------------------------------------------------------------------

fn png_facts(bytes: &[u8]) -> Option<ImageFacts> {
    // sig(8) len(4) "IHDR"(4) | w(4) h(4) depth(1) color(1) comp(1) filter(1) interlace(1)
    if bytes.len() < 33 || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?) as u64;
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?) as u64;
    let color = match bytes[25] {
        0 => "Grayscale",
        2 => "RGB",
        3 => "Indexed",
        4 => "Grayscale + Alpha",
        6 => "RGBA",
        _ => "unknown",
    };
    let interlace = match bytes[28] {
        0 => "Non-Interlaced",
        1 => "Adam7 Interlaced",
        _ => "unknown",
    };
    let compression = match bytes[26] {
        0 => "Deflate",
        m => return Some(ImageFacts {
            width: Some(width),
            height: Some(height),
            bit_depth: Some(bytes[24].to_string()),
            color_type: Some(color.into()),
            interlace: Some(interlace.into()),
            compression: Some(format!("unknown method {m}")),
        }),
    };
    Some(ImageFacts {
        width: Some(width),
        height: Some(height),
        bit_depth: Some(bytes[24].to_string()),
        color_type: Some(color.into()),
        interlace: Some(interlace.into()),
        compression: Some(compression.into()),
    })
}

fn jpeg_facts(bytes: &[u8]) -> Option<ImageFacts> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        // Standalone markers without a length field.
        if marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let data = &bytes[i + 2..i + seg_len];
        match marker {
            // Start of frame variants (excluding DHT/JPG/DAC).
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                if data.len() < 6 {
                    return None;
                }
                let precision = data[0];
                let height = u16::from_be_bytes([data[1], data[2]]) as u64;
                let width = u16::from_be_bytes([data[3], data[4]]) as u64;
                let components = data[5];
                let (coding, progressive) = match marker {
                    0xC0 => ("baseline", false),
                    0xC1 => ("extended sequential", false),
                    0xC2 => ("progressive", true),
                    0xC3 => ("lossless", false),
                    0xC5 => ("differential sequential", false),
                    0xC6 => ("differential progressive", true),
                    0xC7 => ("differential lossless", false),
                    0xC9 => ("extended sequential, arithmetic", false),
                    0xCA => ("progressive, arithmetic", true),
                    0xCB => ("lossless, arithmetic", false),
                    _ => ("arithmetic", false),
                };
                let color = match components {
                    1 => "Grayscale",
                    3 => "YCbCr",
                    4 => "CMYK",
                    n => return Some(ImageFacts {
                        width: Some(width),
                        height: Some(height),
                        bit_depth: Some(precision.to_string()),
                        color_type: Some(format!("{n} components")),
                        interlace: Some(if progressive { "Progressive" } else { "Non-Interlaced" }.into()),
                        compression: Some(format!("JPEG ({coding})")),
                    }),
                };
                return Some(ImageFacts {
                    width: Some(width),
                    height: Some(height),
                    bit_depth: Some(precision.to_string()),
                    color_type: Some(color.into()),
                    interlace: Some(if progressive { "Progressive" } else { "Non-Interlaced" }.into()),
                    compression: Some(format!("JPEG ({coding})")),
                });
            }
            // Scan data before any SOF — malformed; give up.
            0xDA => return None,
            _ => i += seg_len,
        }
    }
    None
}

fn webp_facts(bytes: &[u8]) -> Option<ImageFacts> {
    if bytes.len() < 20 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    let mut facts = ImageFacts::default();
    let mut has_vp8 = false;
    let mut has_vp8l = false;
    let mut alpha = false;
    let mut o = 12usize;
    while o + 8 <= bytes.len() {
        let fourcc = &bytes[o..o + 4];
        let size = u32::from_le_bytes(bytes[o + 4..o + 8].try_into().ok()?) as usize;
        let payload = &bytes[o + 8..(o + 8 + size).min(bytes.len())];
        match fourcc {
            b"VP8 " => {
                has_vp8 = true;
                // Lossy bitstream: 3-byte tag, 0x9D 0x01 0x2A, then 14-bit dims.
                if payload.len() >= 10 && payload[3] == 0x9D && payload[4] == 0x01 && payload[5] == 0x2A {
                    let w = u16::from_le_bytes([payload[6], payload[7]]) & 0x3FFF;
                    let h = u16::from_le_bytes([payload[8], payload[9]]) & 0x3FFF;
                    facts.width = Some(w as u64);
                    facts.height = Some(h as u64);
                }
                facts.color_type = Some("YCbCr".into());
                facts.bit_depth = Some("8".into());
            }
            b"VP8L" => {
                has_vp8l = true;
                if payload.len() >= 5 && payload[0] == 0x2F {
                    let bits = u32::from_le_bytes(payload[1..5].try_into().ok()?);
                    facts.width = Some(((bits & 0x3FFF) + 1) as u64);
                    facts.height = Some((((bits >> 14) & 0x3FFF) + 1) as u64);
                }
                facts.color_type = Some("RGBA".into());
                facts.bit_depth = Some("8".into());
            }
            b"VP8X"
                // flags(1) reserved(3) w-1(3) h-1(3)
                if payload.len() >= 10 => {
                    let w = (payload[4] as u32) | ((payload[5] as u32) << 8) | ((payload[6] as u32) << 16);
                    let h = (payload[7] as u32) | ((payload[8] as u32) << 8) | ((payload[9] as u32) << 16);
                    facts.width = Some((w + 1) as u64);
                    facts.height = Some((h + 1) as u64);
                    alpha = payload[0] & 0x10 != 0;
                }
            _ => {}
        }
        o += 8 + size + (size & 1); // chunks are 2-byte aligned
    }
    facts.compression = Some(
        match (has_vp8, has_vp8l) {
            (true, false) => "VP8 (lossy)",
            (false, true) => "VP8L (lossless)",
            (true, true) => "VP8 + VP8L (mixed)",
            (false, false) => "WebP",
        }
        .into(),
    );
    if facts.color_type.is_none() {
        facts.color_type = Some(if alpha { "RGBA" } else { "RGB" }.into());
    }
    facts.interlace = Some("None".into());
    facts.width?;
    Some(facts)
}

fn gif_facts(bytes: &[u8]) -> Option<ImageFacts> {
    if bytes.len() < 13 || !(bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        return None;
    }
    let width = u16::from_le_bytes([bytes[6], bytes[7]]) as u64;
    let height = u16::from_le_bytes([bytes[8], bytes[9]]) as u64;
    let packed = bytes[10];
    let gct_flag = packed & 0x80 != 0;
    let bit_depth = (packed >> 4 & 0x07) + 1;
    // Global color table: 2^(N+1) entries × 3 bytes.
    let gct_bytes = if gct_flag { 3usize << ((packed & 0x07) + 1) } else { 0 };
    let mut interlace = "Non-Interlaced".to_string();
    // Walk to the first image descriptor (0x2C) to read its interlace flag.
    let mut o = 13 + gct_bytes;
    while o < bytes.len() {
        match bytes[o] {
            0x2C => {
                if o + 10 <= bytes.len() && bytes[o + 9] & 0x40 != 0 {
                    interlace = "Interlaced".into();
                }
                break;
            }
            // Extension block: label byte + sub-blocks terminated by 0.
            0x21 => {
                o += 2;
                while o < bytes.len() {
                    let n = bytes[o] as usize;
                    o += 1;
                    if n == 0 {
                        break;
                    }
                    o += n;
                }
            }
            _ => break,
        }
    }
    Some(ImageFacts {
        width: Some(width),
        height: Some(height),
        bit_depth: Some(bit_depth.to_string()),
        color_type: Some("Indexed".into()),
        interlace: Some(interlace),
        compression: Some("LZW".into()),
    })
}

fn tiff_facts(bytes: &[u8]) -> Option<ImageFacts> {
    use exif::{In, Reader, Tag, Value};
    let exif = Reader::new()
        .continue_on_error(true)
        .read_raw(bytes.to_vec())
        .ok()?;
    let get = |t: Tag| exif.get_field(t, In::PRIMARY);
    let get_uint = |t: Tag| get(t).and_then(|f| f.value.get_uint(0));
    let mut facts = ImageFacts {
        width: get_uint(Tag::ImageWidth).map(|v| v as u64),
        height: get_uint(Tag::ImageLength).map(|v| v as u64),
        ..Default::default()
    };
    if let Some(f) = get(Tag::BitsPerSample) {
        if let Value::Short(v) = &f.value {
            let all_same = v.iter().all(|x| *x == v[0]);
            facts.bit_depth = Some(if all_same {
                v[0].to_string()
            } else {
                v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("/")
            });
        }
    }
    if let Some(c) = get_uint(Tag::Compression) {
        facts.compression = Some(
            match c {
                1 => "Uncompressed",
                2 => "CCITT 1D",
                3 => "CCITT Group 3",
                4 => "CCITT Group 4",
                5 => "LZW",
                6 => "JPEG (old-style)",
                7 => "JPEG",
                8 => "Deflate",
                32773 => "PackBits",
                34661 => "JBIG",
                34676 | 34677 => "SGI Log",
                _ => "other",
            }
            .into(),
        );
    }
    if let Some(p) = get_uint(Tag::PhotometricInterpretation) {
        facts.color_type = Some(
            match p {
                0 => "WhiteIsZero (gray)",
                1 => "BlackIsZero (gray)",
                2 => "RGB",
                3 => "Palette/Indexed",
                4 => "Transparency Mask",
                5 => "CMYK",
                6 => "YCbCr",
                8 => "CIELab",
                _ => "other",
            }
            .into(),
        );
    }
    if let Some(p) = get_uint(Tag::PlanarConfiguration) {
        facts.interlace = Some(if p == 2 { "Planar" } else { "Chunky" }.into());
    }
    facts.width?;
    Some(facts)
}

fn image_facts(kind: FileKind, bytes: &[u8]) -> Option<ImageFacts> {
    match kind {
        FileKind::Png => png_facts(bytes),
        FileKind::Jpeg => jpeg_facts(bytes),
        FileKind::WebP => webp_facts(bytes),
        FileKind::Gif => gif_facts(bytes),
        FileKind::Tiff => tiff_facts(bytes),
        _ => None,
    }
}

// ---------------------------------------------------------------------------

/// All file.* fields (always) plus image.* fields for pixel kinds.
pub fn read(path: &Path, kind: FileKind) -> Vec<MetaField> {
    let mut out = Vec::with_capacity(16);

    out.push(fact(
        "file.name",
        path.file_name().map(|n| n.to_string_lossy().to_string()),
    ));
    out.push(fact(
        "file.directory",
        path.parent().map(|p| {
            let s = p.display().to_string();
            if s.is_empty() { ".".into() } else { s }
        }),
    ));

    let md = std::fs::metadata(path).ok();
    if let Some(md) = &md {
        out.push(fact("file.size_bytes", Some(md.len().to_string())));
        out.push(fact("file.size", Some(human_size(md.len()))));
        out.push(fact("file.permissions", Some(permissions_string(md))));
        out.push(fact(
            "file.readonly",
            Some(md.permissions().readonly().to_string()),
        ));
    }
    out.push(fact("file.type", Some(type_name(kind).into())));
    out.push(fact(
        "file.extension",
        Some(
            path.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_else(|| canonical_extension(kind).to_string()),
        ),
    ));
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| canonical_extension(kind).to_string());
    out.push(fact("file.mime_type", Some(mime_type(kind, &ext).into())));

    if matches!(
        kind,
        FileKind::Jpeg | FileKind::Png | FileKind::WebP | FileKind::Tiff | FileKind::Gif
    ) {
        if let Some(f) = std::fs::read(path).ok().and_then(|b| image_facts(kind, &b)) {
            out.push(fact("image.width", f.width.map(|w| w.to_string())));
            out.push(fact("image.height", f.height.map(|h| h.to_string())));
            if let (Some(w), Some(h)) = (f.width, f.height) {
                let mp = (w * h) as f64 / 1_000_000.0;
                let v = if mp >= 10.0 {
                    format!("{mp:.1}")
                } else {
                    format!("{mp:.2}")
                };
                out.push(fact("image.megapixels", Some(v)));
            }
            out.push(fact("image.bit_depth", f.bit_depth));
            out.push(fact("image.color_type", f.color_type));
            out.push(fact("image.interlace", f.interlace));
            out.push(fact("image.compression", f.compression));
        }
    }

    out
}

// ---------------------------------------------------------------------------
// image.* transforms — decode → resize/color/bit-depth convert → re-encode.
// Plus file.mime_type / file.type: full format transcode.
// ---------------------------------------------------------------------------

use crate::error::{ErrorCode, MetaError};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus};

/// Encode format for a kind (container the re-encoded bytes are written as).
fn image_format(kind: FileKind) -> Option<image::ImageFormat> {
    Some(match kind {
        FileKind::Jpeg => image::ImageFormat::Jpeg,
        FileKind::Png => image::ImageFormat::Png,
        FileKind::WebP => image::ImageFormat::WebP,
        FileKind::Gif => image::ImageFormat::Gif,
        FileKind::Tiff => image::ImageFormat::Tiff,
        _ => return None,
    })
}

/// Kinds that carry pixel data we can decode/re-encode.
fn is_pixel_kind(kind: FileKind) -> bool {
    matches!(
        kind,
        FileKind::Jpeg | FileKind::Png | FileKind::WebP | FileKind::Gif | FileKind::Tiff
    )
}

/// Target color layout requested via image.color_type.
#[derive(Clone, Copy, PartialEq)]
enum ColorTarget {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
    Indexed,
}

fn parse_color_target(v: &str) -> Option<ColorTarget> {
    let s = v.trim().to_ascii_lowercase();
    Some(match s.as_str() {
        "grayscale" | "gray" | "grey" | "luma" | "monochrome" => ColorTarget::Gray,
        "grayscale + alpha" | "gray + alpha" | "graya" | "luma+alpha" | "la" => {
            ColorTarget::GrayAlpha
        }
        "rgb" | "truecolor" | "ycc" | "ycbcr" => ColorTarget::Rgb,
        "rgba" | "rgb + alpha" | "rgb+alpha" => ColorTarget::Rgba,
        "indexed" | "palette" | "paletted" => ColorTarget::Indexed,
        _ => return None,
    })
}

fn color_target_name(t: ColorTarget) -> &'static str {
    match t {
        ColorTarget::Gray => "Grayscale",
        ColorTarget::GrayAlpha => "Grayscale + Alpha",
        ColorTarget::Rgb => "RGB",
        ColorTarget::Rgba => "RGBA",
        ColorTarget::Indexed => "Indexed",
    }
}

fn parse_bit_depth(v: &str) -> Option<u8> {
    match v.trim() {
        "8" | "8-bit" => Some(8),
        "16" | "16-bit" => Some(16),
        _ => None,
    }
}

/// Parse an interlace flag: true = interlaced/progressive scan order.
fn parse_interlace(v: &str) -> Option<bool> {
    let s = v.trim().to_ascii_lowercase();
    match s.as_str() {
        "interlaced" | "progressive" | "adam7" | "yes" | "true" | "1" | "on" => Some(true),
        "non-interlaced" | "baseline" | "sequential" | "none" | "no" | "false" | "0"
        | "off" => Some(false),
        _ => None,
    }
}

/// PNG deflate level: named presets or a raw 0-9.
fn parse_png_compression(v: &str) -> Option<image::codecs::png::CompressionType> {
    use image::codecs::png::CompressionType as C;
    let s = v.trim().to_ascii_lowercase();
    match s.as_str() {
        "default" | "deflate" | "balanced" | "6" => Some(C::Default),
        "fast" | "speed" | "1" | "2" | "3" => Some(C::Fast),
        "best" | "max" | "maximum" | "9" | "8" | "7" => Some(C::Best),
        "uncompressed" | "none" | "0" | "store" => Some(C::Uncompressed),
        _ => None,
    }
}

fn parse_jpeg_quality(v: &str) -> Option<u8> {
    let s = v.trim().trim_start_matches("quality").trim();
    let n: u8 = s.parse().ok()?;
    (1..=100).contains(&n).then_some(n)
}

/// Map a MIME type or type name to a pixel FileKind for transcoding.
/// Returns Err(None) for non-image targets, Err(Some(reason)) for
/// recognized-but-unsupported ones.
fn target_image_kind(value: &str) -> std::result::Result<FileKind, Option<&'static str>> {
    let s = value.trim().to_ascii_lowercase();
    let s = s.strip_prefix("image/").unwrap_or(&s);
    Ok(match s {
        "jpeg" | "jpg" | "pjpeg" => FileKind::Jpeg,
        "png" | "x-png" => FileKind::Png,
        "webp" => FileKind::WebP,
        "tiff" | "tif" => FileKind::Tiff,
        "gif" => FileKind::Gif,
        "svg" | "svg+xml" => return Err(Some("SVG is vector — cannot transcode pixels into it")),
        "bmp" | "x-ms-bmp" => return Err(Some("BMP output is not supported by the encoder")),
        _ => return Err(None),
    })
}

/// Result of a transform stage: possibly-rewritten bytes + per-edit outcomes.
type StageOut = (Vec<u8>, Vec<FieldOutcome>);

fn fail_outcome(e: &FieldEdit, msg: impl Into<String>) -> FieldOutcome {
    FieldOutcome {
        key: e.key.clone(),
        status: FieldStatus::Failed,
        old: None,
        new: e.value.clone(),
        message: Some(msg.into()),
    }
}

fn applied_outcome(e: &FieldEdit, old: Option<String>, msg: &str) -> FieldOutcome {
    FieldOutcome {
        key: e.key.clone(),
        status: FieldStatus::Applied,
        old,
        new: e.value.clone(),
        message: if msg.is_empty() { None } else { Some(msg.to_string()) },
    }
}

/// Format conversion: decode the image and re-encode as `target` — this is
/// what setting `file.mime_type`/`file.type` on an image does.
pub fn transcode_image(
    bytes: &[u8],
    target: FileKind,
) -> crate::error::Result<Vec<u8>> {
    let img = image::load_from_memory(bytes).map_err(|e| {
        MetaError::new(ErrorCode::ProviderFailed, format!("image decode: {e}"))
    })?;
    encode_for_kind(&img, target, &EncodeOpts::default()).map_err(|e| {
        MetaError::new(ErrorCode::WriteFailed, format!("transcode: {e}"))
    })
}

/// Everything the image encoders need beyond the pixels themselves.
#[derive(Default)]
struct EncodeOpts {
    png_compression: Option<image::codecs::png::CompressionType>,
    jpeg_quality: Option<u8>,
    jpeg_progressive: Option<bool>,
    gif_interlaced: Option<bool>,
}

fn encode_for_kind(
    img: &image::DynamicImage,
    kind: FileKind,
    opts: &EncodeOpts,
) -> std::result::Result<Vec<u8>, String> {
    match kind {
        FileKind::Jpeg => {
            // jpeg-encoder gives us quality + progressive control that the
            // `image` crate's wrapper doesn't expose.
            let rgb = img.to_rgb8();
            let (w, h) = (rgb.width() as u16, rgb.height() as u16);
            let mut buf = Vec::new();
            let mut enc = jpeg_encoder::Encoder::new(&mut buf, opts.jpeg_quality.unwrap_or(90));
            if opts.jpeg_progressive.unwrap_or(false) {
                enc.set_progressive(true);
            }
            enc.encode(&rgb, w, h, jpeg_encoder::ColorType::Rgb)
                .map_err(|e| format!("JPEG encode: {e}"))?;
            Ok(buf)
        }
        FileKind::Gif => {
            // gif::Frame::interlaced — the `image` wrapper doesn't expose it.
            let mut rgba = img.to_rgba8();
            let mut buf = Vec::new();
            {
                let mut enc = gif::Encoder::new(
                    &mut buf,
                    rgba.width() as u16,
                    rgba.height() as u16,
                    &[],
                )
                .map_err(|e| format!("GIF encode: {e}"))?;
                let mut frame = gif::Frame::from_rgba_speed(
                    rgba.width() as u16,
                    rgba.height() as u16,
                    &mut rgba,
                    10,
                );
                frame.interlaced = opts.gif_interlaced.unwrap_or(false);
                enc.write_frame(&frame).map_err(|e| format!("GIF encode: {e}"))?;
            }
            Ok(buf)
        }
        FileKind::Png => {
            use image::codecs::png::{CompressionType, FilterType, PngEncoder};
            use image::ImageEncoder;
            let mut buf = Vec::new();
            let enc = PngEncoder::new_with_quality(
                &mut buf,
                opts.png_compression.unwrap_or(CompressionType::Default),
                FilterType::Adaptive,
            );
            enc.write_image(
                img.as_bytes(),
                img.width(),
                img.height(),
                img.color().into(),
            )
            .map_err(|e| format!("PNG encode: {e}"))?;
            Ok(buf)
        }
        _ => {
            let format = image_format(kind).ok_or("cannot re-encode this format")?;
            let mut buf = std::io::Cursor::new(Vec::new());
            img.write_to(&mut buf, format)
                .map_err(|e| format!("re-encode: {e}"))?;
            Ok(buf.into_inner())
        }
    }
}

/// Convert a decoded image to a requested color layout / bit depth.
/// `note` collects human-readable fallbacks (e.g. "indexed → RGB").
fn convert_layout(
    img: image::DynamicImage,
    kind: FileKind,
    color: Option<ColorTarget>,
    bit: Option<u8>,
    note: &mut Vec<String>,
) -> image::DynamicImage {
    use image::DynamicImage as D;
    let color = match color {
        Some(ColorTarget::Indexed) if kind == FileKind::Gif => {
            // GIF is always paletted — the encoder quantizes; nothing to do.
            None
        }
        Some(ColorTarget::Indexed) => {
            note.push("indexed palettes aren't encodable here — converted to RGB".into());
            Some(ColorTarget::Rgb)
        }
        other => other,
    };
    if kind == FileKind::Jpeg
        && matches!(color, Some(ColorTarget::Rgba | ColorTarget::GrayAlpha))
    {
        note.push("JPEG has no alpha — converted to RGB".into());
    }
    let color = match (kind, color) {
        (FileKind::Jpeg, Some(ColorTarget::Rgba | ColorTarget::GrayAlpha)) => {
            Some(ColorTarget::Rgb)
        }
        (FileKind::WebP, Some(ColorTarget::Gray | ColorTarget::GrayAlpha)) => {
            note.push("WebP encode is RGB/RGBA only — converted to RGB".into());
            Some(ColorTarget::Rgb)
        }
        (_, c) => c,
    };
    let bit = match (kind, bit) {
        (FileKind::Jpeg | FileKind::Gif | FileKind::WebP, Some(16)) => {
            note.push("this format is 8-bit only — staying at 8".into());
            None
        }
        (_, b) => b,
    };

    match (color, bit.unwrap_or(8)) {
        (Some(ColorTarget::Gray), 16) => D::ImageLuma16(img.to_luma16()),
        (Some(ColorTarget::Gray), _) => D::ImageLuma8(img.to_luma8()),
        (Some(ColorTarget::GrayAlpha), 16) => D::ImageLumaA16(img.to_luma_alpha16()),
        (Some(ColorTarget::GrayAlpha), _) => D::ImageLumaA8(img.to_luma_alpha8()),
        (Some(ColorTarget::Rgb), 16) => D::ImageRgb16(img.to_rgb16()),
        (Some(ColorTarget::Rgb), _) => D::ImageRgb8(img.to_rgb8()),
        (Some(ColorTarget::Rgba), 16) => D::ImageRgba16(img.to_rgba16()),
        (Some(ColorTarget::Rgba), _) => D::ImageRgba8(img.to_rgba8()),
        (Some(ColorTarget::Indexed), _) => img, // GIF: handled by the encoder
        (None, 16) => img.to_rgba16().into(),   // bit-depth only: keep channels
        (None, _) => img,
    }
}

/// Apply `image.*` transforms. Every edit lands as a per-field outcome;
/// undecodable input or codec limits fail that field, never the batch.
pub fn transform_image(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
    mode: crate::model::EditMode,
) -> StageOut {
    // Patch mode pokes the stored header declaration and leaves the
    // pixels untouched — no decode/re-encode at all.
    if mode == crate::model::EditMode::Patch {
        return patch_image_header(kind, bytes, edits);
    }
    // -- stage 1: parse -------------------------------------------------------
    let mut w: Option<u32> = None;
    let mut h: Option<u32> = None;
    let mut mp: Option<f64> = None;
    let mut bit: Option<u8> = None;
    let mut color: Option<ColorTarget> = None;
    let mut interlace: Option<bool> = None;
    let mut opts = EncodeOpts::default();
    let mut outcomes: Vec<FieldOutcome> = Vec::new();
    let mut invalid: Vec<(&FieldEdit, String)> = Vec::new();

    for e in edits {
        match e.key.as_str() {
            "image.width" | "image.height" => {
                let slot = if e.key == "image.width" { &mut w } else { &mut h };
                match &e.value {
                    None => invalid.push((e, "cannot remove image dimensions".into())),
                    Some(v) => match v.trim().parse::<u32>() {
                        Ok(n) if (1..=65535).contains(&n) => *slot = Some(n),
                        _ => invalid.push((e, "must be an integer in 1..=65535".into())),
                    },
                }
            }
            "image.megapixels" => match &e.value {
                None => invalid.push((e, "cannot remove megapixels".into())),
                Some(v) => match v.trim().parse::<f64>() {
                    Ok(n) if n > 0.0 => mp = Some(n),
                    _ => invalid.push((e, "must be a positive number".into())),
                },
            },
            "image.bit_depth" => match &e.value {
                None => invalid.push((e, "cannot remove bit depth".into())),
                Some(v) => match parse_bit_depth(v) {
                    Some(b) => bit = Some(b),
                    None => invalid.push((e, "supported: 8, 16".into())),
                },
            },
            "image.color_type" => match &e.value {
                None => invalid.push((e, "cannot remove color type".into())),
                Some(v) => match parse_color_target(v) {
                    Some(c) => color = Some(c),
                    None => invalid.push((
                        e,
                        "supported: grayscale, grayscale + alpha, rgb, rgba, indexed".into(),
                    )),
                },
            },
            "image.interlace" => match &e.value {
                None => invalid.push((e, "cannot remove interlace".into())),
                Some(v) => match parse_interlace(v) {
                    Some(i) => interlace = Some(i),
                    None => invalid.push((
                        e,
                        "supported: interlaced/progressive, non-interlaced/baseline".into(),
                    )),
                },
            },
            "image.compression" => match &e.value {
                None => invalid.push((e, "cannot remove compression".into())),
                Some(v) => match kind {
                    FileKind::Png => match parse_png_compression(v) {
                        Some(c) => opts.png_compression = Some(c),
                        None => {
                            invalid.push((e, "PNG levels: fast, default, best, uncompressed".into()))
                        }
                    },
                    FileKind::Jpeg => match parse_jpeg_quality(v) {
                        Some(q) => opts.jpeg_quality = Some(q),
                        None => invalid.push((e, "JPEG quality: a number in 1..=100".into())),
                    },
                    _ => invalid.push((
                        e,
                        "compression is only tunable for PNG (level) and JPEG (quality)".into(),
                    )),
                },
            },
            _ => invalid.push((e, "not a writable image field".into())),
        }
    }
    for (e, msg) in invalid {
        outcomes.push(fail_outcome(e, msg));
    }
    let requested = w.is_some()
        || h.is_some()
        || mp.is_some()
        || bit.is_some()
        || color.is_some()
        || interlace.is_some()
        || opts.png_compression.is_some()
        || opts.jpeg_quality.is_some();
    if !requested {
        return (bytes.to_vec(), outcomes);
    }

    // -- stage 2: decode + resize + layout ------------------------------------
    let img = match image::load_from_memory(bytes) {
        Ok(i) => i,
        Err(err) => {
            let msg = format!("image decode: {err}");
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    outcomes.push(fail_outcome(e, msg.clone()));
                }
            }
            return (bytes.to_vec(), outcomes);
        }
    };
    let (w0, h0) = (img.width(), img.height());
    let (tw, th) = if let Some(m) = mp {
        // keep the aspect, hit the requested pixel count
        let scale = ((m * 1_000_000.0) / (w0 as f64 * h0 as f64)).sqrt();
        let w = w.or(Some(((w0 as f64) * scale).round().max(1.0) as u32));
        let h = h.or(Some(((h0 as f64) * scale).round().max(1.0) as u32));
        (w.unwrap(), h.unwrap())
    } else {
        match (w, h) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, ((h0 as u64 * w as u64) / w0 as u64).max(1) as u32),
            (None, Some(h)) => (((w0 as u64 * h as u64) / h0 as u64).max(1) as u32, h),
            (None, None) => (w0, h0),
        }
    };

    let resized = if tw == w0 && th == h0 {
        img
    } else if w.is_some() && h.is_some() && mp.is_none() {
        img.resize_exact(tw, th, image::imageops::FilterType::Lanczos3)
    } else {
        img.resize(tw, th, image::imageops::FilterType::Lanczos3)
    };

    // interlace support matrix
    match (kind, interlace) {
        (FileKind::Jpeg, Some(i)) => opts.jpeg_progressive = Some(i),
        (FileKind::Gif, Some(i)) => opts.gif_interlaced = Some(i),
        (FileKind::Png, Some(_)) => outcomes.extend(
            edits
                .iter()
                .filter(|e| e.key == "image.interlace")
                .map(|e| {
                    fail_outcome(e, "Adam7-interlaced output isn't supported by the PNG codec")
                }),
        ),
        (_, Some(_)) => outcomes.extend(
            edits
                .iter()
                .filter(|e| e.key == "image.interlace")
                .map(|e| fail_outcome(e, "interlacing doesn't apply to this format")),
        ),
        (_, None) => {}
    }
    if matches!(kind, FileKind::Png | FileKind::Tiff | FileKind::WebP) && interlace.is_some() {
        // outcome already pushed; don't treat as applied later
    }
    let interlace_ok = matches!(kind, FileKind::Jpeg | FileKind::Gif);

    let mut notes: Vec<String> = Vec::new();
    let converted = convert_layout(resized, kind, color, bit, &mut notes);
    let note_base = match kind {
        FileKind::Jpeg => "re-encoded (lossy); embedded metadata was reset",
        FileKind::WebP => "re-encoded (lossless); embedded metadata was reset",
        _ => "re-encoded; embedded metadata was reset",
    };
    let note = if notes.is_empty() {
        note_base.to_string()
    } else {
        format!("{note_base} — {}", notes.join("; "))
    };

    let out_bytes = match encode_for_kind(&converted, kind, &opts) {
        Ok(b) => b,
        Err(err) => {
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    outcomes.push(fail_outcome(e, err.clone()));
                }
            }
            return (bytes.to_vec(), outcomes);
        }
    };

    // -- stage 3: outcomes -----------------------------------------------------
    for e in edits {
        if outcomes.iter().any(|o| o.key == e.key) {
            continue; // already failed
        }
        let (old, new_val) = match e.key.as_str() {
            "image.width" => (Some(w0.to_string()), tw.to_string()),
            "image.height" => (Some(h0.to_string()), th.to_string()),
            "image.megapixels" => (
                Some(format!("{:.2}", w0 as f64 * h0 as f64 / 1e6)),
                format!("{:.2}", tw as f64 * th as f64 / 1e6),
            ),
            "image.bit_depth" => (None, bit.map(|b| b.to_string()).unwrap_or_default()),
            "image.color_type" => (
                None,
                color.map(color_target_name).unwrap_or("unchanged").to_string(),
            ),
            "image.compression" => (None, e.value.clone().unwrap_or_default()),
            "image.interlace" => {
                if !interlace_ok {
                    continue;
                }
                (
                    None,
                    if interlace == Some(true) { "Progressive" } else { "Non-Interlaced" }
                        .to_string(),
                )
            }
            _ => continue,
        };
        outcomes.push(applied_outcome(
            e,
            old,
            &note,
        ));
        // normalize the reported value back to what the user asked
        if let Some(o) = outcomes.iter_mut().last() {
            o.new = Some(new_val);
        }
    }
    (out_bytes, outcomes)
}

// ---------------------------------------------------------------------------
// Patch mode — poke the stored header declaration, leave the pixels alone
// ---------------------------------------------------------------------------

/// Declared (not decoded) pixel dimensions, read straight from the
/// header — needed to resolve `image.megapixels` into w/h pokes.
fn declared_dims(kind: FileKind, bytes: &[u8]) -> Option<(u32, u32)> {
    match kind {
        FileKind::Png => {
            if bytes.len() >= 24 && &bytes[12..16] == b"IHDR" {
                Some((
                    u32::from_be_bytes(bytes[16..20].try_into().ok()?),
                    u32::from_be_bytes(bytes[20..24].try_into().ok()?),
                ))
            } else {
                None
            }
        }
        FileKind::Jpeg => jpeg_sof(bytes).map(|s| {
            (
                u16::from_be_bytes(bytes[s + 7..s + 9].try_into().unwrap()) as u32,
                u16::from_be_bytes(bytes[s + 5..s + 7].try_into().unwrap()) as u32,
            )
        }),
        FileKind::Gif => {
            if bytes.len() >= 10 && &bytes[..3] == b"GIF" {
                Some((
                    u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32,
                    u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32,
                ))
            } else {
                None
            }
        }
        FileKind::WebP => webp_chunks(bytes)
            .into_iter()
            .find_map(|(off, fcc, len)| match &fcc {
                b"VP8X" if len >= 10 => {
                    let d = &bytes[off + 8..];
                    Some((
                        1 + u32::from_le_bytes([d[4], d[5], d[6], 0]),
                        1 + u32::from_le_bytes([d[7], d[8], d[9], 0]),
                    ))
                }
                _ => None,
            }),
        FileKind::Tiff => {
            let le = match &bytes[..2] {
                b"II" => true,
                b"MM" => false,
                _ => return None,
            };
            let (mut w, mut h) = (None, None);
            for e in tiff_ifd_entries(bytes, le) {
                let v = tiff_entry_value(bytes, &e, le)?;
                match e.tag {
                    256 => w = Some(v as u32),
                    257 => h = Some(v as u32),
                    _ => {}
                }
                if w.is_some() && h.is_some() {
                    break;
                }
            }
            Some((w?, h?))
        }
        _ => None,
    }
}

/// Offset of the first JPEG SOFn segment start (the 0xFF byte), if any.
fn jpeg_sof(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        match marker {
            0xD8 | 0xD9 | 0x01 | 0xD0..=0xD7 => i += 2,
            0xDA => return None, // scan data — SOF always precedes SOS
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => return Some(i),
            _ => {
                let len = u16::from_be_bytes(bytes[i + 2..i + 4].try_into().ok()?) as usize;
                if len < 2 {
                    return None;
                }
                i += 2 + len;
            }
        }
    }
    None
}

/// (offset, fourcc, declared len) of each chunk in a RIFF WEBP payload.
fn webp_chunks(bytes: &[u8]) -> Vec<(usize, [u8; 4], usize)> {
    let mut out = Vec::new();
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return out;
    }
    let mut o = 12;
    while o + 8 <= bytes.len() {
        let fcc: [u8; 4] = bytes[o..o + 4].try_into().unwrap();
        let len = u32::from_le_bytes(bytes[o + 4..o + 8].try_into().unwrap()) as usize;
        out.push((o, fcc, len));
        o += 8 + len + (len & 1);
    }
    out
}

struct TiffEntry {
    tag: u16,
    ty: u16,
    count: u32,
    /// Absolute offset of the 4-byte value-or-offset field.
    field: usize,
}

/// First-IFD entries of a TIFF, with absolute offsets for in-place pokes.
fn tiff_ifd_entries(bytes: &[u8], le: bool) -> Vec<TiffEntry> {
    let rd = |r: &std::ops::Range<usize>| -> Option<Vec<u8>> {
        bytes.get(r.clone()).map(|s| s.to_vec())
    };
    let u16e = |o: usize| -> Option<u16> {
        let b = rd(&(o..o + 2))?;
        Some(if le {
            u16::from_le_bytes(b.try_into().unwrap())
        } else {
            u16::from_be_bytes(b.try_into().unwrap())
        })
    };
    let u32e = |o: usize| -> Option<u32> {
        let b = rd(&(o..o + 4))?;
        Some(if le {
            u32::from_le_bytes(b.try_into().unwrap())
        } else {
            u32::from_be_bytes(b.try_into().unwrap())
        })
    };
    let Some(ifd) = u32e(4) else { return Vec::new() };
    let ifd = ifd as usize;
    let Some(count) = u16e(ifd) else { return Vec::new() };
    let mut out = Vec::new();
    for i in 0..count as usize {
        let base = ifd + 2 + i * 12;
        if base + 12 > bytes.len() {
            break;
        }
        out.push(TiffEntry {
            tag: u16e(base).unwrap_or(0),
            ty: u16e(base + 2).unwrap_or(0),
            count: u32e(base + 4).unwrap_or(0),
            field: base + 8,
        });
    }
    out
}

/// Current numeric value of a SHORT/LONG IFD entry (first element).
fn tiff_entry_value(bytes: &[u8], e: &TiffEntry, le: bool) -> Option<u64> {
    let width = match e.ty {
        3 => 2,
        4 => 4,
        _ => return None,
    };
    let at = if e.count * width as u32 <= 4 {
        e.field
    } else {
        let b = bytes.get(e.field..e.field + 4)?;
        (if le {
            u32::from_le_bytes(b.try_into().unwrap())
        } else {
            u32::from_be_bytes(b.try_into().unwrap())
        }) as usize
    };
    let raw = bytes.get(at..at + width as usize)?;
    Some(match width {
        2 => (if le {
            u16::from_le_bytes(raw.try_into().unwrap())
        } else {
            u16::from_be_bytes(raw.try_into().unwrap())
        }) as u64,
        _ => (if le {
            u32::from_le_bytes(raw.try_into().unwrap())
        } else {
            u32::from_be_bytes(raw.try_into().unwrap())
        }) as u64,
    })
}

/// Poke `val` into a SHORT/LONG IFD entry (inline when it fits, else into
/// the pointed-to array — all `count` elements get the same value).
fn tiff_poke(out: &mut Vec<u8>, e: &TiffEntry, le: bool, val: u64) -> bool {
    let width = match e.ty {
        3 => 2usize,
        4 => 4usize,
        _ => return false,
    };
    let wr = |buf: &mut Vec<u8>, at: usize, v: u64| {
        if at + width > buf.len() {
            return false;
        }
        match (width, le) {
            (2, true) => buf[at..at + 2].copy_from_slice(&(v as u16).to_le_bytes()),
            (2, false) => buf[at..at + 2].copy_from_slice(&(v as u16).to_be_bytes()),
            (_, true) => buf[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes()),
            _ => buf[at..at + 4].copy_from_slice(&(v as u32).to_be_bytes()),
        }
        true
    };
    if e.count * width as u32 <= 4 {
        return wr(out, e.field, val);
    }
    let Some(b) = out.get(e.field..e.field + 4) else { return false };
    let base = (if le {
        u32::from_le_bytes(b.try_into().unwrap())
    } else {
        u32::from_be_bytes(b.try_into().unwrap())
    }) as usize;
    let mut ok = false;
    for i in 0..e.count as usize {
        ok |= wr(out, base + i * width, val);
    }
    ok
}

/// Named TIFF compression tag values (`image.compression` patch input).
fn parse_tiff_compression(v: &str) -> Option<u32> {
    let s = v.trim().to_ascii_lowercase();
    if let Ok(n) = s.parse::<u32>() {
        return Some(n);
    }
    Some(match s.as_str() {
        "none" | "uncompressed" | "raw" => 1,
        "ccitt" | "g3" | "fax" => 3,
        "g4" => 4,
        "lzw" => 5,
        "ojpeg" => 6,
        "jpeg" => 7,
        "deflate" | "zip" | "adobe-deflate" => 8,
        "packbits" => 32773,
        _ => return None,
    })
}

/// Named TIFF photometric values (`image.color_type` patch input).
fn parse_tiff_photometric(t: ColorTarget) -> u32 {
    match t {
        ColorTarget::Gray | ColorTarget::GrayAlpha => 1, // BlackIsZero
        ColorTarget::Rgb | ColorTarget::Rgba => 2,
        ColorTarget::Indexed => 3,
    }
}

/// PNG `color_type` byte for a ColorTarget.
fn png_color_byte(t: ColorTarget) -> u8 {
    match t {
        ColorTarget::Gray => 0,
        ColorTarget::Rgb => 2,
        ColorTarget::Indexed => 3,
        ColorTarget::GrayAlpha => 4,
        ColorTarget::Rgba => 6,
    }
}

const PATCH_NOTE: &str =
    "declaration patched in place — pixel data untouched; readers trusting the header \
     report the new value, strict decoders may flag the mismatch";

/// Patch-mode realization for `image.*`: overwrite the stored header
/// declaration (IHDR / SOF / LSD / IFD / VP8X-VP8L / BMP-IFD fields)
/// without touching the pixel bitstream. Byte length never changes —
/// the file *claims* to be what the edit says.
pub fn patch_image_header(kind: FileKind, bytes: &[u8], edits: &[FieldEdit]) -> StageOut {
    let mut out = bytes.to_vec();
    let mut outcomes: Vec<FieldOutcome> = Vec::new();

    // -- resolve requested values --------------------------------------------
    let mut w: Option<u32> = None;
    let mut h: Option<u32> = None;
    let mut mp: Option<f64> = None;
    let mut bit: Option<u8> = None;
    let mut color: Option<ColorTarget> = None;
    let mut interlace: Option<bool> = None;
    let mut compress: Option<u32> = None;
    let mut compress_raw = false;

    for e in edits {
        let Some(v) = e.value.as_deref() else {
            outcomes.push(fail_outcome(e, "cannot remove a declared property"));
            continue;
        };
        match e.key.as_str() {
            "image.width" | "image.height" => {
                let slot = if e.key == "image.width" { &mut w } else { &mut h };
                match v.trim().parse::<u32>() {
                    Ok(n) if n >= 1 => *slot = Some(n),
                    _ => outcomes.push(fail_outcome(e, "must be a positive integer")),
                }
            }
            "image.megapixels" => match v.trim().parse::<f64>() {
                Ok(n) if n > 0.0 => mp = Some(n),
                _ => outcomes.push(fail_outcome(e, "must be a positive number")),
            },
            "image.bit_depth" => match v.trim().parse::<u8>() {
                Ok(n) if (1..=16).contains(&n) => bit = Some(n),
                _ => outcomes.push(fail_outcome(e, "declared bit depth must be 1..=16")),
            },
            "image.color_type" => match parse_color_target(v) {
                Some(c) => color = Some(c),
                None => outcomes.push(fail_outcome(
                    e,
                    "supported: grayscale, grayscale + alpha, rgb, rgba, indexed",
                )),
            },
            "image.interlace" => match parse_interlace(v) {
                Some(i) => interlace = Some(i),
                None => outcomes.push(fail_outcome(
                    e,
                    "supported: interlaced/progressive, non-interlaced/baseline",
                )),
            },
            "image.compression" => {
                if let Some(n) = parse_tiff_compression(v) {
                    compress = Some(n);
                    compress_raw = true;
                } else {
                    outcomes.push(fail_outcome(
                        e,
                        "patchable values: none, lzw, jpeg, deflate, packbits or a tag number",
                    ));
                }
            }
            _ => outcomes.push(fail_outcome(e, "not a writable image field")),
        }
    }

    // megapixels → derive the w/h lie from the declared aspect
    if let Some(m) = mp {
        match declared_dims(kind, bytes) {
            Some((dw, dh)) if dw > 0 && dh > 0 => {
                let scale = ((m * 1_000_000.0) / (dw as f64 * dh as f64)).sqrt();
                if w.is_none() {
                    w = Some(((dw as f64 * scale).round().max(1.0)) as u32);
                }
                if h.is_none() {
                    h = Some(((dh as f64 * scale).round().max(1.0)) as u32);
                }
            }
            _ => outcomes.extend(
                edits
                    .iter()
                    .filter(|e| e.key == "image.megapixels")
                    .map(|e| fail_outcome(e, "cannot read declared dimensions")),
            ),
        }
    }

    let (dw, dh) = declared_dims(kind, bytes).unwrap_or((0, 0));
    macro_rules! mark {
        ($e:expr, $old:expr) => {
            outcomes.push(FieldOutcome {
                key: $e.key.clone(),
                status: FieldStatus::Applied,
                old: $old,
                new: $e.value.clone(),
                message: Some(PATCH_NOTE.into()),
            })
        };
    }

    match kind {
        FileKind::Png => {
            let ihdr_ok = out.len() >= 33 && &out[12..16] == b"IHDR";
            if !ihdr_ok {
                for e in edits {
                    if outcomes.iter().all(|o| o.key != e.key) {
                        outcomes.push(fail_outcome(e, "no IHDR chunk at expected offset"));
                    }
                }
                return (bytes.to_vec(), outcomes);
            }
            if let Some(v) = w {
                out[16..20].copy_from_slice(&v.to_be_bytes());
            }
            if let Some(v) = h {
                out[20..24].copy_from_slice(&v.to_be_bytes());
            }
            if let Some(v) = bit {
                out[24] = v;
            }
            if let Some(c) = color {
                out[25] = png_color_byte(c);
            }
            if let Some(i) = interlace {
                out[28] = u8::from(i);
            }
            // IHDR is CRC-protected — a stale CRC makes the lie detectable
            // (and the file invalid) even to tolerant readers.
            let mut hasher = crc32fast::Hasher::new();
            hasher.update(&out[12..29]);
            let crc = hasher.finalize();
            out[29..33].copy_from_slice(&crc.to_be_bytes());
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    let old = match e.key.as_str() {
                        "image.width" => Some(dw.to_string()),
                        "image.height" => Some(dh.to_string()),
                        "image.bit_depth" => Some(bytes[24].to_string()),
                        "image.color_type" => Some(bytes[25].to_string()),
                        "image.interlace" => Some(bytes[28].to_string()),
                        _ => None,
                    };
                    match e.key.as_str() {
                        "image.compression" => outcomes.push(fail_outcome(
                            e,
                            "PNG stores only 'deflate (zlib)' — the method byte has no legal \
                             alternative to declare",
                        )),
                        _ => mark!(e, old),
                    }
                }
            }
        }
        FileKind::Jpeg => {
            let Some(sof) = jpeg_sof(bytes) else {
                for e in edits {
                    if outcomes.iter().all(|o| o.key != e.key) {
                        outcomes.push(fail_outcome(e, "no SOF segment found"));
                    }
                }
                return (bytes.to_vec(), outcomes);
            };
            if let Some(v) = h {
                out[sof + 5..sof + 7].copy_from_slice(&(v as u16).to_be_bytes());
            }
            if let Some(v) = w {
                out[sof + 7..sof + 9].copy_from_slice(&(v as u16).to_be_bytes());
            }
            if let Some(v) = bit {
                out[sof + 4] = v;
            }
            let old_marker = bytes[sof + 1];
            if let Some(prog) = interlace {
                out[sof + 1] = if prog { 0xC2 } else { 0xC0 };
            }
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    let old = match e.key.as_str() {
                        "image.width" => Some(dw.to_string()),
                        "image.height" => Some(dh.to_string()),
                        "image.bit_depth" => Some(bytes[sof + 4].to_string()),
                        "image.interlace" => {
                            Some(if old_marker == 0xC2 { "Progressive" } else { "Non-Interlaced" }.into())
                        }
                        _ => None,
                    };
                    match e.key.as_str() {
                        "image.color_type" => outcomes.push(fail_outcome(
                            e,
                            "JPEG color space is the SOF component count — structural, not a \
                             standalone declaration",
                        )),
                        "image.compression" => outcomes.push(fail_outcome(
                            e,
                            "JPEG stores no compression/quality field — it's inherent to the \
                             entropy-coded scan",
                        )),
                        _ => mark!(e, old),
                    }
                }
            }
        }
        FileKind::Gif => {
            if let Some(v) = w {
                out[6..8].copy_from_slice(&(v as u16).to_le_bytes());
            }
            if let Some(v) = h {
                out[8..10].copy_from_slice(&(v as u16).to_le_bytes());
            }
            let packed = out[10];
            if let Some(v) = bit {
                // Color-resolution bits are bd-1 in the low 3 bits.
                out[10] = (packed & !0x07) | (v.saturating_sub(1) & 0x07);
            }
            let mut interlace_poked = false;
            if let Some(il) = interlace {
                // Walk blocks to the first image descriptor (0x2C);
                // interlace is bit 6 of its packed field.
                let gct = if out[10] & 0x80 != 0 {
                    3usize << ((out[10] & 0x07) + 1)
                } else {
                    0
                };
                let mut p = 13 + gct;
                while p + 1 < out.len() {
                    match out[p] {
                        0x2C => {
                            if p + 9 < out.len() {
                                if il {
                                    out[p + 9] |= 0x40;
                                } else {
                                    out[p + 9] &= !0x40;
                                }
                                interlace_poked = true;
                            }
                            break;
                        }
                        0x21 => {
                            // extension: label byte + sub-blocks
                            let mut q = p + 2;
                            while let Some(&n) = out.get(q) {
                                if n == 0 {
                                    break;
                                }
                                q += 1 + n as usize;
                            }
                            p = q + 1;
                        }
                        _ => break,
                    }
                }
            }
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    let old = match e.key.as_str() {
                        "image.width" => Some(dw.to_string()),
                        "image.height" => Some(dh.to_string()),
                        _ => None,
                    };
                    match e.key.as_str() {
                        "image.color_type" | "image.compression" => outcomes.push(fail_outcome(
                            e,
                            "GIF is always indexed/LZW — inherent to the format, nothing stored \
                             to override",
                        )),
                        "image.interlace" if interlace.is_some() && !interlace_poked => outcomes
                            .push(fail_outcome(e, "first image descriptor not found")),
                        _ => mark!(e, old),
                    }
                }
            }
        }
        FileKind::Tiff => {
            let le = match &bytes[..2] {
                b"II" => true,
                b"MM" => false,
                _ => {
                    for e in edits {
                        if outcomes.iter().all(|o| o.key != e.key) {
                            outcomes.push(fail_outcome(e, "not a TIFF byte order"));
                        }
                    }
                    return (bytes.to_vec(), outcomes);
                }
            };
            let entries = tiff_ifd_entries(bytes, le);
            let poke_tag = |out: &mut Vec<u8>, tag: u16, val: u64| -> bool {
                match entries.iter().find(|e| e.tag == tag) {
                    Some(e) => tiff_poke(out, e, le, val),
                    None => false,
                }
            };
            let mut poked: Vec<&'static str> = Vec::new();
            if let Some(v) = w {
                if poke_tag(&mut out, 256, v as u64) {
                    poked.push("image.width");
                }
            }
            if let Some(v) = h {
                if poke_tag(&mut out, 257, v as u64) {
                    poked.push("image.height");
                }
            }
            if let Some(v) = bit {
                if poke_tag(&mut out, 258, v as u64) {
                    poked.push("image.bit_depth");
                }
            }
            if let Some(v) = compress {
                if compress_raw && poke_tag(&mut out, 259, v as u64) {
                    poked.push("image.compression");
                }
            }
            if let Some(c) = color {
                if poke_tag(&mut out, 262, parse_tiff_photometric(c) as u64) {
                    poked.push("image.color_type");
                }
            }
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    let old = match e.key.as_str() {
                        "image.width" => Some(dw.to_string()),
                        "image.height" => Some(dh.to_string()),
                        _ => None,
                    };
                    if e.key == "image.interlace" {
                        outcomes.push(fail_outcome(
                            e,
                            "TIFF has no interlace declaration — scan order is implicit",
                        ));
                    } else if poked.contains(&e.key.as_str()) {
                        mark!(e, old);
                    } else {
                        outcomes.push(fail_outcome(e, "matching IFD tag not found"));
                    }
                }
            }
        }
        FileKind::WebP => {
            let chunks = webp_chunks(bytes);
            let mut dims_poked = false;
            let mut srcs = Vec::new();
            for (off, fcc, len) in &chunks {
                let d = off + 8;
                match fcc {
                    b"VP8X" if *len >= 10 && d + 10 <= out.len() => {
                        if let Some(v) = w {
                            let m = v.saturating_sub(1);
                            out[d + 4..d + 7]
                                .copy_from_slice(&m.to_le_bytes()[..3]);
                        }
                        if let Some(v) = h {
                            let m = v.saturating_sub(1);
                            out[d + 7..d + 10]
                                .copy_from_slice(&m.to_le_bytes()[..3]);
                        }
                        if w.is_some() || h.is_some() {
                            dims_poked = true;
                            srcs.push("VP8X canvas");
                        }
                    }
                    b"VP8 " if *len >= 10 && d + 10 <= out.len() => {
                        if out[d + 3..d + 6] == [0x9D, 0x01, 0x2A] {
                            if let Some(v) = w {
                                let cur = u16::from_le_bytes(
                                    out[d + 6..d + 8].try_into().unwrap(),
                                ) & 0xC000;
                                out[d + 6..d + 8].copy_from_slice(
                                    &(cur | (v as u16 & 0x3FFF)).to_le_bytes(),
                                );
                            }
                            if let Some(v) = h {
                                let cur = u16::from_le_bytes(
                                    out[d + 8..d + 10].try_into().unwrap(),
                                ) & 0xC000;
                                out[d + 8..d + 10].copy_from_slice(
                                    &(cur | (v as u16 & 0x3FFF)).to_le_bytes(),
                                );
                            }
                            if w.is_some() || h.is_some() {
                                dims_poked = true;
                                srcs.push("VP8 frame header");
                            }
                        }
                    }
                    b"VP8L"
                        if *len >= 5
                            && d + 5 <= out.len()
                            && out[d] == 0x2F
                            && (w.is_some() || h.is_some()) =>
                    {
                        {
                            let cur = u32::from_le_bytes(
                                out[d + 1..d + 5].try_into().unwrap(),
                            );
                            let mut v = cur & 0xF000_0000;
                            if let Some(x) = w {
                                v |= x.saturating_sub(1) & 0x3FFF;
                            } else {
                                v |= cur & 0x3FFF;
                            }
                            if let Some(y) = h {
                                v |= (y.saturating_sub(1) & 0x3FFF) << 14;
                            } else {
                                v |= cur & (0x3FFF << 14);
                            }
                            out[d + 1..d + 5].copy_from_slice(&v.to_le_bytes());
                            dims_poked = true;
                            srcs.push("VP8L header");
                        }
                    }
                    _ => {}
                }
            }
            let src_note = if srcs.is_empty() {
                PATCH_NOTE.to_string()
            } else {
                format!("{PATCH_NOTE} (patched: {})", srcs.join(" + "))
            };
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    let old = match e.key.as_str() {
                        "image.width" => Some(dw.to_string()),
                        "image.height" => Some(dh.to_string()),
                        _ => None,
                    };
                    match e.key.as_str() {
                        "image.width" | "image.height" | "image.megapixels"
                            if !dims_poked =>
                        {
                            outcomes.push(fail_outcome(
                                e,
                                "no VP8X/VP8/VP8L dimension fields found",
                            ));
                        }
                        "image.width" | "image.height" | "image.megapixels" => outcomes
                            .push(FieldOutcome {
                                key: e.key.clone(),
                                status: FieldStatus::Applied,
                                old,
                                new: e.value.clone(),
                                message: Some(src_note.clone()),
                            }),
                        _ => outcomes.push(fail_outcome(
                            e,
                            "WebP declares no such property — only dimensions live in the header",
                        )),
                    }
                }
            }
        }
        _ => {
            for e in edits {
                if outcomes.iter().all(|o| o.key != e.key) {
                    outcomes.push(fail_outcome(e, "no patchable header for this format"));
                }
            }
        }
    }
    (out, outcomes)
}

/// Encode candidates for shrinking to `target`, biggest-quality first.
/// JPEG bisects quality; PNG tries the best compression first; other
/// formats emit a single default encode.
fn shrink_candidates(
    img: &image::DynamicImage,
    kind: FileKind,
    target: u64,
) -> Vec<Vec<u8>> {
    match kind {
        FileKind::Jpeg => {
            // bisect quality 1..=100 for the largest encode ≤ target
            let mut lo = 1u8;
            let mut hi = 100u8;
            let mut best: Option<Vec<u8>> = None;
            let mut smallest: Option<Vec<u8>> = None;
            while lo <= hi {
                let q = lo + (hi - lo) / 2;
                let b = encode_for_kind(
                    img,
                    kind,
                    &EncodeOpts {
                        jpeg_quality: Some(q),
                        ..Default::default()
                    },
                );
                let Ok(b) = b else { break };
                if smallest
                    .as_ref()
                    .map(|s| b.len() < s.len())
                    .unwrap_or(true)
                {
                    smallest = Some(b.clone());
                }
                if (b.len() as u64) <= target {
                    if best
                        .as_ref()
                        .map(|x| b.len() > x.len())
                        .unwrap_or(true)
                    {
                        best = Some(b);
                    }
                    lo = q.saturating_add(1);
                } else {
                    hi = q.saturating_sub(1);
                    if q == 0 {
                        break;
                    }
                }
            }
            let mut out = Vec::new();
            if let Some(b) = best {
                out.push(b);
            }
            if let Some(s) = smallest {
                out.push(s);
            }
            out
        }
        FileKind::Png => {
            use image::codecs::png::CompressionType as C;
            // Uncompressed last — it's the fattest encode for growing.
            [C::Best, C::Default, C::Fast, C::Uncompressed]
                .iter()
                .filter_map(|c| {
                    encode_for_kind(
                        img,
                        kind,
                        &EncodeOpts {
                            png_compression: Some(*c),
                            ..Default::default()
                        },
                    )
                    .ok()
                })
                .collect()
        }
        _ => encode_for_kind(img, kind, &EncodeOpts::default())
            .into_iter()
            .collect(),
    }
}

/// Re-encode `img` toward exactly `target` bytes. Shrinking bisects codec
/// quality then progressively downscales 0.75×; growing uses the fattest
/// encode then zero-pads (decoders stop at the format's end marker — the
/// trailing bytes are inert). Returns the fitted bytes plus a note.
fn fit_to_size(
    img: &image::DynamicImage,
    kind: FileKind,
    target: u64,
) -> std::result::Result<(Vec<u8>, String), String> {
    // Grow direction: biggest encode first (JPEG q=100, PNG uncompressed),
    // then zero-pad the remainder.
    let mut current = img.clone();
    let mut chosen: Option<Vec<u8>> = None;
    let mut smallest: Option<Vec<u8>> = None;
    let mut scaled_down = false;
    for _ in 0..6 {
        for b in shrink_candidates(&current, kind, target) {
            if smallest
                .as_ref()
                .map(|s| b.len() < s.len())
                .unwrap_or(true)
            {
                smallest = Some(b.clone());
            }
            if (b.len() as u64) <= target
                && chosen
                    .as_ref()
                    .map(|c| b.len() > c.len())
                    .unwrap_or(true)
            {
                chosen = Some(b);
            }
        }
        if chosen.is_some() {
            break;
        }
        let (w, h) = (current.width(), current.height());
        if w <= 8 || h <= 8 {
            break;
        }
        current = current.resize(
            (w * 3 / 4).max(1),
            (h * 3 / 4).max(1),
            image::imageops::FilterType::Lanczos3,
        );
        scaled_down = true;
    }
    let mut b = match chosen {
        Some(b) => b,
        None => {
            // Couldn't reach ≤ target — report the closest achievable.
            let s = smallest.ok_or("image could not be re-encoded")?;
            return Ok((
                s.clone(),
                format!(
                    "could not shrink to {target} bytes — smallest achievable is {}",
                    s.len()
                ),
            ));
        }
    };
    let mut note = format!("re-encoded to {} bytes", b.len());
    if scaled_down {
        note.push_str(&format!(" (downscaled to {}×{})", current.width(), current.height()));
    }
    if (b.len() as u64) < target {
        b.resize(target as usize, 0);
        note.push_str(&format!(
            ", then zero-padded to {target} — decoders stop at the end-of-image marker"
        ));
    }
    Ok((b, note))
}

/// `file.size`/`file.size_bytes` on an image: reach the target byte count
/// by re-encoding instead of truncating mid-stream (which corrupts the
/// file). Routed through the embedded pipeline so metadata providers can
/// re-attach afterwards. `reserve` is headroom the caller subtracts from
/// the target for embedded metadata that gets attached post-fit.
pub fn apply_size_edit(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
    reserve: u64,
) -> StageOut {
    let mut outcomes = Vec::new();
    let mut out = bytes.to_vec();
    for e in edits {
        let old = out.len() as u64;
        let Some(v) = &e.value else {
            outcomes.push(fail_outcome(e, "cannot remove file size"));
            continue;
        };
        let Some(requested) = crate::providers::sysops::parse_size_value(v) else {
            outcomes.push(fail_outcome(
                e,
                "expected a byte count or a human size like \"1.2 MB\"",
            ));
            continue;
        };
        let target = requested.saturating_sub(reserve);
        if target == old {
            outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Unchanged,
                old: Some(old.to_string()),
                new: Some(requested.to_string()),
                message: None,
            });
            continue;
        }
        let img = match image::load_from_memory(&out) {
            Ok(i) => i,
            Err(err) => {
                outcomes.push(fail_outcome(e, format!("image decode: {err}")));
                continue;
            }
        };
        match fit_to_size(&img, kind, target) {
            Ok((b, note)) => {
                out = b;
                outcomes.push(FieldOutcome {
                    key: e.key.clone(),
                    status: FieldStatus::Applied,
                    old: Some(old.to_string()),
                    new: Some(out.len().to_string()),
                    message: Some(note),
                });
            }
            Err(msg) => outcomes.push(fail_outcome(e, msg)),
        }
    }
    (out, outcomes)
}

/// Outcome of a format edit batch: new bytes, per-field outcomes, and the
/// new kind when a transcode actually converted the file.
pub type FormatEditsOut = (Vec<u8>, Vec<FieldOutcome>, Option<FileKind>);

/// `file.mime_type` / `file.type` edits → image format transcode. Returns
/// the new bytes + the target kind (the engine renames the extension).
/// Non-image targets land as Failed outcomes with a hint.
pub fn apply_format_edits(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> std::result::Result<FormatEditsOut, MetaError> {
    let mut outcomes = Vec::new();
    let mut new_bytes = bytes.to_vec();
    let mut new_kind = None;

    for e in edits {
        let Some(v) = &e.value else {
            outcomes.push(fail_outcome(e, "cannot remove the file's type"));
            continue;
        };
        if !is_pixel_kind(kind) {
            outcomes.push(fail_outcome(
                e,
                "format conversion is only supported between image formats",
            ));
            continue;
        }
        match target_image_kind(v) {
            Err(None) => outcomes.push(fail_outcome(
                e,
                format!("unsupported target type '{v}' — supported: jpeg, png, webp, tiff, gif"),
            )),
            Err(Some(reason)) => outcomes.push(fail_outcome(e, reason)),
            Ok(target) if target == kind => outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Unchanged,
                old: Some(v.clone()),
                new: Some(v.clone()),
                message: Some("already in this format".into()),
            }),
            Ok(target) => match transcode_image(&new_bytes, target) {
                Ok(b) => {
                    new_bytes = b;
                    new_kind = Some(target);
                    outcomes.push(applied_outcome(
                        e,
                        Some(type_name(kind).to_string()),
                        &format!("transcoded to {}", type_name(target)),
                    ));
                }
                Err(err) => outcomes.push(fail_outcome(e, err.message)),
            },
        }
    }
    Ok((new_bytes, outcomes, new_kind))
}
