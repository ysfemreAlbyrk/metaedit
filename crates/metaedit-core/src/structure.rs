//! Raw container structure inspection: lists the physical segments of a
//! file (PNG chunks, JPEG markers, RIFF chunks, GIF blocks, TIFF IFDs, PDF
//! objects) along with anomalies like bad CRCs, non-contiguous IDAT, and
//! bytes hiding after the logical end of the file.

use std::path::{Path, PathBuf};

use crate::detect::{detect_kind, FileKind};
use crate::error::{ErrorCode, MetaError, Result};

/// One physical segment of the container.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Segment {
    /// Byte offset of the segment header.
    pub offset: u64,
    /// Total bytes including headers/CRC.
    pub length: u64,
    /// Short type tag: "IHDR", "APP1", "IDAT", "IFD0", ...
    pub kind: String,
    /// Human explanation of what this segment is.
    pub description: String,
    /// Whether the container needs this segment to decode.
    pub critical: bool,
    /// CRC validity (PNG only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crc_ok: Option<bool>,
    /// Small text preview of the payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct StructureReport {
    pub path: PathBuf,
    pub kind: FileKind,
    pub size_bytes: u64,
    pub segments: Vec<Segment>,
    /// Bytes after the logical end of the file (after IEND / EOI / %%EOF).
    /// A classic hiding spot — anything non-zero is worth a look.
    pub trailing_bytes: u64,
    /// Anomalies detected while walking the structure.
    pub warnings: Vec<String>,
}

pub fn analyze(path: &Path) -> Result<StructureReport> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let kind = detect_kind(path);
    let mut report = StructureReport {
        path: path.to_path_buf(),
        kind,
        size_bytes: bytes.len() as u64,
        segments: Vec::new(),
        trailing_bytes: 0,
        warnings: Vec::new(),
    };
    match kind {
        FileKind::Png => png_segments(&bytes, &mut report),
        FileKind::Jpeg => jpeg_segments(&bytes, &mut report),
        FileKind::WebP => webp_segments(&bytes, &mut report),
        FileKind::Gif => gif_segments(&bytes, &mut report),
        FileKind::Tiff => tiff_segments(&bytes, &mut report),
        FileKind::Pdf => pdf_segments(&bytes, &mut report),
        FileKind::Mp3 | FileKind::Flac | FileKind::Ogg | FileKind::Wav => {
            crate::struct_audio::segments(&bytes, &mut report)
        }
        FileKind::M4a | FileKind::Mp4 | FileKind::Mkv | FileKind::Avi => {
            crate::struct_video::segments(&bytes, &mut report)
        }
        FileKind::Zip | FileKind::Office | FileKind::Epub => {
            crate::struct_zip::segments(&bytes, &mut report)
        }
        FileKind::Rar | FileKind::SevenZ => crate::struct_rar7z::segments(&bytes, &mut report),
        FileKind::Exe => crate::struct_pe::segments(&bytes, &mut report),
        FileKind::Font => crate::struct_font::segments(&bytes, &mut report),
        FileKind::Svg => crate::struct_svg::segments(&bytes, &mut report),
        other => {
            return Err(MetaError::new(
                ErrorCode::UnsupportedFileType,
                format!("no structure parser for {} files", other.as_str()),
            )
            .with_hint("supported: png, jpeg, webp, gif, tiff, pdf"))
        }
    }
    Ok(report)
}

// ---------------------------------------------------------------------------
// PNG
// ---------------------------------------------------------------------------

fn png_kind_desc(fourcc: &[u8]) -> (&'static str, bool) {
    let known = match fourcc {
        b"IHDR" => "image header",
        b"PLTE" => "palette",
        b"IDAT" => "image data (deflate stream)",
        b"IEND" => "end of image",
        b"cHRM" => "chromaticities",
        b"gAMA" => "gamma",
        b"iCCP" => "ICC color profile",
        b"sBIT" => "significant bits",
        b"sRGB" => "sRGB colorspace intent",
        b"bKGD" => "background color",
        b"hIST" => "palette histogram",
        b"tRNS" => "transparency",
        b"pHYs" => "physical pixel dimensions",
        b"sPLT" => "suggested palette",
        b"tIME" => "modification time",
        b"tEXt" => "text (latin-1)",
        b"zTXt" => "compressed text",
        b"iTXt" => "international text (utf-8)",
        b"eXIf" => "EXIF metadata",
        b"acTL" => "APNG animation control",
        b"fcTL" => "APNG frame control",
        b"fdAT" => "APNG frame data",
        b"oFFs" => "image offset",
        b"pCAL" => "pixel calibration",
        b"sCAL" => "physical scale",
        b"sTER" => "stereo layout",
        b"cICP" => "CICP color info",
        b"dSIG" => "digital signature",
        b"iDOT" => "Apple iDOT (animation hint)",
        _ => "unknown chunk — not part of the PNG spec",
    };
    // Bit 5 of the first letter: lowercase = ancillary (not critical).
    let critical = fourcc[0].is_ascii_uppercase();
    (known, critical)
}

fn png_preview(kind: &[u8], data: &[u8]) -> Option<String> {
    let s = match kind {
        b"IHDR" if data.len() >= 13 => {
            let w = u32::from_be_bytes(data[0..4].try_into().ok()?);
            let h = u32::from_be_bytes(data[4..8].try_into().ok()?);
            let color = match data[9] {
                0 => "Grayscale",
                2 => "RGB",
                3 => "Indexed",
                4 => "Grayscale+Alpha",
                6 => "RGBA",
                _ => "?",
            };
            format!("{w}x{h}, {}-bit {color}{}", data[8], if data[12] == 1 { ", Adam7" } else { "" })
        }
        b"tEXt" => {
            let nul = data.iter().position(|&b| b == 0).unwrap_or(data.len());
            let kw = String::from_utf8_lossy(&data[..nul]);
            let start = (nul + 1).min(data.len());
            let val: String = data[start..].iter().take(40).map(|&b| b as char).collect();
            format!("{kw} = {val}")
        }
        b"iTXt" | b"zTXt" => {
            let nul = data.iter().position(|&b| b == 0).unwrap_or(data.len());
            let kw = String::from_utf8_lossy(&data[..nul]);
            format!("{kw} = <{} bytes>", data.len() - nul)
        }
        b"tIME" if data.len() >= 7 => {
            let y = u16::from_be_bytes([data[0], data[1]]);
            format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", y, data[2], data[3], data[4], data[5], data[6])
        }
        b"pHYs" if data.len() >= 9 => {
            let x = u32::from_be_bytes(data[0..4].try_into().ok()?);
            let y = u32::from_be_bytes(data[4..8].try_into().ok()?);
            if data[8] == 1 {
                format!("{x}x{y} pixels/meter ({:.0} dpi)", x.max(y) as f64 * 0.0254)
            } else {
                format!("{x}x{y} (unitless)")
            }
        }
        b"gAMA" if data.len() == 4 => {
            let g = u32::from_be_bytes(data.try_into().ok()?);
            format!("gamma {:.5}", g as f64 / 100_000.0)
        }
        b"sRGB" if !data.is_empty() => format!("rendering intent {}", data[0]),
        b"eXIf" => format!("EXIF payload, {} bytes", data.len()),
        _ => return None,
    };
    Some(s)
}

fn png_segments(bytes: &[u8], r: &mut StructureReport) {
    r.segments.push(Segment {
        offset: 0,
        length: 8,
        kind: "SIGNATURE".into(),
        description: "PNG 8-byte signature".into(),
        critical: true,
        crc_ok: None,
        preview: None,
    });
    let mut o = 8usize;
    let mut seen_iend = false;
    let mut last_idat_end: Option<usize> = None;
    let mut seen_kinds: Vec<String> = Vec::new();
    while !seen_iend {
        if o + 8 > bytes.len() {
            r.warnings.push("file ends inside a chunk header (no IEND)".into());
            break;
        }
        let len = u32::from_be_bytes(bytes[o..o + 4].try_into().unwrap()) as usize;
        let kind_bytes = &bytes[o + 4..o + 8];
        let kind = String::from_utf8_lossy(kind_bytes).to_string();
        let total = len + 12;
        if o + total > bytes.len() {
            r.segments.push(Segment {
                offset: o as u64,
                length: (bytes.len() - o) as u64,
                kind: kind.clone(),
                description: format!("TRUNCATED chunk (declared {len} bytes)"),
                critical: kind_bytes[0].is_ascii_uppercase(),
                crc_ok: Some(false),
                preview: None,
            });
            r.warnings.push(format!("{kind} declares {len} bytes but the file ends early"));
            break;
        }
        let data = &bytes[o + 8..o + 8 + len];
        let crc_stored = u32::from_be_bytes(
            bytes[o + 8 + len..o + 8 + len + 4].try_into().unwrap(),
        );
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&bytes[o + 4..o + 8 + len]);
        let crc_ok = hasher.finalize() == crc_stored;
        if !crc_ok {
            r.warnings.push(format!("{kind} @ {o}: CRC mismatch (file may be damaged or hand-edited)"));
        }
        if kind_bytes[2].is_ascii_lowercase() {
            r.warnings.push(format!("{kind}: reserved flag bit is set (spec violation)"));
        }
        if seen_kinds.contains(&kind) && matches!(kind.as_str(), "IHDR" | "PLTE" | "IEND" | "sRGB" | "gAMA" | "iCCP" | "tIME") {
            r.warnings.push(format!("{kind} appears more than once"));
        }
        seen_kinds.push(kind.clone());
        if kind == "IDAT" {
            if let Some(end) = last_idat_end {
                if end != o {
                    r.warnings.push("IDAT chunks are not contiguous".into());
                }
            }
            last_idat_end = Some(o + total);
        }
        let (desc, critical) = png_kind_desc(kind_bytes);
        let flags: Vec<&str> = [
            (kind_bytes[0].is_ascii_lowercase()).then_some("ancillary"),
            (kind_bytes[1].is_ascii_lowercase()).then_some("private"),
            (kind_bytes[3].is_ascii_lowercase()).then_some("safe-to-copy"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let description = if flags.is_empty() {
            desc.to_string()
        } else {
            format!("{desc} [{}]", flags.join(", "))
        };
        r.segments.push(Segment {
            offset: o as u64,
            length: total as u64,
            kind: kind.clone(),
            description,
            critical,
            crc_ok: Some(crc_ok),
            preview: png_preview(kind_bytes, data),
        });
        o += total;
        if kind == "IEND" {
            seen_iend = true;
        }
    }
    if o < bytes.len() {
        r.trailing_bytes = (bytes.len() - o) as u64;
        r.warnings.push(format!(
            "{} byte(s) after IEND — trailing data is invisible to normal readers",
            bytes.len() - o
        ));
    }
}

// ---------------------------------------------------------------------------
// JPEG
// ---------------------------------------------------------------------------

fn jpeg_seg_name(marker: u8, data: &[u8]) -> (String, &'static str, Option<String>) {
    match marker {
        0xD8 => ("SOI".into(), "start of image", None),
        0xD9 => ("EOI".into(), "end of image", None),
        0xFE => {
            let t: String = data.iter().take(60).map(|&b| b as char).collect();
            ("COM".into(), "comment", Some(t))
        }
        0xDB => ("DQT".into(), "quantization tables", None),
        0xC4 => ("DHT".into(), "huffman tables", None),
        0xDD => (
            "DRI".into(),
            "restart interval",
            data.get(..2).map(|b| {
                format!("every {} MCU", u16::from_be_bytes([b[0], b[1]]))
            }),
        ),
        0xDA => ("SOS".into(), "start of scan (image data follows)", None),
        0xDC => ("DNL".into(), "define number of lines", None),
        0xE0 => {
            if data.starts_with(b"JFIF\0") {
                ("APP0".into(), "JFIF header", Some(format!("JFIF {}.{:02}", data[5], data[6])))
            } else if data.starts_with(b"JFXX\0") {
                ("APP0".into(), "JFIF extension (thumbnail)", None)
            } else {
                ("APP0".into(), "application segment 0", None)
            }
        }
        0xE1 => {
            if data.starts_with(b"Exif\0\0") {
                ("APP1".into(), "EXIF metadata", None)
            } else if data.starts_with(b"http://ns.adobe.com/xap/1.0/\0") {
                ("APP1".into(), "XMP metadata", None)
            } else {
                ("APP1".into(), "application segment 1", None)
            }
        }
        0xE2 => {
            if data.starts_with(b"ICC_PROFILE\0") {
                let seq = data.get(12).copied().unwrap_or(0);
                let cnt = data.get(13).copied().unwrap_or(0);
                ("APP2".into(), "ICC color profile", Some(format!("part {seq}/{cnt}")))
            } else {
                ("APP2".into(), "application segment 2", None)
            }
        }
        0xED => {
            if data.starts_with(b"Photoshop 3.0\0") || data.starts_with(b"8BIM") {
                ("APP13".into(), "Photoshop IRB (may contain IPTC)", None)
            } else {
                ("APP13".into(), "application segment 13", None)
            }
        }
        0xEE => ("APP14".into(), if data.starts_with(b"Adobe") { "Adobe header" } else { "application segment 14" }, None),
        m @ (0xE3..=0xEC | 0xEF) => (format!("APP{}", m - 0xE0), "application segment", None),
        m @ (0xC0..=0xCF) if !matches!(m, 0xC4 | 0xC8 | 0xCC) => {
            if data.len() >= 6 {
                let h = u16::from_be_bytes([data[1], data[2]]);
                let w = u16::from_be_bytes([data[3], data[4]]);
                let name = match m {
                    0xC0 => "SOF0 (baseline DCT)",
                    0xC1 => "SOF1 (extended sequential)",
                    0xC2 => "SOF2 (progressive)",
                    0xC3 => "SOF3 (lossless)",
                    _ => "SOF (other coding)",
                };
                (
                    format!("SOF{m:X}"),
                    name,
                    Some(format!("{w}x{h}, {}-bit, {} components", data[0], data[5])),
                )
            } else {
                (format!("SOF{m:X}"), "start of frame", None)
            }
        }
        m => (format!("0xFF{m:02X}"), "other marker", None),
    }
}

fn jpeg_segments(bytes: &[u8], r: &mut StructureReport) {
    let mut o = 0usize;
    let mut saw_eoi = false;
    let mut seg_idx = 0usize;
    while o + 1 < bytes.len() && !saw_eoi {
        if bytes[o] != 0xFF {
            r.warnings.push(format!("garbage byte before marker at offset {o}"));
            o += 1;
            continue;
        }
        while o < bytes.len() && bytes[o] == 0xFF {
            o += 1;
        }
        if o >= bytes.len() {
            break;
        }
        let marker = bytes[o];
        let marker_off = o - 1;
        o += 1;
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue; // standalone
        }
        if marker == 0xD9 {
            r.segments.push(Segment {
                offset: marker_off as u64,
                length: 2,
                kind: "EOI".into(),
                description: "end of image".into(),
                critical: true,
                crc_ok: None,
                preview: None,
            });
            saw_eoi = true;
            break;
        }
        if marker == 0xD8 {
            r.segments.push(Segment {
                offset: marker_off as u64,
                length: 2,
                kind: "SOI".into(),
                description: "start of image".into(),
                critical: true,
                crc_ok: None,
                preview: None,
            });
            continue;
        }
        if o + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[o], bytes[o + 1]]) as usize;
        if seg_len < 2 || o + seg_len > bytes.len() {
            r.warnings.push(format!("marker 0xFF{marker:02X} @ {marker_off} runs past EOF"));
            break;
        }
        let data = &bytes[o + 2..o + seg_len];
        let (kind, desc, preview) = jpeg_seg_name(marker, data);
        let critical = matches!(marker, 0xDB | 0xC4 | 0xDA | 0xDC) || (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        r.segments.push(Segment {
            offset: marker_off as u64,
            length: (2 + seg_len) as u64,
            kind,
            description: desc.into(),
            critical,
            crc_ok: None,
            preview,
        });
        o += seg_len;
        seg_idx += 1;

        if marker == 0xDA {
            // Compressed scan data runs until the next real marker.
            let scan_start = o;
            while o + 1 < bytes.len() {
                if bytes[o] == 0xFF {
                    let next = bytes[o + 1];
                    if next == 0x00 || (0xD0..=0xD7).contains(&next) {
                        o += 2;
                        continue;
                    }
                    break; // real marker
                }
                o += 1;
            }
            if o > scan_start {
                r.segments.push(Segment {
                    offset: scan_start as u64,
                    length: (o - scan_start) as u64,
                    kind: "DATA".into(),
                    description: "compressed scan data".into(),
                    critical: true,
                    crc_ok: None,
                    preview: None,
                });
            }
        }
    }
    if !saw_eoi {
        r.warnings.push("no EOI marker found (truncated JPEG)".into());
    }
    if saw_eoi && o < bytes.len() {
        r.trailing_bytes = (bytes.len() - o) as u64;
        r.warnings.push(format!(
            "{} byte(s) after EOI — trailing data is invisible to normal readers",
            bytes.len() - o
        ));
    }
    let _ = seg_idx;
}

// ---------------------------------------------------------------------------
// WebP (RIFF)
// ---------------------------------------------------------------------------

fn webp_segments(bytes: &[u8], r: &mut StructureReport) {
    let riff_len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as u64 + 8;
    if riff_len != bytes.len() as u64 {
        r.warnings.push(format!(
            "RIFF declares {} bytes but file is {} ({} extra/missing)",
            riff_len,
            bytes.len(),
            bytes.len() as i64 - riff_len as i64
        ));
    }
    r.segments.push(Segment {
        offset: 0,
        length: 12,
        kind: "RIFF".into(),
        description: "RIFF container header (WEBP)".into(),
        critical: true,
        crc_ok: None,
        preview: None,
    });
    let mut o = 12usize;
    while o + 8 <= bytes.len() {
        let fourcc = String::from_utf8_lossy(&bytes[o..o + 4]).to_string();
        let size = u32::from_le_bytes(bytes[o + 4..o + 8].try_into().unwrap()) as usize;
        let desc = match fourcc.as_str() {
            "VP8 " => "lossy image bitstream",
            "VP8L" => "lossless image bitstream",
            "VP8X" => "extended features (alpha/EXIF/XMP/anim flags)",
            "ICCP" => "ICC color profile",
            "EXIF" => "EXIF metadata",
            "XMP " => "XMP metadata",
            "ANIM" => "animation parameters",
            "ANMF" => "animation frame",
            "ALPH" => "alpha channel",
            _ => "unknown chunk",
        };
        r.segments.push(Segment {
            offset: o as u64,
            length: (8 + size + (size & 1)) as u64,
            kind: fourcc.trim_end().to_string(),
            description: desc.into(),
            critical: matches!(fourcc.as_str(), "VP8 " | "VP8L" | "VP8X"),
            crc_ok: None,
            preview: None,
        });
        o += 8 + size + (size & 1);
    }
    if o < bytes.len() {
        r.trailing_bytes = (bytes.len() - o) as u64;
        r.warnings.push(format!("{} trailing byte(s) after last chunk", bytes.len() - o));
    }
}

// ---------------------------------------------------------------------------
// GIF
// ---------------------------------------------------------------------------

fn gif_segments(bytes: &[u8], r: &mut StructureReport) {
    r.segments.push(Segment {
        offset: 0,
        length: 13,
        kind: "HEADER".into(),
        description: format!("{} + logical screen descriptor", String::from_utf8_lossy(&bytes[0..6])),
        critical: true,
        crc_ok: None,
        preview: None,
    });
    let packed = bytes[10];
    let gct_bytes = if packed & 0x80 != 0 { 3usize << ((packed & 7) + 1) } else { 0 };
    let mut o = 13;
    if gct_bytes > 0 {
        r.segments.push(Segment {
            offset: o as u64,
            length: gct_bytes as u64,
            kind: "GCT".into(),
            description: "global color table".into(),
            critical: true,
            crc_ok: None,
            preview: None,
        });
        o += gct_bytes;
    }
    let mut img = 0u32;
    while o < bytes.len() {
        match bytes[o] {
            0x3B => {
                r.segments.push(Segment {
                    offset: o as u64,
                    length: 1,
                    kind: "TRAILER".into(),
                    description: "end of GIF".into(),
                    critical: true,
                    crc_ok: None,
                    preview: None,
                });
                o += 1;
                if o < bytes.len() {
                    r.trailing_bytes = (bytes.len() - o) as u64;
                    r.warnings.push(format!("{} byte(s) after GIF trailer", bytes.len() - o));
                }
                return;
            }
            0x2C => {
                img += 1;
                let start = o;
                if o + 10 > bytes.len() {
                    r.warnings.push("truncated image descriptor".into());
                    return;
                }
                let interlaced = bytes[o + 9] & 0x40 != 0;
                let lct = bytes[o + 9] & 0x80 != 0;
                let lct_bytes = if lct { 3usize << ((bytes[o + 9] & 7) + 1) } else { 0 };
                o += 10 + lct_bytes;
                // LZW min code + sub-blocks
                o += 1;
                while o < bytes.len() {
                    let n = bytes[o] as usize;
                    o += 1;
                    if n == 0 {
                        break;
                    }
                    o += n;
                }
                r.segments.push(Segment {
                    offset: start as u64,
                    length: (o - start) as u64,
                    kind: format!("IMAGE #{img}"),
                    description: if interlaced { "image data (interlaced LZW)" } else { "image data (LZW)" }.into(),
                    critical: true,
                    crc_ok: None,
                    preview: None,
                });
            }
            0x21 => {
                let start = o;
                let label = bytes.get(o + 1).copied().unwrap_or(0);
                let name = match label {
                    0xF9 => "graphic control extension (delay/disposal/transparency)",
                    0xFF => "application extension (e.g. NETSCAPE loop)",
                    0xFE => "comment",
                    0x01 => "plain text",
                    _ => "extension block",
                };
                let preview = if label == 0xFE {
                    Some(format!(
                        "\"{}\"",
                        bytes[o + 3..].iter().take(40).map(|&b| b as char).collect::<String>()
                    ))
                } else {
                    None
                };
                o += 2;
                while o < bytes.len() {
                    let n = bytes[o] as usize;
                    o += 1;
                    if n == 0 {
                        break;
                    }
                    o += n;
                }
                r.segments.push(Segment {
                    offset: start as u64,
                    length: (o - start) as u64,
                    kind: format!("EXT 0x{label:02X}"),
                    description: name.into(),
                    critical: false,
                    crc_ok: None,
                    preview,
                });
            }
            b => {
                r.warnings.push(format!("unexpected byte 0x{b:02X} at offset {o} — structure walk stopped"));
                r.trailing_bytes = (bytes.len() - o) as u64;
                return;
            }
        }
    }
    r.warnings.push("no GIF trailer (0x3B) found".into());
}

// ---------------------------------------------------------------------------
// TIFF
// ---------------------------------------------------------------------------

fn tiff_segments(bytes: &[u8], r: &mut StructureReport) {
    let little = bytes.starts_with(b"II");
    let rd16 = |o: usize| -> Option<u16> {
        let b = bytes.get(o..o + 2)?;
        Some(if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let rd32 = |o: usize| -> Option<u32> {
        let b = bytes.get(o..o + 4)?;
        Some(if little {
            u32::from_le_bytes(b.try_into().ok()?)
        } else {
            u32::from_be_bytes(b.try_into().ok()?)
        })
    };
    r.segments.push(Segment {
        offset: 0,
        length: 8,
        kind: "HEADER".into(),
        description: format!("TIFF header ({} endian)", if little { "little" } else { "big" }),
        critical: true,
        crc_ok: None,
        preview: None,
    });
    let mut off = match rd32(4) {
        Some(v) if v as usize <= bytes.len() => v as usize,
        _ => {
            r.warnings.push("invalid IFD0 offset".into());
            return;
        }
    };
    // Pointer tags that link to sub-IFDs.
    const SUBIFD_TAGS: &[(u16, &str)] = &[
        (0x8769, "Exif IFD"),
        (0x8825, "GPS IFD"),
        (0xA005, "Interop IFD"),
    ];
    let mut ifd_idx = 0usize;
    let mut guard = 0;
    while off != 0 && off + 2 <= bytes.len() && guard < 64 {
        guard += 1;
        let count = rd16(off).unwrap_or(0) as usize;
        let table_end = off + 2 + count * 12 + 4;
        if table_end > bytes.len() {
            r.warnings.push(format!("IFD{ifd_idx} @ {off} runs past EOF"));
            return;
        }
        r.segments.push(Segment {
            offset: off as u64,
            length: (table_end - off) as u64,
            kind: format!("IFD{ifd_idx}"),
            description: if ifd_idx == 0 {
                format!("primary image directory — {count} entries")
            } else {
                format!("image directory (usually thumbnail) — {count} entries")
            },
            critical: true,
            crc_ok: None,
            preview: None,
        });
        // Scan entries for sub-IFD pointers and strip/tile data ranges.
        for e in 0..count {
            let eo = off + 2 + e * 12;
            let Some(tag) = rd16(eo) else { continue };
            if let Some((_, name)) = SUBIFD_TAGS.iter().find(|(t, _)| *t == tag) {
                if let Some(sub) = rd32(eo + 8) {
                    let s = sub as usize;
                    if s + 2 <= bytes.len() {
                        let n = rd16(s).unwrap_or(0) as usize;
                        let end = (s + 2 + n * 12 + 4).min(bytes.len());
                        r.segments.push(Segment {
                            offset: s as u64,
                            length: (end - s) as u64,
                            kind: name.to_string().replace(' ', "").to_uppercase(),
                            description: format!("{name} — {n} entries"),
                            critical: false,
                            crc_ok: None,
                            preview: None,
                        });
                    }
                }
            }
        }
        off = rd32(off + 2 + count * 12).unwrap_or(0) as usize;
        ifd_idx += 1;
    }
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

fn pdf_segments(bytes: &[u8], r: &mut StructureReport) {
    r.segments.push(Segment {
        offset: 0,
        length: 8,
        kind: "HEADER".into(),
        description: "PDF header + binary comment".into(),
        critical: true,
        crc_ok: None,
        preview: Some(
            bytes[..bytes.len().min(8)]
                .iter()
                .map(|&b| b as char)
                .collect(),
        ),
    });
    match lopdf::Document::load_mem(bytes) {
        Ok(doc) => {
            r.segments.push(Segment {
                offset: 0,
                length: 0,
                kind: "OBJECTS".into(),
                description: format!("{} objects in xref tables", doc.objects.len()),
                critical: true,
                crc_ok: None,
                preview: None,
            });
            if bytes[..bytes.len().min(4096)]
                .windows(10)
                .any(|w| w == b"Linearized")
            {
                r.segments.push(Segment {
                    offset: 0,
                    length: 0,
                    kind: "LINEARIZED".into(),
                    description: "linearized (fast web view) document".into(),
                    critical: false,
                    crc_ok: None,
                    preview: None,
                });
            }
            if doc.encryption_state.is_some() {
                r.segments.push(Segment {
                    offset: 0,
                    length: 0,
                    kind: "ENCRYPT".into(),
                    description: "encryption dictionary present".into(),
                    critical: false,
                    crc_ok: None,
                    preview: None,
                });
            }
            let keys: Vec<String> = doc
                .trailer
                .iter()
                .map(|(k, _)| String::from_utf8_lossy(k).to_string())
                .collect();
            r.segments.push(Segment {
                offset: 0,
                length: 0,
                kind: "TRAILER".into(),
                description: "document trailer".into(),
                critical: true,
                crc_ok: None,
                preview: Some(format!("keys: {}", keys.join(", "))),
            });
        }
        Err(e) => {
            r.warnings.push(format!("lopdf could not parse: {e}"));
        }
    }
    // Data after the last %%EOF (incremental updates end with one).
    if let Some(pos) = bytes
        .windows(5)
        .rposition(|w| w == b"%%EOF")
    {
        let end = pos + 5;
        let rest = &bytes[end..];
        let non_ws = rest.iter().filter(|b| !b.is_ascii_whitespace()).count();
        if non_ws > 0 {
            r.trailing_bytes = non_ws as u64;
            r.warnings.push(format!(
                "{non_ws} non-whitespace byte(s) after the final %%EOF"
            ));
        }
    }
}
