//! XMP packet writes (`xmp.packet`) for JPEG and WebP.
//!
//! - JPEG: replace the APP1 `http://ns.adobe.com/xap/1.0/` segment, or
//!   insert a new one right after the last APPn header segment.
//! - WebP: replace the `XMP ` RIFF chunk or append one; img-parts'
//!   encoder rebuilds the VP8X feature flags from the chunk list, so the
//!   XMP flag stays consistent automatically.
//!
//! (PNG uses the `XML:com.adobe.xmp` iTXt keyword — handled inside the
//! PNG text provider; PDF is a metadata stream handled in the PDF provider.)

use img_parts::jpeg::{Jpeg, JpegSegment};
use img_parts::riff::RiffContent;
use img_parts::webp::{WebP, CHUNK_XMP};
use img_parts::Bytes;

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};

const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\x00";
const JPEG_APP1: u8 = 0xE1;

/// Read the embedded XMP packet, when present, as an `xmp.packet` field.
/// PNG's packet is read via the iTXt text provider instead.
pub fn read_image_xmp(kind: FileKind, bytes: &[u8]) -> Option<crate::model::MetaField> {
    let packet: Option<String> = match kind {
        FileKind::Jpeg => Jpeg::from_bytes(Bytes::from(bytes.to_vec()))
            .ok()
            .and_then(|img| {
                img.segments()
                    .iter()
                    .find(|s| s.marker() == JPEG_APP1 && s.contents().starts_with(XMP_HEADER))
                    .map(|s| {
                        String::from_utf8_lossy(&s.contents()[XMP_HEADER.len()..]).to_string()
                    })
            }),
        FileKind::WebP => WebP::from_bytes(Bytes::from(bytes.to_vec()))
            .ok()
            .and_then(|img| {
                img.chunks()
                    .iter()
                    .find(|c| c.id() == CHUNK_XMP)
                    .and_then(|c| c.content().data())
                    .map(|d| String::from_utf8_lossy(d).to_string())
            }),
        _ => None,
    };
    let packet = packet?;
    Some(crate::model::MetaField {
        key: "xmp.packet".into(),
        namespace: "xmp".into(),
        label: "XMP Packet".into(),
        value: Some(packet),
        raw: None,
        writable: true,
        value_kind: crate::model::ValueKind::Raw,
        description: Some("Raw XMP metadata packet embedded in the file.".into()),
        example: None,
        exif_ifd: None,
    })
}

fn corrupt(e: img_parts::Error) -> MetaError {
    MetaError::new(ErrorCode::CorruptFile, format!("container parse: {e}"))
}

fn enc_err(e: std::io::Error) -> MetaError {
    MetaError::new(ErrorCode::WriteFailed, format!("container encode: {e}"))
}

/// Write (or remove) the XMP packet in `bytes`. `value = Some(xml)`
/// replaces/creates the packet, `None` strips it. Returns the new bytes
/// and a short note (e.g. "inserted APP1 XMP").
pub fn apply_image_xmp(
    kind: FileKind,
    bytes: &[u8],
    value: Option<&str>,
) -> Result<(Vec<u8>, String)> {
    match kind {
        FileKind::Jpeg => jpeg_xmp(bytes, value),
        FileKind::WebP => webp_xmp(bytes, value),
        other => Err(MetaError::new(
            ErrorCode::FieldNotWritable,
            format!("xmp.packet is not supported for {} files", other.as_str()),
        )),
    }
}

fn jpeg_xmp(bytes: &[u8], value: Option<&str>) -> Result<(Vec<u8>, String)> {
    let mut img = Jpeg::from_bytes(Bytes::from(bytes.to_vec())).map_err(corrupt)?;

    // Existing XMP packet segment (APP1 with the XMP namespace header).
    let idx = img
        .segments()
        .iter()
        .position(|s| s.marker() == JPEG_APP1 && s.contents().starts_with(XMP_HEADER));

    let note = match (idx, value) {
        (Some(i), Some(xml)) => {
            let mut c = Vec::with_capacity(XMP_HEADER.len() + xml.len());
            c.extend_from_slice(XMP_HEADER);
            c.extend_from_slice(xml.as_bytes());
            img.segments_mut()[i] = JpegSegment::new_with_contents(JPEG_APP1, Bytes::from(c));
            "replaced APP1 XMP packet"
        }
        (Some(i), None) => {
            img.segments_mut().remove(i);
            "removed APP1 XMP packet"
        }
        (None, Some(xml)) => {
            let mut c = Vec::with_capacity(XMP_HEADER.len() + xml.len());
            c.extend_from_slice(XMP_HEADER);
            c.extend_from_slice(xml.as_bytes());
            let seg = JpegSegment::new_with_contents(JPEG_APP1, Bytes::from(c));
            // Sit after the last APPn header segment so the packet precedes
            // tables and scan data, like reference encoders do.
            let pos = img
                .segments()
                .iter()
                .position(|s| !(0xE0..=0xEF).contains(&s.marker()))
                .unwrap_or_else(|| img.segments().len());
            img.segments_mut().insert(pos, seg);
            "inserted APP1 XMP packet"
        }
        (None, None) => "no XMP packet present",
    };

    let mut out = Vec::new();
    img.encoder().write_to(&mut out).map_err(enc_err)?;
    Ok((out, note.to_string()))
}

fn webp_xmp(bytes: &[u8], value: Option<&str>) -> Result<(Vec<u8>, String)> {
    let mut img = WebP::from_bytes(Bytes::from(bytes.to_vec())).map_err(corrupt)?;

    let had = img.chunks().iter().any(|c| c.id() == CHUNK_XMP);
    let note = match value {
        Some(xml) => {
            let data = Bytes::from(xml.as_bytes().to_vec());
            match img.chunks_mut().iter_mut().find(|c| c.id() == CHUNK_XMP) {
                Some(c) => *c.content_mut() = RiffContent::Data(data),
                None => img.chunks_mut().push(img_parts::riff::RiffChunk::new(
                    CHUNK_XMP,
                    RiffContent::Data(data),
                )),
            }
            if had { "replaced XMP chunk" } else { "added XMP chunk" }
        }
        None => {
            img.chunks_mut().retain(|c| c.id() != CHUNK_XMP);
            if had { "removed XMP chunk" } else { "no XMP chunk present" }
        }
    };

    let mut out = Vec::new();
    img.encoder().write_to(&mut out).map_err(enc_err)?;
    Ok((out, note.to_string()))
}
