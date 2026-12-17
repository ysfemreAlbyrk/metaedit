//! Raw container structure for audio files: ID3v2 frame lists, FLAC metadata
//! blocks, Ogg pages, and RIFF chunks — all walked by hand (no lofty).
use crate::detect::FileKind;
use crate::structure::{Segment, StructureReport};

/// Fill `report.segments`/`warnings`/`trailing_bytes` by walking the raw
/// container structure of `bytes`.
pub fn segments(bytes: &[u8], r: &mut StructureReport) {
    match r.kind {
        FileKind::Mp3 => mp3(bytes, r),
        FileKind::Flac => flac(bytes, r),
        FileKind::Ogg => ogg(bytes, r),
        FileKind::Wav => wav(bytes, r),
        _ => {}
    }
}

fn push(r: &mut StructureReport, offset: u64, length: u64, kind: &str, description: String, critical: bool) {
    r.segments.push(Segment {
        offset,
        length,
        kind: kind.into(),
        description,
        critical,
        crc_ok: None,
        preview: None,
    });
}

fn preview(s: &mut Segment, p: Option<String>) {
    s.preview = p;
}

// ---------------------------------------------------------------------------
// MP3
// ---------------------------------------------------------------------------

fn syncsafe(b: &[u8]) -> usize {
    ((b[0] as usize) << 21) | ((b[1] as usize) << 14) | ((b[2] as usize) << 7) | b[3] as usize
}

/// Decode an ID3 text-frame payload: byte 0 is the encoding.
fn id3_text(data: &[u8]) -> String {
    let Some((&enc, body)) = data.split_first() else {
        return String::new();
    };
    match enc {
        // UTF-16 with BOM
        1 if body.len() >= 2 => {
            let (data, le) = if body[0] == 0xFF && body[1] == 0xFE {
                (&body[2..], true)
            } else if body[0] == 0xFE && body[1] == 0xFF {
                (&body[2..], false)
            } else {
                (body, false) // no BOM -> big-endian per spec
            };
            String::from_utf16_lossy(&utf16_units(data, le))
        }
        // UTF-16BE
        2 => String::from_utf16_lossy(&utf16_units(body, false)),
        // UTF-8
        3 => String::from_utf8_lossy(body).into_owned(),
        // latin-1
        _ => body.iter().map(|&b| b as char).collect(),
    }
}

fn utf16_units(b: &[u8], le: bool) -> Vec<u16> {
    b.chunks_exact(2)
        .map(|c| {
            if le {
                u16::from_le_bytes([c[0], c[1]])
            } else {
                u16::from_be_bytes([c[0], c[1]])
            }
        })
        .collect()
}

fn id3v1_field(b: &[u8]) -> String {
    let end = b.iter().position(|&x| x == 0).unwrap_or(b.len());
    b[..end].iter().map(|&x| x as char).collect::<String>()
}

fn id3_frame_name(id: &[u8]) -> Option<&'static str> {
    Some(match id {
        b"TIT2" | b"TT2" => "song title",
        b"TPE1" | b"TP1" => "lead artist",
        b"TALB" | b"TAL" => "album",
        b"TPE2" | b"TP2" => "album artist",
        b"TCON" | b"TCO" => "genre",
        b"TDRC" => "recording time",
        b"TYER" | b"TYE" => "year",
        b"TRCK" | b"TRK" => "track number",
        b"TPOS" | b"TPA" => "disc number",
        b"TCOM" | b"TCM" => "composer",
        b"COMM" | b"COM" => "comment",
        b"TCOP" | b"TCR" => "copyright",
        b"TSSE" | b"TSS" => "encoder software",
        b"TENC" | b"TEN" => "encoded by",
        b"USLT" | b"ULT" => "unsynchronized lyrics",
        b"APIC" | b"PIC" => "attached picture",
        b"TXXX" | b"TXX" => "user-defined text",
        b"WXXX" | b"WXX" => "user-defined URL",
        b"PRIV" => "private data",
        b"POPM" => "popularimeter (rating)",
        b"UFID" | b"UFI" => "unique file identifier",
        b"GEOB" | b"GEO" => "encapsulated object",
        b"TBPM" | b"TBP" => "BPM",
        b"TLEN" | b"TLE" => "length",
        b"TIT1" | b"TT1" => "content group",
        b"TIT3" | b"TT3" => "subtitle",
        b"TOPE" => "original artist",
        b"TPUB" | b"TPB" => "publisher",
        b"TSOA" | b"TSOP" | b"TSO2" | b"TSOT" | b"TSOC" => "sort order",
        b"WOAR" => "artist URL",
        b"WCOP" | b"WCP" => "copyright URL",
        b"TDOR" | b"TOR" => "original release time",
        b"TMED" | b"TMT" => "media type",
        b"TPE3" | b"TP3" => "conductor",
        b"TPE4" | b"TP4" => "remixer",
        b"TEXT" | b"TXT" => "lyricist",
        b"TLAN" | b"TLA" => "language",
        b"MOOD" => "mood",
        b"SYLT" => "synchronized lyrics",
        b"ETCO" | b"ETC" => "event timing codes",
        b"MCDI" | b"MCD" => "music CD identifier",
        b"RVAD" | b"RVA2" => "replaygain / volume",
        b"PCNT" | b"CNT" => "play counter",
        _ => return None,
    })
}

fn mp3(bytes: &[u8], r: &mut StructureReport) {
    let mut pos = 0usize;

    // -- ID3v2 --------------------------------------------------------------
    if bytes.len() >= 10 && &bytes[0..3] == b"ID3" {
        let (major, minor, flags) = (bytes[3], bytes[4], bytes[5]);
        let declared = syncsafe(&bytes[6..10]);
        // v2.4 footer flag appends a 10-byte "3DI" footer after the tag body
        let footer_len = if major == 4 && flags & 0x10 != 0 { 10 } else { 0 };
        let tag_end = 10usize
            .saturating_add(declared)
            .saturating_add(footer_len)
            .min(bytes.len());
        if 10 + declared > bytes.len() {
            r.warnings.push(format!(
                "ID3v2 tag declares {declared} bytes but the file ends early"
            ));
        }
        let mut flag_names: Vec<&str> = Vec::new();
        if flags & 0x80 != 0 {
            flag_names.push("unsynchronised");
        }
        if flags & 0x40 != 0 {
            flag_names.push("extended-header");
        }
        if flags & 0x20 != 0 {
            flag_names.push("experimental");
        }
        if flags & 0x10 != 0 {
            flag_names.push("footer");
        }
        r.segments.push(Segment {
            offset: 0,
            length: 10,
            kind: "ID3V2".into(),
            description: format!(
                "ID3v2.{major}.{minor} header — tag body {declared} bytes{}",
                if flag_names.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", flag_names.join(", "))
                }
            ),
            critical: false,
            crc_ok: None,
            preview: None,
        });

        // Extended header (v2.3: u32 size, v2.4: syncsafe size, both exclude
        // their own size field's semantics slightly differently — skip it).
        let mut f = 10usize;
        if flags & 0x40 != 0 && f + 4 <= tag_end {
            let ext = if major == 4 {
                syncsafe(&bytes[f..f + 4])
            } else {
                u32::from_be_bytes(bytes[f..f + 4].try_into().unwrap()) as usize
            };
            let skip = if major == 4 { ext } else { ext + 4 };
            push(
                r,
                f as u64,
                skip.min(tag_end - f) as u64,
                "ID3EXT",
                "ID3v2 extended header".into(),
                false,
            );
            f += skip.min(tag_end - f);
        }

        // -- frame list ----------------------------------------------------
        let (id_len, hdr_len, sync_size) = match major {
            2 => (3usize, 6usize, false),
            4 => (4, 10, true),
            _ => (4, 10, false),
        };
        let mut frames = 0usize;
        while f + hdr_len <= tag_end && frames < 1000 {
            let id = &bytes[f..f + id_len];
            if id.iter().all(|&b| b == 0) {
                // padding to the end of the tag
                if tag_end - f > 0 {
                    push(
                        r,
                        f as u64,
                        (tag_end - f) as u64,
                        "PADDING",
                        "ID3v2 zero padding".into(),
                        false,
                    );
                }
                break;
            }
            if id.starts_with(b"3DI") {
                push(
                    r,
                    f as u64,
                    (tag_end - f).min(10) as u64,
                    "ID3FT",
                    "ID3v2.4 footer".into(),
                    false,
                );
                break;
            }
            if !id.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
                r.warnings.push(format!(
                    "ID3v2 frame at {f} has invalid id {:?} — rest of tag is unreadable",
                    String::from_utf8_lossy(id)
                ));
                break;
            }
            let size = if major == 2 {
                // v2.2: 24-bit BE size right after the 3-byte id
                ((bytes[f + 3] as usize) << 16)
                    | ((bytes[f + 4] as usize) << 8)
                    | bytes[f + 5] as usize
            } else {
                let size_bytes = &bytes[f + id_len..f + id_len + 4];
                if sync_size {
                    // v2.4: syncsafe 7-bit
                    syncsafe(size_bytes)
                } else {
                    // v2.3: plain u32
                    u32::from_be_bytes(size_bytes.try_into().unwrap()) as usize
                }
            };
            let flags = if major >= 3 {
                u16::from_be_bytes([bytes[f + 8], bytes[f + 9]])
            } else {
                0
            };
            let frame_end = f + hdr_len + size;
            let id_str = String::from_utf8_lossy(id).to_string();
            if frame_end > tag_end {
                r.segments.push(Segment {
                    offset: f as u64,
                    length: (tag_end - f) as u64,
                    kind: id_str.clone(),
                    description: format!("TRUNCATED ID3v2 frame (declared {size} bytes)"),
                    critical: false,
                    crc_ok: None,
                    preview: None,
                });
                r.warnings.push(format!(
                    "ID3v2 frame {id_str} declares {size} bytes but the tag ends early"
                ));
                break;
            }
            let data = &bytes[f + hdr_len..frame_end];
            let name = id3_frame_name(id).unwrap_or("unknown frame");
            let mut seg = Segment {
                offset: f as u64,
                length: (hdr_len + size) as u64,
                kind: id_str.clone(),
                description: format!(
                    "ID3v2 {name} ({} bytes{})",
                    size,
                    if flags != 0 {
                        format!(", flags 0x{flags:04X}")
                    } else {
                        String::new()
                    }
                ),
                critical: false,
                crc_ok: None,
                preview: None,
            };
            if id[0] == b'T' && id_str != "TXXX" {
                let text = id3_text(data);
                let trimmed = text.trim_end_matches('\0');
                if trimmed.len() <= 60 {
                    preview(&mut seg, Some(trimmed.to_string()));
                } else {
                    preview(&mut seg, Some(format!("{}…", &trimmed[..60])));
                }
            }
            r.segments.push(seg);
            f = frame_end;
            frames += 1;
        }
        if frames == 1000 {
            r.warnings.push("ID3v2 frame walk stopped after 1000 frames".into());
        }
        pos = tag_end;
    }

    // -- trailing tags: locate them before slicing the audio region ----------
    let mut end = bytes.len();
    let has_id3v1 = end >= 128 && &bytes[end - 128..end - 125] == b"TAG";
    let ape_zone_end = if has_id3v1 { end - 128 } else { end };
    let ape_start = if ape_zone_end >= 32
        && &bytes[ape_zone_end - 32..ape_zone_end - 24] == b"APETAGEX"
    {
        let size = u32::from_le_bytes(
            bytes[ape_zone_end - 20..ape_zone_end - 16].try_into().unwrap(),
        ) as usize;
        Some(ape_zone_end.saturating_sub(size))
    } else {
        None
    };
    if let Some(a) = ape_start {
        end = a;
    } else if has_id3v1 {
        end -= 128;
    }

    // -- audio stream -------------------------------------------------------
    if pos < end {
        let synced = bytes[pos] == 0xFF
            && pos + 1 < bytes.len()
            && (bytes[pos + 1] & 0xE0) == 0xE0;
        r.segments.push(Segment {
            offset: pos as u64,
            length: (end - pos) as u64,
            kind: "AUDIO".into(),
            description: "MPEG audio frames".into(),
            critical: true,
            crc_ok: None,
            preview: None,
        });
        if !synced && end - pos > 16 {
            r.warnings.push(format!(
                "audio data at {pos} does not start with an MPEG frame sync (possible junk)"
            ));
        }
    }

    // -- APEv2 ---------------------------------------------------------------
    if let Some(ape_start) = ape_start {
        let ver = u32::from_le_bytes(
            bytes[ape_zone_end - 24..ape_zone_end - 20].try_into().unwrap(),
        );
        let count = u32::from_le_bytes(
            bytes[ape_zone_end - 16..ape_zone_end - 12].try_into().unwrap(),
        );
        r.segments.push(Segment {
            offset: ape_start as u64,
            length: (ape_zone_end - ape_start) as u64,
            kind: "APEV2".into(),
            description: format!("APEv{} tag, {count} item(s)", ver / 1000),
            critical: false,
            crc_ok: None,
            preview: None,
        });
    }

    // -- ID3v1 ---------------------------------------------------------------
    if has_id3v1 {
        let t = &bytes[bytes.len() - 125..];
        let title = id3v1_field(&t[0..30]);
        let artist = id3v1_field(&t[30..60]);
        let album = id3v1_field(&t[60..90]);
        let year = id3v1_field(&t[90..94]);
        let mut parts = Vec::new();
        if !title.is_empty() {
            parts.push(format!("title={title:?}"));
        }
        if !artist.is_empty() {
            parts.push(format!("artist={artist:?}"));
        }
        if !album.is_empty() {
            parts.push(format!("album={album:?}"));
        }
        if !year.is_empty() {
            parts.push(format!("year={year:?}"));
        }
        r.segments.push(Segment {
            offset: (bytes.len() - 128) as u64,
            length: 128,
            kind: "ID3V1".into(),
            description: "ID3v1 tag (128-byte footer)".into(),
            critical: false,
            crc_ok: None,
            preview: (!parts.is_empty()).then(|| parts.join(", ")),
        });
    }

    if pos == 0 {
        r.warnings
            .push("no ID3v2 header — file starts directly with audio data".into());
    }
}

// ---------------------------------------------------------------------------
// FLAC
// ---------------------------------------------------------------------------

fn be24(b: &[u8]) -> usize {
    ((b[0] as usize) << 16) | ((b[1] as usize) << 8) | b[2] as usize
}

fn flac_block_name(t: u8) -> &'static str {
    match t {
        0 => "STREAMINFO",
        1 => "PADDING",
        2 => "APPLICATION",
        3 => "SEEKTABLE",
        4 => "VORBIS_COMMENT",
        5 => "CUESHEET",
        6 => "PICTURE",
        127 => "INVALID",
        _ => "RESERVED",
    }
}

fn streaminfo_preview(d: &[u8]) -> Option<String> {
    if d.len() < 34 {
        return None;
    }
    let packed = u64::from_be_bytes(d[10..18].try_into().ok()?);
    let rate = packed >> 44;
    let channels = ((packed >> 41) & 0x7) + 1;
    let bps = ((packed >> 36) & 0x1F) + 1;
    let total = packed & 0xF_FFFF_FFFF;
    Some(format!(
        "{rate} Hz, {channels} ch, {bps}-bit, {total} samples{}",
        if total > 0 && rate > 0 {
            format!(" ({:.1} s)", total as f64 / rate as f64)
        } else {
            String::new()
        }
    ))
}

fn vorbis_comment_preview(d: &[u8]) -> Option<String> {
    if d.len() < 8 {
        return None;
    }
    let vlen = u32::from_le_bytes(d[0..4].try_into().ok()?) as usize;
    let vendor_end = 4usize.checked_add(vlen)?;
    if vendor_end + 4 > d.len() {
        return None;
    }
    let vendor = String::from_utf8_lossy(&d[4..vendor_end]).into_owned();
    let count = u32::from_le_bytes(d[vendor_end..vendor_end + 4].try_into().ok()?) as usize;
    let mut pos = vendor_end + 4;
    let mut items = Vec::new();
    for _ in 0..count.min(6) {
        if pos + 4 > d.len() {
            break;
        }
        let l = u32::from_le_bytes(d[pos..pos + 4].try_into().ok()?) as usize;
        pos += 4;
        if pos + l > d.len() {
            break;
        }
        items.push(String::from_utf8_lossy(&d[pos..pos + l]).into_owned());
        pos += l;
    }
    let mut s = format!("vendor {vendor:?}, {count} comment(s)");
    if !items.is_empty() {
        s.push_str(": ");
        s.push_str(&items.join("; "));
    }
    Some(s.chars().take(120).collect())
}

fn picture_preview(d: &[u8]) -> Option<String> {
    // type(4) mime_len(4) mime mime_len desc_len(4) desc w h depth colors data_len
    if d.len() < 8 {
        return None;
    }
    let mlen = u32::from_be_bytes(d[4..8].try_into().ok()?) as usize;
    let mime_end = 8usize.checked_add(mlen)?;
    if mime_end + 4 > d.len() {
        return None;
    }
    let mime = String::from_utf8_lossy(&d[8..mime_end]).into_owned();
    let dl = u32::from_be_bytes(d[mime_end..mime_end + 4].try_into().ok()?) as usize;
    let dpos = mime_end + 4 + dl;
    if dpos + 20 > d.len() {
        return Some(format!("{mime} picture"));
    }
    let w = u32::from_be_bytes(d[dpos..dpos + 4].try_into().ok()?);
    let h = u32::from_be_bytes(d[dpos + 4..dpos + 8].try_into().ok()?);
    let size = u32::from_be_bytes(d[dpos + 16..dpos + 20].try_into().ok()?);
    Some(format!("{mime} {w}x{h}, {size} bytes"))
}

fn flac(bytes: &[u8], r: &mut StructureReport) {
    if !bytes.starts_with(b"fLaC") {
        r.warnings.push("missing fLaC stream marker".into());
        return;
    }
    push(r, 0, 4, "fLaC", "FLAC stream marker".into(), true);
    let mut pos = 4usize;
    loop {
        if pos + 4 > bytes.len() {
            r.warnings.push(format!(
                "FLAC metadata block list ends mid-header at {pos}"
            ));
            break;
        }
        let last = bytes[pos] & 0x80 != 0;
        let btype = bytes[pos] & 0x7F;
        let len = be24(&bytes[pos + 1..pos + 4]);
        let data = &bytes[pos + 4..];
        if data.len() < len {
            r.segments.push(Segment {
                offset: pos as u64,
                length: (bytes.len() - pos) as u64,
                kind: flac_block_name(btype).into(),
                description: format!("TRUNCATED FLAC block (declared {len} bytes)"),
                critical: btype == 0,
                crc_ok: None,
                preview: None,
            });
            r.warnings.push(format!(
                "FLAC block {} declares {len} bytes but the file ends early",
                flac_block_name(btype)
            ));
            break;
        }
        let data = &data[..len];
        let mut seg = Segment {
            offset: pos as u64,
            length: (4 + len) as u64,
            kind: flac_block_name(btype).into(),
            description: match btype {
                0 => "FLAC stream info (required first block)".into(),
                4 => "Vorbis comment metadata".into(),
                6 => "embedded picture".into(),
                2 if data.len() >= 4 => format!(
                    "application block ({:?})",
                    String::from_utf8_lossy(&data[..4])
                ),
                t if (7..127).contains(&t) => {
                    format!("reserved block type {t} — not part of the FLAC spec")
                }
                _ => format!("{} metadata block", flac_block_name(btype)),
            },
            critical: btype == 0,
            crc_ok: None,
            preview: None,
        };
        preview(
            &mut seg,
            match btype {
                0 => streaminfo_preview(data),
                4 => vorbis_comment_preview(data),
                6 => picture_preview(data),
                _ => None,
            },
        );
        if (7..127).contains(&btype) {
            r.warnings
                .push(format!("reserved FLAC block type {btype} at {pos}"));
        }
        r.segments.push(seg);
        pos += 4 + len;
        if last {
            break;
        }
    }
    if pos < bytes.len() {
        r.segments.push(Segment {
            offset: pos as u64,
            length: (bytes.len() - pos) as u64,
            kind: "AUDIO".into(),
            description: "FLAC audio frames".into(),
            critical: true,
            crc_ok: None,
            preview: None,
        });
    }
}

// ---------------------------------------------------------------------------
// OGG
// ---------------------------------------------------------------------------

/// Ogg CRC-32: poly 0x04C11DB7, init 0, no reflection, no xor-out.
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

fn ogg_codec(d: &[u8]) -> Option<&'static str> {
    if d.starts_with(b"\x01vorbis") {
        Some("Vorbis")
    } else if d.starts_with(b"OpusHead") {
        Some("Opus")
    } else if d.starts_with(b"Speex   ") {
        Some("Speex")
    } else if d.starts_with(b"\x7fFLAC") {
        Some("FLAC-in-Ogg")
    } else if d.starts_with(b"fishead\0") {
        Some("Skeleton")
    } else if d.starts_with(b"\x80theora") {
        Some("Theora")
    } else {
        None
    }
}

fn ogg(bytes: &[u8], r: &mut StructureReport) {
    let mut pos = 0usize;
    let mut seen: Vec<(u32, u32)> = Vec::new(); // serial -> last seq
    let mut codec: Option<&'static str> = None;
    while pos + 27 <= bytes.len() {
        if &bytes[pos..pos + 4] != b"OggS" {
            r.warnings.push(format!(
                "no OggS capture pattern at {pos} — stream is damaged or has holes"
            ));
            break;
        }
        let version = bytes[pos + 4];
        let htype = bytes[pos + 5];
        let granule = u64::from_le_bytes(bytes[pos + 6..pos + 14].try_into().unwrap());
        let serial = u32::from_le_bytes(bytes[pos + 14..pos + 18].try_into().unwrap());
        let seq = u32::from_le_bytes(bytes[pos + 18..pos + 22].try_into().unwrap());
        let stored_crc = u32::from_le_bytes(bytes[pos + 22..pos + 26].try_into().unwrap());
        let nsegs = bytes[pos + 26] as usize;
        if version != 0 {
            r.warnings.push(format!(
                "Ogg page at {pos} has stream structure version {version} (expected 0)"
            ));
        }
        if pos + 27 + nsegs > bytes.len() {
            r.warnings.push(format!("Ogg page at {pos} runs past EOF"));
            break;
        }
        let seg_table = &bytes[pos + 27..pos + 27 + nsegs];
        let data_len: usize = seg_table.iter().map(|&b| b as usize).sum();
        let total = 27 + nsegs + data_len;
        if pos + total > bytes.len() {
            r.segments.push(Segment {
                offset: pos as u64,
                length: (bytes.len() - pos) as u64,
                kind: "OGG".into(),
                description: format!(
                    "TRUNCATED Ogg page #{seq} (needs {total} bytes)"
                ),
                critical: true,
                crc_ok: Some(false),
                preview: None,
            });
            r.warnings
                .push(format!("Ogg page at {pos} declares {total} bytes but EOF cuts it off"));
            break;
        }
        let page = &bytes[pos..pos + total];
        let mut zeroed = page.to_vec();
        zeroed[22..26].fill(0);
        let crc_ok = ogg_crc(&zeroed) == stored_crc;
        if !crc_ok {
            r.warnings
                .push(format!("Ogg page #{seq} @ {pos}: CRC mismatch"));
        }
        // sequence continuity per serial
        if let Some(&last_seq) = seen.iter().find_map(|(s, q)| (*s == serial).then_some(q)) {
            if seq != last_seq + 1 {
                r.warnings.push(format!(
                    "Ogg page sequence gap for serial 0x{serial:08X}: {last_seq} -> {seq}"
                ));
            }
        }
        if let Some(entry) = seen.iter_mut().find(|(s, _)| *s == serial) {
            entry.1 = seq;
        } else {
            seen.push((serial, seq));
        }

        let data = &bytes[pos + 27 + nsegs..pos + total];
        if codec.is_none() && !data.is_empty() {
            codec = ogg_codec(data);
        }
        let mut flags = Vec::new();
        if htype & 0x01 != 0 {
            flags.push("continued");
        }
        if htype & 0x02 != 0 {
            flags.push("BOS");
        }
        if htype & 0x04 != 0 {
            flags.push("EOS");
        }
        let codec_note = codec
            .filter(|_| pos == 0)
            .map(|c| format!(", {c}"))
            .unwrap_or_default();
        r.segments.push(Segment {
            offset: pos as u64,
            length: total as u64,
            kind: "OGG".into(),
            description: format!(
                "Ogg page #{seq}, serial 0x{serial:08X}, granule {granule}{codec_note}{}",
                if flags.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", flags.join(", "))
                }
            ),
            critical: htype & 0x02 != 0,
            crc_ok: Some(crc_ok),
            preview: Some(format!("{nsegs} packet segment(s), {data_len} bytes")),
        });
        pos += total;
    }
    if pos == 0 {
        r.warnings.push("not an Ogg stream".into());
        r.trailing_bytes = bytes.len() as u64;
        return;
    }
    if pos < bytes.len() {
        r.trailing_bytes = (bytes.len() - pos) as u64;
        r.warnings.push(format!(
            "{} byte(s) after the last Ogg page",
            bytes.len() - pos
        ));
    }
}

// ---------------------------------------------------------------------------
// WAV (RIFF)
// ---------------------------------------------------------------------------

fn wav_chunk_desc(fourcc: &str, data: &[u8]) -> String {
    match fourcc {
        "fmt " => "audio format".into(),
        "data" => "audio sample data".into(),
        "LIST" => {
            if data.len() >= 4 && &data[..4] == b"INFO" {
                "INFO metadata list".into()
            } else {
                "list chunk".into()
            }
        }
        "bext" => "broadcast extension (BWF)".into(),
        "fact" => "fact chunk (sample count)".into(),
        "cue " => "cue points".into(),
        "plst" => "playlist".into(),
        "smpl" => "sampler info".into(),
        "inst" => "instrument".into(),
        "id3 " | "ID3 " | "ID32" => "ID3 tag".into(),
        "PEAK" => "peak envelope".into(),
        "JUNK" | "PAD " | "FLLR" => "padding".into(),
        "DISP" => "display info".into(),
        "acid" => "ACID loop info".into(),
        "strc" => "instrument structure".into(),
        "wavl" => "wave list".into(),
        "axml" => "iXML metadata".into(),
        "_PMX" => "XMP metadata".into(),
        "cart" => "AES46 cart chunk".into(),
        "minf" | "elm1" | "regn" | "ovwf" | "umid" => "EBU metadata".into(),
        other => format!("unknown chunk {other:?}"),
    }
}

fn wav_fmt_preview(d: &[u8]) -> Option<String> {
    if d.len() < 16 {
        return None;
    }
    let tag = u16::from_le_bytes([d[0], d[1]]);
    let ch = u16::from_le_bytes([d[2], d[3]]);
    let rate = u32::from_le_bytes(d[4..8].try_into().ok()?);
    let bits = u16::from_le_bytes([d[14], d[15]]);
    let fmt = match tag {
        0x0001 => "PCM".to_string(),
        0x0003 => "IEEE float".to_string(),
        0x0006 => "A-law".to_string(),
        0x0007 => "mu-law".to_string(),
        0xFFFE => "extensible".to_string(),
        t => format!("format 0x{t:04X}"),
    };
    Some(format!("{fmt}, {rate} Hz, {ch} ch, {bits}-bit"))
}

fn wav_info_preview(d: &[u8]) -> Option<String> {
    if d.len() < 4 || &d[..4] != b"INFO" {
        return None;
    }
    let mut pos = 4usize;
    let mut items = Vec::new();
    while pos + 8 <= d.len() && items.len() < 8 {
        let id = String::from_utf8_lossy(&d[pos..pos + 4]).into_owned();
        let size = u32::from_le_bytes(d[pos + 4..pos + 8].try_into().ok()?) as usize;
        let end = (pos + 8 + size).min(d.len());
        let text: String = d[pos + 8..end]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| b as char)
            .collect();
        items.push(format!("{id}={text:?}"));
        pos += 8 + size + (size & 1);
    }
    (!items.is_empty()).then(|| items.join(", ").chars().take(140).collect())
}

fn wav_bext_preview(d: &[u8]) -> Option<String> {
    let desc: String = d
        .iter()
        .take(256)
        .take_while(|&&b| b != 0)
        .map(|&b| b as char)
        .collect();
    (!desc.is_empty()).then_some(desc)
}

fn wav(bytes: &[u8], r: &mut StructureReport) {
    if bytes.len() < 12 {
        r.warnings.push("file too small for a RIFF/WAVE header".into());
        return;
    }
    let declared = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as u64 + 8;
    if declared != bytes.len() as u64 {
        r.warnings.push(format!(
            "RIFF declares {declared} bytes but file is {}",
            bytes.len()
        ));
    }
    let riff_end = declared.min(bytes.len() as u64);
    push(
        r,
        0,
        12,
        "RIFF",
        "RIFF container header (WAVE)".into(),
        true,
    );
    let mut pos = 12usize;
    while (pos as u64) + 8 <= riff_end {
        let fourcc = String::from_utf8_lossy(&bytes[pos..pos + 4]).to_string();
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let total = 8 + size + (size & 1);
        if pos + 8 + size > bytes.len() {
            r.segments.push(Segment {
                offset: pos as u64,
                length: (bytes.len() - pos) as u64,
                kind: fourcc.trim_end().into(),
                description: format!("TRUNCATED chunk (declared {size} bytes)"),
                critical: matches!(fourcc.as_str(), "fmt " | "data"),
                crc_ok: None,
                preview: None,
            });
            r.warnings
                .push(format!("{fourcc} declares {size} bytes but the file ends early"));
            break;
        }
        let data = &bytes[pos + 8..pos + 8 + size];
        let mut seg = Segment {
            offset: pos as u64,
            length: total as u64,
            kind: fourcc.trim_end().into(),
            description: wav_chunk_desc(&fourcc, data),
            critical: matches!(fourcc.as_str(), "fmt " | "data"),
            crc_ok: None,
            preview: None,
        };
        preview(
            &mut seg,
            match fourcc.as_str() {
                "fmt " => wav_fmt_preview(data),
                "LIST" => wav_info_preview(data),
                "bext" => wav_bext_preview(data),
                "fact" if data.len() >= 4 => Some(format!(
                    "{} samples",
                    u32::from_le_bytes(data[..4].try_into().unwrap())
                )),
                _ => None,
            },
        );
        r.segments.push(seg);
        pos += total; // keep walking — tags can legally follow the data chunk
    }
    if (pos as u64) < bytes.len() as u64 {
        r.trailing_bytes = bytes.len() as u64 - pos as u64;
        r.warnings.push(format!(
            "{} byte(s) after the last RIFF chunk",
            bytes.len() - pos
        ));
    }
}
