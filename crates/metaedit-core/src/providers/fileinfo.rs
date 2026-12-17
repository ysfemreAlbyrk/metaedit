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

fn canonical_extension(kind: FileKind) -> &'static str {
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
// image.* transforms — pixel resize via decode → resize → re-encode.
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

/// Re-encode the image with new pixel dimensions. One dimension keeps the
/// aspect ratio; both force an exact size. This is a pixel-level rewrite —
/// the re-encode is lossy for JPEG/WebP and drops embedded metadata.
pub fn resize_image(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> crate::error::Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut w: Option<u32> = None;
    let mut h: Option<u32> = None;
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
            _ => invalid.push((e, "not a writable image dimension".into())),
        }
    }
    for (e, msg) in invalid {
        outcomes.push(FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: None,
            new: e.value.clone(),
            message: Some(msg),
        });
    }
    if w.is_none() && h.is_none() {
        return Ok((bytes.to_vec(), outcomes));
    }

    let img = image::load_from_memory(bytes).map_err(|e| {
        MetaError::new(ErrorCode::ProviderFailed, format!("image decode: {e}"))
    })?;
    let (w0, h0) = (img.width(), img.height());
    let (tw, th) = match (w, h) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, ((h0 as u64 * w as u64) / w0 as u64).max(1) as u32),
        (None, Some(h)) => (((w0 as u64 * h as u64) / h0 as u64).max(1) as u32, h),
        _ => unreachable!(),
    };

    let resized = if tw == w0 && th == h0 {
        img
    } else if w.is_some() && h.is_some() {
        img.resize_exact(tw, th, image::imageops::FilterType::Lanczos3)
    } else {
        img.resize(tw, th, image::imageops::FilterType::Lanczos3)
    };

    let format = image_format(kind).ok_or_else(|| {
        MetaError::new(ErrorCode::UnsupportedFileType, "cannot re-encode this format")
    })?;
    let mut buf = std::io::Cursor::new(Vec::new());
    resized.write_to(&mut buf, format).map_err(|e| {
        MetaError::new(ErrorCode::WriteFailed, format!("image re-encode: {e}"))
    })?;
    let note = match kind {
        FileKind::Jpeg | FileKind::WebP => {
            "re-encoded (lossy); embedded metadata was reset".to_string()
        }
        _ => "re-encoded; embedded metadata was reset".to_string(),
    };

    for e in edits.iter().filter(|e| matches!(e.key.as_str(), "image.width" | "image.height")) {
        outcomes.push(FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Applied,
            old: Some(match e.key.as_str() {
                "image.width" => w0.to_string(),
                _ => h0.to_string(),
            }),
            new: Some(
                match e.key.as_str() {
                    "image.width" => resized.width(),
                    _ => resized.height(),
                }
                .to_string(),
            ),
            message: Some(note.clone()),
        });
    }
    Ok((buf.into_inner(), outcomes))
}
