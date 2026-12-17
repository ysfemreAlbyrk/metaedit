//! End-to-end tests: generate minimal containers, edit metadata, verify,
//! and exercise the history/undo machinery.

use std::path::{Path, PathBuf};

use metaedit_core::{
    apply_edits, history_entries, inspect, restore_to, undo, EditOptions, FieldEdit, FieldStatus,
};

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("metaedit-tests")
        .join(format!("{}-{}", name, std::process::id()));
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
// fixture generators
// ---------------------------------------------------------------------------

fn png_bytes() -> Vec<u8> {
    fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(data.len() + 12);
        v.extend_from_slice(&(data.len() as u32).to_be_bytes());
        v.extend_from_slice(kind);
        v.extend_from_slice(data);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(data);
        v.extend_from_slice(&hasher.finalize().to_be_bytes());
        v
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let ihdr = [
        0, 0, 0, 1, // width 1
        0, 0, 0, 1, // height 1
        8, 6, 0, 0, 0, // 8-bit RGBA
    ];
    out.extend(chunk(b"IHDR", &ihdr));
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 255, 0, 0, 255], 6);
    out.extend(chunk(b"IDAT", &idat));
    out.extend(chunk(b"IEND", &[]));
    out
}

fn pdf_bytes() -> Vec<u8> {
    use lopdf::{dictionary, Document, Object};
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let page = dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    };
    let page_id = doc.add_object(page);
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![Object::Reference(page_id)],
        "Count" => 1,
    };
    doc.objects.insert(pages_id, pages.into());
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    let mut buf = Vec::new();
    doc.save_to(&mut buf).unwrap();
    buf
}

fn jpeg_bytes() -> Vec<u8> {
    // Minimal JPEG: SOI + a JFIF-ish APP0 + SOF0 (2x3, 8-bit, 3 comps) + EOI.
    vec![
        0xFF, 0xD8, // SOI
        0xFF, 0xE0, 0x00, 0x10, // APP0, len 16
        b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00,
        0xFF, 0xC0, 0x00, 0x11, // SOF0, len 17
        0x08, 0x00, 0x03, 0x00, 0x02, 0x03, // 8-bit, h=3, w=2, 3 components
        0x01, 0x22, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01,
        0xFF, 0xD9, // EOI
    ]
}

fn gif_bytes() -> Vec<u8> {
    // GIF89a, 4x3, GCT (4 colors, 8-bit res), interlaced image descriptor.
    let mut v = Vec::new();
    v.extend_from_slice(b"GIF89a");
    v.extend_from_slice(&[0x04, 0x00, 0x03, 0x00, 0xF1, 0x00, 0x00]); // LSD
    v.extend_from_slice(&[0u8; 12]); // GCT: 3 << (1+1) = 12 bytes
    v.extend_from_slice(&[0x2C, 0, 0, 0, 0, 0x04, 0x00, 0x03, 0x00, 0x40]); // interlaced
    v.extend_from_slice(&[0x02, 0x02, 0x44, 0x01, 0x00]); // LZW data
    v.push(0x3B);
    v
}

fn webp_bytes() -> Vec<u8> {
    // RIFF/WEBP with a single VP8L chunk: 10x20 lossless.
    let bits: u32 = 9 | (19 << 14); // w-1 | (h-1) << 14
    let mut payload = vec![0x2F];
    payload.extend_from_slice(&bits.to_le_bytes());
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&((12 + 8 + payload.len() + 1 - 8) as u32).to_le_bytes());
    v.extend_from_slice(b"WEBP");
    v.extend_from_slice(b"VP8L");
    v.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    v.extend_from_slice(&payload);
    v.push(0); // odd-size pad
    v
}

// ---------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------

#[test]
fn jpeg_exif_roundtrip() {
    let dir = workdir("jpeg");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, jpeg_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "exif.make".into(), value: Some("Canon".into()) },
            FieldEdit {
                key: "exif.datetime_original".into(),
                value: Some("2026-03-15 10:30:00".into()),
            },
            FieldEdit { key: "exif.gps_latitude".into(), value: Some("41.0082".into()) },
            FieldEdit { key: "exif.orientation".into(), value: Some("6".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "exif.make"), Some("Canon"));
    assert_eq!(field(&insp, "exif.datetime_original"), Some("2026-03-15 10:30:00"));
    let lat: f64 = field(&insp, "exif.gps_latitude").unwrap().parse().unwrap();
    assert!((lat - 41.0082).abs() < 0.0001);
    assert_eq!(field(&insp, "exif.orientation"), Some("6"));

    // removal
    let report = set(
        &file,
        vec![FieldEdit { key: "exif.make".into(), value: None }],
    );
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "exif.make"), None);

    // history + undo
    let entries = history_entries(&file).unwrap();
    assert!(entries.len() >= 2);
    undo(&file).unwrap(); // undoes removal -> make is back
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "exif.make"), Some("Canon"));
}

#[test]
fn png_text_and_exif_roundtrip() {
    let dir = workdir("png");
    let file = dir.join("render.png");
    std::fs::write(&file, png_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "png.title".into(), value: Some("Test Image".into()) },
            FieldEdit { key: "png.comment".into(), value: Some("héllo ünıcode".into()) },
            FieldEdit { key: "exif.software".into(), value: Some("metaedit".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "png.title"), Some("Test Image"));
    assert_eq!(field(&insp, "png.comment"), Some("héllo ünıcode"));
    assert_eq!(field(&insp, "exif.software"), Some("metaedit"));
}

#[test]
fn pdf_info_roundtrip() {
    let dir = workdir("pdf");
    let file = dir.join("doc.pdf");
    std::fs::write(&file, pdf_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "pdf.title".into(), value: Some("Quarterly Report".into()) },
            FieldEdit { key: "pdf.author".into(), value: Some("Jane Doe".into()) },
            FieldEdit { key: "pdf.keywords".into(), value: Some("finance, q1".into()) },
            FieldEdit {
                key: "pdf.creation_date".into(),
                value: Some("2020-01-02 03:04:05".into()),
            },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "pdf.title"), Some("Quarterly Report"));
    assert_eq!(field(&insp, "pdf.author"), Some("Jane Doe"));
    assert_eq!(field(&insp, "pdf.creation_date"), Some("2020-01-02 03:04:05"));
    assert_eq!(field(&insp, "pdf.page_count"), Some("1"));

    // restore to pre-edit snapshot
    let entries = history_entries(&file).unwrap();
    assert_eq!(entries.len(), 1);
    restore_to(&file, entries[0].id).unwrap();
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "pdf.title"), None);
}

#[test]
fn fs_times_and_copy_fallback() {
    let dir = workdir("fs");
    let file = dir.join("plain.bin");
    std::fs::write(&file, b"hello").unwrap();

    let report = set(
        &file,
        vec![FieldEdit {
            key: "fs.modified".into(),
            value: Some("2001-02-03 04:05:06".into()),
        }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "fs.modified"), Some("2001-02-03 04:05:06"));

    // fs.created on Windows should work; on other platforms it must fail cleanly
    let report = set(
        &file,
        vec![FieldEdit {
            key: "fs.created".into(),
            value: Some("2001-02-03 04:05:06".into()),
        }],
    );
    #[cfg(windows)]
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    #[cfg(not(windows))]
    assert!(!report.ok());
}

#[test]
fn explicit_output_copy() {
    let dir = workdir("copy");
    let file = dir.join("photo.jpg");
    let out = dir.join("photo-edited.jpg");
    std::fs::write(&file, jpeg_bytes()).unwrap();

    let report = apply_edits(
        &file,
        &[FieldEdit { key: "exif.artist".into(), value: Some("Jane".into()) }],
        &EditOptions { output: Some(out.clone()), ..Default::default() },
    )
    .unwrap();
    assert_eq!(report.strategy, metaedit_core::Strategy::Copy);
    assert_eq!(report.output_path, out);
    // original untouched
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "exif.artist"), None);
    // copy has the data
    let insp = inspect(&out).unwrap();
    assert_eq!(field(&insp, "exif.artist"), Some("Jane"));
}

#[test]
fn validation_errors_are_friendly() {
    let dir = workdir("errs");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, jpeg_bytes()).unwrap();

    // unknown field with suggestion
    let err = apply_edits(
        &file,
        &[FieldEdit { key: "exif.mak".into(), value: Some("x".into()) }],
        &EditOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, metaedit_core::ErrorCode::UnknownField);
    assert!(err.hint.unwrap().contains("exif.make"));

    // field not applicable to kind
    let err = apply_edits(
        &file,
        &[FieldEdit { key: "pdf.title".into(), value: Some("x".into()) }],
        &EditOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, metaedit_core::ErrorCode::FieldNotWritable);

    // invalid value
    let report = apply_edits(
        &file,
        &[FieldEdit {
            key: "exif.datetime_original".into(),
            value: Some("not a date".into()),
        }],
        &EditOptions::default(),
    )
    .unwrap();
    assert!(report
        .outcomes
        .iter()
        .any(|o| o.status == FieldStatus::Failed));
}

#[test]
fn file_facts_everywhere() {
    let dir = workdir("facts");
    let file = dir.join("weird.bin");
    std::fs::write(&file, b"\x00\x01\x02").unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "file.name"), Some("weird.bin"));
    assert_eq!(field(&insp, "file.extension"), Some("bin"));
    assert_eq!(field(&insp, "file.size_bytes"), Some("3"));
    assert_eq!(field(&insp, "file.type"), Some("other"));
    assert_eq!(field(&insp, "file.mime_type"), Some("application/octet-stream"));
    assert_eq!(field(&insp, "file.readonly"), Some("false"));
    assert!(field(&insp, "file.permissions").is_some());
    assert!(field(&insp, "file.directory").is_some());
    // fs.* fields still present on unknown kinds
    assert!(field(&insp, "fs.modified").is_some());
}

#[test]
fn jpeg_structural_facts() {
    let dir = workdir("jpgfacts");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, jpeg_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.width"), Some("2"));
    assert_eq!(field(&insp, "image.height"), Some("3"));
    assert_eq!(field(&insp, "image.bit_depth"), Some("8"));
    assert_eq!(field(&insp, "image.color_type"), Some("YCbCr"));
    assert_eq!(field(&insp, "image.compression"), Some("JPEG (baseline)"));
    assert_eq!(field(&insp, "image.interlace"), Some("Non-Interlaced"));
    assert_eq!(field(&insp, "file.mime_type"), Some("image/jpeg"));
    assert_eq!(field(&insp, "file.type"), Some("JPEG"));
}

#[test]
fn png_structural_facts() {
    let dir = workdir("pngfacts");
    let file = dir.join("render.png");
    std::fs::write(&file, png_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.width"), Some("1"));
    assert_eq!(field(&insp, "image.height"), Some("1"));
    assert_eq!(field(&insp, "image.bit_depth"), Some("8"));
    assert_eq!(field(&insp, "image.color_type"), Some("RGBA"));
    assert_eq!(field(&insp, "image.compression"), Some("Deflate"));
    assert_eq!(field(&insp, "image.interlace"), Some("Non-Interlaced"));
    assert!(field(&insp, "image.megapixels").is_some());
}

#[test]
fn gif_and_webp_facts() {
    let dir = workdir("gifwebp");

    let gif = dir.join("anim.gif");
    std::fs::write(&gif, gif_bytes()).unwrap();
    let insp = inspect(&gif).unwrap();
    assert_eq!(field(&insp, "image.width"), Some("4"));
    assert_eq!(field(&insp, "image.height"), Some("3"));
    assert_eq!(field(&insp, "image.color_type"), Some("Indexed"));
    assert_eq!(field(&insp, "image.compression"), Some("LZW"));
    assert_eq!(field(&insp, "image.interlace"), Some("Interlaced"));
    assert_eq!(field(&insp, "image.bit_depth"), Some("8"));
    assert_eq!(field(&insp, "file.mime_type"), Some("image/gif"));

    let webp = dir.join("pic.webp");
    std::fs::write(&webp, webp_bytes()).unwrap();
    let insp = inspect(&webp).unwrap();
    assert_eq!(field(&insp, "image.width"), Some("10"));
    assert_eq!(field(&insp, "image.height"), Some("20"));
    assert_eq!(field(&insp, "image.compression"), Some("VP8L (lossless)"));
    assert_eq!(field(&insp, "image.color_type"), Some("RGBA"));
}

#[test]
fn computed_fields_are_read_only() {
    let dir = workdir("ro");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, jpeg_bytes()).unwrap();

    // a key that doesn't exist at all → hard error with suggestion
    let err = apply_edits(
        &file,
        &[FieldEdit { key: "file.mime_typ".into(), value: Some("x".into()) }],
        &EditOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, metaedit_core::ErrorCode::UnknownField);

    // a computed-with-no-write-semantics field → FieldNotWritable
    let pdf = dir.join("doc.pdf");
    std::fs::write(&pdf, pdf_bytes()).unwrap();
    let err = apply_edits(
        &pdf,
        &[FieldEdit { key: "pdf.page_count".into(), value: Some("99".into()) }],
        &EditOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, metaedit_core::ErrorCode::FieldNotWritable);
}

// ---------------------------------------------------------------------------
// writable computed fields: file.* ops, xmp.packet, image resize
// ---------------------------------------------------------------------------

#[test]
fn file_rename_ext_and_readonly() {
    let dir = workdir("fileops");
    let file = dir.join("original.png");
    std::fs::write(&file, png_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "file.name".into(), value: Some("renamed.png".into()) },
            FieldEdit { key: "file.readonly".into(), value: Some("true".into()) },
        ],
    );
    let renamed = dir.join("renamed.png");
    assert_eq!(report.output_path, renamed);
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert!(!file.exists() && renamed.exists());

    let insp = inspect(&renamed).unwrap();
    assert_eq!(field(&insp, "file.name"), Some("renamed.png"));
    assert_eq!(field(&insp, "file.readonly"), Some("true"));

    // extension change renames too; clear the flag while we're here
    let report = set(
        &renamed,
        vec![
            FieldEdit { key: "file.extension".into(), value: Some("jpeg".into()) },
            FieldEdit { key: "file.readonly".into(), value: Some("false".into()) },
        ],
    );
    let with_ext = dir.join("renamed.jpeg");
    assert_eq!(report.output_path, with_ext);
    assert!(with_ext.exists());
    // cleanup so the temp dir can be removed on Windows
    let mut perm = std::fs::metadata(&with_ext).unwrap().permissions();
    perm.set_readonly(false);
    std::fs::set_permissions(&with_ext, perm).unwrap();

    // a path-separator name is rejected, not executed
    let report = set(
        &with_ext,
        vec![FieldEdit { key: "file.name".into(), value: Some("../evil.png".into()) }],
    );
    assert!(report
        .outcomes
        .iter()
        .any(|o| o.key == "file.name" && o.status == FieldStatus::Failed));
    assert!(with_ext.exists());
}

#[test]
fn file_size_bytes_resize() {
    let dir = workdir("filesize");
    let file = dir.join("blob.bin");
    std::fs::write(&file, b"0123456789").unwrap();

    let report = set(
        &file,
        vec![FieldEdit { key: "file.size_bytes".into(), value: Some("4".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 4);

    let report = set(
        &file,
        vec![FieldEdit { key: "file.size_bytes".into(), value: Some("8".into()) }],
    );
    assert!(report.ok());
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes, b"0123\0\0\0\0");
}

const XMP_SAMPLE: &str =
    "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF/></x:xmpmeta>";

#[test]
fn xmp_packet_jpeg_roundtrip() {
    let dir = workdir("xmpjpg");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, jpeg_bytes()).unwrap();

    let report = set(
        &file,
        vec![FieldEdit { key: "xmp.packet".into(), value: Some(XMP_SAMPLE.into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "xmp.packet"), Some(XMP_SAMPLE));

    // removal strips the APP1 XMP segment again
    let report = set(&file, vec![FieldEdit { key: "xmp.packet".into(), value: None }]);
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "xmp.packet"), None);
    // the file still parses as JPEG
    assert_eq!(field(&insp, "image.width"), Some("2"));
}

#[test]
fn xmp_packet_png_and_pdf() {
    let dir = workdir("xmppngpdf");

    let png = dir.join("render.png");
    std::fs::write(&png, png_bytes()).unwrap();
    let report = set(
        &png,
        vec![FieldEdit { key: "xmp.packet".into(), value: Some(XMP_SAMPLE.into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&png).unwrap();
    assert_eq!(field(&insp, "xmp.packet"), Some(XMP_SAMPLE));

    let pdf = dir.join("doc.pdf");
    std::fs::write(&pdf, pdf_bytes()).unwrap();
    let report = set(
        &pdf,
        vec![FieldEdit { key: "xmp.packet".into(), value: Some(XMP_SAMPLE.into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&pdf).unwrap();
    assert_eq!(field(&insp, "xmp.packet"), Some(XMP_SAMPLE));
    // removal drops the catalog Metadata entry
    let report = set(&pdf, vec![FieldEdit { key: "xmp.packet".into(), value: None }]);
    assert!(report.ok());
    assert_eq!(field(&inspect(&pdf).unwrap(), "xmp.packet"), None);
}

#[test]
fn image_structural_transforms() {
    let dir = workdir("transforms");
    let file = dir.join("tiny.png");
    std::fs::write(&file, png_bytes()).unwrap(); // 1x1 RGBA8

    // color type + bit depth: RGBA8 → grayscale 16-bit
    let report = set(
        &file,
        vec![
            FieldEdit { key: "image.color_type".into(), value: Some("grayscale".into()) },
            FieldEdit { key: "image.bit_depth".into(), value: Some("16".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.color_type"), Some("Grayscale"));
    assert_eq!(field(&insp, "image.bit_depth"), Some("16"));

    // megapixels resizes keeping the aspect
    let report = set(
        &file,
        vec![FieldEdit { key: "image.megapixels".into(), value: Some("0.000004".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.width"), Some("2"));
    assert_eq!(field(&insp, "image.height"), Some("2"));

    // PNG compression level
    let report = set(
        &file,
        vec![FieldEdit { key: "image.compression".into(), value: Some("best".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    // PNG interlace can't be encoded → honest failure, not a crash
    let report = set(
        &file,
        vec![FieldEdit { key: "image.interlace".into(), value: Some("Adam7".into()) }],
    );
    assert!(report
        .outcomes
        .iter()
        .any(|o| o.key == "image.interlace" && o.status == FieldStatus::Failed));
}

#[test]
fn jpeg_progressive_and_quality() {
    let dir = workdir("jpgxforms");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, jpeg_bytes_real()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "image.interlace".into(), value: Some("progressive".into()) },
            FieldEdit { key: "image.compression".into(), value: Some("80".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.interlace"), Some("Progressive"));
    assert_eq!(field(&insp, "image.compression"), Some("JPEG (progressive)"));
}

#[test]
fn pdf_version_header_edit() {
    let dir = workdir("pdfver");
    let file = dir.join("doc.pdf");
    std::fs::write(&file, pdf_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    let old_version = field(&insp, "pdf.version").map(str::to_string);
    assert!(old_version.is_some());

    let report = set(
        &file,
        vec![FieldEdit { key: "pdf.version".into(), value: Some("1.4".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "pdf.version"), Some("1.4"));
    // the on-disk header literally changed
    let bytes = std::fs::read(&file).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4"), "header: {:?}", &bytes[..8]);

    // bogus versions fail cleanly
    let report = set(
        &file,
        vec![FieldEdit { key: "pdf.version".into(), value: Some("9.9".into()) }],
    );
    assert!(!report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);
}

#[test]
fn gif_interlace_flag() {
    let dir = workdir("gifinter");
    // build a real decodable 2x2 GIF
    let mut buf = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut buf, 2, 2, &[]).unwrap();
        let mut rgba = vec![255u8; 2 * 2 * 4];
        let frame = gif::Frame::from_rgba_speed(2, 2, &mut rgba, 10);
        enc.write_frame(&frame).unwrap();
    }
    let file = dir.join("anim.gif");
    std::fs::write(&file, &buf).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.interlace"), Some("Non-Interlaced"));

    let report = set(
        &file,
        vec![FieldEdit { key: "image.interlace".into(), value: Some("interlaced".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.interlace"), Some("Interlaced"));
}

#[test]
fn mime_type_transcodes_and_renames() {
    let dir = workdir("transcode");
    let file = dir.join("pic.png");
    std::fs::write(&file, png_bytes()).unwrap();

    let report = set(
        &file,
        vec![FieldEdit { key: "file.mime_type".into(), value: Some("image/jpeg".into()) }],
    );
    let renamed = dir.join("pic.jpg");
    assert_eq!(report.output_path, renamed);
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert!(renamed.exists());

    // the transcode really happened — magic bytes now say JPEG
    let insp = inspect(&renamed).unwrap();
    assert_eq!(field(&insp, "file.type"), Some("JPEG"));
    assert_eq!(field(&insp, "file.mime_type"), Some("image/jpeg"));

    // non-image target fails cleanly
    let report = set(
        &renamed,
        vec![FieldEdit { key: "file.mime_type".into(), value: Some("application/pdf".into()) }],
    );
    assert!(report
        .outcomes
        .iter()
        .any(|o| o.key == "file.mime_type" && o.status == FieldStatus::Failed));
}

/// A real decodable JPEG (4x4) produced via jpeg-encoder.
fn jpeg_bytes_real() -> Vec<u8> {
    let mut buf = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut buf, 90);
    let data = vec![128u8; 4 * 4 * 3];
    enc.encode(&data, 4, 4, jpeg_encoder::ColorType::Rgb).unwrap();
    buf
}

#[test]
fn file_permissions_and_size_alias() {
    let dir = workdir("permssize");
    let file = dir.join("blob.bin");
    std::fs::write(&file, b"0123456789").unwrap();

    // human-readable size alias
    let report = set(
        &file,
        vec![FieldEdit { key: "file.size".into(), value: Some("4 KB".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 4096);

    // Windows attribute flags
    let report = set(
        &file,
        vec![FieldEdit { key: "file.permissions".into(), value: Some("+hidden".into()) }],
    );
    #[cfg(windows)]
    {
        assert!(report.ok(), "outcomes: {:?}", report.outcomes);
        let insp = inspect(&file).unwrap();
        assert!(field(&insp, "file.permissions").unwrap().contains("hidden"));
        let report = set(
            &file,
            vec![FieldEdit { key: "file.permissions".into(), value: Some("-hidden".into()) }],
        );
        assert!(report.ok());
        let insp = inspect(&file).unwrap();
        assert!(!field(&insp, "file.permissions").unwrap().contains("hidden"));
    }
    #[cfg(not(windows))]
    let _ = report;
}

#[test]
fn file_size_on_image_refits_content() {
    let dir = workdir("sizefit");
    // synthesize a real, decodable 64x64 PNG with noisy pixels
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba([(x % 251) as u8, (y % 241) as u8, ((x * y) % 229) as u8, 255])
    }));
    let mut png = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();

    // shrink: re-encode to reach the target — file must stay valid
    let file = dir.join("pic.png");
    std::fs::write(&file, &png).unwrap();
    let target = png.len() as u64 / 2;
    let report = set(
        &file,
        vec![FieldEdit { key: "file.size_bytes".into(), value: Some(target.to_string()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let got = std::fs::metadata(&file).unwrap().len();
    assert_eq!(got, target, "size {} != target {}", got, target);
    // still a valid, decodable PNG — magic intact, IEND-parsing ok
    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Png);
    image::load_from_memory(&std::fs::read(&file).unwrap()).expect("PNG must still decode");

    // grow: pad to exact target, still decodable
    let report = set(
        &file,
        vec![FieldEdit { key: "file.size".into(), value: Some("256 KB".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), 256 * 1024);
    image::load_from_memory(&std::fs::read(&file).unwrap()).expect("padded PNG must still decode");
}

#[test]
fn file_size_on_jpeg_bisects_quality() {
    let dir = workdir("sizefitjpg");
    // noisy 96x96 JPEG at quality 95 — real content to compress
    let img = image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(96, 96, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, ((x * 3 + y * 7) % 229) as u8])
    }));
    let rgb = img.to_rgb8();
    let mut jpeg = Vec::new();
    let mut enc = jpeg_encoder::Encoder::new(&mut jpeg, 95);
    enc.encode(&rgb, 96, 96, jpeg_encoder::ColorType::Rgb).unwrap();

    let file = dir.join("pic.jpg");
    std::fs::write(&file, &jpeg).unwrap();

    // ~40% of original — quality bisect should land it without downscale
    let target = jpeg.len() as u64 * 4 / 10;
    let report = set(
        &file,
        vec![FieldEdit { key: "file.size_bytes".into(), value: Some(target.to_string()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert_eq!(std::fs::metadata(&file).unwrap().len(), target);
    let decoded = image::load_from_memory(&std::fs::read(&file).unwrap())
        .expect("JPEG must still decode");
    assert_eq!((decoded.width(), decoded.height()), (96, 96));
    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Jpeg);
}

#[test]
fn png_resize_reencodes() {
    let dir = workdir("resize");
    let file = dir.join("tiny.png");
    std::fs::write(&file, png_bytes()).unwrap(); // 1x1

    let report = set(
        &file,
        vec![FieldEdit { key: "image.width".into(), value: Some("4".into()) }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    let insp = inspect(&file).unwrap();
    // aspect preserved when height is unset: 1x1 -> 4x4
    assert_eq!(field(&insp, "image.width"), Some("4"));
    assert_eq!(field(&insp, "image.height"), Some("4"));

    // broken/dirty values land as failed outcomes, not hard errors
    let report = set(
        &file,
        vec![FieldEdit { key: "image.width".into(), value: Some("banana".into()) }],
    );
    assert!(report
        .outcomes
        .iter()
        .any(|o| o.key == "image.width" && o.status == FieldStatus::Failed));
}

// ---------------------------------------------------------------------------
// structure analysis
// ---------------------------------------------------------------------------

fn png_with_weird_chunks() -> Vec<u8> {
    fn chunk(kind: &[u8; 4], data: &[u8], good_crc: bool) -> Vec<u8> {
        let mut v = Vec::with_capacity(data.len() + 12);
        v.extend_from_slice(&(data.len() as u32).to_be_bytes());
        v.extend_from_slice(kind);
        v.extend_from_slice(data);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(data);
        let crc = if good_crc { hasher.finalize() } else { hasher.finalize().wrapping_add(1) };
        v.extend_from_slice(&crc.to_be_bytes());
        v
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let ihdr = [0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0];
    out.extend(chunk(b"IHDR", &ihdr, true));
    out.extend(chunk(b"abCD", b"hidden payload", true)); // private ancillary chunk
    let idat = miniz_oxide::deflate::compress_to_vec_zlib(&[0, 255, 0, 0, 255], 6);
    out.extend(chunk(b"IDAT", &idat, false)); // intentionally broken CRC
    out.extend(chunk(b"IEND", &[], true));
    out.extend_from_slice(b"PK\x03\x04-secret-appendix"); // data after IEND
    out
}

#[test]
fn structure_png_anomalies() {
    let dir = workdir("structpng");
    let file = dir.join("weird.png");
    std::fs::write(&file, png_with_weird_chunks()).unwrap();

    let rep = metaedit_core::analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"IHDR") && kinds.contains(&"abCD") && kinds.contains(&"IEND"));
    // unknown chunk described as such
    let abcd = rep.segments.iter().find(|s| s.kind == "abCD").unwrap();
    assert!(abcd.description.contains("unknown chunk"));
    assert!(!abcd.critical); // first letter lowercase => ancillary
    // IDAT CRC is broken
    let idat = rep.segments.iter().find(|s| s.kind == "IDAT").unwrap();
    assert_eq!(idat.crc_ok, Some(false));
    // trailing data after IEND detected
    assert_eq!(rep.trailing_bytes, 20);
    assert!(rep.warnings.iter().any(|w| w.contains("after IEND")));
    assert!(rep.warnings.iter().any(|w| w.contains("CRC mismatch")));
}

#[test]
fn structure_jpeg_segments() {
    let dir = workdir("structjpg");
    let mut bytes = jpeg_bytes();
    bytes.extend_from_slice(b"hidden-after-eoi");
    let file = dir.join("photo.jpg");
    std::fs::write(&file, &bytes).unwrap();

    let rep = metaedit_core::analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"SOI"));
    assert!(kinds.contains(&"APP0") && kinds.contains(&"SOFC0") || kinds.contains(&"SOF0") || kinds.iter().any(|k| k.starts_with("SOF")));
    assert!(kinds.contains(&"EOI"));
    assert_eq!(rep.trailing_bytes, 16);
    assert!(rep.warnings.iter().any(|w| w.contains("after EOI")));
}

// ===========================================================================
// Patch mode — stored declaration rewritten, content bytes untouched
// ===========================================================================

fn set_mode(
    path: &Path,
    edits: Vec<FieldEdit>,
    mode: metaedit_core::EditMode,
) -> metaedit_core::EditReport {
    apply_edits(path, &edits, &EditOptions { mode, ..EditOptions::default() }).unwrap()
}

#[test]
fn png_patch_mode_pokes_ihdr() {
    let dir = workdir("png-patch");
    let file = dir.join("img.png");
    let orig = png_bytes();
    std::fs::write(&file, &orig).unwrap();

    let report = set_mode(
        &file,
        vec![
            FieldEdit { key: "image.width".into(), value: Some("64".into()) },
            FieldEdit { key: "image.height".into(), value: Some("32".into()) },
        ],
        metaedit_core::EditMode::Patch,
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    // readers trusting IHDR report the declared dims
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "image.width"), Some("64"));
    assert_eq!(field(&insp, "image.height"), Some("32"));

    let new = std::fs::read(&file).unwrap();
    assert_eq!(new.len(), orig.len(), "patch must never grow the file");
    // IDAT payload untouched — only IHDR bytes + its recomputed CRC differ
    let idat_pos = orig.windows(4).position(|w| w == b"IDAT").unwrap();
    let diffs: Vec<usize> = (0..orig.len()).filter(|&i| orig[i] != new[i]).collect();
    assert!(diffs.iter().all(|&i| i < idat_pos - 4), "diffs past IHDR: {diffs:?}");
    // IHDR CRC was recomputed: verify it against the patched payload
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(b"IHDR");
    hasher.update(&new[16..29]);
    let stored = u32::from_be_bytes(new[29..33].try_into().unwrap());
    assert_eq!(hasher.finalize(), stored, "IHDR CRC not recomputed");
}

#[test]
fn file_size_refuses_to_patch() {
    let dir = workdir("size-patch");
    let file = dir.join("img.png");
    std::fs::write(&file, png_bytes()).unwrap();

    for kind_file in [&file] {
        let report = set_mode(
            kind_file,
            vec![FieldEdit { key: "file.size".into(), value: Some("1".into()) }],
            metaedit_core::EditMode::Patch,
        );
        let o = &report.outcomes[0];
        assert_eq!(o.status, FieldStatus::Failed);
        assert!(
            o.message.as_deref().unwrap_or("").contains("OS reports the real byte count"),
            "unexpected message: {:?}",
            o.message
        );
    }
}

#[test]
fn png_patch_megapixels_derives_dim_lie() {
    let dir = workdir("patch-mp");
    let file = dir.join("img.png");
    std::fs::write(&file, png_bytes()).unwrap();

    // megapixels has no slot of its own — patch derives declared dims from
    // the declared aspect (1:1 here) so the reported MP lands on target.
    let report = set_mode(
        &file,
        vec![FieldEdit { key: "image.megapixels".into(), value: Some("2".into()) }],
        metaedit_core::EditMode::Patch,
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    let w: u32 = field(&insp, "image.width").unwrap().parse().unwrap();
    let h: u32 = field(&insp, "image.height").unwrap().parse().unwrap();
    assert!(w >= 1400 && w <= 1430 && h == w, "unexpected dims {w}x{h}");
    let mp: f64 = field(&insp, "image.megapixels").unwrap().parse().unwrap();
    assert!((mp - 2.0).abs() < 0.01);
}
