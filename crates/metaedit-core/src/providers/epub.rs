//! EPUB metadata: Dublin Core (`dc:*`) elements in the OPF package document.
//!
//! An EPUB is a ZIP whose FIRST member must be an uncompressed `mimetype`
//! entry (`application/epub+zip`); `META-INF/container.xml` then points at
//! the `.opf` package document whose `<metadata>` element carries the
//! `dc:*` children. Editing rebuilds the archive: every member is copied
//! with its raw compressed bytes — keeping order *and* compression, so
//! `mimetype` stays first and Stored per spec — and only the OPF payload
//! is replaced by a text-patched version. That way the untouched bytes of
//! the OPF (whitespace, `<meta refines>` records, unknown elements) are
//! preserved verbatim.

use std::io::{Cursor, Read, Write};
use std::ops::Range;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::reader::Reader;
use zip::write::{SimpleFileOptions, ZipWriter};
use zip::{CompressionMethod, ZipArchive};

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::schema;

/// Dublin Core local names we understand, in schema order.
const DC_ELEMS: &[&str] = &[
    "title",
    "creator",
    "language",
    "publisher",
    "description",
    "subject",
    "identifier",
    "rights",
    "date",
];

/// Map an `epub.*` field key to the `dc:` local element name.
fn dc_name_for_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "epub.title" => "title",
        "epub.creator" => "creator",
        "epub.language" => "language",
        "epub.publisher" => "publisher",
        "epub.description" => "description",
        "epub.subject" => "subject",
        "epub.identifier" => "identifier",
        "epub.rights" => "rights",
        "epub.date" => "date",
        _ => return None,
    })
}

/// Is `qname`/`local` a Dublin Core element we track? Accepts the canonical
/// `dc:` prefix and, tolerantly, no prefix at all.
fn is_dc_elem(qname: &str, local: &str) -> bool {
    DC_ELEMS.contains(&local) && (qname == local || qname.starts_with("dc:"))
}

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

/// `dc:date` is W3CDTF — i.e. it may legally be just `YYYY`, `YYYY-MM` or
/// `YYYY-MM-DD`, or a full RFC-3339 timestamp. `schema::parse_datetime` only
/// handles datetime-shaped inputs, so widen it here.
fn parse_opf_date(raw: &str) -> Result<chrono::NaiveDateTime> {
    let s = raw.trim();
    if let Ok(dt) = schema::parse_datetime(s) {
        return Ok(dt);
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(d.and_hms_opt(0, 0, 0).unwrap());
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Ok(dt.naive_utc());
    }
    for f in ["%Y-%m", "%Y"] {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, f) {
            return Ok(d.and_hms_opt(0, 0, 0).unwrap());
        }
    }
    Err(MetaError::new(
        ErrorCode::InvalidValue,
        format!("unrecognized dc:date: {raw:?}"),
    )
    .with_hint("use ISO-8601 / W3CDTF, e.g. '2020-05-01' or '2020-05-01 10:30:00'"))
}

/// `dc:date` display normalisation — mirrors the PDF provider's date
/// handling. Returns the display form, or None when unparseable.
fn normalize_opf_date(raw: &str) -> Option<String> {
    parse_opf_date(raw)
        .ok()
        .map(|dt| schema::format_display_datetime(&dt))
}

// ---------------------------------------------------------------------------
// ZIP plumbing
// ---------------------------------------------------------------------------

type MemArchive = ZipArchive<Cursor<Vec<u8>>>;

fn open_archive(bytes: &[u8]) -> Result<MemArchive> {
    ZipArchive::new(Cursor::new(bytes.to_vec())).map_err(|e| {
        MetaError::new(
            ErrorCode::CorruptFile,
            format!("cannot read EPUB archive: {e}"),
        )
        .with_hint("an EPUB is a ZIP with an uncompressed `mimetype` member first")
    })
}

/// Locate the OPF package document: `META-INF/container.xml` →
/// `<rootfile full-path>`; falls back to the first `*.opf` member.
fn find_opf_path(archive: &mut MemArchive) -> Result<String> {
    if let Ok(mut f) = archive.by_name("META-INF/container.xml") {
        let mut s = String::new();
        if f.read_to_string(&mut s).is_ok() {
            if let Some(p) = parse_container(&s) {
                return Ok(p);
            }
        }
    }
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            if let Ok(n) = f.name() {
                if n.to_ascii_lowercase().ends_with(".opf") {
                    return Ok(n.into_owned());
                }
            }
        }
    }
    Err(MetaError::new(
        ErrorCode::CorruptFile,
        "not an EPUB: no OPF package document found",
    )
    .with_hint("missing META-INF/container.xml and no *.opf member"))
}

fn parse_container(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                if e.local_name().into_inner() == "rootfile" {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() as &str == "full-path" {
                            return a
                                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .ok()
                                .map(|v| v.into_owned());
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    None
}

fn read_member(archive: &mut MemArchive, name: &str) -> Result<Vec<u8>> {
    let mut f = archive.by_name(name).map_err(|e| {
        MetaError::new(
            ErrorCode::CorruptFile,
            format!("cannot read {name} inside EPUB: {e}"),
        )
    })?;
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut buf).map_err(|e| {
        MetaError::new(
            ErrorCode::CorruptFile,
            format!("cannot decompress {name}: {e}"),
        )
    })?;
    Ok(buf)
}

// ---------------------------------------------------------------------------
// OPF structure scan: where are the dc:* children of <metadata>?
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ElemSpan {
    local: String,
    /// `<dc:x ...>..</dc:x>` byte range (self-closing included).
    outer: Range<usize>,
    /// inner-text byte range (empty for self-closing elements).
    inner: Range<usize>,
}

#[derive(Default)]
struct OpfSpans {
    /// Byte offset just after `>` of `<metadata ...>` (insertion edge).
    meta_open_end: Option<usize>,
    /// Byte offset of `<` of `</metadata>` (insertion point at the end).
    meta_close_start: Option<usize>,
    /// `<metadata/>` self-closing span, when that's what the file has.
    meta_empty: Option<Range<usize>>,
    /// Byte offset just after `>` of `<package ...>` — last resort so a
    /// missing `<metadata>` can be created as its first child.
    package_open_end: Option<usize>,
    /// dc:* children of `<metadata>` in document order.
    elems: Vec<ElemSpan>,
}

fn locate_opf(opf: &str) -> OpfSpans {
    let mut s = OpfSpans::default();
    let mut reader = Reader::from_str(opf);
    reader.config_mut().check_end_names = false;
    let mut in_meta = false;
    loop {
        let pos = reader.buffer_position() as usize;
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = e.local_name().into_inner().to_string();
                if !in_meta {
                    if local == "metadata" {
                        in_meta = true;
                        s.meta_open_end = Some(reader.buffer_position() as usize);
                    } else if local == "package" && s.package_open_end.is_none() {
                        s.package_open_end = Some(reader.buffer_position() as usize);
                    }
                } else {
                    // A child of <metadata>: swallow its whole subtree.
                    match reader.read_to_end(e.name()) {
                        Ok(inner) => {
                            let end = reader.buffer_position() as usize;
                            if is_dc_elem(e.name().as_ref(), &local) {
                                s.elems.push(ElemSpan {
                                    local,
                                    outer: pos..end,
                                    inner: inner.start as usize..inner.end as usize,
                                });
                            }
                        }
                        Err(_) => break,
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                let local = e.local_name().into_inner().to_string();
                let end = reader.buffer_position() as usize;
                if !in_meta {
                    if local == "metadata" && s.meta_empty.is_none() {
                        s.meta_empty = Some(pos..end);
                    }
                } else if is_dc_elem(e.name().as_ref(), &local) {
                    s.elems.push(ElemSpan {
                        local,
                        outer: pos..end,
                        inner: end..end,
                    });
                }
            }
            Ok(Event::End(e)) => {
                if in_meta && e.local_name().into_inner() == "metadata" {
                    in_meta = false;
                    s.meta_close_start = Some(pos);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    s
}

/// Read the current dc:* values as (local, decoded-text) pairs in doc order.
fn dc_values(opf: &str) -> Vec<(String, String)> {
    locate_opf(opf)
        .elems
        .iter()
        .map(|el| (el.local.clone(), decode_text(&opf[el.inner.clone()])))
        .collect()
}

/// Ensure the document has a `<metadata>` element and return the byte offset
/// at which new children should be inserted (just before `</metadata>`).
/// Mutates `xml` only when metadata must be created/expanded.
fn ensure_metadata(xml: &mut String, s: &OpfSpans) -> Option<usize> {
    if let Some(p) = s.meta_close_start {
        return Some(p);
    }
    if let Some(r) = &s.meta_empty {
        xml.replace_range(r.clone(), "<metadata></metadata>");
        return Some(r.start + "<metadata>".len());
    }
    if let Some(p) = s.package_open_end {
        xml.insert_str(p, "<metadata></metadata>");
        return Some(p + "<metadata>".len());
    }
    None
}

fn remove_ranges(xml: &mut String, mut ranges: Vec<Range<usize>>) {
    ranges.sort_by_key(|r| std::cmp::Reverse(r.start)); // back-to-front keeps offsets valid
    for r in ranges {
        xml.replace_range(r, "");
    }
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

/// Patch the OPF string for one edit. Called once per edit, each time
/// re-scanning the document so byte spans always match the current text.
fn apply_opf_edit(xml: &mut String, edit: &FieldEdit) -> FieldOutcome {
    let Some(local) = dc_name_for_key(&edit.key) else {
        return outcome(
            edit,
            FieldStatus::Failed,
            None,
            Some("not a writable EPUB field".into()),
        );
    };

    let spans = locate_opf(xml);
    let matching: Vec<ElemSpan> = spans
        .elems
        .iter()
        .filter(|e| e.local == local)
        .cloned()
        .collect();
    let old_vals: Vec<String> = matching
        .iter()
        .map(|e| decode_text(&xml[e.inner.clone()]))
        .collect();
    let old = if old_vals.is_empty() {
        None
    } else {
        Some(old_vals.join(", "))
    };
    let old = old.map(|v| {
        if edit.key == "epub.date" {
            normalize_opf_date(&v).unwrap_or(v)
        } else {
            v
        }
    });

    let Some(raw) = edit.value.as_ref() else {
        // value: None → remove every element with this dc name.
        remove_ranges(xml, matching.iter().map(|e| e.outer.clone()).collect());
        return outcome(edit, FieldStatus::Removed, old, None);
    };

    // Normalise dc:date to a W3CDTF-ish timestamp (YYYY-MM-DDThh:mm:ss).
    let stored = if edit.key == "epub.date" {
        match parse_opf_date(raw) {
            Ok(dt) => dt.format("%Y-%m-%dT%H:%M:%S").to_string(),
            Err(e) => {
                return outcome(edit, FieldStatus::Failed, old, Some(e.message));
            }
        }
    } else {
        raw.clone()
    };

    // dc:subject is multi-valued: one element per comma-separated item.
    let wanted: Vec<String> = if local == "subject" {
        stored
            .split(',')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    } else {
        vec![stored]
    };
    if local == "subject" && wanted.is_empty() {
        remove_ranges(xml, matching.iter().map(|e| e.outer.clone()).collect());
        return outcome(edit, FieldStatus::Removed, old, None);
    }
    if old_vals == wanted {
        return outcome(edit, FieldStatus::Unchanged, old, None);
    }

    if matching.is_empty() {
        // Insert new element(s). `spans` is still valid — nothing mutated yet.
        let Some(pos) = ensure_metadata(xml, &spans) else {
            return outcome(
                edit,
                FieldStatus::Failed,
                old,
                Some("OPF has no <metadata>/<package> element to edit".into()),
            );
        };
        let mut frag = String::new();
        for item in &wanted {
            frag.push_str(&format!("<dc:{local}>{}</dc:{local}>", esc(item)));
        }
        xml.insert_str(pos, &frag);
    } else {
        // Keep the first element (replace its text), drop the duplicates.
        remove_ranges(xml, matching[1..].iter().map(|e| e.outer.clone()).collect());
        let inner = matching[0].inner.clone();
        let escaped_first = esc(&wanted[0]);
        xml.replace_range(inner, &escaped_first);
        if local == "subject" {
            // Additional subjects become new elements right after the first.
            // The first element's `outer.end` shifted by the inner-text delta.
            let delta = escaped_first.len() as isize
                - (matching[0].inner.end - matching[0].inner.start) as isize;
            let first_outer_end = (matching[0].outer.end as isize + delta) as usize;
            let mut frag = String::new();
            for item in &wanted[1..] {
                frag.push_str(&format!("<dc:{local}>{}</dc:{local}>", esc(item)));
            }
            xml.insert_str(first_outer_end, &frag);
        }
    }
    outcome(edit, FieldStatus::Applied, old, None)
}

// ---------------------------------------------------------------------------
// public provider API
// ---------------------------------------------------------------------------

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let mut archive = open_archive(&bytes)?;
    let opf_path = find_opf_path(&mut archive)?;
    let opf_bytes = read_member(&mut archive, &opf_path)?;
    // Tolerant read: invalid UTF-8 is lossy-decoded rather than fatal.
    let opf = String::from_utf8_lossy(&opf_bytes);
    let values = dc_values(&opf);

    let mut fields = Vec::new();
    for spec in schema::fields_for_kind(FileKind::Epub) {
        if !spec.key.starts_with("epub.") {
            continue;
        }
        let mut f = MetaField::absent(spec);
        if let Some(local) = dc_name_for_key(spec.key) {
            let vals: Vec<&str> = values
                .iter()
                .filter(|(n, _)| n == local)
                .map(|(_, v)| v.as_str())
                .collect();
            if !vals.is_empty() {
                let joined = vals.join(", ");
                f.value = Some(if spec.key == "epub.date" {
                    normalize_opf_date(&joined).unwrap_or(joined)
                } else {
                    joined
                });
            }
        }
        fields.push(f);
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(fields)
}

/// Rebuild the archive, copying members verbatim (`raw_copy_file` preserves
/// each entry's compression and order — `mimetype` stays first & Stored)
/// and replacing only the OPF member's payload.
fn rewrite_zip(orig: &[u8], opf_name: &str, new_opf: &[u8]) -> Result<Vec<u8>> {
    let mut archive = open_archive(orig)?;
    let mut writer = ZipWriter::new(Cursor::new(Vec::with_capacity(orig.len())));
    let werr = |e: zip::result::ZipError| {
        MetaError::new(ErrorCode::WriteFailed, format!("cannot rewrite EPUB: {e}"))
    };
    let ioerr = |e: std::io::Error| {
        MetaError::new(ErrorCode::WriteFailed, format!("cannot rewrite EPUB: {e}"))
    };

    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(werr)?;
        // Non-UTF-8 member names can't equal our (UTF-8) OPF path — copy raw.
        let Ok(name) = file.name() else {
            writer.raw_copy_file(file).map_err(werr)?;
            continue;
        };
        let name = name.into_owned();
        if name == opf_name {
            let method = match file.compression() {
                CompressionMethod::Stored => CompressionMethod::Stored,
                _ => CompressionMethod::Deflated,
            };
            let mut opts = SimpleFileOptions::default().compression_method(method);
            if let Some(dt) = file.last_modified() {
                opts = opts.last_modified_time(dt);
            }
            writer.start_file(&name, opts).map_err(werr)?;
            writer.write_all(new_opf).map_err(ioerr)?;
        } else if writer.raw_copy_file(file).is_err() {
            // Fallback for entries raw_copy can't handle: recompress through
            // the decompressor so nothing is silently dropped.
            let mut file = archive.by_index(i).map_err(werr)?;
            let mut data = Vec::new();
            file.read_to_end(&mut data).map_err(|e| {
                MetaError::new(
                    ErrorCode::CorruptFile,
                    format!("cannot decompress {name}: {e}"),
                )
            })?;
            let mut opts =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            if let Some(dt) = file.last_modified() {
                opts = opts.last_modified_time(dt);
            }
            writer.start_file(&name, opts).map_err(werr)?;
            writer.write_all(&data).map_err(ioerr)?;
        }
    }
    let cursor = writer.finish().map_err(werr)?;
    Ok(cursor.into_inner())
}

pub fn apply(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let mut archive = open_archive(bytes)?;
    let opf_path = find_opf_path(&mut archive)?;
    let opf_bytes = read_member(&mut archive, &opf_path)?;
    let mut xml = String::from_utf8(opf_bytes)
        .map_err(|_| MetaError::new(ErrorCode::CorruptFile, "OPF document is not valid UTF-8"))?;

    let mut outcomes = Vec::with_capacity(edits.len());
    for edit in edits {
        outcomes.push(apply_opf_edit(&mut xml, edit));
    }

    let out = rewrite_zip(bytes, &opf_path, xml.as_bytes())?;
    Ok((out, outcomes))
}
