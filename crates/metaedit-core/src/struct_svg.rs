//! Structural view of an SVG document: the XML prolog/DOCTYPE plus one
//! pseudo-segment per direct child of the root `<svg>` element — byte
//! offset, full byte span, element name as kind, and a truncated attribute
//! preview. Anything after `</svg>` is reported as `trailing_bytes`.

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::structure::{Segment, StructureReport};

/// (description, critical) for known root-child element names.
/// "Critical" = removing it visibly breaks the graphic; metadata-ish
/// elements are non-critical.
fn element_desc(name: &str) -> (&'static str, bool) {
    match name {
        "title" => ("document title", false),
        "desc" => ("document description", false),
        "metadata" => ("metadata block (RDF / Dublin Core)", false),
        "defs" => ("reusable element definitions", true),
        "g" => ("group of shapes", true),
        "svg" => ("nested svg viewport", true),
        "symbol" => ("reusable symbol", true),
        "use" => ("instance of a defined element", true),
        "switch" => ("conditional-processing branch", true),
        "image" => ("embedded raster image", true),
        "text" => ("text run", true),
        "a" => ("hyperlink", true),
        "style" => ("embedded CSS stylesheet", true),
        "script" => ("embedded script", false),
        "foreignObject" => ("embedded foreign content (often HTML)", true),
        "linearGradient" | "radialGradient" | "pattern" => ("paint server", true),
        "filter" => ("filter effect chain", true),
        "clipPath" | "mask" | "marker" | "view" => ("declarative helper", true),
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" => ("shape", true),
        "animate" | "animateTransform" | "animateMotion" | "set" | "animateColor" => {
            ("animation", true)
        }
        _ => ("element", true),
    }
}

/// One-line, ≤60-char preview of a tag's attribute list.
fn preview_attrs(raw: &str) -> Option<String> {
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.is_empty() {
        None
    } else {
        let truncated: String = joined.chars().take(60).collect();
        Some(if joined.chars().count() > 60 {
            format!("{truncated}…")
        } else {
            truncated
        })
    }
}

fn push(
    r: &mut StructureReport,
    start: usize,
    end: usize,
    kind: &str,
    desc: &str,
    critical: bool,
    preview: Option<String>,
) {
    r.segments.push(Segment {
        offset: start as u64,
        length: (end - start) as u64,
        kind: kind.to_string(),
        description: desc.to_string(),
        critical,
        crc_ok: None,
        preview,
    });
}

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => {
            r.warnings
                .push("file is not valid UTF-8 — SVG must be text".into());
            return;
        }
    };
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = false;

    let mut depth = 0usize;
    let mut root_seen = false;
    let mut root_closed_end: Option<usize> = None;
    // Root element's (name, start offset, attr preview) — its segment is
    // emitted once the matching `</svg>` gives us the full span.
    let mut root: Option<(String, usize, Option<String>)> = None;
    let mut root_seg_idx = 0usize; // where the root segment must be inserted

    loop {
        let pos = reader.buffer_position() as usize;
        match reader.read_event() {
            Ok(Event::Decl(_)) => {
                let end = reader.buffer_position() as usize;
                push(r, pos, end, "DECL", "XML declaration", false, None);
            }
            Ok(Event::DocType(_)) => {
                let end = reader.buffer_position() as usize;
                push(
                    r,
                    pos,
                    end,
                    "DOCTYPE",
                    "document type declaration",
                    false,
                    None,
                );
            }
            Ok(Event::PI(_)) => {
                let end = reader.buffer_position() as usize;
                push(r, pos, end, "PI", "processing instruction", false, None);
            }
            Ok(Event::Comment(_)) => {
                let end = reader.buffer_position() as usize;
                push(r, pos, end, "COMMENT", "XML comment", false, None);
            }
            Ok(Event::Start(e)) => {
                if depth == 0 {
                    let name = e.name().as_ref().to_string();
                    if name != "svg" {
                        r.warnings
                            .push(format!("root element is <{name}>, expected <svg>"));
                    }
                    root = Some((name, pos, preview_attrs(e.attributes_raw())));
                    root_seg_idx = r.segments.len();
                    root_seen = true;
                    depth = 1;
                } else if depth == 1 {
                    // Direct child of the root: one segment, whole subtree.
                    let name = e.name().as_ref().to_string();
                    let preview = preview_attrs(e.attributes_raw());
                    match reader.read_to_end(e.name()) {
                        Ok(_) => {
                            let end = reader.buffer_position() as usize;
                            let (desc, crit) = element_desc(&name);
                            push(r, pos, end, &name, desc, crit, preview);
                        }
                        Err(err) => {
                            r.warnings.push(format!("XML error inside <{name}>: {err}"));
                            break;
                        }
                    }
                } else {
                    depth += 1;
                }
            }
            Ok(Event::Empty(e)) => {
                let name = e.name().as_ref().to_string();
                let end = reader.buffer_position() as usize;
                if depth == 0 {
                    if name != "svg" {
                        r.warnings
                            .push(format!("root element is <{name}>, expected <svg>"));
                    }
                    push(
                        r,
                        pos,
                        end,
                        &name,
                        "root element (self-closing — no content)",
                        true,
                        preview_attrs(e.attributes_raw()),
                    );
                    root_seen = true;
                    root_closed_end = Some(end);
                    break;
                } else if depth == 1 {
                    let (desc, crit) = element_desc(&name);
                    push(
                        r,
                        pos,
                        end,
                        &name,
                        desc,
                        crit,
                        preview_attrs(e.attributes_raw()),
                    );
                }
            }
            Ok(Event::End(_)) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    let end = reader.buffer_position() as usize;
                    if let Some((name, start, preview)) = root.take() {
                        r.segments.insert(
                            root_seg_idx,
                            Segment {
                                offset: start as u64,
                                length: (end - start) as u64,
                                kind: name,
                                description: "root element".into(),
                                critical: true,
                                crc_ok: None,
                                preview,
                            },
                        );
                    }
                    root_closed_end = Some(end);
                    break;
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                r.warnings
                    .push(format!("XML parse error at byte {pos}: {err}"));
                break;
            }
            _ => {} // Text / CData: ignored
        }
    }

    if !root_seen {
        r.warnings
            .push("no root element found — not an SVG document".into());
    } else if root_closed_end.is_none() {
        r.warnings
            .push("document ended before the root element closed".into());
    }
    if let Some(end) = root_closed_end {
        if end < bytes.len() {
            r.trailing_bytes = (bytes.len() - end) as u64;
            r.warnings.push(format!(
                "{} byte(s) after the root element — trailing data is invisible to normal readers",
                bytes.len() - end
            ));
        }
    }
}
