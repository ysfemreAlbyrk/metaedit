//! Binary-format providers: PE VERSIONINFO/headers (read-only) and sfnt
//! font name tables (readable + rewritable with checksum fixups).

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
// PE fixtures
// ---------------------------------------------------------------------------

/// Minimal PE32+ image: DOS stub, PE sig, COFF, 240-byte optional header,
/// one .text section, plus overlay bytes at the end.
fn pe_bytes(overlay: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; 0x80];
    v[0] = b'M';
    v[1] = b'Z';
    v[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes()); // e_lfanew

    v.extend_from_slice(b"PE\0\0");
    // COFF header (20 bytes): AMD64, 1 section, opt header 240, executable
    v.extend_from_slice(&0x8664u16.to_le_bytes()); // Machine
    v.extend_from_slice(&1u16.to_le_bytes()); // NumberOfSections
    v.extend_from_slice(&0u32.to_le_bytes()); // TimeDateStamp
    v.extend_from_slice(&0u32.to_le_bytes()); // PointerToSymbolTable
    v.extend_from_slice(&0u32.to_le_bytes()); // NumberOfSymbols
    v.extend_from_slice(&0xF0u16.to_le_bytes()); // SizeOfOptionalHeader
    v.extend_from_slice(&0x0022u16.to_le_bytes()); // Characteristics: EXECUTABLE|LARGE_ADDRESS_AWARE

    // Optional header (240 bytes, PE32+).
    let opt = v.len();
    v.resize(opt + 0xF0, 0);
    v[opt..opt + 2].copy_from_slice(&0x20Bu16.to_le_bytes()); // Magic = PE32+
    v[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes()); // AddressOfEntryPoint
    v[opt + 68..opt + 70].copy_from_slice(&3u16.to_le_bytes()); // Subsystem = console
    v[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes()); // NumberOfRvaAndSizes

    // Section header (40 bytes): .text, raw data at 0x200, 0x20 bytes, R-X code.
    let sec = v.len();
    v.resize(sec + 40, 0);
    v[sec..sec + 5].copy_from_slice(b".text");
    v[sec + 8..sec + 12].copy_from_slice(&0x10u32.to_le_bytes()); // VirtualSize
    v[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // VirtualAddress
    v[sec + 16..sec + 20].copy_from_slice(&0x20u32.to_le_bytes()); // SizeOfRawData
    v[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes()); // PointerToRawData
    v[sec + 36..sec + 40].copy_from_slice(&0x60000020u32.to_le_bytes()); // CODE|EXEC|READ

    v.resize(0x200 + 0x20, 0); // section raw data
    v.extend_from_slice(overlay);
    v
}

// ---------------------------------------------------------------------------
// Font fixtures
// ---------------------------------------------------------------------------

fn utf16be(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect()
}

fn sfnt_checksum(data: &[u8], is_head: bool) -> u32 {
    let mut sum = 0u32;
    for (i, chunk) in data.chunks(4).enumerate() {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        if !(is_head && i == 2) {
            sum = sum.wrapping_add(u32::from_be_bytes(word));
        }
    }
    sum
}

/// Minimal TTF: sfnt header, dir with `head` + `name`, real checksums,
/// valid checkSumAdjustment so the whole-font checksum hits 0xB1B0AFBA.
fn ttf_bytes() -> Vec<u8> {
    // name table records: (platform, encoding, lang, id, value)
    let names: Vec<(u16, u16, u16, u16, Vec<u8>)> = vec![
        (3, 1, 0x0409, 0, utf16be("Copyright Test")),
        (1, 0, 0, 1, b"MacFamily".to_vec()), // Mac record — should lose to platform 3
        (3, 1, 0x0409, 1, utf16be("TestSans")),
        (3, 1, 0x0409, 2, utf16be("Regular")),
        (3, 1, 0x0409, 4, utf16be("TestSans Regular")),
        (3, 1, 0x0409, 5, utf16be("Version 1.00")),
        (3, 1, 0x0409, 6, utf16be("TestSans-Regular")),
        (3, 1, 0x0409, 8, utf16be("Test Foundry")),
        (3, 1, 0x0409, 9, utf16be("A. Designer")),
        (3, 1, 0x0409, 10, utf16be("A test font")),
    ];
    let mut name_table = Vec::new();
    name_table.extend_from_slice(&0u16.to_be_bytes()); // format
    name_table.extend_from_slice(&(names.len() as u16).to_be_bytes());
    name_table.extend_from_slice(&(6u16 + names.len() as u16 * 12).to_be_bytes()); // stringOffset
    let mut storage = Vec::new();
    for (platform, enc, lang, id, s) in &names {
        name_table.extend_from_slice(&platform.to_be_bytes());
        name_table.extend_from_slice(&enc.to_be_bytes());
        name_table.extend_from_slice(&lang.to_be_bytes());
        name_table.extend_from_slice(&id.to_be_bytes());
        name_table.extend_from_slice(&(s.len() as u16).to_be_bytes());
        name_table.extend_from_slice(&(storage.len() as u16).to_be_bytes());
        storage.extend_from_slice(s);
    }
    name_table.extend_from_slice(&storage);

    // head table (54 bytes), unitsPerEm = 2048.
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x00010000u32.to_be_bytes()); // version
    head[12..16].copy_from_slice(&0x5F0F3CF5u32.to_be_bytes()); // magicNumber
    head[18..20].copy_from_slice(&2048u16.to_be_bytes()); // unitsPerEm

    // Layout: 12-byte offset table + 2×16 dir, then head, then name.
    let dir_end = 12 + 2 * 16;
    let head_off = dir_end;
    let name_off = head_off + head.len();

    let mut font = Vec::new();
    font.extend_from_slice(&0x00010000u32.to_be_bytes()); // sfnt version
    font.extend_from_slice(&2u16.to_be_bytes()); // numTables
    font.extend_from_slice(&0u16.to_be_bytes()); // searchRange (unused)
    font.extend_from_slice(&0u16.to_be_bytes()); // entrySelector
    font.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    for (tag, off, data) in [
        (b"head", head_off, &head),
        (b"name", name_off, &name_table),
    ] {
        font.extend_from_slice(tag.as_slice());
        font.extend_from_slice(&sfnt_checksum(data, tag == b"head").to_be_bytes());
        font.extend_from_slice(&(off as u32).to_be_bytes());
        font.extend_from_slice(&(data.len() as u32).to_be_bytes());
    }
    font.extend_from_slice(&head);
    font.extend_from_slice(&name_table);

    // checkSumAdjustment: whole font sums to 0xB1B0AFBA.
    let adjust_off = head_off + 8;
    let sum = sfnt_checksum(&font, false);
    let adj = 0xB1B0AFBAu32.wrapping_sub(sum);
    font[adjust_off..adjust_off + 4].copy_from_slice(&adj.to_be_bytes());
    font
}

// ---------------------------------------------------------------------------
// PE tests
// ---------------------------------------------------------------------------

#[test]
fn pe_current_exe_reads_headers() {
    let exe = std::env::current_exe().unwrap();
    let insp = inspect(&exe).unwrap();
    // The test binary itself is a real PE: machine/subsystem/image_type
    // must populate from the headers even without VERSIONINFO strings.
    let machine = field(&insp, "pe.machine").expect("pe.machine populated");
    assert!(
        matches!(machine, "x86_64" | "x86" | "ARM64" | "IA64"),
        "unexpected machine {machine:?}"
    );
    let subsystem = field(&insp, "pe.subsystem").expect("pe.subsystem populated");
    assert!(
        matches!(subsystem, "console" | "Windows GUI"),
        "unexpected subsystem {subsystem:?}"
    );
    let image = field(&insp, "pe.image_type").expect("pe.image_type populated");
    assert!(image.starts_with("PE32"), "unexpected image_type {image:?}");
    assert!(image.contains("executable") || image.contains("DLL"));
}

#[test]
fn pe_versioninfo_strings_when_present() {
    // Rust test binaries built by cargo embed a VERSIONINFO resource on
    // Windows MSVC targets; tolerate its absence (GNU/non-Windows CI).
    let exe = std::env::current_exe().unwrap();
    let insp = inspect(&exe).unwrap();
    if let Some(desc) = field(&insp, "pe.file_description") {
        assert!(!desc.is_empty());
    }
    // All pe.* schema keys must at least exist as fields (Some or absent).
    for key in [
        "pe.file_description",
        "pe.product_name",
        "pe.company_name",
        "pe.file_version",
        "pe.product_version",
        "pe.original_filename",
        "pe.internal_name",
        "pe.legal_copyright",
        "pe.machine",
        "pe.subsystem",
        "pe.image_type",
    ] {
        assert!(
            insp.fields.iter().any(|f| f.key == key),
            "field {key} missing from inspection"
        );
    }
}

#[test]
fn pe_edits_on_versionless_exe() {
    let dir = workdir("pe-apply");
    let file = dir.join("app.exe");
    std::fs::write(&file, pe_bytes(b"")).unwrap();

    // pe.image_type stays read-only in the schema → FieldNotWritable.
    let err = apply_edits(
        &file,
        &[FieldEdit {
            key: "pe.image_type".into(),
            value: Some("dll".into()),
        }],
        &EditOptions::default(),
    )
    .unwrap_err();
    assert_eq!(err.code, metaedit_core::ErrorCode::FieldNotWritable);

    // Writable pe.* on an exe without VERSIONINFO → per-field Failed, not Err.
    let report = apply_edits(
        &file,
        &[FieldEdit {
            key: "pe.company_name".into(),
            value: Some("Acme".into()),
        }],
        &EditOptions::default(),
    )
    .unwrap();
    assert_eq!(report.outcomes.len(), 1);
    assert_eq!(report.outcomes[0].status, FieldStatus::Failed);
    assert!(report.outcomes[0]
        .message
        .as_deref()
        .unwrap_or("")
        .contains("no VERSIONINFO resource"));

    // Provider-level (bypassing the engine) fails per-field too.
    let (bytes, outcomes) = metaedit_core::providers::pe::apply(
        &std::fs::read(&file).unwrap(),
        &[FieldEdit {
            key: "pe.company_name".into(),
            value: Some("Acme".into()),
        }],
    )
    .unwrap();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(outcomes[0].status, FieldStatus::Failed);
    assert_eq!(bytes, std::fs::read(&file).unwrap());
}

#[test]
fn structure_pe_sections_and_overlay() {
    let dir = workdir("structpe");
    let file = dir.join("mini.exe");
    let overlay = b"SECRET-OVERLAY-DATA";
    std::fs::write(&file, pe_bytes(overlay)).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    for expect in ["DOS_STUB", "PE_SIG", "COFF", "OPT_HDR", "SECTION", "OVERLAY"] {
        assert!(kinds.contains(&expect), "segment {expect} missing: {kinds:?}");
    }
    let coff = rep.segments.iter().find(|s| s.kind == "COFF").unwrap();
    assert!(coff.description.contains("x86_64"), "{}", coff.description);
    let opt = rep.segments.iter().find(|s| s.kind == "OPT_HDR").unwrap();
    assert!(opt.description.contains("PE32+"), "{}", opt.description);
    assert!(opt.description.contains("console"), "{}", opt.description);
    let sec = rep.segments.iter().find(|s| s.kind == "SECTION").unwrap();
    assert!(sec.description.contains(".text"), "{}", sec.description);
    assert!(sec.description.contains("[RX]"), "{}", sec.description);
    assert_eq!(rep.trailing_bytes, overlay.len() as u64);
    assert!(rep.warnings.iter().any(|w| w.contains("overlay")));
}

#[test]
fn structure_pe_truncated_section_table() {
    let mut bytes = pe_bytes(b"");
    // Declare 5 sections but provide only 1's worth of table space.
    let coff = 0x80 + 4;
    bytes[coff + 2..coff + 4].copy_from_slice(&5u16.to_le_bytes());
    bytes.truncate(0x80 + 4 + 20 + 0xF0 + 40); // keep one section header

    let dir = workdir("structpe-trunc");
    let file = dir.join("trunc.exe");
    std::fs::write(&file, &bytes).unwrap();

    let rep = analyze_structure(&file).unwrap();
    assert!(rep
        .warnings
        .iter()
        .any(|w| w.contains("section table truncated")));
}

// ---------------------------------------------------------------------------
// Font tests
// ---------------------------------------------------------------------------

#[test]
fn font_ttf_name_table() {
    let dir = workdir("font");
    let file = dir.join("testsans.ttf");
    std::fs::write(&file, ttf_bytes()).unwrap();

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "font.family"), Some("TestSans"));
    assert_eq!(field(&insp, "font.subfamily"), Some("Regular"));
    assert_eq!(field(&insp, "font.full_name"), Some("TestSans Regular"));
    assert_eq!(field(&insp, "font.postscript_name"), Some("TestSans-Regular"));
    assert_eq!(field(&insp, "font.version"), Some("Version 1.00"));
    assert_eq!(field(&insp, "font.vendor"), Some("Test Foundry"));
    assert_eq!(field(&insp, "font.designer"), Some("A. Designer"));
    assert_eq!(field(&insp, "font.copyright"), Some("Copyright Test"));
    assert_eq!(field(&insp, "font.units_per_em"), Some("2048"));
    assert_eq!(field(&insp, "font.format"), Some("TrueType"));
}

#[test]
fn font_name_table_rewrite() {
    let dir = workdir("font-apply");
    let file = dir.join("testsans.ttf");
    std::fs::write(&file, ttf_bytes()).unwrap();

    let report = set(
        &file,
        vec![
            FieldEdit {
                key: "font.family".into(),
                value: Some("Renamed Sans".into()),
            },
            FieldEdit {
                key: "font.version".into(),
                value: Some("Version 2.00".into()),
            },
            FieldEdit {
                key: "font.designer".into(),
                value: None,
            },
        ],
    );
    assert!(report.ok(), "outcomes: {:?}", report.outcomes);

    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "font.family"), Some("Renamed Sans"));
    assert_eq!(field(&insp, "font.version"), Some("Version 2.00"));
    assert_eq!(field(&insp, "font.designer"), None);
    // untouched strings survive the re-layout
    assert_eq!(field(&insp, "font.full_name"), Some("TestSans Regular"));
    assert_eq!(field(&insp, "font.vendor"), Some("Test Foundry"));

    // Both the Windows AND the Mac name-id-1 records must carry the new
    // family — the old Mac string must be gone entirely.
    let bytes = std::fs::read(&file).unwrap();
    assert!(
        bytes.windows("MacFamily".len()).all(|w| w != b"MacFamily"),
        "stale Mac record survived"
    );
    // whole-font checksum must still satisfy 0xB1B0AFBA
    assert_eq!(sfnt_checksum(&bytes, false), 0xB1B0AFBA);

    // units_per_em is a stored head field — pokes without touching glyphs
    let report = apply_edits(
        &file,
        &[FieldEdit {
            key: "font.units_per_em".into(),
            value: Some("1024".into()),
        }],
        &EditOptions::default(),
    )
    .unwrap();
    assert!(report.ok());
    let insp = inspect(&file).unwrap();
    assert_eq!(field(&insp, "font.units_per_em"), Some("1024"));
    // checksum still satisfied after the head poke
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(sfnt_checksum(&bytes, false), 0xB1B0AFBA);
}

#[test]
fn structure_font_tables() {
    let dir = workdir("structfont");
    let file = dir.join("testsans.ttf");
    std::fs::write(&file, ttf_bytes()).unwrap();

    let rep = analyze_structure(&file).unwrap();
    let kinds: Vec<&str> = rep.segments.iter().map(|s| s.kind.as_str()).collect();
    for expect in ["SFNT", "DIR", "head", "name"] {
        assert!(kinds.contains(&expect), "segment {expect} missing: {kinds:?}");
    }
    // fixture computes real checksums → every table segment crc_ok == true
    for s in rep.segments.iter().filter(|s| s.crc_ok.is_some()) {
        assert_eq!(s.crc_ok, Some(true), "checksum failed for {}", s.kind);
    }
    assert!(rep.warnings.is_empty(), "warnings: {:?}", rep.warnings);
    assert_eq!(rep.trailing_bytes, 0);
}

#[test]
fn real_windows_fonts() {
    // Real system fonts — skipped when the files aren't there (CI/Linux).
    for name in ["arial.ttf", "seguiemj.ttf"] {
        let p = Path::new("C:/Windows/Fonts").join(name);
        if !p.exists() {
            return;
        }
        let insp = inspect(&p).unwrap();
        let family = field(&insp, "font.family").expect("font.family populated");
        assert!(!family.is_empty());
        assert_eq!(field(&insp, "font.units_per_em").is_some(), true);
        let fmt = field(&insp, "font.format").unwrap_or("");
        assert!(fmt.contains("TrueType") || fmt.contains("OpenType") || fmt.contains("Collection"));

        let rep = analyze_structure(&p).unwrap();
        assert!(rep.segments.iter().any(|s| s.kind == "name"));
        assert!(rep.segments.iter().any(|s| s.kind == "head"));
    }
}

#[test]
fn real_windows_ttc() {
    // A TrueType Collection if one is installed.
    let candidates = ["msyh.ttc", "simsun.ttc", "msgothic.ttc", "mingliub.ttc"];
    let p = candidates
        .iter()
        .map(|n| Path::new("C:/Windows/Fonts").join(n))
        .find(|p| p.exists());
    let Some(p) = p else { return };
    let rep = analyze_structure(&p).unwrap();
    assert!(rep.segments.iter().any(|s| s.kind == "TTC"));
    assert!(rep.segments.iter().any(|s| s.kind.starts_with("FONT")));
}
