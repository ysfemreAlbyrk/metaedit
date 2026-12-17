//! PNG textual metadata: tEXt / iTXt / zTXt chunks.

use img_parts::png::{Png, PngChunk};
use img_parts::Bytes;

use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField, ValueKind};

const CHUNK_TEXT: [u8; 4] = *b"tEXt";
const CHUNK_ITXT: [u8; 4] = *b"iTXt";
const CHUNK_ZTXT: [u8; 4] = *b"zTXt";
const CHUNK_IEND: [u8; 4] = *b"IEND";

/// The registered iTXt keyword carrying an embedded XMP packet.
const XMP_KEYWORD: &str = "XML:com.adobe.xmp";

/// key -> registered PNG keyword.
fn keyword_for_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "png.title" => "Title",
        "png.author" => "Author",
        "png.description" => "Description",
        "png.copyright" => "Copyright",
        "png.creation_time" => "Creation Time",
        "png.software" => "Software",
        "png.disclaimer" => "Disclaimer",
        "png.warning" => "Warning",
        "png.source" => "Source",
        "png.comment" => "Comment",
        _ => return None,
    })
}

fn key_for_keyword(keyword: &str) -> String {
    if keyword == XMP_KEYWORD {
        return "xmp.packet".to_string();
    }
    crate::schema::all_fields()
        .iter()
        .find(|s| s.key.starts_with("png.") && keyword_for_key(s.key) == Some(keyword))
        .map(|s| s.key.to_string())
        .unwrap_or_else(|| {
            format!(
                "png.{}",
                keyword.to_ascii_lowercase().replace(' ', "_")
            )
        })
}

fn parse_text_chunk(contents: &[u8]) -> Option<(String, String)> {
    let nul = contents.iter().position(|&b| b == 0)?;
    let keyword = String::from_utf8_lossy(&contents[..nul]).to_string();
    let text = contents[nul + 1..]
        .iter()
        .map(|&b| b as char)
        .collect::<String>(); // latin-1
    Some((keyword, text))
}

fn parse_itxt_chunk(contents: &[u8]) -> Option<(String, String)> {
    // keyword \0 comp_flag comp_method lang \0 transkw \0 utf8-text
    let mut pos = contents.iter().position(|&b| b == 0)?;
    let keyword = String::from_utf8_lossy(&contents[..pos]).to_string();
    let rest = &contents[pos + 1..];
    if rest.len() < 2 {
        return None;
    }
    pos = 2; // skip flag + method (we only read uncompressed iTXt)
    let lang_end = pos + rest[pos..].iter().position(|&b| b == 0)?;
    pos = lang_end + 1;
    let trans_end = pos + rest[pos..].iter().position(|&b| b == 0)?;
    pos = trans_end + 1;
    Some((
        keyword,
        String::from_utf8_lossy(&rest[pos..]).to_string(),
    ))
}

fn make_itxt(keyword: &str, text: &str) -> Bytes {
    let mut buf = Vec::with_capacity(keyword.len() + text.len() + 8);
    buf.extend_from_slice(keyword.as_bytes());
    buf.push(0);
    buf.push(0); // compression flag: uncompressed
    buf.push(0); // compression method
    buf.push(0); // empty language tag
    buf.push(0); // empty translated keyword
    buf.extend_from_slice(text.as_bytes());
    Bytes::from(buf)
}

fn chunk_keyword(chunk: &PngChunk) -> Option<String> {
    let c = chunk.contents();
    let nul = c.iter().position(|&b| b == 0)?;
    Some(String::from_utf8_lossy(&c[..nul]).to_string())
}

pub fn read_text(png: &Png) -> Vec<MetaField> {
    let mut out = Vec::new();
    for chunk in png.chunks() {
        let (kind, contents) = (chunk.kind(), chunk.contents());
        let parsed = match kind {
            CHUNK_TEXT => parse_text_chunk(contents),
            CHUNK_ITXT => parse_itxt_chunk(contents),
            CHUNK_ZTXT => chunk_keyword(chunk).map(|k| (k, "<compressed zTXt>".to_string())),
            _ => None,
        };
        if let Some((keyword, text)) = parsed {
            let key = key_for_keyword(&keyword);
            let spec = crate::schema::field_spec(&key);
            out.push(MetaField {
                key: key.clone(),
                namespace: "png".into(),
                label: spec
                    .map(|s| s.label.to_string())
                    .unwrap_or_else(|| format!("Text: {keyword}")),
                value: Some(text),
                raw: None,
                writable: spec.map(|s| s.writable).unwrap_or(false),
                value_kind: spec.map(|s| s.value_kind).unwrap_or(ValueKind::Raw),
                description: spec.map(|s| s.description.to_string()),
                example: spec.and_then(|s| s.example.map(|e| e.to_string())),
                exif_ifd: None,
            });
        }
    }
    out
}

pub fn apply_text(png: &mut Png, edits: &[FieldEdit]) -> Vec<FieldOutcome> {
    let mut outcomes = Vec::new();
    for edit in edits {
        // `xmp.packet` lives in an iTXt chunk with the registered
        // XMP keyword — same machinery as regular text fields.
        let keyword = if edit.key == "xmp.packet" {
            Some(XMP_KEYWORD)
        } else {
            keyword_for_key(&edit.key)
        };
        let Some(keyword) = keyword else {
            outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: edit.value.clone(),
                message: Some("unknown PNG text field".into()),
            });
            continue;
        };
        let old = png
            .chunks()
            .iter()
            .filter(|c| matches!(c.kind(), CHUNK_TEXT | CHUNK_ITXT | CHUNK_ZTXT))
            .find(|c| chunk_keyword(c).as_deref() == Some(keyword))
            .and_then(|c| match c.kind() {
                CHUNK_TEXT => parse_text_chunk(c.contents()).map(|p| p.1),
                CHUNK_ITXT => parse_itxt_chunk(c.contents()).map(|p| p.1),
                _ => None,
            });

        // Drop all chunks carrying this keyword.
        png.chunks_mut().retain(|c| {
            !(matches!(c.kind(), CHUNK_TEXT | CHUNK_ITXT | CHUNK_ZTXT)
                && chunk_keyword(c).as_deref() == Some(keyword))
        });

        match edit.value.as_deref() {
            None => outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Removed,
                old,
                new: None,
                message: None,
            }),
            Some(text) => {
                let chunk = PngChunk::new(CHUNK_ITXT, make_itxt(keyword, text));
                // before IEND
                let pos = png
                    .chunks()
                    .iter()
                    .position(|c| c.kind() == CHUNK_IEND)
                    .unwrap_or_else(|| png.chunks().len());
                png.chunks_mut().insert(pos, chunk);
                outcomes.push(FieldOutcome {
                    key: edit.key.clone(),
                    status: if old.as_deref() == Some(text) {
                        FieldStatus::Unchanged
                    } else {
                        FieldStatus::Applied
                    },
                    old,
                    new: Some(text.to_string()),
                    message: None,
                });
            }
        }
    }
    outcomes
}
