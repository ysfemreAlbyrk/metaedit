//! Office documents: OOXML (.docx/.xlsx/.pptx and the macro-enabled
//! .docm/.xlsm/.pptm) and ODF (.odt/.ods/.odp/.ott). Both are ZIP
//! containers; metadata lives in `docProps/core.xml` + `docProps/app.xml`
//! (OOXML) or `meta.xml` (ODF).

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::reader::Reader;
use quick_xml::Writer;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::schema::{self, parse_datetime};

// ---------------------------------------------------------------------------
// Flavor detection
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Ooxml,
    Odf,
}

#[derive(Debug)]
struct Flavor {
    family: Family,
    /// Display name for the read-only `office.flavor` field.
    name: String,
}

fn zip_err(context: &str, e: impl std::fmt::Display) -> MetaError {
    MetaError::new(ErrorCode::CorruptFile, format!("{context}: {e}"))
}

fn open_archive(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>> {
    ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| zip_err("not a readable zip/office container", e))
}

fn entry_name<R: std::io::Read + std::io::Seek>(f: &zip::read::ZipFile<'_, R>) -> String {
    f.name()
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| String::from_utf8_lossy(f.name_raw()).into_owned())
}

/// Decompressed contents of one archive member (None when absent/unreadable).
fn member_bytes(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Option<Vec<u8>> {
    let mut f = archive.by_name(name).ok()?;
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn odf_flavor_name(mime: &[u8]) -> Option<String> {
    const PREFIX: &[u8] = b"application/vnd.oasis.opendocument.";
    if !mime.starts_with(PREFIX) {
        return None;
    }
    let suffix = &mime[PREFIX.len()..];
    let name = match suffix {
        s if s.starts_with(b"text-template") => "ott",
        s if s.starts_with(b"text-master") => "odm",
        s if s.starts_with(b"text-web") => "oth",
        s if s.starts_with(b"text") => "odt",
        s if s.starts_with(b"spreadsheet-template") => "ots",
        s if s.starts_with(b"spreadsheet") => "ods",
        s if s.starts_with(b"presentation-template") => "otp",
        s if s.starts_with(b"presentation") => "odp",
        s if s.starts_with(b"graphics") => "odg",
        s if s.starts_with(b"chart") => "odc",
        s if s.starts_with(b"database") => "odb",
        s if s.starts_with(b"image") => "odi",
        s if s.starts_with(b"formula") => "odf",
        _ => "odf",
    };
    Some(name.to_string())
}

/// Sniff `[Content_Types].xml` for the main-document content type.
fn ooxml_flavor_name(content_types: &str) -> String {
    for (needle, name) in [
        ("wordprocessingml.document.macroEnabled.main", "docm"),
        ("wordprocessingml.template", "dotx"),
        ("wordprocessingml.document.main", "docx"),
        ("spreadsheetml.sheet.macroEnabled.main", "xlsm"),
        ("spreadsheetml.template", "xltx"),
        ("spreadsheetml.sheet.main", "xlsx"),
        ("presentationml.presentation.macroEnabled.main", "pptm"),
        ("presentationml.slideshow", "ppsx"),
        ("presentationml.template", "potx"),
        ("presentationml.presentation.main", "pptx"),
    ] {
        if content_types.contains(needle) {
            return name.to_string();
        }
    }
    "ooxml".into()
}

fn detect_flavor(archive: &mut ZipArchive<Cursor<&[u8]>>) -> Flavor {
    // ODF (and EPUB) keep an uncompressed `mimetype` member first.
    if !archive.is_empty() {
        if let Ok(mut first) = archive.by_index(0) {
            if entry_name(&first) == "mimetype" {
                let mut buf = Vec::new();
                if first.read_to_end(&mut buf).is_ok() {
                    if let Some(name) = odf_flavor_name(&buf) {
                        return Flavor {
                            family: Family::Odf,
                            name,
                        };
                    }
                    if buf.starts_with(b"application/epub+zip") {
                        return Flavor {
                            family: Family::Odf,
                            name: "epub".into(),
                        };
                    }
                }
            }
        }
    }
    // OOXML: the content-type of the main document part decides the family.
    if let Some(ct) = member_bytes(archive, "[Content_Types].xml") {
        let text = String::from_utf8_lossy(&ct);
        return Flavor {
            family: Family::Ooxml,
            name: ooxml_flavor_name(&text),
        };
    }
    // Fallback: directory layout hints.
    let mut name = "ooxml".to_string();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let n = entry_name(&f);
            if n.starts_with("word/") {
                name = "docx".into();
                break;
            }
            if n.starts_with("xl/") {
                name = "xlsx".into();
                break;
            }
            if n.starts_with("ppt/") {
                name = "pptx".into();
                break;
            }
        }
    }
    Flavor {
        family: Family::Ooxml,
        name,
    }
}

// ---------------------------------------------------------------------------
// XML property extraction
// ---------------------------------------------------------------------------

/// Collect the text of each `wanted` element into `qname -> Vec<text>`.
/// Only direct children of the document root (OOXML) or of `office:meta`
/// (ODF) are considered.
fn collect_elements(xml: &[u8], parent: Option<&str>, wanted: &[&str]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut reader = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    loop {
        buf.clear();
        let ev = match reader.read_event_into(&mut buf) {
            Ok(e) => e,
            Err(_) => break,
        };
        match ev {
            Event::Start(e) => {
                let name = e.name().as_ref().to_string();
                let is_child = match parent {
                    None => stack.len() == 1,
                    Some(p) => stack.last().map(|t| t.as_str() == p).unwrap_or(false),
                };
                if is_child && wanted.contains(&name.as_str()) {
                    // gather text until the matching end tag
                    let mut text = String::new();
                    let mut depth = 0i32;
                    loop {
                        buf.clear();
                        match reader.read_event_into(&mut buf) {
                            Ok(Event::Start(_)) => depth += 1,
                            Ok(Event::Text(t)) => {
                                let raw = t.xml10_content();
                                text.push_str(&raw);
                            }
                            Ok(Event::GeneralRef(r)) => {
                                // &entity; / &#N; arrive as separate events
                                let name = r.xml10_content();
                                if r.is_char_ref() {
                                    if let Ok(Some(ch)) = r.resolve_char_ref() {
                                        text.push(ch);
                                    }
                                } else if let Some(s) =
                                    quick_xml::escape::resolve_xml_entity(&name)
                                {
                                    text.push_str(s);
                                } else {
                                    text.push('&');
                                    text.push_str(&name);
                                    text.push(';');
                                }
                            }
                            Ok(Event::CData(t)) => {
                                let raw = t.xml10_content();
                                text.push_str(&raw);
                            }
                            Ok(Event::End(_)) => {
                                if depth == 0 {
                                    break;
                                }
                                depth -= 1;
                            }
                            Ok(Event::Eof) | Err(_) => break,
                            _ => {}
                        }
                    }
                    out.entry(name).or_default().push(text);
                    // element consumed; do not push onto the stack
                } else {
                    stack.push(name);
                }
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_string();
                let is_child = match parent {
                    None => stack.len() == 1,
                    Some(p) => stack.last().map(|t| t.as_str() == p).unwrap_or(false),
                };
                if is_child && wanted.contains(&name.as_str()) {
                    out.entry(name).or_default().push(String::new());
                }
            }
            Event::End(_) => {
                stack.pop();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// First non-blank text for `qname`; empty elements count as absent.
fn first(props: &BTreeMap<String, Vec<String>>, qname: &str) -> Option<String> {
    props
        .get(qname)
        .and_then(|v| v.iter().find(|s| !s.trim().is_empty()).cloned())
}

/// W3CDTF (or RFC3339, or a plain datetime) -> "YYYY-MM-DD HH:MM:SS".
fn display_datetime(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(schema::format_display_datetime(&dt.naive_utc()));
    }
    parse_datetime(s)
        .ok()
        .map(|dt| schema::format_display_datetime(&dt))
}

/// Keywords arrive either as one ";"/","-separated string (OOXML) or as
/// repeated elements (ODF). Canonical display joins with ", ".
fn normalize_keywords<'a>(items: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in items {
        for piece in raw.split([',', ';']) {
            let p = piece.trim();
            if !p.is_empty() {
                out.push(p.to_string());
            }
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join(", "))
    }
}

/// Build the MetaField list for `office.*` from extracted element texts.
fn build_fields(
    flavor: &Flavor,
    props: &BTreeMap<String, Vec<String>>,
    app: &BTreeMap<String, Vec<String>>,
) -> Vec<MetaField> {
    let mut values: BTreeMap<&'static str, Option<String>> = BTreeMap::new();
    match flavor.family {
        Family::Ooxml => {
            values.insert("office.title", first(props, "dc:title"));
            values.insert("office.subject", first(props, "dc:subject"));
            values.insert("office.creator", first(props, "dc:creator"));
            values.insert(
                "office.keywords",
                props
                    .get("cp:keywords")
                    .and_then(|v| normalize_keywords(v.iter().map(|s| s.as_str()))),
            );
            values.insert("office.description", first(props, "dc:description"));
            values.insert(
                "office.last_modified_by",
                first(props, "cp:lastModifiedBy"),
            );
            values.insert("office.category", first(props, "cp:category"));
            values.insert("office.revision", first(props, "cp:revision"));
            values.insert(
                "office.created",
                first(props, "dcterms:created").and_then(|s| display_datetime(&s)),
            );
            values.insert(
                "office.modified",
                first(props, "dcterms:modified").and_then(|s| display_datetime(&s)),
            );
            values.insert("office.application", first(app, "Application"));
            values.insert("office.company", first(app, "Company"));
            // app.xml statistics — stored declarations, often stale in
            // real documents.
            values.insert("office.page_count", first(app, "Pages"));
            values.insert("office.word_count", first(app, "Words"));
            values.insert("office.character_count", first(app, "Characters"));
            values.insert("office.paragraph_count", first(app, "Paragraphs"));
            values.insert("office.slide_count", first(app, "Slides"));
            values.insert("office.line_count", first(app, "Lines"));
            values.insert("office.total_editing_time", first(app, "TotalTime"));
        }
        Family::Odf => {
            values.insert("office.title", first(props, "dc:title"));
            values.insert("office.subject", first(props, "dc:subject"));
            values.insert(
                "office.creator",
                first(props, "dc:creator").or_else(|| first(props, "meta:initial-creator")),
            );
            values.insert(
                "office.keywords",
                props
                    .get("meta:keyword")
                    .and_then(|v| normalize_keywords(v.iter().map(|s| s.as_str()))),
            );
            values.insert("office.description", first(props, "dc:description"));
            values.insert("office.last_modified_by", None);
            values.insert("office.category", None);
            values.insert("office.revision", first(props, "meta:editing-cycles"));
            values.insert(
                "office.created",
                first(props, "meta:creation-date").and_then(|s| display_datetime(&s)),
            );
            values.insert(
                "office.modified",
                first(props, "dc:date").and_then(|s| display_datetime(&s)),
            );
            values.insert("office.application", first(props, "meta:generator"));
            values.insert("office.company", None);
        }
    }
    values.insert("office.flavor", Some(flavor.name.clone()));

    let mut fields = Vec::new();
    for spec in schema::fields_for_kind(FileKind::Office) {
        if !spec.key.starts_with("office.") {
            continue;
        }
        let mut f = MetaField::absent(spec);
        if let Some(Some(v)) = values.get(spec.key) {
            f.value = Some(v.clone());
        }
        fields.push(f);
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    fields
}

/// Element names we extract from each metadata part.
const CORE_WANTED: &[&str] = &[
    "dc:title",
    "dc:subject",
    "dc:creator",
    "cp:keywords",
    "dc:description",
    "cp:lastModifiedBy",
    "cp:category",
    "cp:revision",
    "dcterms:created",
    "dcterms:modified",
];

const APP_WANTED: &[&str] = &[
    "Application",
    "Company",
    "Pages",
    "Words",
    "Characters",
    "Paragraphs",
    "Slides",
    "Lines",
    "TotalTime",
];

const ODF_WANTED: &[&str] = &[
    "dc:title",
    "dc:subject",
    "dc:creator",
    "meta:initial-creator",
    "meta:keyword",
    "dc:description",
    "meta:editing-cycles",
    "meta:creation-date",
    "dc:date",
    "meta:generator",
];

fn read_bytes(bytes: &[u8]) -> Result<Vec<MetaField>> {
    let mut archive = open_archive(bytes)?;
    let flavor = detect_flavor(&mut archive);
    let (props, app) = match flavor.family {
        Family::Ooxml => {
            let core = member_bytes(&mut archive, "docProps/core.xml")
                .map(|x| collect_elements(&x, None, CORE_WANTED))
                .unwrap_or_default();
            let app = member_bytes(&mut archive, "docProps/app.xml")
                .map(|x| collect_elements(&x, None, APP_WANTED))
                .unwrap_or_default();
            (core, app)
        }
        Family::Odf => {
            let meta = member_bytes(&mut archive, "meta.xml")
                .map(|x| collect_elements(&x, Some("office:meta"), ODF_WANTED))
                .unwrap_or_default();
            (meta, BTreeMap::new())
        }
    };
    Ok(build_fields(&flavor, &props, &app))
}

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    read_bytes(&bytes)
}

// ---------------------------------------------------------------------------
// XML patching
// ---------------------------------------------------------------------------

/// One pending metadata edit expressed as XML element surgery.
struct Patch {
    /// Public field key (for outcomes).
    key: String,
    /// Existing element qnames that carry this value.
    matches: &'static [&'static str],
    /// Elements dropped only when this edit is a removal (e.g. ODF
    /// `meta:initial-creator` alongside `dc:creator`).
    drop_on_remove: &'static [&'static str],
    /// QName used when writing/inserting elements.
    write_as: &'static str,
    /// Attribute that must always be present on the written element
    /// (`xsi:type="dcterms:W3CDTF"` for OOXML date fields).
    force_attr: Option<(&'static str, &'static str)>,
    /// Replacement texts; empty = remove the element(s).
    values: Vec<String>,
    /// Set when the element was found in the source document.
    applied: bool,
}

fn emit_element<W: Write>(
    w: &mut Writer<W>,
    qname: &str,
    force_attr: Option<(&'static str, &'static str)>,
    attrs: Option<&BytesStart>,
    value: &str,
) -> std::io::Result<()> {
    let mut elem = BytesStart::new(qname);
    if let Some(src) = attrs {
        for attr in src.attributes().flatten() {
            if let Some((k, _)) = force_attr {
                if attr.key.as_ref() == k {
                    continue;
                }
            }
            elem.push_attribute(attr);
        }
    }
    if let Some((k, v)) = force_attr {
        elem.push_attribute((k, v));
    }
    w.write_event(Event::Start(elem))?;
    if !value.is_empty() {
        w.write_event(Event::Text(BytesText::new(value)))?;
    }
    w.write_event(Event::End(BytesEnd::new(qname)))?;
    Ok(())
}

fn emit_pending<W: Write>(w: &mut Writer<W>, patches: &mut [Patch]) -> std::io::Result<()> {
    for p in patches.iter_mut() {
        if p.applied {
            continue;
        }
        for v in &p.values {
            emit_element(w, p.write_as, p.force_attr, None, v)?;
        }
        p.applied = true;
    }
    Ok(())
}

/// Rewrite `xml`, applying `patches` to children of `insert_parent`
/// (`None` = the document root element). Missing elements are inserted
/// just before the parent's end tag (a missing `insert_parent` element is
/// synthesized inside the root).
fn patch_member_xml(xml: &[u8], insert_parent: Option<&str>, patches: &mut [Patch]) -> Result<Vec<u8>> {
    let mut reader = Reader::from_reader(xml);
    let mut writer = Writer::new(Vec::with_capacity(xml.len() + 256));
    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();

    // Skip events until the end tag matching the element just opened.
    macro_rules! skip_element_body {
        ($reader:expr, $buf:expr) => {{
            let mut depth = 0i32;
            loop {
                $buf.clear();
                match $reader.read_event_into(&mut $buf) {
                    Ok(Event::Start(_)) => depth += 1,
                    Ok(Event::End(_)) => {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    Ok(Event::Eof) => break,
                    Err(e) => {
                        return Err(MetaError::new(
                            ErrorCode::CorruptFile,
                            format!("cannot parse metadata XML: {e}"),
                        ))
                    }
                    _ => {}
                }
            }
        }};
    }

    macro_rules! parent_is {
        ($stack:expr, $p:expr) => {
            match $p {
                None => $stack.len() == 1,
                Some(pp) => $stack
                    .last()
                    .map(|t| t.as_str() == pp)
                    .unwrap_or(false),
            }
        };
    }

    loop {
        buf.clear();
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| MetaError::new(ErrorCode::CorruptFile, format!("cannot parse metadata XML: {e}")))?;
        match ev {
            Event::Start(e) => {
                let name = e.name().as_ref().to_string();
                let child_of_parent = parent_is!(stack, insert_parent);
                if child_of_parent {
                    let pi = patches.iter().position(|p| {
                        p.matches.contains(&name.as_str())
                            || (p.values.is_empty()
                                && p.drop_on_remove.contains(&name.as_str()))
                    });
                    if let Some(pi) = pi {
                        // Emit the replacement *before* skipping — `e` borrows
                        // `buf`, which the skip loop overwrites. Already-applied
                        // patches drop extra occurrences (e.g. repeated
                        // meta:keyword elements collapse into the new list).
                        let p = &patches[pi];
                        let matched = p.matches.contains(&name.as_str());
                        if matched && !p.applied && !p.values.is_empty() {
                            emit_element(&mut writer, p.write_as, p.force_attr, Some(&e), &p.values[0])
                                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                            for v in &p.values[1..] {
                                emit_element(&mut writer, p.write_as, p.force_attr, None, v)
                                    .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                            }
                        }
                        // else: element dropped (removal / duplicate)
                        skip_element_body!(reader, buf);
                        patches[pi].applied = true;
                        continue;
                    }
                }
                stack.push(name);
                writer
                    .write_event(Event::Start(e))
                    .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
            }
            Event::Empty(e) => {
                let name = e.name().as_ref().to_string();
                let child_of_parent = parent_is!(stack, insert_parent);
                let mut handled = false;
                if child_of_parent {
                    let pi = patches.iter().position(|p| {
                        p.matches.contains(&name.as_str())
                            || (p.values.is_empty()
                                && p.drop_on_remove.contains(&name.as_str()))
                    });
                    if let Some(pi) = pi {
                        let p = &patches[pi];
                        let matched = p.matches.contains(&name.as_str());
                        if matched && !p.applied && !p.values.is_empty() {
                            emit_element(&mut writer, p.write_as, p.force_attr, Some(&e), &p.values[0])
                                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                            for v in &p.values[1..] {
                                emit_element(&mut writer, p.write_as, p.force_attr, None, v)
                                    .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                            }
                        }
                        patches[pi].applied = true;
                        handled = true;
                    }
                }
                // Self-closing parent element: expand it so pending inserts land inside.
                let is_empty_parent = match insert_parent {
                    None => stack.is_empty(),
                    Some(pp) => name == pp,
                };
                if !handled && is_empty_parent && patches.iter().any(|p| !p.applied && !p.values.is_empty()) {
                    // Rebuild as <parent attrs>…inserts…</parent>
                    let mut start = BytesStart::new(name.clone());
                    for attr in e.attributes().flatten() {
                        start.push_attribute(attr);
                    }
                    writer
                        .write_event(Event::Start(start))
                        .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                    emit_pending(&mut writer, patches)
                        .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                    writer
                        .write_event(Event::End(BytesEnd::new(name.clone())))
                        .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                    handled = true;
                }
                if !handled {
                    writer
                        .write_event(Event::Empty(e))
                        .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                }
            }
            Event::End(e) => {
                let name = e.name().as_ref().to_string();
                let closes_parent = match insert_parent {
                    None => stack.len() == 1,
                    Some(pp) => stack.last().map(|t| t.as_str()) == Some(pp)
                        && name == pp,
                };
                if closes_parent {
                    emit_pending(&mut writer, patches)
                        .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                } else if stack.len() == 1 && stack[0] == name {
                    // Closing the root while `insert_parent` was never seen:
                    // synthesize it (ODF <office:meta>) around pending inserts.
                    if let Some(pp) = insert_parent {
                        if patches.iter().any(|p| !p.applied && !p.values.is_empty()) {
                            writer
                                .write_event(Event::Start(BytesStart::new(pp)))
                                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                            emit_pending(&mut writer, patches)
                                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                            writer
                                .write_event(Event::End(BytesEnd::new(pp)))
                                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                        }
                    }
                }
                writer
                    .write_event(Event::End(e))
                    .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                stack.pop();
            }
            Event::Eof => break,
            other => writer
                .write_event(other)
                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?,
        }
    }
    Ok(writer.into_inner())
}

// ---------------------------------------------------------------------------
// Edit -> patch mapping
// ---------------------------------------------------------------------------

struct Binding {
    matches: &'static [&'static str],
    drop_on_remove: &'static [&'static str],
    write_as: &'static str,
    force_attr: Option<(&'static str, &'static str)>,
    /// Element may repeat (ODF `meta:keyword`) — values split on ","/";".
    list: bool,
    /// Value is a datetime to store as W3CDTF.
    datetime: bool,
    /// Value must be a non-negative integer.
    integer: bool,
}

const fn b(matches: &'static [&'static str], write_as: &'static str) -> Binding {
    Binding {
        matches,
        drop_on_remove: &[],
        write_as,
        force_attr: None,
        list: false,
        datetime: false,
        integer: false,
    }
}

const fn b_int(matches: &'static [&'static str], write_as: &'static str) -> Binding {
    Binding {
        matches,
        drop_on_remove: &[],
        write_as,
        force_attr: None,
        list: false,
        datetime: false,
        integer: true,
    }
}

const fn dt(matches: &'static [&'static str], write_as: &'static str, force_attr: Option<(&'static str, &'static str)>) -> Binding {
    Binding {
        matches,
        drop_on_remove: &[],
        write_as,
        force_attr,
        list: false,
        datetime: true,
        integer: false,
    }
}

fn binding_for(family: Family, key: &str) -> Option<Binding> {
    Some(match family {
        Family::Ooxml => match key {
            "office.title" => b(&["dc:title"], "dc:title"),
            "office.subject" => b(&["dc:subject"], "dc:subject"),
            "office.creator" => b(&["dc:creator"], "dc:creator"),
            "office.keywords" => Binding {
                matches: &["cp:keywords"],
                write_as: "cp:keywords",
                ..b(&[], "")
            },
            "office.description" => b(&["dc:description"], "dc:description"),
            "office.last_modified_by" => b(&["cp:lastModifiedBy"], "cp:lastModifiedBy"),
            "office.category" => b(&["cp:category"], "cp:category"),
            "office.revision" => Binding {
                matches: &["cp:revision"],
                write_as: "cp:revision",
                integer: true,
                ..b(&[], "")
            },
            "office.created" => dt(
                &["dcterms:created"],
                "dcterms:created",
                Some(("xsi:type", "dcterms:W3CDTF")),
            ),
            "office.modified" => dt(
                &["dcterms:modified"],
                "dcterms:modified",
                Some(("xsi:type", "dcterms:W3CDTF")),
            ),
            // app.xml lives in a different package part — partitioned later.
            "office.application" => b(&["Application"], "Application"),
            "office.company" => b(&["Company"], "Company"),
            "office.page_count" => b_int(&["Pages"], "Pages"),
            "office.word_count" => b_int(&["Words"], "Words"),
            "office.character_count" => b_int(&["Characters"], "Characters"),
            "office.paragraph_count" => b_int(&["Paragraphs"], "Paragraphs"),
            "office.slide_count" => b_int(&["Slides"], "Slides"),
            "office.line_count" => b_int(&["Lines"], "Lines"),
            "office.total_editing_time" => b_int(&["TotalTime"], "TotalTime"),
            _ => return None,
        },
        Family::Odf => match key {
            "office.title" => b(&["dc:title"], "dc:title"),
            "office.subject" => b(&["dc:subject"], "dc:subject"),
            "office.creator" => Binding {
                matches: &["dc:creator"],
                drop_on_remove: &["meta:initial-creator"],
                write_as: "dc:creator",
                ..b(&[], "")
            },
            "office.keywords" => Binding {
                matches: &["meta:keyword"],
                write_as: "meta:keyword",
                list: true,
                ..b(&[], "")
            },
            "office.description" => b(&["dc:description"], "dc:description"),
            "office.revision" => Binding {
                matches: &["meta:editing-cycles"],
                write_as: "meta:editing-cycles",
                integer: true,
                ..b(&[], "")
            },
            "office.created" => dt(&["meta:creation-date"], "meta:creation-date", None),
            "office.modified" => dt(&["dc:date"], "dc:date", None),
            "office.application" => b(&["meta:generator"], "meta:generator"),
            _ => return None,
        },
    })
}

/// True when the key lives in `docProps/app.xml` rather than the core/meta
/// member — only for OOXML (ODF keeps everything in meta.xml).
fn is_app_part_field(family: Family, key: &str) -> bool {
    family == Family::Ooxml
        && matches!(
            key,
            "office.application"
                | "office.company"
                | "office.page_count"
                | "office.word_count"
                | "office.character_count"
                | "office.paragraph_count"
                | "office.slide_count"
                | "office.line_count"
                | "office.total_editing_time"
        )
}

/// Canonical display form used for old/new comparison.
fn display_value_for(key: &str, stored: &str, binding: &Binding) -> String {
    if binding.datetime {
        display_datetime(stored).unwrap_or_else(|| stored.to_string())
    } else if key == "office.keywords" {
        normalize_keywords(std::iter::once(stored)).unwrap_or_default()
    } else {
        stored.to_string()
    }
}

fn fail_outcome(edit: &FieldEdit, old: Option<String>, msg: impl Into<String>) -> FieldOutcome {
    FieldOutcome {
        key: edit.key.clone(),
        status: FieldStatus::Failed,
        old,
        new: edit.value.clone(),
        message: Some(msg.into()),
    }
}

const FRESH_CORE_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"></cp:coreProperties>"#;

const FRESH_META_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"><office:meta></office:meta></office:document-meta>"#;

const FRESH_APP_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"></Properties>"#;

/// Copy `method` when it's writable by this build, else fall back to
/// deflate (the only encoder enabled besides store).
fn writable_method(method: CompressionMethod) -> CompressionMethod {
    match method {
        CompressionMethod::Stored => CompressionMethod::Stored,
        _ => CompressionMethod::Deflated,
    }
}

/// Rebuild the archive with `member_name` replaced by `new_content`
/// (created at the end when missing). Entry order and compression are
/// preserved; ODF `mimetype` stays first and uncompressed.
fn rewrite_zip(src: &[u8], member_name: &str, new_content: &[u8]) -> Result<Vec<u8>> {
    let mut archive = open_archive(src)?;
    let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(src.len() + 256)));
    let mut replaced = false;

    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| zip_err("bad zip entry", e))?;
        let name = entry_name(&f);
        if name == "mimetype" && !f.is_dir() && f.compression() != CompressionMethod::Stored {
            // ODF mandates an uncompressed `mimetype` — normalize it
            // instead of preserving a non-compliant compression.
            let mut data = Vec::with_capacity(f.size() as usize);
            f.read_to_end(&mut data)
                .map_err(|e| zip_err("cannot decode zip entry", e))?;
            let mut opts =
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            if let Some(dt) = f.last_modified() {
                opts = opts.last_modified_time(dt);
            }
            writer
                .start_file(&name, opts)
                .map_err(|e| zip_err("cannot rewrite zip entry", e))?;
            writer
                .write_all(&data)
                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
        } else if name == member_name && !f.is_dir() {
            let mut opts =
                SimpleFileOptions::default().compression_method(writable_method(f.compression()));
            if let Some(dt) = f.last_modified() {
                opts = opts.last_modified_time(dt);
            }
            writer
                .start_file(&name, opts)
                .map_err(|e| zip_err("cannot rewrite zip entry", e))?;
            writer
                .write_all(new_content)
                .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
            replaced = true;
        } else {
            match writer.raw_copy_file(f) {
                Ok(()) => {}
                Err(_) => {
                    // Raw copy unsupported (rare): decompress + rewrite.
                    let mut f2 = archive
                        .by_index(i)
                        .map_err(|e| zip_err("bad zip entry", e))?;
                    let mut data = Vec::with_capacity(f2.size() as usize);
                    f2.read_to_end(&mut data)
                        .map_err(|e| zip_err("cannot decode zip entry", e))?;
                    let mut opts = SimpleFileOptions::default()
                        .compression_method(writable_method(f2.compression()));
                    if let Some(dt) = f2.last_modified() {
                        opts = opts.last_modified_time(dt);
                    }
                    if f2.is_dir() {
                        writer
                            .add_directory(&name, opts)
                            .map_err(|e| zip_err("cannot rewrite zip entry", e))?;
                    } else {
                        writer
                            .start_file(&name, opts)
                            .map_err(|e| zip_err("cannot rewrite zip entry", e))?;
                        writer
                            .write_all(&data)
                            .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
                    }
                }
            }
        }
    }

    if !replaced {
        // New metadata member goes last — `mimetype` keeps its first slot.
        writer
            .start_file(
                member_name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .map_err(|e| zip_err("cannot add zip entry", e))?;
        writer
            .write_all(new_content)
            .map_err(|e| MetaError::new(ErrorCode::WriteFailed, e.to_string()))?;
    }

    let comment = archive.comment();
    if !comment.is_empty() {
        let _ = writer.set_raw_comment(comment.into());
    }

    let cur = writer
        .finish()
        .map_err(|e| MetaError::new(ErrorCode::WriteFailed, format!("cannot finish zip: {e}")))?;
    Ok(cur.into_inner())
}

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut archive = open_archive(bytes)?;
    let flavor = detect_flavor(&mut archive);
    drop(archive);

    // Snapshot old display values once (same semantics as the PDF provider).
    let old_fields = read_bytes(bytes).unwrap_or_default();
    let old_value = |key: &str| -> Option<String> {
        old_fields
            .iter()
            .find(|f| f.key == key)
            .and_then(|f| f.value.clone())
    };

    let member = match flavor.family {
        Family::Ooxml => "docProps/core.xml",
        Family::Odf => "meta.xml",
    };
    let insert_parent: Option<&str> = match flavor.family {
        Family::Ooxml => None,
        Family::Odf => Some("office:meta"),
    };

    let mut outcomes: Vec<FieldOutcome> = Vec::new();
    let mut patches: Vec<Patch> = Vec::new();

    for edit in edits {
        let old = old_value(&edit.key);
        let spec = match schema::field_spec(&edit.key) {
            Some(s) => s,
            None => {
                outcomes.push(fail_outcome(edit, old, "unknown field"));
                continue;
            }
        };
        if !edit.key.starts_with("office.") {
            outcomes.push(fail_outcome(edit, old, "not an office metadata field"));
            continue;
        }
        if !spec.writable {
            outcomes.push(fail_outcome(edit, old, "field is read-only"));
            continue;
        }
        let Some(binding) = binding_for(flavor.family, &edit.key) else {
            outcomes.push(fail_outcome(
                edit,
                old,
                format!("no {} element stores this field", flavor.name),
            ));
            continue;
        };

        // Normalize / validate the new value into stored form(s).
        let values: Vec<String> = match edit.value.as_deref() {
            None => Vec::new(),
            Some(raw) => {
                if binding.datetime {
                    match parse_datetime(raw).or_else(|_| {
                        chrono::DateTime::parse_from_rfc3339(raw.trim())
                            .map(|d| d.naive_utc())
                            .map_err(|_| MetaError::new(ErrorCode::InvalidValue, "bad datetime"))
                    }) {
                        Ok(dt) => vec![dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()],
                        Err(e) => {
                            outcomes.push(fail_outcome(edit, old, e.message));
                            continue;
                        }
                    }
                } else if binding.integer {
                    match raw.trim().parse::<u32>() {
                        Ok(n) => vec![n.to_string()],
                        Err(_) => {
                            outcomes.push(fail_outcome(
                                edit,
                                old,
                                format!("expected a non-negative integer, got {raw:?}"),
                            ));
                            continue;
                        }
                    }
                } else if binding.list {
                    raw.split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                } else {
                    vec![raw.to_string()]
                }
            }
        };

        let status = if edit.value.is_none() || (binding.list && values.is_empty()) {
            FieldStatus::Removed
        } else if old.as_deref()
            == Some(display_value_for(&edit.key, &values.join(", "), &binding).as_str())
        {
            FieldStatus::Unchanged
        } else {
            FieldStatus::Applied
        };

        // Later edits to the same field win — drop any earlier patch.
        patches.retain(|p| p.key != edit.key);
        patches.push(Patch {
            key: edit.key.clone(),
            matches: binding.matches,
            drop_on_remove: binding.drop_on_remove,
            write_as: binding.write_as,
            force_attr: binding.force_attr,
            values,
            applied: false,
        });
        outcomes.push(FieldOutcome {
            key: edit.key.clone(),
            status,
            old,
            new: edit.value.clone(),
            message: None,
        });
    }

    if patches.is_empty() {
        return Ok((bytes.to_vec(), outcomes));
    }

    // OOXML `office.application`/`company` live in `docProps/app.xml`, a
    // different package part than core.xml — split the patch sets.
    let (mut app_patches, mut core_patches): (Vec<Patch>, Vec<Patch>) = patches
        .into_iter()
        .partition(|p| is_app_part_field(flavor.family, &p.key));

    let skeleton: &[u8] = match flavor.family {
        Family::Ooxml => FRESH_CORE_XML,
        Family::Odf => FRESH_META_XML,
    };
    let mut out = bytes.to_vec();
    if !core_patches.is_empty() {
        let mut archive = open_archive(&out)?;
        let source_xml = member_bytes(&mut archive, member);
        drop(archive);
        let xml = source_xml.as_deref().unwrap_or(skeleton);
        let patched = patch_member_xml(xml, insert_parent, &mut core_patches)?;
        out = rewrite_zip(&out, member, &patched)?;
    }
    if !app_patches.is_empty() {
        let mut archive = open_archive(&out)?;
        let source_xml = member_bytes(&mut archive, "docProps/app.xml");
        drop(archive);
        let app_existed = source_xml.is_some();
        let xml = source_xml.as_deref().unwrap_or(FRESH_APP_XML);
        let patched = patch_member_xml(xml, None, &mut app_patches)?;
        out = rewrite_zip(&out, "docProps/app.xml", &patched)?;
        if !app_existed {
            out = register_app_part(&out)?;
        }
    }
    Ok((out, outcomes))
}

/// Make a newly-created `docProps/app.xml` a real package part: add the
/// content-type override and the package relationship. Surgical text
/// inserts — both files are small well-formed XML.
fn register_app_part(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = bytes.to_vec();
    {
        let mut archive = open_archive(&out)?;
        if let Some(ct) = member_bytes(&mut archive, "[Content_Types].xml") {
            if !ct.windows(20).any(|w| w == b"/docProps/app.xml") {
                let mut s = String::from_utf8_lossy(&ct).into_owned();
                if let Some(pos) = s.rfind("</Types>") {
                    s.insert_str(
                        pos,
                        "<Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>",
                    );
                    drop(archive);
                    out = rewrite_zip(&out, "[Content_Types].xml", s.as_bytes())?;
                }
            }
        }
    }
    let mut archive = open_archive(&out)?;
    if let Some(rels) = member_bytes(&mut archive, "_rels/.rels") {
        if !rels.windows(17).any(|w| w == b"docProps/app.xml") {
            let mut s = String::from_utf8_lossy(&rels).into_owned();
            if let Some(pos) = s.rfind("</Relationships>") {
                // Pick an rId not already used.
                let mut n = 1u32;
                while s.contains(&format!("Id=\"rId{n}\"")) {
                    n += 1;
                }
                s.insert_str(
                    pos,
                    &format!(
                        "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>"
                    ),
                );
                drop(archive);
                out = rewrite_zip(&out, "_rels/.rels", s.as_bytes())?;
            }
        }
    }
    Ok(out)
}
