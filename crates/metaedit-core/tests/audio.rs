//! Audio provider tests: hand-built MP3/FLAC/OGG/WAV fixtures, read/write
//! roundtrips through lofty, and raw structure walks.

use std::path::{Path, PathBuf};

use metaedit_core::{
    analyze_structure, apply_edits, inspect, EditOptions, FieldEdit, FieldStatus, Inspection,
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

fn field<'a>(insp: &'a Inspection, key: &str) -> Option<&'a str> {
    insp.fields
        .iter()
        .find(|f| f.key == key)
        .and_then(|f| f.value.as_deref())
}

// ---------------------------------------------------------------------------
// fixtures
// ---------------------------------------------------------------------------

fn syncsafe(n: usize) -> [u8; 4] {
    [
        ((n >> 21) & 0x7F) as u8,
        ((n >> 14) & 0x7F) as u8,
        ((n >> 7) & 0x7F) as u8,
        (n & 0x7F) as u8,
    ]
}

fn id3v24_frame(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend_from_slice(&syncsafe(payload.len()));
    v.extend_from_slice(&[0, 0]);
    v.extend_from_slice(payload);
    v
}

fn text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut p = vec![3u8]; // UTF-8 encoding byte
    p.extend_from_slice(text.as_bytes());
    id3v24_frame(id, &p)
}

fn mp3_bytes() -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(text_frame(b"TIT2", "Test Song"));
    body.extend(text_frame(b"TPE1", "Test Artist"));
    body.extend(text_frame(b"TALB", "Test Album"));

    let mut f = b"ID3".to_vec();
    f.extend_from_slice(&[4, 0, 0]); // v2.4.0, no flags
    f.extend_from_slice(&syncsafe(body.len()));
    f.extend_from_slice(&body);

    // MPEG-1 Layer III, 128 kbps, 44100 Hz, no padding => 417-byte frames.
    for _ in 0..20 {
        f.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        f.extend_from_slice(&[0u8; 413]);
    }
    f
}

fn be24(n: usize) -> [u8; 3] {
    [((n >> 16) & 0xFF) as u8, ((n >> 8) & 0xFF) as u8, (n & 0xFF) as u8]
}

fn flac_bytes() -> Vec<u8> {
    let mut f = b"fLaC".to_vec();

    // STREAMINFO: 4096-sample blocks, 44100 Hz, 2 ch, 16-bit, 88200 samples.
    let mut si = Vec::new();
    si.extend_from_slice(&4096u16.to_be_bytes());
    si.extend_from_slice(&4096u16.to_be_bytes());
    si.extend_from_slice(&[0, 0, 0]);
    si.extend_from_slice(&[0, 0, 0]);
    let packed: u64 = (44100u64 << 44) | ((2 - 1) << 41) | ((16 - 1) << 36) | 88200;
    si.extend_from_slice(&packed.to_be_bytes());
    si.extend_from_slice(&[0u8; 16]); // MD5
    f.push(0x00); // block type 0, not last
    f.extend_from_slice(&be24(si.len()));
    f.extend_from_slice(&si);

    // VORBIS_COMMENT (last metadata block)
    let mut vc = Vec::new();
    let vendor = b"metaedit-test";
    vc.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    vc.extend_from_slice(vendor);
    let comments: [&[u8]; 2] = [b"TITLE=Flac Song", b"ARTIST=Flac Artist"];
    vc.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in comments {
        vc.extend_from_slice(&(c.len() as u32).to_le_bytes());
        vc.extend_from_slice(c);
    }
    f.push(0x84); // block type 4 + last-block flag
    f.extend_from_slice(&be24(vc.len()));
    f.extend_from_slice(&vc);

    // fake audio
    f.extend_from_slice(&[0xFF, 0xF8]);
    f.extend_from_slice(&[0u8; 256]);
    f
}

/// Ogg CRC-32: poly 0x04C11DB7, init 0, no reflection.
fn ogg_crc(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in bytes {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn ogg_page(serial: u32, seq: u32, htype: u8, granule: u64, packets: &[&[u8]]) -> Vec<u8> {
    let mut lacing = Vec::new();
    let mut data = Vec::new();
    for p in packets {
        data.extend_from_slice(p);
        let mut n = p.len();
        while n >= 255 {
            lacing.push(255u8);
            n -= 255;
        }
        lacing.push(n as u8);
    }
    let mut page = b"OggS".to_vec();
    page.push(0); // stream structure version
    page.push(htype);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&[0; 4]); // crc, patched below
    page.push(lacing.len() as u8);
    page.extend_from_slice(&lacing);
    page.extend_from_slice(&data);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

fn ogg_vorbis_bytes() -> Vec<u8> {
    // identification packet: vorbis, 2 ch, 44100 Hz
    let mut id = b"\x01vorbis".to_vec();
    id.extend_from_slice(&0u32.to_le_bytes()); // vorbis version
    id.push(2); // channels
    id.extend_from_slice(&44100u32.to_le_bytes());
    id.extend_from_slice(&[0; 12]); // bitrate max/nominal/min
    id.push(0xB8); // blocksize 256/2048
    id.push(0x01); // framing flag

    // comment packet
    let mut cmt = b"\x03vorbis".to_vec();
    let vendor = b"metaedit-test";
    cmt.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    cmt.extend_from_slice(vendor);
    let comments: [&[u8]; 2] = [b"TITLE=Ogg Song", b"ARTIST=Ogg Artist"];
    cmt.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in comments {
        cmt.extend_from_slice(&(c.len() as u32).to_le_bytes());
        cmt.extend_from_slice(c);
    }
    cmt.push(0x01); // framing bit

    // (fake) setup packet so the header page looks complete
    let mut setup = b"\x05vorbis".to_vec();
    setup.extend_from_slice(&[0u8; 32]);

    let mut f = Vec::new();
    f.extend(ogg_page(0xABCD, 0, 0x02, 0, &[&id])); // BOS
    f.extend(ogg_page(0xABCD, 1, 0x00, 0, &[&cmt, &setup]));
    // one audio page, EOS, granule 132300 => 3 s
    f.extend(ogg_page(0xABCD, 2, 0x04, 132300, &[&[0xAA; 64]]));
    f
}

fn riff_chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut v = id.to_vec();
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(data);
    if data.len() % 2 == 1 {
        v.push(0);
    }
    v
}

fn wav_bytes() -> Vec<u8> {
    // fmt: PCM, 2 ch, 44100 Hz, 16-bit
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&44100u32.to_le_bytes());
    fmt.extend_from_slice(&176400u32.to_le_bytes()); // byte rate
    fmt.extend_from_slice(&4u16.to_le_bytes()); // block align
    fmt.extend_from_slice(&16u16.to_le_bytes()); // bits

    // LIST/INFO with INAM + IART
    let mut info = b"INFO".to_vec();
    info.extend(riff_chunk(b"INAM", b"Wave Title\0"));
    info.extend(riff_chunk(b"IART", b"Wave Artist\0"));

    // 4410 stereo 16-bit frames of silence = 0.1 s
    let data = vec![0u8; 4410 * 4];

    let mut chunks = riff_chunk(b"fmt ", &fmt);
    chunks.extend(riff_chunk(b"LIST", &info));
    chunks.extend(riff_chunk(b"data", &data));

    let mut f = b"RIFF".to_vec();
    f.extend_from_slice(&(chunks.len() as u32 + 4).to_le_bytes());
    f.extend_from_slice(b"WAVE");
    f.extend_from_slice(&chunks);
    f
}

// ---------------------------------------------------------------------------
// read + write roundtrips
// ---------------------------------------------------------------------------

#[test]
fn mp3_id3v2_roundtrip() {
    let dir = workdir("mp3");
    let file = dir.join("song.mp3");
    std::fs::write(&file, mp3_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Test Song"));
    assert_eq!(field(&insp, "audio.artist"), Some("Test Artist"));
    assert_eq!(field(&insp, "audio.album"), Some("Test Album"));
    assert_eq!(field(&insp, "audio.codec"), Some("mp3"));
    assert_eq!(field(&insp, "audio.tag_type"), Some("ID3v2"));
    assert_eq!(field(&insp, "audio.sample_rate_hz"), Some("44100"));
    assert_eq!(field(&insp, "audio.bitrate_kbps"), Some("128"));

    let report = set(
        &file,
        vec![
            FieldEdit { key: "audio.title".into(), value: Some("New Song".into()) },
            FieldEdit { key: "audio.genre".into(), value: Some("Rock".into()) },
            FieldEdit { key: "audio.year".into(), value: Some("1999".into()) },
            FieldEdit { key: "audio.track".into(), value: Some("3".into()) },
            FieldEdit { key: "audio.track_total".into(), value: Some("12".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("New Song"));
    assert_eq!(field(&insp, "audio.genre"), Some("Rock"));
    assert_eq!(field(&insp, "audio.year"), Some("1999"));
    assert_eq!(field(&insp, "audio.track"), Some("3"));
    assert_eq!(field(&insp, "audio.track_total"), Some("12"));
    // untouched fields survive
    assert_eq!(field(&insp, "audio.album"), Some("Test Album"));

    // removal
    let report = set(
        &file,
        vec![FieldEdit { key: "audio.artist".into(), value: None }],
    );
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.artist"), None);
}

#[test]
fn flac_vorbis_comment_roundtrip() {
    let dir = workdir("flac");
    let file = dir.join("song.flac");
    std::fs::write(&file, flac_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Flac Song"));
    assert_eq!(field(&insp, "audio.artist"), Some("Flac Artist"));
    assert_eq!(field(&insp, "audio.codec"), Some("flac"));
    assert_eq!(field(&insp, "audio.tag_type"), Some("VorbisComment"));
    assert_eq!(field(&insp, "audio.sample_rate_hz"), Some("44100"));
    assert_eq!(field(&insp, "audio.channels"), Some("2"));

    let report = set(
        &file,
        vec![
            FieldEdit { key: "audio.title".into(), value: Some("Flac 2".into()) },
            FieldEdit { key: "audio.comment".into(), value: Some("hello".into()) },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Flac 2"));
    assert_eq!(field(&insp, "audio.comment"), Some("hello"));
    assert_eq!(field(&insp, "audio.artist"), Some("Flac Artist"));
}

#[test]
fn ogg_vorbis_roundtrip() {
    let dir = workdir("ogg");
    let file = dir.join("song.ogg");
    std::fs::write(&file, ogg_vorbis_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Ogg Song"));
    assert_eq!(field(&insp, "audio.artist"), Some("Ogg Artist"));
    assert_eq!(field(&insp, "audio.codec"), Some("vorbis"));
    assert_eq!(field(&insp, "audio.duration_seconds"), Some("3"));

    let report = set(
        &file,
        vec![FieldEdit {
            key: "audio.album".into(),
            value: Some("Ogg Album".into()),
        }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.album"), Some("Ogg Album"));
    assert_eq!(field(&insp, "audio.title"), Some("Ogg Song"));
}

#[test]
fn wav_list_and_id3_roundtrip() {
    let dir = workdir("wav");
    let file = dir.join("tone.wav");
    std::fs::write(&file, wav_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Wave Title"));
    assert_eq!(field(&insp, "audio.artist"), Some("Wave Artist"));
    assert_eq!(field(&insp, "audio.codec"), Some("pcm"));
    assert_eq!(field(&insp, "audio.sample_rate_hz"), Some("44100"));
    assert_eq!(field(&insp, "audio.channels"), Some("2"));

    // WAV's primary tag type is ID3v2 — a new `ID3 ` chunk gets written.
    let report = set(
        &file,
        vec![FieldEdit {
            key: "audio.title".into(),
            value: Some("Wave 2".into()),
        }],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Wave 2"));
}

#[test]
fn audio_readonly_fields_fail_per_field() {
    let dir = workdir("ro");
    let file = dir.join("song.mp3");
    std::fs::write(&file, mp3_bytes()).unwrap();
    let bytes = std::fs::read(&file).unwrap();

    let (out, outcomes) = metaedit_core::providers::audio::apply(
        metaedit_core::FileKind::Mp3,
        &bytes,
        &[
            FieldEdit { key: "audio.duration".into(), value: Some("9".into()) },
            FieldEdit { key: "audio.title".into(), value: Some("Still Works".into()) },
        ],
    )
    .unwrap();

    let dur = outcomes.iter().find(|o| o.key == "audio.duration").unwrap();
    assert_eq!(dur.status, FieldStatus::Failed);
    // MP3 duration is derived from the bitstream — nothing stored to poke.
    assert!(dur.message.as_deref().unwrap().contains("derived"));
    let title = outcomes.iter().find(|o| o.key == "audio.title").unwrap();
    assert_eq!(title.status, FieldStatus::Applied);
    assert_eq!(title.old.as_deref(), Some("Test Song"));

    // the returned bytes carry the applied edit
    let tmp = dir.join("copy.mp3");
    std::fs::write(&tmp, &out).unwrap();
    let insp = inspect(&tmp).unwrap();
    assert_eq!(field(&insp, "audio.title"), Some("Still Works"));
}

// ---------------------------------------------------------------------------
// structure analysis
// ---------------------------------------------------------------------------

#[test]
fn structure_mp3_id3v2_frames() {
    let dir = workdir("smp3");
    let mut bytes = mp3_bytes();
    // add an ID3v1 footer
    let mut v1 = b"TAG".to_vec();
    let f30 = |s: &str| {
        let mut b = [0u8; 30];
        b[..s.len()].copy_from_slice(s.as_bytes());
        b
    };
    v1.extend_from_slice(&f30("Old Title"));
    v1.extend_from_slice(&f30("Old Artist"));
    v1.extend_from_slice(&f30("Old Album"));
    v1.extend_from_slice(b"1995");
    v1.extend_from_slice(&[0u8; 30]); // comment
    v1.push(13); // genre
    bytes.extend_from_slice(&v1);

    let file = dir.join("song.mp3");
    std::fs::write(&file, &bytes).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"ID3V2"));
    assert!(kinds.contains(&"TIT2"));
    assert!(kinds.contains(&"TPE1"));
    assert!(kinds.contains(&"AUDIO"));
    assert!(kinds.contains(&"ID3V1"));
    let tit2 = rep.segments.iter().find(|s| s.kind == "TIT2").unwrap();
    assert_eq!(tit2.preview.as_deref(), Some("Test Song"));
    assert!(tit2.description.contains("song title"));
}

#[test]
fn structure_flac_blocks() {
    let dir = workdir("sflac");
    let file = dir.join("song.flac");
    std::fs::write(&file, flac_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"fLaC"));
    assert!(kinds.contains(&"STREAMINFO"));
    assert!(kinds.contains(&"VORBIS_COMMENT"));
    assert!(kinds.contains(&"AUDIO"));
    let si = rep.segments.iter().find(|s| s.kind == "STREAMINFO").unwrap();
    assert!(si.preview.as_deref().unwrap().contains("44100 Hz"));
    let vc = rep.segments.iter().find(|s| s.kind == "VORBIS_COMMENT").unwrap();
    assert!(vc.preview.as_deref().unwrap().contains("TITLE=Flac Song"));
}

#[test]
fn structure_ogg_pages() {
    let dir = workdir("sogg");
    let file = dir.join("song.ogg");
    std::fs::write(&file, ogg_vorbis_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let pages: Vec<_> = rep.segments.iter().filter(|s| s.kind == "OGG").collect();
    assert_eq!(pages.len(), 3);
    assert_eq!(pages[0].crc_ok, Some(true));
    assert!(pages[0].description.contains("BOS"));
    assert!(pages[0].description.contains("Vorbis"));
    assert!(pages[2].description.contains("EOS"));
    assert_eq!(rep.trailing_bytes, 0);
}

#[test]
fn structure_wav_chunks() {
    let dir = workdir("swav");
    let file = dir.join("tone.wav");
    std::fs::write(&file, wav_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"RIFF"));
    assert!(kinds.contains(&"fmt"));
    assert!(kinds.contains(&"LIST"));
    assert!(kinds.contains(&"data"));
    let fmt = rep.segments.iter().find(|s| s.kind == "fmt").unwrap();
    assert!(fmt.preview.as_deref().unwrap().contains("44100 Hz"));
    let list = rep.segments.iter().find(|s| s.kind == "LIST").unwrap();
    let p = list.preview.as_deref().unwrap();
    assert!(p.contains("INAM=\"Wave Title\""), "preview: {p}");
    assert!(p.contains("IART=\"Wave Artist\""), "preview: {p}");
    assert_eq!(rep.trailing_bytes, 0);
}
