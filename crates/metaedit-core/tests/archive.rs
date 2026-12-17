//! End-to-end tests for the archive provider: ZIP comment round-trip,
//! read-only RAR4 / 7z facts, and RAR structure walking.

use std::io::Write;
use std::path::{Path, PathBuf};

use metaedit_core::{
    analyze_structure, apply_edits, inspect, EditOptions, FieldEdit, FieldStatus,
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

fn crc32(data: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(data);
    h.finalize()
}

// ---------------------------------------------------------------------------
// fixtures
// ---------------------------------------------------------------------------

/// A real ZIP produced by the `zip` crate: two stored entries plus an
/// optional archive comment.
fn zip_bytes(comment: Option<&str>) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored);
    w.start_file("hello.txt", opts).unwrap();
    w.write_all(b"hello world").unwrap(); // 11 bytes
    w.start_file("docs/readme.md", opts).unwrap();
    w.write_all(b"# readme\n").unwrap(); // 9 bytes
    if let Some(c) = comment {
        w.set_comment(c.to_string()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// Hand-built RAR4: marker + MAIN_HEAD + one FILE_HEAD + ENDARC_HEAD.
/// `with_comment` adds the MHD_COMMENT flag and a COMM_HEAD block.
fn rar4_bytes(with_comment: bool) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"Rar!\x1A\x07\x00"); // MARK_HEAD (7 bytes)

    // MAIN_HEAD: crc(2) type(1) flags(2) size(2) reserved(6)
    v.extend_from_slice(&[0x90, 0xCF]); // fake crc
    v.push(0x73);
    v.extend_from_slice(&(if with_comment { 0x0002u16 } else { 0 })
        .to_le_bytes());
    v.extend_from_slice(&13u16.to_le_bytes());
    v.extend_from_slice(&[0; 6]);

    if with_comment {
        // COMM_HEAD: head_size includes the add_size field; comment follows.
        let c = b"packed on build-42";
        v.extend_from_slice(&[0; 2]);
        v.push(0x75);
        v.extend_from_slice(&0x8000u16.to_le_bytes());
        v.extend_from_slice(&11u16.to_le_bytes());
        v.extend_from_slice(&(c.len() as u32).to_le_bytes());
        v.extend_from_slice(c);
    }

    // FILE_HEAD for "note.txt": 15 packed bytes, 123 unpacked.
    let name = b"note.txt";
    let data = b"compressed-data"; // 15 bytes
    let head_size = 32 + name.len() as u16;
    v.extend_from_slice(&[0; 2]); // crc
    v.push(0x74);
    v.extend_from_slice(&0x8000u16.to_le_bytes()); // data area follows
    v.extend_from_slice(&head_size.to_le_bytes());
    v.extend_from_slice(&(data.len() as u32).to_le_bytes()); // pack_size
    v.extend_from_slice(&123u32.to_le_bytes()); // unp_size
    v.push(3); // host_os: unix
    v.extend_from_slice(&0u32.to_le_bytes()); // file crc
    v.extend_from_slice(&0u32.to_le_bytes()); // ftime
    v.push(29); // unp_ver
    v.push(0x30); // method: store
    v.extend_from_slice(&(name.len() as u16).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes()); // file attr
    v.extend_from_slice(name);
    v.extend_from_slice(data);

    // ENDARC_HEAD
    v.extend_from_slice(&[0; 2]);
    v.push(0x7B);
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&7u16.to_le_bytes());
    v
}

/// Minimal 7z: signature header + a one-byte "next header" (kEnd).
fn sevenz_bytes() -> Vec<u8> {
    let next = [0x00u8];
    let mut tail = Vec::new();
    tail.extend_from_slice(&0u64.to_le_bytes()); // next header offset
    tail.extend_from_slice(&(next.len() as u64).to_le_bytes());
    tail.extend_from_slice(&crc32(&next).to_le_bytes());
    let start_crc = crc32(&tail);

    let mut v = Vec::new();
    v.extend_from_slice(b"7z\xBC\xAF\x27\x1C");
    v.extend_from_slice(&[0, 4]); // version 0.4
    v.extend_from_slice(&start_crc.to_le_bytes());
    v.extend_from_slice(&tail);
    v.extend_from_slice(&next);
    v
}

// ---------------------------------------------------------------------------
// ZIP
// ---------------------------------------------------------------------------

#[test]
fn zip_read_and_comment_roundtrip() {
    let dir = workdir("zip");
    let file = dir.join("docs.zip");
    std::fs::write(&file, zip_bytes(Some("initial comment"))).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.format"), Some("ZIP"));
    assert_eq!(field(&insp, "archive.comment"), Some("initial comment"));
    assert_eq!(field(&insp, "archive.file_count"), Some("2"));
    // Stored entries: packed size equals unpacked size (11 + 9 = 20).
    assert_eq!(field(&insp, "archive.compressed_size"), Some("20"));
    assert_eq!(field(&insp, "archive.uncompressed_size"), Some("20"));

    // Rewrite the comment via the engine.
    let report = set(
        &file,
        vec![FieldEdit {
            key: "archive.comment".into(),
            value: Some("updated by metaedit".into()),
        }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);
    assert_eq!(report.outcomes[0].status, FieldStatus::Applied);
    assert_eq!(report.outcomes[0].old.as_deref(), Some("initial comment"));

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.comment"), Some("updated by metaedit"));
    // other fields still intact after the rebuild
    assert_eq!(field(&insp, "archive.file_count"), Some("2"));

    // Sanity: the rewritten file is still a valid zip for other readers.
    let raw = std::fs::read(&file).unwrap();
    let mut za = zip::ZipArchive::new(std::io::Cursor::new(raw)).unwrap();
    assert_eq!(za.len(), 2);
    assert_eq!(za.by_name("hello.txt").unwrap().size(), 11);

    // Removal.
    let report = set(
        &file,
        vec![FieldEdit {
            key: "archive.comment".into(),
            value: None,
        }],
    );
    assert!(report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Removed);
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.comment"), None);
}

#[test]
fn zip_comment_from_scratch_and_too_long() {
    let dir = workdir("zipfresh");
    let file = dir.join("plain.zip");
    std::fs::write(&file, zip_bytes(None)).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.comment"), None);

    // Adding a comment to a comment-less EOCD.
    let report = set(
        &file,
        vec![FieldEdit {
            key: "archive.comment".into(),
            value: Some("added later".into()),
        }],
    );
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.comment"), Some("added later"));

    // Comments are capped at u16::MAX bytes.
    let report = set(
        &file,
        vec![FieldEdit {
            key: "archive.comment".into(),
            value: Some("x".repeat(70_000)),
        }],
    );
    assert!(!report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);
    // File kept its previous comment.
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.comment"), Some("added later"));
}

// ---------------------------------------------------------------------------
// RAR4
// ---------------------------------------------------------------------------

#[test]
fn rar4_facts() {
    let dir = workdir("rar");
    let file = dir.join("notes.rar");
    std::fs::write(&file, rar4_bytes(false)).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.format"), Some("RAR4"));
    assert_eq!(field(&insp, "archive.file_count"), Some("1"));
    assert_eq!(field(&insp, "archive.compressed_size"), Some("15"));
    assert_eq!(field(&insp, "archive.uncompressed_size"), Some("123"));
    assert_eq!(field(&insp, "archive.comment"), None);
}

#[test]
fn rar4_comment_read() {
    let dir = workdir("rarcmt");
    let file = dir.join("notes.rar");
    std::fs::write(&file, rar4_bytes(true)).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.format"), Some("RAR4"));
    assert_eq!(field(&insp, "archive.comment"), Some("packed on build-42"));
}

#[test]
fn rar_comment_write_fails_cleanly() {
    let dir = workdir("rarwrite");
    let file = dir.join("notes.rar");
    std::fs::write(&file, rar4_bytes(false)).unwrap();

    let report = set(
        &file,
        vec![FieldEdit {
            key: "archive.comment".into(),
            value: Some("nope".into()),
        }],
    );
    assert!(!report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);
    assert!(report.outcomes[0]
        .message
        .as_deref()
        .unwrap()
        .contains("not supported"));
    // bytes untouched
    assert_eq!(std::fs::read(&file).unwrap(), rar4_bytes(false));
}

// ---------------------------------------------------------------------------
// 7z
// ---------------------------------------------------------------------------

#[test]
fn sevenz_minimal_read() {
    let dir = workdir("7z");
    let file = dir.join("tiny.7z");
    std::fs::write(&file, sevenz_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "archive.format"), Some("7z"));
    // counts stay absent: the file table is a packed stream we can't decode
    assert_eq!(field(&insp, "archive.file_count"), None);
    assert_eq!(field(&insp, "archive.compressed_size"), None);
    assert_eq!(field(&insp, "archive.uncompressed_size"), None);
}

#[test]
fn sevenz_comment_write_fails_cleanly() {
    let dir = workdir("7zwrite");
    let file = dir.join("tiny.7z");
    std::fs::write(&file, sevenz_bytes()).unwrap();

    let report = set(
        &file,
        vec![FieldEdit {
            key: "archive.comment".into(),
            value: Some("nope".into()),
        }],
    );
    assert!(!report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);
}

// ---------------------------------------------------------------------------
// structure analysis
// ---------------------------------------------------------------------------

#[test]
fn structure_rar4_blocks() {
    let dir = workdir("structrar");
    let mut bytes = rar4_bytes(true);
    bytes.extend_from_slice(b"TAIL!"); // 5 trailing bytes
    let file = dir.join("notes.rar");
    std::fs::write(&file, &bytes).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec!["MARK_HEAD", "MAIN_HEAD", "COMM_HEAD", "FILE_HEAD", "ENDARC_HEAD"]
    );

    // MAIN_HEAD knows it declares a comment.
    let main = rep.segments.iter().find(|s| s.kind == "MAIN_HEAD").unwrap();
    assert!(main.description.contains("comment"));

    // COMM_HEAD previews the comment text.
    let comm = rep.segments.iter().find(|s| s.kind == "COMM_HEAD").unwrap();
    assert_eq!(comm.preview.as_deref(), Some("packed on build-42"));

    // FILE_HEAD previews the entry name.
    let file_seg = rep.segments.iter().find(|s| s.kind == "FILE_HEAD").unwrap();
    assert_eq!(file_seg.preview.as_deref(), Some("note.txt"));
    assert!(file_seg.description.contains("15 bytes packed"));

    // Trailing bytes after ENDARC are reported.
    assert_eq!(rep.trailing_bytes, 5);
    assert!(rep.warnings.iter().any(|w| w.contains("trailing data")));
}

#[test]
fn structure_7z_headers() {
    let dir = workdir("struct7z");
    let file = dir.join("tiny.7z");
    std::fs::write(&file, sevenz_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds, vec!["SIGNATURE", "NEXT_HEADER"]);

    let sig = &rep.segments[0];
    assert_eq!(sig.crc_ok, Some(true));
    assert!(sig.description.contains("0.4"));

    let nh = &rep.segments[1];
    assert_eq!(nh.offset, 32);
    assert_eq!(nh.length, 1);
    assert_eq!(nh.crc_ok, Some(true));
    assert_eq!(rep.trailing_bytes, 0);
}

#[test]
fn structure_rar4_truncated() {
    let dir = workdir("structrartrunc");
    // Chop the fixture inside the FILE_HEAD data area.
    let bytes = rar4_bytes(false)[..40].to_vec();
    let file = dir.join("broken.rar");
    std::fs::write(&file, &bytes).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"MARK_HEAD") && kinds.contains(&"MAIN_HEAD"));
    assert!(rep.warnings.iter().any(|w| w.contains("ENDARC")));
}
