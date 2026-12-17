//! SVG metadata: `<title>`/`<desc>` root children + `dc:creator` in
//! `<metadata>`, plus the root element's `width`/`height`/`viewBox`
//! (read-only facts).
//!
//! SVG is user-editable XML text: reading uses a real XML tokeniser
//! (quick-xml) while writing is done as surgical text patches so the rest
//! of the document — whitespace, comments, attribute order — survives
//! byte-for-byte. `<title>`/`<desc>` are matched as *direct children of the
//! root element only*: the first such element wins, and titles nested in
//! `<g>`/`<defs>` are ignored (approximating the spec's "first direct
//! child" convention).

use std::ops::Range;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::schema;

// ---------------------------------------------------------------------------
// small shared helpers (same shape as the EPUB provider's)
// ---------------------------------------------------------------------------

/// Decode element inner markup to a display value: unwraps a wrapping CDATA
/// section, strips nested markup (`<rdf:li>x</rdf:li>` → `x`), then unescapes
/// entities and trims.
fn decode_text(raw: &str) -> String {
    let t = raw.trim();
    let body = if let Some(inner) = t
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
    {
        inner.to_string()
    } else if t.contains('<') {
        strip_markup(t)
    } else {
        t.to_string()
    };
    quick_xml::escape::unescape(&body)
        .map(|c| c.trim().to_string())
        .unwrap_or_else(|_| body.trim().to_string())
}

fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Escape a value for XML text content.
fn esc(v: &str) -> String {
    quick_xml::escape::escape(v).into_owned()
}

// ---------------------------------------------------------------------------
// document scan
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ElemSpan {
    /// `<x ...>..</x>` byte range (self-closing included).
    outer: Range<usize>,
    /// inner-text byte range (empty for self-closing elements).
    inner: Range<usize>,
}

#[derive(Default)]
struct SvgSpans {
    /// `<svg ...>` open-tag byte range (`<` through `>`).
    root_tag: Option<Range<usize>>,
    /// Byte offset just after `>` of the `<svg ...>` open tag.
    root_open_end: Option<usize>,
    /// `<svg .../>` span when the root is self-closing.
    root_empty: Option<Range<usize>>,
    /// Root attributes.
    width: Option<String>,
    height: Option<String>,
    viewbox: Option<String>,
    /// First direct-child `<title>` / `<desc>` of the root.
    title: Option<ElemSpan>,
    desc: Option<ElemSpan>,
    /// `<metadata>` direct child: open-tag end / self-closing span.
    meta_open_end: Option<usize>,
    meta_empty: Option<Range<usize>>,
    /// First `dc:creator` anywhere inside `<metadata>`.
    dc_creator: Option<ElemSpan>,
}

fn attr_value(e: &quick_xml::events::BytesStart<'_>, want: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        if a.key.as_ref() as &str == want {
            return a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .ok()
                .map(|v| v.into_owned());
        }
    }
    None
}

fn is_dc_name(qname: &str, local: &str) -> bool {
    qname == local || qname.starts_with("dc:")
}

fn locate_svg(text: &str) -> Result<SvgSpans> {
    locate_svg_mode(text, true)
}

/// Scan the document for the spans/facts we need. `strict` errors out on
/// malformed XML (needed before patching); lenient mode keeps whatever was
/// found before the error so `read` still shows partial fields.
fn locate_svg_mode(text: &str, strict: bool) -> Result<SvgSpans> {
    let mut s = SvgSpans::default();
    let mut reader = Reader::from_str(text);
    reader.config_mut().check_end_names = false;
    let mut depth = 0usize; // currently open elements
    let mut meta_at = 0usize; // depth at which <metadata> is open (0 = outside)
    loop {
        let pos = reader.buffer_position() as usize;
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = e.local_name().into_inner().to_string();
                if depth == 0 {
                    depth = 1;
                    if local == "svg" {
                        let end = reader.buffer_position() as usize;
                        s.root_tag = Some(pos..end);
                        s.root_open_end = Some(end);
                        s.width = attr_value(&e, "width");
                        s.height = attr_value(&e, "height");
                        s.viewbox = attr_value(&e, "viewBox");
                    }
                } else if meta_at == 0 && depth == 1 {
                    match local.as_str() {
                        "title" | "desc" => {
                            let slot = if local == "title" {
                                &mut s.title
                            } else {
                                &mut s.desc
                            };
                            if slot.is_none() {
                                match reader.read_to_end(e.name()) {
                                    Ok(inner) => {
                                        let end = reader.buffer_position() as usize;
                                        *slot = Some(ElemSpan {
                                            outer: pos..end,
                                            inner: inner.start as usize..inner.end as usize,
                                        });
                                    }
                                    Err(_) => break,
                                }
                            } else {
                                // Duplicate title/desc — skip its subtree.
                                let _ = reader.read_to_end(e.name());
                            }
                        }
                        "metadata" if s.meta_open_end.is_none() => {
                            s.meta_open_end = Some(reader.buffer_position() as usize);
                            meta_at = depth + 1;
                            depth += 1;
                        }
                        _ => {
                            // Anything else (shapes, <defs>, <g>…) can't hold
                            // a root-level field — swallow the whole subtree.
                            let _ = reader.read_to_end(e.name());
                        }
                    }
                } else if meta_at > 0 {
                    // Inside <metadata>: dc:creator may be nested in RDF.
                    if is_dc_name(e.name().as_ref(), &local)
                        && local == "creator"
                        && s.dc_creator.is_none()
                    {
                        match reader.read_to_end(e.name()) {
                            Ok(inner) => {
                                let end = reader.buffer_position() as usize;
                                s.dc_creator = Some(ElemSpan {
                                    outer: pos..end,
                                    inner: inner.start as usize..inner.end as usize,
                                });
                            }
                            Err(_) => break,
                        }
                    } else {
                        depth += 1;
                    }
                } else {
                    depth += 1;
                }
            }
            Ok(Event::Empty(e)) => {
                let local = e.local_name().into_inner().to_string();
                let end = reader.buffer_position() as usize;
                if depth == 0 {
                    if local == "svg" {
                        s.root_empty = Some(pos..end);
                        s.root_tag = Some(pos..end);
                        s.width = attr_value(&e, "width");
                        s.height = attr_value(&e, "height");
                        s.viewbox = attr_value(&e, "viewBox");
                    }
                } else if meta_at == 0 && depth == 1 {
                    match local.as_str() {
                        "title" if s.title.is_none() => {
                            s.title = Some(ElemSpan {
                                outer: pos..end,
                                inner: end..end,
                            });
                        }
                        "desc" if s.desc.is_none() => {
                            s.desc = Some(ElemSpan {
                                outer: pos..end,
                                inner: end..end,
                            });
                        }
                        "metadata" if s.meta_open_end.is_none() && s.meta_empty.is_none() => {
                            s.meta_empty = Some(pos..end)
                        }
                        _ => {}
                    }
                } else if meta_at > 0
                    && is_dc_name(e.name().as_ref(), &local)
                    && local == "creator"
                    && s.dc_creator.is_none()
                {
                    s.dc_creator = Some(ElemSpan {
                        outer: pos..end,
                        inner: end..end,
                    });
                }
            }
            Ok(Event::End(e)) => {
                if meta_at > 0 && depth == meta_at && e.local_name().into_inner() == "metadata" {
                    meta_at = 0;
                }
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break; // root closed — ignore trailing siblings
                }
            }
            Ok(Event::Eof) => break,
            Err(err) => {
                if strict {
                    return Err(MetaError::new(
                        ErrorCode::CorruptFile,
                        format!("malformed SVG/XML at byte {pos}: {err}"),
                    ));
                }
                break;
            }
            _ => {}
        }
    }
    Ok(s)
}

// ---------------------------------------------------------------------------
// patching
// ---------------------------------------------------------------------------

/// Byte offset where a new root child can be inserted — right after the
/// `<svg ...>` open tag. Expands a self-closing `<svg .../>` in place.
fn ensure_open_root(xml: &mut String, s: &SvgSpans) -> Result<usize> {
    if let Some(r) = &s.root_empty {
        // `<svg .../>` → `<svg ...></svg>`; the `/>` is always contiguous.
        let open = xml[r.start..r.end - 2].to_string();
        xml.replace_range(r.clone(), &format!("{open}></svg>"));
        return Ok(r.end - 1);
    }
    s.root_open_end
        .ok_or_else(|| MetaError::new(ErrorCode::CorruptFile, "no <svg> root element found"))
}

fn outcome(
    edit: &FieldEdit,
    status: FieldStatus,
    old: Option<String>,
    message: Option<String>,
) -> FieldOutcome {
    FieldOutcome {
        key: edit.key.clone(),
        status,
        old,
        new: edit.value.clone(),
        message,
    }
}

/// Patch `<title>`/`<desc>`: replace inner text, remove the element, or
/// insert it at the canonical position (title first, desc after title).
fn patch_leaf(
    xml: &mut String,
    s: &SvgSpans,
    tag: &str,
    existing: Option<&ElemSpan>,
    edit: &FieldEdit,
) -> Result<FieldOutcome> {
    let old = existing.map(|el| decode_text(&xml[el.inner.clone()]));
    let Some(v) = edit.value.as_ref() else {
        if let Some(el) = existing {
            let r = el.outer.clone();
            xml.replace_range(r, "");
        }
        return Ok(outcome(edit, FieldStatus::Removed, old, None));
    };
    if old.as_deref() == Some(v.as_str()) {
        return Ok(outcome(edit, FieldStatus::Unchanged, old, None));
    }
    if let Some(el) = existing {
        let inner = el.inner.clone();
        xml.replace_range(inner, &esc(v));
    } else {
        // Canonical order: <title> then <desc> then everything else.
        let pos = match tag {
            "desc" => match &s.title {
                Some(t) => t.outer.end,
                None => ensure_open_root(xml, s)?,
            },
            _ => ensure_open_root(xml, s)?,
        };
        xml.insert_str(pos, &format!("<{tag}>{}</{tag}>", esc(v)));
    }
    Ok(outcome(edit, FieldStatus::Applied, old, None))
}

/// Locate `name="value"` inside a tag's text: returns
/// (name_start, value_start, value_end) as offsets within `tag`.
fn find_attr(tag: &str, name: &str) -> Option<(usize, usize, usize)> {
    let tb = tag.as_bytes();
    let nb = name.as_bytes();
    let mut i = 0usize;
    while i + nb.len() <= tb.len() {
        if &tb[i..i + nb.len()] == nb && i > 0 && tb[i - 1].is_ascii_whitespace() {
            let mut j = i + nb.len();
            while j < tb.len() && tb[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < tb.len() && tb[j] == b'=' {
                j += 1;
                while j < tb.len() && tb[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < tb.len() && (tb[j] == b'"' || tb[j] == b'\'') {
                    let q = tb[j];
                    let vs = j + 1;
                    let mut ve = vs;
                    while ve < tb.len() && tb[ve] != q {
                        ve += 1;
                    }
                    if ve < tb.len() {
                        return Some((i, vs, ve));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Patch a root `<svg>` attribute (width/height/viewBox): rewrite the quoted
/// value, drop the attribute, or insert it before `>`/`/>`.
fn patch_root_attr(
    xml: &mut String,
    s: &SvgSpans,
    attr: &str,
    old: Option<String>,
    edit: &FieldEdit,
) -> Result<FieldOutcome> {
    let Some(tag_range) = s.root_tag.clone() else {
        return Ok(outcome(
            edit,
            FieldStatus::Failed,
            old,
            Some("no <svg> root element found".into()),
        ));
    };
    if old.as_deref() == edit.value.as_deref() {
        return Ok(outcome(edit, FieldStatus::Unchanged, old, None));
    }
    let tag = xml[tag_range.clone()].to_string();
    let found = find_attr(&tag, attr);
    match (edit.value.as_ref(), found) {
        (None, Some((name_start, _, ve))) => {
            // Remove ` name="…"` including its leading whitespace.
            let start = tag_range.start + name_start - 1;
            let end = tag_range.start + ve + 1; // past closing quote
            xml.replace_range(start..end, "");
            Ok(outcome(edit, FieldStatus::Removed, old, None))
        }
        (None, None) => Ok(outcome(edit, FieldStatus::Unchanged, old, None)),
        (Some(v), Some((_, vs, ve))) => {
            let range = tag_range.start + vs..tag_range.start + ve;
            xml.replace_range(range, &esc(v));
            Ok(outcome(edit, FieldStatus::Applied, old, None))
        }
        (Some(v), None) => {
            // Insert before `>` (or `/>` for a self-closing root).
            let insert = tag_range.end
                - if xml[..tag_range.end].ends_with("/>") { 2 } else { 1 };
            xml.insert_str(insert, &format!(" {attr}=\"{}\"", esc(v)));
            Ok(outcome(edit, FieldStatus::Applied, old, None))
        }
    }
}

/// Patch `dc:creator` inside `<metadata>`; creates a minimal metadata block
/// when the document lacks one entirely.
fn patch_creator(xml: &mut String, s: &SvgSpans, edit: &FieldEdit) -> Result<FieldOutcome> {
    let old = s
        .dc_creator
        .as_ref()
        .map(|el| decode_text(&xml[el.inner.clone()]));
    let Some(v) = edit.value.as_ref() else {
        if let Some(el) = &s.dc_creator {
            let r = el.outer.clone();
            xml.replace_range(r, "");
        }
        return Ok(outcome(edit, FieldStatus::Removed, old, None));
    };
    if old.as_deref() == Some(v.as_str()) {
        return Ok(outcome(edit, FieldStatus::Unchanged, old, None));
    }
    if let Some(el) = &s.dc_creator {
        let inner = el.inner.clone();
        xml.replace_range(inner, &esc(v));
    } else if let Some(r) = &s.meta_empty {
        // `<metadata/>` → `<metadata><dc:creator>…</dc:creator></metadata>`
        xml.replace_range(
            r.clone(),
            &format!("<metadata><dc:creator>{}</dc:creator></metadata>", esc(v)),
        );
    } else if let Some(pos) = s.meta_open_end {
        xml.insert_str(pos, &format!("<dc:creator>{}</dc:creator>", esc(v)));
    } else {
        // No <metadata> at all: insert a minimal block after <title>/<desc>
        // (the conventional slot, ahead of shapes).
        let pos = s
            .desc
            .as_ref()
            .map(|d| d.outer.end)
            .or_else(|| s.title.as_ref().map(|t| t.outer.end))
            .map(Ok)
            .unwrap_or_else(|| ensure_open_root(xml, s))?;
        xml.insert_str(
            pos,
            &format!("<metadata><dc:creator>{}</dc:creator></metadata>", esc(v)),
        );
    }
    Ok(outcome(edit, FieldStatus::Applied, old, None))
}

// ---------------------------------------------------------------------------
// public provider API
// ---------------------------------------------------------------------------

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let text = String::from_utf8_lossy(&bytes);
    let spans = locate_svg_mode(&text, false)?;

    let mut fields = Vec::new();
    for spec in schema::fields_for_kind(FileKind::Svg) {
        if !spec.key.starts_with("svg.") {
            continue;
        }
        let mut f = MetaField::absent(spec);
        f.value = match spec.key {
            "svg.title" => spans
                .title
                .as_ref()
                .map(|e| decode_text(&text[e.inner.clone()])),
            "svg.description" => spans
                .desc
                .as_ref()
                .map(|e| decode_text(&text[e.inner.clone()])),
            "svg.creator" => spans
                .dc_creator
                .as_ref()
                .map(|e| decode_text(&text[e.inner.clone()])),
            "svg.width" => spans.width.clone(),
            "svg.height" => spans.height.clone(),
            "svg.viewbox" => spans.viewbox.clone(),
            _ => None,
        };
        fields.push(f);
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(fields)
}

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut xml = String::from_utf8(bytes.to_vec()).map_err(|_| {
        MetaError::new(
            ErrorCode::CorruptFile,
            "SVG is not valid UTF-8 — cannot safely patch it",
        )
    })?;
    let mut outcomes = Vec::with_capacity(edits.len());
    for edit in edits {
        // Re-scan per edit: every patch invalidates earlier byte offsets.
        let spans = locate_svg(&xml)?;
        let res = match edit.key.as_str() {
            "svg.title" => patch_leaf(&mut xml, &spans, "title", spans.title.as_ref(), edit),
            "svg.description" => patch_leaf(&mut xml, &spans, "desc", spans.desc.as_ref(), edit),
            "svg.creator" => patch_creator(&mut xml, &spans, edit),
            "svg.width" => {
                patch_root_attr(&mut xml, &spans, "width", spans.width.clone(), edit)
            }
            "svg.height" => {
                patch_root_attr(&mut xml, &spans, "height", spans.height.clone(), edit)
            }
            "svg.viewbox" => {
                patch_root_attr(&mut xml, &spans, "viewBox", spans.viewbox.clone(), edit)
            }
            _ => Ok(outcome(
                edit,
                FieldStatus::Failed,
                None,
                Some("not a writable SVG field".into()),
            )),
        };
        outcomes.push(res?);
    }
    Ok((xml.into_bytes(), outcomes))
}
