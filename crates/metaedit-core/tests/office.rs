//! Office provider tests: minimal OOXML (.docx) and ODF (.odt) containers
//! built with the `zip` crate, edited through the public engine API, plus
//! a raw-container structure check.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use metaedit_core::{
    analyze_structure, apply_edits, inspect, EditOptions, FieldEdit, FieldStatus,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("metaedit-tests")
        .join(format!("{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn field<'a>(insp: &'a metaedit_core::Inspection, key: &str) -> Option<&'a str> {
    insp.fields
        .iter()
        .find(|f| f.key == key)
        .and_then(|f| f.value.as_deref())
}

fn set(path: &Path, edits: Vec<FieldEdit>) -> metaedit_core::EditReport {
    apply_edits(path, &edits, &EditOptions::default()).unwrap()
}

// ---------------------------------------------------------------------------
// fixture builders
// ---------------------------------------------------------------------------

fn make_zip(entries: &[(&str, &[u8], CompressionMethod)], comment: Option<&str>) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, method) in entries {
        w.start_file(*name, SimpleFileOptions::default().compression_method(*method))
            .unwrap();
        w.write_all(data).unwrap();
    }
    if let Some(c) = comment {
        w.set_comment(c.to_string()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

const CORE_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>Quarterly Report</dc:title><dc:subject>finances</dc:subject><dc:creator>Alice</dc:creator><cp:keywords>alpha; beta</cp:keywords><cp:revision>3</cp:revision><dcterms:created xsi:type="dcterms:W3CDTF">2024-01-15T09:30:00Z</dcterms:created><dcterms:modified xsi:type="dcterms:W3CDTF">2024-01-20T14:00:00Z</dcterms:modified></cp:coreProperties>"#;

const APP_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Microsoft Office Word</Application><Company>Contoso Ltd.</Company></Properties>"#;

const CONTENT_TYPES: &[u8] = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/><Override PartName="/docProps/app.xml" ContentType="application/vnd.openxmlformats-officedocument.extended-properties+xml"/></Types>"#;

fn docx_bytes() -> Vec<u8> {
    make_zip(
        &[
            ("[Content_Types].xml", CONTENT_TYPES, CompressionMethod::Deflated),
            ("docProps/core.xml", CORE_XML, CompressionMethod::Deflated),
            ("docProps/app.xml", APP_XML, CompressionMethod::Deflated),
            ("word/document.xml", b"<w:document/>" as &[u8], CompressionMethod::Deflated),
        ],
        None,
    )
}

const META_XML: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-meta xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0"><office:meta><meta:generator>LibreOffice/7.6</meta:generator><dc:title>Notes</dc:title><dc:subject>misc</dc:subject><meta:initial-creator>Bob</meta:initial-creator><meta:creation-date>2024-03-01T10:00:00</meta:creation-date><dc:date>2024-03-02T11:00:00</dc:date><meta:keyword>todo</meta:keyword><meta:keyword>draft</meta:keyword><meta:editing-cycles>7</meta:editing-cycles></office:meta></office:document-meta>"#;

fn odt_bytes() -> Vec<u8> {
    // ODF spec: `mimetype` must be the FIRST member, stored uncompressed.
    make_zip(
        &[
            (
                "mimetype",
                b"application/vnd.oasis.opendocument.text" as &[u8],
                CompressionMethod::Stored,
            ),
            ("meta.xml", META_XML, CompressionMethod::Deflated),
            ("content.xml", b"<office:document-content/>" as &[u8], CompressionMethod::Deflated),
        ],
        None,
    )
}

// ---------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------

#[test]
fn docx_read_and_roundtrip() {
    let dir = workdir("docx");
    let file = dir.join("report.docx");
    std::fs::write(&file, docx_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "file.extension"), Some("docx"));
    assert_eq!(field(&insp, "office.flavor"), Some("docx"));
    assert_eq!(field(&insp, "office.title"), Some("Quarterly Report"));
    assert_eq!(field(&insp, "office.subject"), Some("finances"));
    assert_eq!(field(&insp, "office.creator"), Some("Alice"));
    assert_eq!(field(&insp, "office.keywords"), Some("alpha, beta"));
    assert_eq!(field(&insp, "office.revision"), Some("3"));
    assert_eq!(field(&insp, "office.created"), Some("2024-01-15 09:30:00"));
    assert_eq!(field(&insp, "office.modified"), Some("2024-01-20 14:00:00"));
    assert_eq!(field(&insp, "office.application"), Some("Microsoft Office Word"));
    assert_eq!(field(&insp, "office.company"), Some("Contoso Ltd."));

    let report = set(
        &file,
        vec![
            FieldEdit { key: "office.title".into(), value: Some("Annual Report 2024".into()) },
            FieldEdit { key: "office.creator".into(), value: Some("Alice & Bob".into()) },
            FieldEdit { key: "office.keywords".into(), value: Some("audit, 2024, final".into()) },
            FieldEdit { key: "office.subject".into(), value: None },
            FieldEdit { key: "office.last_modified_by".into(), value: Some("Carol".into()) },
            FieldEdit { key: "office.category".into(), value: Some("reports".into()) },
            FieldEdit { key: "office.description".into(), value: Some("Yearly summary <draft>".into()) },
            FieldEdit { key: "office.revision".into(), value: Some("4".into()) },
            FieldEdit { key: "office.created".into(), value: Some("2024-02-01 08:00:00".into()) },
            FieldEdit { key: "office.modified".into(), value: Some("2024-02-02T09:00:00".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.title"), Some("Annual Report 2024"));
    assert_eq!(field(&insp, "office.creator"), Some("Alice & Bob"));
    assert_eq!(field(&insp, "office.keywords"), Some("audit, 2024, final"));
    assert_eq!(field(&insp, "office.subject"), None);
    assert_eq!(field(&insp, "office.last_modified_by"), Some("Carol"));
    assert_eq!(field(&insp, "office.category"), Some("reports"));
    assert_eq!(field(&insp, "office.description"), Some("Yearly summary <draft>"));
    assert_eq!(field(&insp, "office.revision"), Some("4"));
    assert_eq!(field(&insp, "office.created"), Some("2024-02-01 08:00:00"));
    assert_eq!(field(&insp, "office.modified"), Some("2024-02-02 09:00:00"));
    // untouched members still there
    assert_eq!(field(&insp, "office.flavor"), Some("docx"));
    assert_eq!(field(&insp, "office.application"), Some("Microsoft Office Word"));

    // the file must still be a valid zip with all original members
    let bytes = std::fs::read(&file).unwrap();
    let mut a = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let names: Vec<String> = (0..a.len())
        .map(|i| a.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();
    for m in ["[Content_Types].xml", "docProps/core.xml", "docProps/app.xml", "word/document.xml"] {
        assert!(names.iter().any(|n| n.as_str() == m), "missing member {m}");
    }
}

#[test]
fn docx_rejects_readonly_and_bad_values() {
    let dir = workdir("docxro");
    let file = dir.join("r.docx");
    std::fs::write(&file, docx_bytes()).unwrap();

    // engine-level validation rejects read-only fields outright
    let err = apply_edits(
        &file,
        &[FieldEdit { key: "office.flavor".into(), value: Some("pptx".into()) }],
        &EditOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, metaedit_core::ErrorCode::FieldNotWritable);

    // provider-level: bad revision / datetime produce Failed outcomes
    let report = set(
        &file,
        vec![
            FieldEdit { key: "office.revision".into(), value: Some("abc".into()) },
            FieldEdit { key: "office.created".into(), value: Some("not a date".into()) },
        ],
    );
    assert!(!report.ok());
    assert!(report
        .outcomes
        .iter()
        .all(|o| o.status == FieldStatus::Failed));
}

#[test]
fn docx_app_xml_part_roundtrip() {
    let dir = workdir("docxapp");
    let file = dir.join("p.docx");
    std::fs::write(&file, docx_bytes()).unwrap();

    // app.xml fields write to a different package part than core.xml.
    let report = set(
        &file,
        vec![
            FieldEdit { key: "office.application".into(), value: Some("metaedit".into()) },
            FieldEdit { key: "office.company".into(), value: Some("Cognition".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.application"), Some("metaedit"));
    assert_eq!(field(&insp, "office.company"), Some("Cognition"));
    // core.xml untouched
    assert_eq!(field(&insp, "office.title"), Some("Quarterly Report"));
}

#[test]
fn docx_provider_failures() {
    let dir = workdir("docxprov");
    let file = dir.join("p.docx");
    std::fs::write(&file, docx_bytes()).unwrap();
    let bytes = std::fs::read(&file).unwrap();

    // Direct provider call (bypasses engine validation).
    let (_, outcomes) = metaedit_core::providers::office::apply(
        &bytes,
        &[
            FieldEdit { key: "office.unknown".into(), value: Some("x".into()) },
            FieldEdit { key: "pdf.title".into(), value: Some("x".into()) },
        ],
    )
    .unwrap();
    assert!(outcomes.iter().all(|o| o.status == FieldStatus::Failed));
}

#[test]
fn odt_read_and_roundtrip() {
    let dir = workdir("odt");
    let file = dir.join("notes.odt");
    std::fs::write(&file, odt_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.flavor"), Some("odt"));
    assert_eq!(field(&insp, "office.title"), Some("Notes"));
    assert_eq!(field(&insp, "office.subject"), Some("misc"));
    assert_eq!(field(&insp, "office.creator"), Some("Bob")); // initial-creator fallback
    assert_eq!(field(&insp, "office.keywords"), Some("todo, draft"));
    assert_eq!(field(&insp, "office.revision"), Some("7"));
    assert_eq!(field(&insp, "office.created"), Some("2024-03-01 10:00:00"));
    assert_eq!(field(&insp, "office.modified"), Some("2024-03-02 11:00:00"));
    assert_eq!(field(&insp, "office.application"), Some("LibreOffice/7.6"));

    let report = set(
        &file,
        vec![
            FieldEdit { key: "office.title".into(), value: Some("Meeting Notes".into()) },
            FieldEdit { key: "office.creator".into(), value: Some("Dana".into()) },
            FieldEdit { key: "office.keywords".into(), value: Some("x, y, z".into()) },
            FieldEdit { key: "office.subject".into(), value: None },
            FieldEdit { key: "office.modified".into(), value: Some("2024-04-01 12:00:00".into()) },
            // meta:generator lives in the same meta.xml member
            FieldEdit { key: "office.application".into(), value: Some("metaedit/0.3".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.title"), Some("Meeting Notes"));
    assert_eq!(field(&insp, "office.application"), Some("metaedit/0.3"));
    assert_eq!(field(&insp, "office.creator"), Some("Dana"));
    assert_eq!(field(&insp, "office.keywords"), Some("x, y, z"));
    assert_eq!(field(&insp, "office.subject"), None);
    assert_eq!(field(&insp, "office.modified"), Some("2024-04-01 12:00:00"));
    // untouched values survive
    assert_eq!(field(&insp, "office.revision"), Some("7"));
    assert_eq!(field(&insp, "office.created"), Some("2024-03-01 10:00:00"));

    // `mimetype` must remain the first member and stay uncompressed.
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(&bytes[0..4], b"PK\x03\x04");
    let mut a = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let first = a.by_index(0).unwrap();
    assert_eq!(first.name_raw(), b"mimetype".as_slice());
    assert_eq!(first.compression(), CompressionMethod::Stored);
}

#[test]
fn odf_only_fields_fail_on_odt() {
    let dir = workdir("odtfail");
    let file = dir.join("n.odt");
    std::fs::write(&file, odt_bytes()).unwrap();

    let bytes = std::fs::read(&file).unwrap();
    let (_, outcomes) = metaedit_core::providers::office::apply(
        &bytes,
        &[
            FieldEdit { key: "office.last_modified_by".into(), value: Some("Eve".into()) },
            FieldEdit { key: "office.category".into(), value: Some("x".into()) },
        ],
    )
    .unwrap();
    assert!(outcomes.iter().all(|o| o.status == FieldStatus::Failed));
    assert!(outcomes[0].message.as_ref().unwrap().contains("odt"));
}

#[test]
fn insert_elements_into_empty_core() {
    let dir = workdir("docxempty");
    let file = dir.join("bare.docx");
    // core.xml exists but holds no property elements.
    let bytes = make_zip(
        &[
            ("[Content_Types].xml", CONTENT_TYPES, CompressionMethod::Deflated),
            (
                "docProps/core.xml",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"></cp:coreProperties>"# as &[u8],
                CompressionMethod::Deflated,
            ),
            ("word/document.xml", b"<w:document/>" as &[u8], CompressionMethod::Deflated),
        ],
        None,
    );
    std::fs::write(&file, &bytes).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.title"), None);

    let report = set(
        &file,
        vec![
            FieldEdit { key: "office.title".into(), value: Some("Inserted".into()) },
            FieldEdit { key: "office.modified".into(), value: Some("2024-05-05 05:05:05".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.title"), Some("Inserted"));
    assert_eq!(field(&insp, "office.modified"), Some("2024-05-05 05:05:05"));

    // xsi:type kept on the inserted dcterms element
    let raw = std::fs::read(&file).unwrap();
    let mut a = zip::ZipArchive::new(Cursor::new(&raw)).unwrap();
    let mut f = a.by_name("docProps/core.xml").unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).unwrap();
    assert!(s.contains("xsi:type=\"dcterms:W3CDTF\""), "core.xml: {s}");
}

#[test]
fn structure_zip_layout() {
    let dir = workdir("structzip");
    let file = dir.join("c.zip");
    let mut bytes = make_zip(
        &[
            ("a.txt", b"hello" as &[u8], CompressionMethod::Stored),
            ("b/b.txt", b"world" as &[u8], CompressionMethod::Deflated),
        ],
        Some("made by metaedit test"),
    );
    bytes.extend_from_slice(b"TRAILING-JUNK!");
    std::fs::write(&file, &bytes).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds.iter().filter(|k| **k == "LOCAL").count(), 2);
    assert_eq!(kinds.iter().filter(|k| **k == "CENTRAL").count(), 2);
    assert!(kinds.contains(&"EOCD"));

    // first member is critical; filenames shown in descriptions
    let local = rep.segments.iter().find(|s| s.kind == "LOCAL").unwrap();
    assert!(local.critical);
    assert!(local.description.contains("a.txt"));
    assert!(local.description.contains("store"));

    // EOCD exposes the archive comment + warning
    let eocd = rep.segments.iter().find(|s| s.kind == "EOCD").unwrap();
    assert_eq!(eocd.preview.as_deref(), Some("made by metaedit test"));
    assert!(rep.warnings.iter().any(|w| w.contains("comment")));

    // junk after EOCD
    assert_eq!(rep.trailing_bytes, 14);
    assert!(rep.warnings.iter().any(|w| w.contains("after the end-of-central-directory")));
}

#[test]
fn structure_zip_odf_mimetype_first() {
    let dir = workdir("structodt");
    let file = dir.join("notes.odt");
    std::fs::write(&file, odt_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let first = rep.segments.iter().find(|s| s.kind == "LOCAL").unwrap();
    assert!(first.description.contains("mimetype"));
    assert!(first.description.contains("store"));
    assert!(first.critical);
}

#[test]
fn docx_stats_patch_mode() {
    let dir = workdir("docx-patch");
    let file = dir.join("stats.docx");
    std::fs::write(&file, docx_bytes()).unwrap();

    // app.xml stats are stored declarations — they apply identically in
    // patch mode (there is no content to transform for a page count).
    let report = apply_edits(
        &file,
        &[
            FieldEdit { key: "office.page_count".into(), value: Some("42".into()) },
            FieldEdit { key: "office.word_count".into(), value: Some("9001".into()) },
        ],
        &metaedit_core::EditOptions {
            mode: metaedit_core::EditMode::Patch,
            ..metaedit_core::EditOptions::default()
        },
    )
    .unwrap();
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "office.page_count"), Some("42"));
    assert_eq!(field(&insp, "office.word_count"), Some("9001"));
}
