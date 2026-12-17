//! Roundtrip tests for the XML-flavoured providers: EPUB (zip + OPF
//! `dc:*` elements) and SVG (root children `<title>`/`<desc>`/`dc:creator`),
//! plus the SVG structure walker.

use std::io::Write;
use std::path::{Path, PathBuf};

use metaedit_core::{analyze_structure, apply_edits, inspect, EditOptions, FieldEdit, FieldStatus};

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("metaedit-tests").join(format!(
        "{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn set(path: &Path, edits: Vec<FieldEdit>) -> metaedit_core::EditReport {
    apply_edits(path, &edits, &EditOptions::default()).unwrap()
}

fn field<'a>(insp: &'a metaedit_core::Inspection, key: &str) -> Option<&'a str> {
    insp.fields
        .iter()
        .find(|f| f.key == key)
        .and_then(|f| f.value.as_deref())
}

// ---------------------------------------------------------------------------
// EPUB
// ---------------------------------------------------------------------------

const OPF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0" unique-identifier="uid">
  <metadata>
    <dc:identifier id="uid">urn:uuid:12345</dc:identifier>
    <dc:title>The Odyssey</dc:title>
    <dc:creator>Homer</dc:creator>
    <dc:language>en</dc:language>
    <dc:subject>epic</dc:subject>
  </metadata>
  <manifest>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine><itemref idref="ch1"/></spine>
</package>
"#;

fn epub_bytes() -> Vec<u8> {
    use zip::write::{SimpleFileOptions, ZipWriter};
    use zip::CompressionMethod;

    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut w = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    // EPUB spec: mimetype must be the FIRST member, stored uncompressed.
    w.start_file("mimetype", stored).unwrap();
    w.write_all(b"application/epub+zip").unwrap();
    w.start_file("META-INF/container.xml", deflated).unwrap();
    w.write_all(
        br#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#,
    )
    .unwrap();
    w.start_file("OEBPS/content.opf", deflated).unwrap();
    w.write_all(OPF.as_bytes()).unwrap();
    w.start_file("OEBPS/ch1.xhtml", deflated).unwrap();
    w.write_all(b"<html><body><p>hi</p></body></html>").unwrap();
    w.finish().unwrap().into_inner()
}

#[test]
fn epub_dc_fields_roundtrip() {
    let dir = workdir("epub");
    let file = dir.join("book.epub");
    std::fs::write(&file, epub_bytes()).unwrap();

    // --- read -----------------------------------------------------------
    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Epub);
    assert_eq!(field(&insp, "epub.title"), Some("The Odyssey"));
    assert_eq!(field(&insp, "epub.creator"), Some("Homer"));
    assert_eq!(field(&insp, "epub.language"), Some("en"));
    assert_eq!(field(&insp, "epub.subject"), Some("epic"));
    assert_eq!(field(&insp, "epub.identifier"), Some("urn:uuid:12345"));
    assert_eq!(field(&insp, "epub.publisher"), None);

    // --- edit: change + insert + multi-value ----------------------------
    let report = set(
        &file,
        vec![
            FieldEdit {
                key: "epub.title".into(),
                value: Some("The Iliad".into()),
            },
            FieldEdit {
                key: "epub.creator".into(),
                value: Some("Homer & friends".into()), // raw '&' must round-trip
            },
            FieldEdit {
                key: "epub.publisher".into(),
                value: Some("Penguin Classics".into()),
            },
            FieldEdit {
                key: "epub.subject".into(),
                value: Some("epic, greek".into()),
            },
            FieldEdit {
                key: "epub.date".into(),
                value: Some("2020-05-01".into()),
            },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "epub.title"), Some("The Iliad"));
    assert_eq!(field(&insp, "epub.creator"), Some("Homer & friends"));
    assert_eq!(field(&insp, "epub.publisher"), Some("Penguin Classics"));
    // two dc:subject elements joined with ", "
    assert_eq!(field(&insp, "epub.subject"), Some("epic, greek"));
    assert_eq!(field(&insp, "epub.date"), Some("2020-05-01 00:00:00"));

    // --- archive invariants ----------------------------------------------
    let bytes = std::fs::read(&file).unwrap();
    let mut za = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    {
        let first = za.by_index(0).unwrap();
        assert_eq!(first.name().unwrap().as_ref(), "mimetype");
        assert_eq!(first.compression(), zip::CompressionMethod::Stored);
    }
    // OPF really carries two dc:subject elements now
    let mut opf = String::new();
    use std::io::Read;
    za.by_name("OEBPS/content.opf")
        .unwrap()
        .read_to_string(&mut opf)
        .unwrap();
    assert_eq!(opf.matches("<dc:subject>").count(), 2);
    assert!(opf.contains("<dc:publisher>Penguin Classics</dc:publisher>"));

    // --- removal ----------------------------------------------------------
    let report = set(
        &file,
        vec![FieldEdit {
            key: "epub.publisher".into(),
            value: None,
        }],
    );
    assert!(report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Removed);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "epub.publisher"), None);
    // other fields survived the rebuild
    assert_eq!(field(&insp, "epub.title"), Some("The Iliad"));
}

// ---------------------------------------------------------------------------
// SVG
// ---------------------------------------------------------------------------

const SVG_FIXTURE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" xmlns:dc="http://purl.org/dc/elements/1.1/" width="640" height="480" viewBox="0 0 640 480">
  <title>Old title</title>
  <rect x="10" y="20" width="100" height="50" fill="blue"/>
</svg>
"#;

#[test]
fn svg_fields_roundtrip() {
    let dir = workdir("svg");
    let file = dir.join("pic.svg");
    std::fs::write(&file, SVG_FIXTURE).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Svg);
    assert_eq!(field(&insp, "svg.width"), Some("640"));
    assert_eq!(field(&insp, "svg.height"), Some("480"));
    assert_eq!(field(&insp, "svg.viewbox"), Some("0 0 640 480"));
    assert_eq!(field(&insp, "svg.title"), Some("Old title"));
    assert_eq!(field(&insp, "svg.description"), None);
    assert_eq!(field(&insp, "svg.creator"), None);

    // root attributes are writable — set/insert/remove all work
    let report = set(
        &file,
        vec![
            FieldEdit { key: "svg.width".into(), value: Some("800".into()) },
            FieldEdit { key: "svg.height".into(), value: Some("600".into()) },
            FieldEdit { key: "svg.viewbox".into(), value: Some("0 0 800 600".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "svg.width"), Some("800"));
    assert_eq!(field(&insp, "svg.height"), Some("600"));
    assert_eq!(field(&insp, "svg.viewbox"), Some("0 0 800 600"));

    // removing an attribute drops it cleanly from the tag
    let report = set(&file, vec![FieldEdit { key: "svg.viewbox".into(), value: None }]);
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "svg.viewbox"), None);
    assert_eq!(field(&insp, "svg.width"), Some("800"));

    let report = set(
        &file,
        vec![
            FieldEdit {
                key: "svg.title".into(),
                value: Some("A blue rectangle".into()),
            },
            FieldEdit {
                key: "svg.description".into(),
                value: Some("Rendered & tested".into()),
            },
            FieldEdit {
                key: "svg.creator".into(),
                value: Some("Jane Doe".into()),
            },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "svg.title"), Some("A blue rectangle"));
    assert_eq!(field(&insp, "svg.description"), Some("Rendered & tested"));
    assert_eq!(field(&insp, "svg.creator"), Some("Jane Doe"));

    // removal
    let report = set(
        &file,
        vec![FieldEdit {
            key: "svg.title".into(),
            value: None,
        }],
    );
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "svg.title"), None);
    assert_eq!(field(&insp, "svg.creator"), Some("Jane Doe"));
}

#[test]
fn svg_structure_lists_children() {
    let dir = workdir("svgstruct");
    let file = dir.join("doc.svg");
    let mut svg = String::from(
        r#"<?xml version="1.0"?>
<svg xmlns="http://www.w3.org/2000/svg" width="100" height="80">
  <title>Doc</title>
  <metadata><dc:creator>A</dc:creator></metadata>
  <defs><linearGradient id="g"/></defs>
  <rect width="10" height="10"/>
</svg>"#,
    );
    svg.push_str("EXTRA"); // trailing junk after </svg>
    std::fs::write(&file, &svg).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"DECL"), "kinds: {kinds:?}");
    assert!(kinds.contains(&"svg"));
    assert!(kinds.contains(&"title"));
    assert!(kinds.contains(&"metadata"));
    assert!(kinds.contains(&"defs"));
    assert!(kinds.contains(&"rect"));

    // rect segment spans exactly the <rect …/> element
    let rect = rep.segments.iter().find(|s| s.kind == "rect").unwrap();
    let off = rect.offset as usize;
    assert!(svg[off..off + rect.length as usize].starts_with("<rect"));
    assert!(rect.preview.as_deref().unwrap_or("").contains("width="));

    assert_eq!(rep.trailing_bytes, 5);
    assert!(rep
        .warnings
        .iter()
        .any(|w| w.contains("after the root element")));
}
