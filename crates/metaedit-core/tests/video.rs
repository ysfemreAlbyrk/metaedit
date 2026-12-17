//! Video provider tests — hand-crafted fixtures:
//! - AVI: RIFF `AVI ` + avih + LIST hdrl/strl + LIST movi + LIST INFO
//! - MP4: ftyp + moov(mvhd + trak[tkhd+mdia(mdhd+hdlr+minf(stbl(stsd+stts))]) + mdat
//! - MKV: EBML header + Segment(Info + Tracks + Tags)

use std::path::{Path, PathBuf};

use metaedit_core::{
    analyze_structure, apply_edits, inspect, undo, EditOptions, FieldEdit, FieldStatus,
};

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join("metaedit-video-tests")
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

// ===========================================================================
// AVI fixture
// ===========================================================================

fn riff_chunk(fcc: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(fcc);
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    if data.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn riff_list(kind: &[u8; 4], children: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"LIST");
    v.extend_from_slice(&((4 + children.len()) as u32).to_le_bytes());
    v.extend_from_slice(kind);
    v.extend_from_slice(children);
    if children.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn avi_bytes() -> Vec<u8> {
    // avih (AVIMAINHEADER, 56 bytes)
    let mut avih = Vec::new();
    avih.extend_from_slice(&40000u32.to_le_bytes()); // µs/frame → 25 fps
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&0u32.to_le_bytes());
    avih.extend_from_slice(&0x10u32.to_le_bytes()); // AVIF_HASINDEX
    avih.extend_from_slice(&1500u32.to_le_bytes()); // total frames → 60 s
    avih.extend_from_slice(&0u32.to_le_bytes()); // initial frames
    avih.extend_from_slice(&1u32.to_le_bytes()); // streams
    avih.extend_from_slice(&0u32.to_le_bytes()); // suggested buffer
    avih.extend_from_slice(&640u32.to_le_bytes()); // width
    avih.extend_from_slice(&480u32.to_le_bytes()); // height
    avih.extend_from_slice(&[0u8; 16]); // reserved
    assert_eq!(avih.len(), 56);

    // strh (AVISTREAMHEADER, 56 bytes)
    let mut strh = Vec::new();
    strh.extend_from_slice(b"vids"); // fccType
    strh.extend_from_slice(b"XVID"); // fccHandler
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwFlags
    strh.extend_from_slice(&0u16.to_le_bytes()); // wPriority
    strh.extend_from_slice(&0u16.to_le_bytes()); // wLanguage
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwInitialFrames
    strh.extend_from_slice(&1u32.to_le_bytes()); // dwScale
    strh.extend_from_slice(&25u32.to_le_bytes()); // dwRate → 25 fps
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwStart
    strh.extend_from_slice(&1500u32.to_le_bytes()); // dwLength
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwSuggestedBufferSize
    strh.extend_from_slice(&u32::MAX.to_le_bytes()); // dwQuality
    strh.extend_from_slice(&0u32.to_le_bytes()); // dwSampleSize
    strh.extend_from_slice(&0u16.to_le_bytes()); // rcFrame left
    strh.extend_from_slice(&0u16.to_le_bytes()); // top
    strh.extend_from_slice(&640u16.to_le_bytes()); // right
    strh.extend_from_slice(&480u16.to_le_bytes()); // bottom
    assert_eq!(strh.len(), 56);

    // strf (BITMAPINFOHEADER, 40 bytes)
    let mut strf = Vec::new();
    strf.extend_from_slice(&40u32.to_le_bytes()); // biSize
    strf.extend_from_slice(&640i32.to_le_bytes()); // biWidth
    strf.extend_from_slice(&480i32.to_le_bytes()); // biHeight
    strf.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    strf.extend_from_slice(&24u16.to_le_bytes()); // biBitCount
    strf.extend_from_slice(b"XVID"); // biCompression
    strf.extend_from_slice(&[0u8; 20]); // sizeImage + ppm×2 + colors×2
    assert_eq!(strf.len(), 40);

    let strl = riff_list(b"strl", &[riff_chunk(b"strh", &strh), riff_chunk(b"strf", &strf)].concat());
    let mut hdrl_body = riff_chunk(b"avih", &avih);
    hdrl_body.extend_from_slice(&strl);
    let hdrl = riff_list(b"hdrl", &hdrl_body);

    let info = riff_list(
        b"INFO",
        &[
            riff_chunk(b"INAM", b"Old Title\0"),
            riff_chunk(b"IART", b"Jane Doe\0"),
            riff_chunk(b"ICRD", b"2001-05-04\0"),
            riff_chunk(b"ISFT", b"TestApp 1.0\0"),
            // unmapped entry — must survive rebuilds
            riff_chunk(b"IENG", b"John Engineer\0"),
        ]
        .concat(),
    );

    let movi = riff_list(
        b"movi",
        &[riff_chunk(b"00dc", &[0xAB; 16]), riff_chunk(b"01wb", &[0xCD; 8])].concat(),
    );

    let junk = riff_chunk(b"JUNK", &[0; 6]);

    let mut body = Vec::new();
    body.extend_from_slice(&hdrl);
    body.extend_from_slice(&info);
    body.extend_from_slice(&movi);
    body.extend_from_slice(&junk);

    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"AVI ");
    out.extend_from_slice(&body);
    out
}

#[test]
fn avi_read_and_structure() {
    let dir = workdir("avi-read");
    let file = dir.join("clip.avi");
    std::fs::write(&file, avi_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Avi);
    assert_eq!(field(&insp, "video.title"), Some("Old Title"));
    assert_eq!(field(&insp, "video.artist"), Some("Jane Doe"));
    assert_eq!(field(&insp, "video.year"), Some("2001"));
    assert_eq!(field(&insp, "video.encoder"), Some("TestApp 1.0"));
    assert_eq!(field(&insp, "video.codec"), Some("xvid"));
    assert_eq!(field(&insp, "video.width"), Some("640"));
    assert_eq!(field(&insp, "video.height"), Some("480"));
    assert_eq!(field(&insp, "video.fps"), Some("25"));
    assert_eq!(field(&insp, "video.duration_seconds"), Some("60"));
    assert_eq!(field(&insp, "video.duration"), Some("0:01:00"));
    assert_eq!(field(&insp, "video.tag_type"), Some("AVI INFO"));
    // unmapped INFO entry surfaced read-only
    assert_eq!(field(&insp, "video.info_IENG"), Some("John Engineer"));
}

#[test]
fn avi_info_roundtrip() {
    let dir = workdir("avi-write");
    let file = dir.join("clip.avi");
    std::fs::write(&file, avi_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "video.title".into(), value: Some("New Title".into()) },
            FieldEdit { key: "video.genre".into(), value: Some("Documentary".into()) },
            FieldEdit { key: "video.comment".into(), value: Some("first take".into()) },
            FieldEdit { key: "video.artist".into(), value: None }, // remove Jane Doe
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "video.title"), Some("New Title"));
    assert_eq!(field(&insp, "video.genre"), Some("Documentary"));
    assert_eq!(field(&insp, "video.comment"), Some("first take"));
    assert_eq!(field(&insp, "video.artist"), None);
    // preserved: encoder + unmapped IENG + facts intact
    assert_eq!(field(&insp, "video.encoder"), Some("TestApp 1.0"));
    assert_eq!(field(&insp, "video.info_IENG"), Some("John Engineer"));
    assert_eq!(field(&insp, "video.codec"), Some("xvid"));
    assert_eq!(field(&insp, "video.width"), Some("640"));

    // RIFF still well-formed: last 4-byte size covers the file
    let bytes = std::fs::read(&file).unwrap();
    let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    assert_eq!(riff_size + 8, bytes.len());

    // history undo restores the original INFO
    undo(&file).unwrap();
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "video.title"), Some("Old Title"));
    assert_eq!(field(&insp, "video.artist"), Some("Jane Doe"));
}

#[test]
fn avi_year_validation() {
    let dir = workdir("avi-year");
    let file = dir.join("clip.avi");
    std::fs::write(&file, avi_bytes()).unwrap();

    let report = set(
        &file,
        vec![FieldEdit { key: "video.year".into(), value: Some("nineteen ninety".into()) }],
    );
    assert!(!report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);

    let report = set(
        &file,
        vec![FieldEdit { key: "video.year".into(), value: Some("2024".into()) }],
    );
    assert!(report.ok());
    assert_eq!(field(&inspect(&file).unwrap(), "video.year"), Some("2024"));
}

#[test]
fn avi_structure() {
    let dir = workdir("avi-struct");
    let file = dir.join("clip.avi");
    std::fs::write(&file, avi_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"RIFF"));
    for want in ["avih", "strh", "strf", "INAM", "IART", "ICRD", "ISFT", "JUNK", "00dc"] {
        assert!(kinds.contains(&want), "missing segment {want} in {kinds:?}");
    }
    let lists: Vec<&String> = rep
        .segments
        .iter()
        .filter(|s| s.kind == "LIST")
        .map(|s| &s.description)
        .collect();
    assert!(lists.iter().any(|d| d.contains("hdrl")));
    assert!(lists.iter().any(|d| d.contains("INFO")));
    assert!(lists.iter().any(|d| d.contains("movi")));
    let inam = rep.segments.iter().find(|s| s.kind == "INAM").unwrap();
    assert!(inam.preview.as_deref().unwrap_or("").contains("Old Title"));
    assert_eq!(rep.trailing_bytes, 0);
}

// ===========================================================================
// MP4 fixture
// ===========================================================================

fn mp4_box(fcc: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&((8 + content.len()) as u32).to_be_bytes());
    v.extend_from_slice(fcc);
    v.extend_from_slice(content);
    v
}

fn mvhd() -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(&[0, 0, 0, 0]); // version + flags
    c.extend_from_slice(&0u32.to_be_bytes()); // creation
    c.extend_from_slice(&0u32.to_be_bytes()); // modification
    c.extend_from_slice(&1000u32.to_be_bytes()); // timescale
    c.extend_from_slice(&61000u32.to_be_bytes()); // duration → 61 s
    c.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
    c.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
    c.extend_from_slice(&[0u8; 10]); // reserved
    for (i, val) in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000].iter().enumerate() {
        let _ = i;
        c.extend_from_slice(&val.to_be_bytes()); // unity matrix
    }
    c.extend_from_slice(&[0u8; 24]); // pre_defined
    c.extend_from_slice(&2u32.to_be_bytes()); // next_track_id
    assert_eq!(c.len(), 100);
    mp4_box(b"mvhd", &c)
}

fn tkhd() -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(&[0, 0, 0, 7]); // flags: enabled|in_movie|in_preview
    c.extend_from_slice(&0u32.to_be_bytes()); // creation
    c.extend_from_slice(&0u32.to_be_bytes()); // modification
    c.extend_from_slice(&1u32.to_be_bytes()); // track_id
    c.extend_from_slice(&0u32.to_be_bytes()); // reserved
    c.extend_from_slice(&61000u32.to_be_bytes()); // duration
    c.extend_from_slice(&[0u8; 8]); // reserved
    c.extend_from_slice(&[0u8; 8]); // layer + alt_group + volume + reserved
    for val in [0x0001_0000u32, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000] {
        c.extend_from_slice(&val.to_be_bytes());
    }
    c.extend_from_slice(&(640u32 << 16).to_be_bytes()); // width 16.16
    c.extend_from_slice(&(480u32 << 16).to_be_bytes()); // height 16.16
    assert_eq!(c.len(), 84);
    mp4_box(b"tkhd", &c)
}

fn mdhd() -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(&[0, 0, 0, 0]);
    c.extend_from_slice(&0u32.to_be_bytes());
    c.extend_from_slice(&0u32.to_be_bytes());
    c.extend_from_slice(&12800u32.to_be_bytes()); // timescale
    c.extend_from_slice(&780800u32.to_be_bytes()); // duration → 61 s
    c.extend_from_slice(&0x55C4u16.to_be_bytes()); // language 'und'
    c.extend_from_slice(&0u16.to_be_bytes()); // quality
    mp4_box(b"mdhd", &c)
}

fn hdlr_vide() -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(&[0, 0, 0, 0]); // version + flags
    c.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
    c.extend_from_slice(b"vide"); // handler type
    c.extend_from_slice(&[0u8; 12]); // reserved
    c.extend_from_slice(b"VideoHandler\0");
    mp4_box(b"hdlr", &c)
}

fn stsd_avc1() -> Vec<u8> {
    // VisualSampleEntry body (78 bytes)
    let mut e = Vec::new();
    e.extend_from_slice(&[0u8; 6]); // reserved
    e.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
    e.extend_from_slice(&[0u8; 16]); // pre_defined + reserved
    e.extend_from_slice(&640u16.to_be_bytes()); // width
    e.extend_from_slice(&480u16.to_be_bytes()); // height
    e.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // horizresolution
    e.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // vertresolution
    e.extend_from_slice(&0u32.to_be_bytes()); // reserved
    e.extend_from_slice(&1u16.to_be_bytes()); // frame_count
    e.extend_from_slice(&[0u8; 32]); // compressorname
    e.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
    e.extend_from_slice(&0xFFFFu16.to_be_bytes()); // pre_defined
    assert_eq!(e.len(), 78);
    let entry = mp4_box(b"avc1", &e);

    let mut c = Vec::new();
    c.extend_from_slice(&[0, 0, 0, 0]); // version + flags
    c.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    c.extend_from_slice(&entry);
    mp4_box(b"stsd", &c)
}

fn stts() -> Vec<u8> {
    let mut c = Vec::new();
    c.extend_from_slice(&[0, 0, 0, 0]);
    c.extend_from_slice(&1u32.to_be_bytes()); // entry_count
    c.extend_from_slice(&1525u32.to_be_bytes()); // sample_count
    c.extend_from_slice(&512u32.to_be_bytes()); // sample_delta (12800/512 = 25 fps)
    mp4_box(b"stts", &c)
}

fn mp4_bytes() -> Vec<u8> {
    let mut ftyp = Vec::new();
    ftyp.extend_from_slice(b"isom");
    ftyp.extend_from_slice(&512u32.to_be_bytes());
    ftyp.extend_from_slice(b"isom");
    ftyp.extend_from_slice(b"iso2");
    let ftyp = mp4_box(b"ftyp", &ftyp);

    let stbl = mp4_box(b"stbl", &[stsd_avc1(), stts()].concat());
    let minf = mp4_box(b"minf", &stbl);
    let mdia = mp4_box(b"mdia", &[mdhd(), hdlr_vide(), minf].concat());
    let trak = mp4_box(b"trak", &[tkhd(), mdia].concat());
    let moov = mp4_box(b"moov", &[mvhd(), trak].concat());
    let mdat = mp4_box(b"mdat", &[1, 2, 3, 4]);

    [ftyp, moov, mdat].concat()
}

#[test]
fn mp4_read_facts() {
    let dir = workdir("mp4-read");
    let file = dir.join("clip.mp4");
    std::fs::write(&file, mp4_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Mp4);
    assert_eq!(field(&insp, "video.duration_seconds"), Some("61"));
    assert_eq!(field(&insp, "video.duration"), Some("0:01:01"));
    assert_eq!(field(&insp, "video.width"), Some("640"));
    assert_eq!(field(&insp, "video.height"), Some("480"));
    assert_eq!(field(&insp, "video.codec"), Some("h264"));
    assert_eq!(field(&insp, "video.fps"), Some("25"));
    assert_eq!(field(&insp, "video.tag_type"), Some("none (no ilst atom)"));
    // all writable fields emitted (absent)
    for k in ["video.title", "video.artist", "video.album", "video.genre",
              "video.year", "video.comment", "video.description",
              "video.copyright", "video.encoder"] {
        assert!(insp.fields.iter().any(|f| f.key == k && f.writable), "missing {k}");
    }
}

#[test]
fn mp4_ilst_roundtrip() {
    let dir = workdir("mp4-write");
    let file = dir.join("clip.mp4");
    std::fs::write(&file, mp4_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit { key: "video.title".into(), value: Some("Bosphorus Trip".into()) },
            FieldEdit { key: "video.artist".into(), value: Some("Jane".into()) },
            FieldEdit { key: "video.genre".into(), value: Some("Documentary".into()) },
            FieldEdit { key: "video.year".into(), value: Some("2024".into()) },
            FieldEdit { key: "video.comment".into(), value: Some("shot on phone".into()) },
            FieldEdit { key: "video.description".into(), value: Some("long take".into()) },
            FieldEdit { key: "video.copyright".into(), value: Some("© Jane 2024".into()) },
            FieldEdit { key: "video.encoder".into(), value: Some("metaedit".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "video.title"), Some("Bosphorus Trip"));
    assert_eq!(field(&insp, "video.artist"), Some("Jane"));
    assert_eq!(field(&insp, "video.genre"), Some("Documentary"));
    assert_eq!(field(&insp, "video.year"), Some("2024"));
    assert_eq!(field(&insp, "video.comment"), Some("shot on phone"));
    assert_eq!(field(&insp, "video.description"), Some("long take"));
    assert_eq!(field(&insp, "video.copyright"), Some("© Jane 2024"));
    assert_eq!(field(&insp, "video.encoder"), Some("metaedit"));
    assert_eq!(field(&insp, "video.tag_type"), Some("MP4 ilst"));

    // removal
    let report = set(
        &file,
        vec![FieldEdit { key: "video.artist".into(), value: None }],
    );
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "video.artist"), None);
    assert_eq!(field(&insp, "video.title"), Some("Bosphorus Trip"));
}

#[test]
fn mp4_structure() {
    let dir = workdir("mp4-struct");
    let file = dir.join("clip.mp4");
    std::fs::write(&file, mp4_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    for want in ["ftyp", "moov", "mvhd", "trak", "tkhd", "mdia", "mdhd", "hdlr",
                 "minf", "stbl", "stsd", "avc1", "stts", "mdat"] {
        assert!(kinds.contains(&want), "missing segment {want} in {kinds:?}");
    }
    let ftyp = rep.segments.iter().find(|s| s.kind == "ftyp").unwrap();
    assert!(ftyp.preview.as_deref().unwrap_or("").contains("isom"));
    let mvhd = rep.segments.iter().find(|s| s.kind == "mvhd").unwrap();
    assert!(mvhd.preview.as_deref().unwrap_or("").contains("61.000s"));
    assert_eq!(rep.trailing_bytes, 0);
}

#[test]
fn mp4_structure_after_write_shows_ilst() {
    let dir = workdir("mp4-struct-ilst");
    let file = dir.join("clip.mp4");
    std::fs::write(&file, mp4_bytes()).unwrap();
    set(&file, vec![FieldEdit { key: "video.title".into(), value: Some("T".into()) }]);

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"udta") && kinds.contains(&"meta") && kinds.contains(&"ilst"),
            "missing tag boxes in {kinds:?}");
}

// ===========================================================================
// MKV / WebM fixture (EBML)
// ===========================================================================

fn eid(id: u32) -> Vec<u8> {
    let b = id.to_be_bytes();
    let n = b.iter().position(|&x| x != 0).unwrap_or(3);
    b[n..].to_vec()
}

fn esize(len: usize) -> Vec<u8> {
    if len < 0x7F {
        vec![0x80 | len as u8]
    } else if len < 0x3FFF {
        vec![0x40 | (len >> 8) as u8, len as u8]
    } else if len < 0x1F_FFFF {
        vec![0x20 | (len >> 16) as u8, (len >> 8) as u8, len as u8]
    } else {
        vec![0x10 | (len >> 24) as u8, (len >> 16) as u8, (len >> 8) as u8, len as u8]
    }
}

fn el(id: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = eid(id);
    v.extend_from_slice(&esize(payload.len()));
    v.extend_from_slice(payload);
    v
}

fn euint(id: u32, val: u64) -> Vec<u8> {
    let b = val.to_be_bytes();
    let n = b.iter().position(|&x| x != 0).unwrap_or(7);
    el(id, &b[n..])
}

fn etext(id: u32, s: &str) -> Vec<u8> {
    el(id, s.as_bytes())
}

fn mkv_bytes() -> Vec<u8> {
    let ebml = el(
        0x1A45DFA3,
        &[
            euint(0x4286, 1), // EBMLVersion
            euint(0x42F7, 1), // EBMLReadVersion
            euint(0x42F2, 4), // MaxIDLength
            euint(0x42F3, 8), // MaxSizeLength
            etext(0x4282, "matroska"),
            euint(0x4287, 4),
        ]
        .concat(),
    );

    let info = el(
        0x1549A966,
        &[
            euint(0x2AD7B1, 1_000_000),        // TimecodeScale (µs)
            el(0x4489, &90000.0f64.to_be_bytes()), // Duration = 90000 ticks → 90 s
            etext(0x7BA9, "Info Title"),
            etext(0x4D80, "libebml v1.4.4"),
            etext(0x5741, "HandBrake 1.7"),
        ]
        .concat(),
    );

    let video_settings = el(0xE0, &[euint(0xB0, 1920), euint(0xBA, 1080)].concat());
    let track = el(
        0xAE,
        &[
            euint(0xD7, 1),        // TrackNumber
            euint(0x83, 1),        // TrackType = video
            etext(0x86, "V_MPEG4/ISO/AVC"),
            euint(0x23E383, 40_000_000), // DefaultDuration 40 ms → 25 fps
            video_settings,
        ]
        .concat(),
    );
    let tracks = el(0x1654AE6B, &track);

    let tags = el(
        0x1254C367,
        &el(
            0x7373,
            &[
                el(0x67C8, &[etext(0x45A3, "TITLE"), etext(0x4487, "Tagged Title")].concat()),
                el(0x67C8, &[etext(0x45A3, "ARTIST"), etext(0x4487, "MKV Artist")].concat()),
                el(0x67C8, &[etext(0x45A3, "GENRE"), etext(0x4487, "Doc")].concat()),
            ]
            .concat(),
        ),
    );

    let segment = el(0x18538067, &[info, tracks, tags].concat());
    [ebml, segment].concat()
}

#[test]
fn mkv_read_facts() {
    let dir = workdir("mkv-read");
    let file = dir.join("clip.mkv");
    std::fs::write(&file, mkv_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(insp.kind, metaedit_core::FileKind::Mkv);
    // SimpleTag beats Info.Title
    assert_eq!(field(&insp, "video.title"), Some("Tagged Title"));
    assert_eq!(field(&insp, "video.artist"), Some("MKV Artist"));
    assert_eq!(field(&insp, "video.genre"), Some("Doc"));
    assert_eq!(field(&insp, "video.encoder"), Some("HandBrake 1.7"));
    assert_eq!(field(&insp, "video.codec"), Some("h264"));
    assert_eq!(field(&insp, "video.width"), Some("1920"));
    assert_eq!(field(&insp, "video.height"), Some("1080"));
    assert_eq!(field(&insp, "video.fps"), Some("25"));
    assert_eq!(field(&insp, "video.duration_seconds"), Some("90"));
    assert_eq!(field(&insp, "video.duration"), Some("0:01:30"));
    assert_eq!(field(&insp, "video.tag_type"), Some("EBML Tags"));
}

#[test]
fn mkv_write_is_rejected_cleanly() {
    let dir = workdir("mkv-write");
    let file = dir.join("clip.mkv");
    let original = mkv_bytes();
    std::fs::write(&file, &original).unwrap();

    let report = set(
        &file,
        vec![FieldEdit { key: "video.title".into(), value: Some("x".into()) }],
    );
    assert!(!report.ok());
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);
    assert!(report.outcomes[0]
        .message
        .as_deref()
        .unwrap_or("")
        .contains("mkv"));
    // bytes untouched
    assert_eq!(std::fs::read(&file).unwrap(), original);
    assert_eq!(field(&inspect(&file).unwrap(), "video.title"), Some("Tagged Title"));
}

#[test]
fn mkv_structure() {
    let dir = workdir("mkv-struct");
    let file = dir.join("clip.mkv");
    std::fs::write(&file, mkv_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    for want in ["EBML", "Segment", "Info", "TimecodeScale", "Duration", "Title",
                 "MuxingApp", "WritingApp", "Tracks", "TrackEntry", "TrackType",
                 "CodecID", "Video", "PixelWidth", "PixelHeight", "DefaultDuration",
                 "Tags", "Tag", "SimpleTag", "TagName", "TagString"] {
        assert!(kinds.contains(&want), "missing segment {want} in {kinds:?}");
    }
    let title = rep.segments.iter().find(|s| s.kind == "Title").unwrap();
    assert!(title.preview.as_deref().unwrap_or("").contains("Info Title"));
    let st = rep.segments.iter().find(|s| s.kind == "SimpleTag").unwrap();
    assert!(st.preview.as_deref().unwrap_or("").contains("TITLE"));
    assert_eq!(rep.trailing_bytes, 0);
}

// ===========================================================================
// Patch mode — stored declarations rewritten, content bytes untouched
// ===========================================================================

fn set_mode(
    path: &Path,
    edits: Vec<FieldEdit>,
    mode: metaedit_core::EditMode,
) -> metaedit_core::EditReport {
    apply_edits(path, &edits, &EditOptions { mode, ..EditOptions::default() }).unwrap()
}

#[test]
fn avi_patch_mode_pokes_header_facts() {
    let dir = workdir("avi-patch");
    let file = dir.join("clip.avi");
    let orig = avi_bytes();
    std::fs::write(&file, &orig).unwrap();

    let report = set_mode(
        &file,
        vec![
            FieldEdit { key: "video.width".into(), value: Some("1920".into()) },
            FieldEdit { key: "video.height".into(), value: Some("1080".into()) },
            FieldEdit { key: "video.fps".into(), value: Some("30".into()) },
            FieldEdit { key: "video.duration_seconds".into(), value: Some("120".into()) },
        ],
        metaedit_core::EditMode::Patch,
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    // the file reports the new declarations…
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "video.width"), Some("1920"));
    assert_eq!(field(&insp, "video.height"), Some("1080"));
    assert_eq!(field(&insp, "video.fps"), Some("30"));
    // µs/frame is quantized to 33333 for 30fps — 3600 declared frames at
    // that step reads back 119.9988s, honestly.
    assert_eq!(field(&insp, "video.duration_seconds"), Some("119.999"));

    // …yet not a single byte was added — frame data is literally the same.
    let new = std::fs::read(&file).unwrap();
    assert_eq!(new.len(), orig.len());
    // every diff must sit inside avih/strh/strf headers; the movi payload
    // (16×0xAB, 8×0xCD markers) is untouched.
    let diffs: Vec<usize> = (0..orig.len()).filter(|&i| orig[i] != new[i]).collect();
    let movi_pos = orig.windows(4).position(|w| w == b"movi").unwrap();
    assert!(diffs.iter().all(|&i| i < movi_pos), "diffs inside movi: {diffs:?}");
}

#[test]
fn mp4_patch_mode_rewrites_timing_atoms() {
    let dir = workdir("mp4-patch");
    let file = dir.join("clip.mp4");
    let orig = mp4_bytes();
    std::fs::write(&file, &orig).unwrap();

    let report = set_mode(
        &file,
        vec![
            FieldEdit { key: "video.duration_seconds".into(), value: Some("30".into()) },
            FieldEdit { key: "video.width".into(), value: Some("1280".into()) },
            FieldEdit { key: "video.height".into(), value: Some("720".into()) },
            FieldEdit { key: "video.fps".into(), value: Some("60".into()) },
        ],
        metaedit_core::EditMode::Patch,
    );

    // duration + tkhd dims applied; fps honestly refuses (stts is timing, not a label)
    let fps_out = report.outcomes.iter().find(|o| o.key == "video.fps").unwrap();
    assert_eq!(fps_out.status, FieldStatus::Failed);
    assert!(fps_out.message.as_deref().unwrap_or("").contains("stts"));
    for o in &report.outcomes {
        if o.key != "video.fps" {
            assert_eq!(o.status, FieldStatus::Applied, "{:?}", o);
        }
    }

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "video.duration_seconds"), Some("30"));
    assert_eq!(field(&insp, "video.width"), Some("1280"));
    assert_eq!(field(&insp, "video.height"), Some("720"));
    // fps is *derived* (samples ÷ media duration): halving the declared
    // duration doubles the reported fps — the fake propagates consistently.
    assert_eq!(field(&insp, "video.fps"), Some("50.833"));

    // mdat payload untouched, size identical
    let new = std::fs::read(&file).unwrap();
    assert_eq!(new.len(), orig.len());
    let mdat_pos = orig.windows(4).position(|w| w == b"mdat").unwrap();
    let diffs: Vec<usize> = (0..orig.len()).filter(|&i| orig[i] != new[i]).collect();
    assert!(diffs.iter().all(|&i| i < mdat_pos));
}
