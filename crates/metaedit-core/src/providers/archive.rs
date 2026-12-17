//! Archive metadata: ZIP end-of-central-directory comment read/write, plus
//! best-effort structural facts for RAR (v4/v5) and 7z.
//!
//! `archive.comment` is only writable for ZIP — RAR comments live inside
//! service blocks (writing them means re-packing the archive) and 7z has no
//! comment field at all, so both stay read-only with a clean failure.

use std::path::Path;

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::schema;

pub(crate) const RAR4_SIG: &[u8; 7] = b"Rar!\x1A\x07\x00";
pub(crate) const RAR5_SIG: &[u8; 8] = b"Rar!\x1A\x07\x01\x00";
pub(crate) const SEVENZ_SIG: &[u8; 6] = b"7z\xBC\xAF\x27\x1C";

// ---------------------------------------------------------------------------
// field construction
// ---------------------------------------------------------------------------

fn af(key: &str, value: impl ToString) -> MetaField {
    let spec = schema::field_spec(key).expect("archive schema key");
    let mut f = MetaField::absent(spec);
    f.value = Some(value.to_string());
    f
}

/// Fill any archive.* specs the parser could not answer (absent fields),
/// mirroring what the engine does on inspect.
fn finish(mut fields: Vec<MetaField>, kind: FileKind) -> Vec<MetaField> {
    for spec in schema::fields_for_kind(kind) {
        if spec.key.starts_with("archive.") && !fields.iter().any(|f| f.key == spec.key) {
            fields.push(MetaField::absent(spec));
        }
    }
    fields.sort_by(|a, b| a.key.cmp(&b.key));
    fields
}

// ---------------------------------------------------------------------------
// ZIP — EOCD comment + central directory stats
// ---------------------------------------------------------------------------

const EOCD_SIG: &[u8; 4] = b"PK\x05\x06";
const EOCD_FIXED: usize = 22;
const CD_SIG: &[u8; 4] = b"PK\x01\x02";
const CD_FIXED: usize = 46;
const MAX_COMMENT: usize = 0xFFFF;

struct Eocd {
    /// Offset of the EOCD record within the file.
    offset: usize,
    /// Total entry count claimed by the EOCD.
    total_entries: u16,
    cd_size: u32,
    cd_offset: u32,
    comment: Vec<u8>,
    /// Fixed record + comment bytes.
    record_len: usize,
}

/// Locate the end-of-central-directory record by scanning the last 64KiB
/// backwards for its signature.
fn find_eocd(bytes: &[u8]) -> Option<Eocd> {
    if bytes.len() < EOCD_FIXED {
        return None;
    }
    let lo = bytes.len().saturating_sub(EOCD_FIXED + MAX_COMMENT);
    for i in (lo..=bytes.len() - EOCD_FIXED).rev() {
        if bytes[i..i + 4] != *EOCD_SIG {
            continue;
        }
        let clen = u16::from_le_bytes([bytes[i + 20], bytes[i + 21]]) as usize;
        if i + EOCD_FIXED + clen > bytes.len() {
            continue; // signature inside data — keep scanning backwards
        }
        return Some(Eocd {
            offset: i,
            total_entries: u16::from_le_bytes([bytes[i + 10], bytes[i + 11]]),
            cd_size: u32::from_le_bytes(bytes[i + 12..i + 16].try_into().unwrap()),
            cd_offset: u32::from_le_bytes(bytes[i + 16..i + 20].try_into().unwrap()),
            comment: bytes[i + 22..i + 22 + clen].to_vec(),
            record_len: EOCD_FIXED + clen,
        });
    }
    None
}

fn eocd_or_err(bytes: &[u8]) -> Result<Eocd> {
    find_eocd(bytes).ok_or_else(|| {
        MetaError::new(
            ErrorCode::CorruptFile,
            "no ZIP end-of-central-directory record found",
        )
        .with_hint("the file may be truncated, corrupt, or not really a ZIP archive")
    })
}

/// Walk central-directory entries; returns (entries, packed, unpacked).
fn zip_dir_stats(bytes: &[u8], eocd: &Eocd) -> (u64, u64, u64) {
    let mut o = eocd.cd_offset as usize;
    let end = o
        .saturating_add(eocd.cd_size as usize)
        .min(bytes.len());
    let (mut n, mut comp, mut uncomp) = (0u64, 0u64, 0u64);
    while o + CD_FIXED <= end && bytes[o..o + 4] == *CD_SIG {
        comp += u32::from_le_bytes(bytes[o + 20..o + 24].try_into().unwrap()) as u64;
        uncomp += u32::from_le_bytes(bytes[o + 24..o + 28].try_into().unwrap()) as u64;
        let nl = u16::from_le_bytes([bytes[o + 28], bytes[o + 29]]) as usize;
        let xl = u16::from_le_bytes([bytes[o + 30], bytes[o + 31]]) as usize;
        let cl = u16::from_le_bytes([bytes[o + 32], bytes[o + 33]]) as usize;
        n += 1;
        o += CD_FIXED + nl + xl + cl;
    }
    (n, comp, uncomp)
}

fn read_zip(bytes: &[u8]) -> Result<Vec<MetaField>> {
    let eocd = eocd_or_err(bytes)?;
    let mut fields = vec![af("archive.format", "ZIP")];
    if !eocd.comment.is_empty() {
        fields.push(af(
            "archive.comment",
            String::from_utf8_lossy(&eocd.comment),
        ));
    }
    let (walked, comp, uncomp) = zip_dir_stats(bytes, &eocd);
    // Prefer the walked count when the directory parses (also covers ZIP64,
    // whose EOCD entry count is saturated at 0xFFFF); else trust the EOCD.
    let count = if walked > 0 {
        walked
    } else {
        u64::from(eocd.total_entries)
    };
    fields.push(af("archive.file_count", count));
    if walked > 0 || eocd.total_entries == 0 {
        fields.push(af("archive.compressed_size", comp));
        fields.push(af("archive.uncompressed_size", uncomp));
    }
    Ok(fields)
}

fn apply_zip(bytes: &[u8], edits: &[FieldEdit]) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    let eocd = eocd_or_err(bytes)?;
    let old = (!eocd.comment.is_empty())
        .then(|| String::from_utf8_lossy(&eocd.comment).to_string());

    let mut outcomes = Vec::new();
    let mut comment: Option<Vec<u8>> = None; // None = leave untouched

    for edit in edits {
        if edit.key != "archive.comment" {
            outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: edit.value.clone(),
                message: Some(format!(
                    "field {:?} is not writable for zip archives",
                    edit.key
                )),
            });
            continue;
        }
        match &edit.value {
            Some(text) if text.len() > MAX_COMMENT => {
                outcomes.push(FieldOutcome {
                    key: edit.key.clone(),
                    status: FieldStatus::Failed,
                    old: old.clone(),
                    new: edit.value.clone(),
                    message: Some(format!(
                        "ZIP comments are limited to {MAX_COMMENT} bytes (got {})",
                        text.len()
                    )),
                });
            }
            value => {
                comment = Some(value.as_deref().unwrap_or("").as_bytes().to_vec());
                let status = match value {
                    None if old.is_none() => FieldStatus::Unchanged,
                    None => FieldStatus::Removed,
                    Some(v) if old.as_deref() == Some(v.as_str()) => FieldStatus::Unchanged,
                    Some(_) => FieldStatus::Applied,
                };
                outcomes.push(FieldOutcome {
                    key: edit.key.clone(),
                    status,
                    old: old.clone(),
                    new: value.clone(),
                    message: None,
                });
            }
        }
    }

    let Some(comment) = comment else {
        return Ok((bytes.to_vec(), outcomes));
    };
    // Rebuild: everything up to the EOCD comment-length field, patched
    // length + new comment, then whatever followed the old comment.
    let tail = eocd.offset + eocd.record_len;
    let mut out = Vec::with_capacity(tail + comment.len());
    out.extend_from_slice(&bytes[..eocd.offset + 20]);
    out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    out.extend_from_slice(&comment);
    out.extend_from_slice(&bytes[tail..]);
    Ok((out, outcomes))
}

// ---------------------------------------------------------------------------
// RAR v4 — fixed 7-byte block headers, optional data area
// ---------------------------------------------------------------------------

/// One RAR4 block (header + declared data area). Shared with struct_rar7z.
pub(crate) struct Rar4Block {
    pub offset: usize,
    /// Header bytes + data bytes, capped at end of file.
    pub total_len: usize,
    /// Declared header size (HEAD_SIZE field).
    pub head_len: usize,
    pub type_id: u8,
    pub flags: u16,
    /// Entry name for FILE_HEAD / SUB_HEAD blocks.
    pub name: Option<String>,
    /// Packed / unpacked sizes for FILE_HEAD / SUB_HEAD blocks.
    pub pack_size: u64,
    pub unp_size: u64,
}

/// Walk RAR4 blocks starting at the marker block (offset 0).
pub(crate) fn rar4_blocks(bytes: &[u8]) -> Vec<Rar4Block> {
    let mut blocks = Vec::new();
    let mut o = 0usize;
    while o + 7 <= bytes.len() {
        let type_id = bytes[o + 2];
        let flags = u16::from_le_bytes([bytes[o + 3], bytes[o + 4]]);
        let head_len = u16::from_le_bytes([bytes[o + 5], bytes[o + 6]]) as usize;
        if head_len < 7 || o + head_len > bytes.len() {
            blocks.push(Rar4Block {
                offset: o,
                total_len: bytes.len() - o,
                head_len,
                type_id,
                flags,
                name: None,
                pack_size: 0,
                unp_size: 0,
            });
            break;
        }
        let head = &bytes[o..o + head_len];
        // HEAD_FLAGS bit 15: a data area follows; its size sits at +7.
        let data_size = if flags & 0x8000 != 0 && head_len >= 11 {
            u64::from(u32::from_le_bytes(head[7..11].try_into().unwrap()))
        } else {
            0
        };
        // FILE_HEAD (0x74) and SUB_HEAD (0x7A) share the same body layout.
        let (pack, unp, name) = if matches!(type_id, 0x74 | 0x7A) && head_len >= 32 {
            let pack_lo = u64::from(u32::from_le_bytes(head[7..11].try_into().unwrap()));
            let unp_lo = u64::from(u32::from_le_bytes(head[11..15].try_into().unwrap()));
            let name_len = u16::from_le_bytes([head[26], head[27]]) as usize;
            // LHD_LARGE: high 32 bits of both sizes precede the name.
            let (pack_hi, unp_hi, name_at): (u64, u64, usize) = if flags & 0x0100 != 0
                && head_len >= 40
            {
                (
                    u64::from(u32::from_le_bytes(head[32..36].try_into().unwrap())),
                    u64::from(u32::from_le_bytes(head[36..40].try_into().unwrap())),
                    40,
                )
            } else {
                (0, 0, 32)
            };
            let name = head
                .get(name_at..name_at.saturating_add(name_len))
                .map(|n| String::from_utf8_lossy(n).to_string());
            ((pack_hi << 32) | pack_lo, (unp_hi << 32) | unp_lo, name)
        } else {
            (0, 0, None)
        };
        let total = head_len
            .saturating_add(data_size as usize)
            .min(bytes.len() - o);
        blocks.push(Rar4Block {
            offset: o,
            total_len: total,
            head_len,
            type_id,
            flags,
            name,
            pack_size: pack,
            unp_size: unp,
        });
        o += total;
        if type_id == 0x7B || total == 0 {
            break; // ENDARC_HEAD, or a zero-length block (would loop forever)
        }
    }
    blocks
}

fn read_rar4(bytes: &[u8]) -> Vec<MetaField> {
    let blocks = rar4_blocks(bytes);
    let mut fields = vec![af("archive.format", "RAR4")];
    let (mut count, mut comp, mut uncomp) = (0u64, 0u64, 0u64);
    let mut comment: Option<String> = None;
    for b in &blocks {
        match b.type_id {
            0x74 => {
                count += 1;
                comp += b.pack_size;
                uncomp += b.unp_size;
            }
            // COMM_HEAD or a 'CMT' service subblock: the data area is the
            // comment text itself.
            0x75 => comment = comment.or_else(|| rar4_comment_body(bytes, b)),
            0x7A if b.name.as_deref() == Some("CMT") => {
                comment = comment.or_else(|| rar4_comment_body(bytes, b))
            }
            _ => {}
        }
    }
    if let Some(c) = comment.filter(|c| !c.trim().is_empty()) {
        fields.push(af("archive.comment", c));
    }
    fields.push(af("archive.file_count", count));
    fields.push(af("archive.compressed_size", comp));
    fields.push(af("archive.uncompressed_size", uncomp));
    fields
}

fn rar4_comment_body(bytes: &[u8], b: &Rar4Block) -> Option<String> {
    let start = (b.offset + b.head_len).min(bytes.len());
    let end = (b.offset + b.total_len).min(bytes.len());
    (end > start).then(|| {
        String::from_utf8_lossy(&bytes[start..end])
            .trim_end_matches('\0')
            .to_string()
    })
}

// ---------------------------------------------------------------------------
// RAR v5 — variable-length headers (vint)
// ---------------------------------------------------------------------------

/// Decode a RAR5 variable-length integer at `p`; returns (value, next pos).
pub(crate) fn vint(bytes: &[u8], mut p: usize) -> Option<(u64, usize)> {
    let mut v = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *bytes.get(p)?;
        p += 1;
        v |= u64::from(b & 0x7F) << shift;
        if b & 0x80 == 0 {
            return Some((v, p));
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

/// One RAR5 header (type 1=main, 2=file, 3=service, 4=encryption, 5=end).
pub(crate) struct Rar5Header {
    pub offset: usize,
    /// Header + data area, capped at end of file.
    pub total_len: usize,
    pub type_id: u64,
    pub flags: u64,
    /// Data area size declared by HEAD_FLAGS bit 1.
    pub data_size: u64,
    /// For file/service headers: unpacked size + name when decodable.
    pub unp_size: Option<u64>,
    pub name: Option<String>,
}

/// Walk RAR5 headers starting after the 8-byte signature.
pub(crate) fn rar5_headers(bytes: &[u8]) -> Vec<Rar5Header> {
    let mut out = Vec::new();
    let mut o = RAR5_SIG.len();
    while o + 5 <= bytes.len() {
        // 4-byte CRC, then a vint header size covering type..extra area.
        let Some((hsize, hstart)) = vint(bytes, o + 4) else {
            break;
        };
        let hend = hstart.saturating_add(hsize as usize);
        if hsize == 0 || hend > bytes.len() {
            break; // truncated header — the caller reports the gap
        }
        let hdr = &bytes[hstart..hend];
        let Some((type_id, mut p)) = vint(hdr, 0) else {
            break;
        };
        let Some((flags, np)) = vint(hdr, p) else {
            break;
        };
        p = np;
        if flags & 1 != 0 {
            let Some((_, np)) = vint(hdr, p) else {
                break;
            };
            p = np; // EXTRA_SIZE
        }
        let mut data_size = 0u64;
        if flags & 2 != 0 {
            let Some((v, np)) = vint(hdr, p) else {
                break;
            };
            data_size = v;
            p = np; // DATA_SIZE
        }
        let (unp_size, name) = if matches!(type_id, 2 | 3) {
            rar5_file_body(hdr, p)
        } else {
            (None, None)
        };
        let avail = bytes.len() - hend;
        let data = usize::try_from(data_size).unwrap_or(usize::MAX).min(avail);
        out.push(Rar5Header {
            offset: o,
            total_len: (hend - o) + data,
            type_id,
            flags,
            data_size,
            unp_size,
            name,
        });
        o = hend + data;
        if type_id == 5 || data < data_size as usize {
            break; // END header, or data area ran past EOF
        }
    }
    out
}

/// RAR5 file/service header body: file_flags, unp_size, attr, optional
/// mtime/crc, compression info, host_os, name_size, name.
fn rar5_file_body(hdr: &[u8], mut p: usize) -> (Option<u64>, Option<String>) {
    let Some((file_flags, np)) = vint(hdr, p) else {
        return (None, None);
    };
    p = np;
    let Some((unp, np)) = vint(hdr, p) else {
        return (None, None);
    };
    p = np;
    let Some((_, np)) = vint(hdr, p) else {
        return (Some(unp), None); // ATTR
    };
    p = np;
    if file_flags & 0x02 != 0 {
        p = p.saturating_add(4); // unix mtime
    }
    if file_flags & 0x04 != 0 {
        p = p.saturating_add(4); // data crc32
    }
    let name = vint(hdr, p)
        .and_then(|(_, np)| vint(hdr, np)) // compression info, host os
        .and_then(|(_, np)| vint(hdr, np)) // name size
        .and_then(|(nlen, np)| {
            let nlen: usize = nlen.try_into().ok()?;
            hdr.get(np..np.checked_add(nlen)?)
        })
        .map(|n| String::from_utf8_lossy(n).to_string());
    (Some(unp), name)
}

fn read_rar5(bytes: &[u8]) -> Vec<MetaField> {
    let headers = rar5_headers(bytes);
    let mut fields = vec![af("archive.format", "RAR5")];
    let (mut count, mut comp, mut uncomp) = (0u64, 0u64, 0u64);
    let mut unp_known = false;
    for h in &headers {
        if h.type_id == 2 {
            count += 1;
            comp += h.data_size;
            if let Some(u) = h.unp_size {
                uncomp += u;
                unp_known = true;
            }
        }
    }
    fields.push(af("archive.file_count", count));
    fields.push(af("archive.compressed_size", comp));
    if unp_known || count == 0 {
        fields.push(af("archive.uncompressed_size", uncomp));
    }
    fields
}

// ---------------------------------------------------------------------------
// 7z — signature header only (the file table is a packed stream)
// ---------------------------------------------------------------------------

fn read_7z(_bytes: &[u8]) -> Vec<MetaField> {
    // Everything useful (files, sizes) lives in the "next header", which is
    // typically a compressed stream — out of scope without a 7z decoder.
    vec![af("archive.format", "7z")]
}

// ---------------------------------------------------------------------------
// public contract
// ---------------------------------------------------------------------------

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
    let (fields, kind) = if bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"PK\x05\x06")
        || bytes.starts_with(b"PK\x07\x08")
    {
        (read_zip(&bytes)?, FileKind::Zip)
    } else if bytes.starts_with(RAR4_SIG) {
        (read_rar4(&bytes), FileKind::Rar)
    } else if bytes.starts_with(RAR5_SIG) {
        (read_rar5(&bytes), FileKind::Rar)
    } else if bytes.starts_with(SEVENZ_SIG) {
        (read_7z(&bytes), FileKind::SevenZ)
    } else {
        return Err(MetaError::new(
            ErrorCode::CorruptFile,
            "unrecognized archive signature (expected ZIP, RAR, or 7z)",
        ));
    };
    Ok(finish(fields, kind))
}

pub fn apply(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    match kind {
        FileKind::Zip => apply_zip(bytes, edits),
        FileKind::Rar | FileKind::SevenZ => {
            let outcomes = edits
                .iter()
                .map(|e| FieldOutcome {
                    key: e.key.clone(),
                    status: FieldStatus::Failed,
                    old: None,
                    new: e.value.clone(),
                    message: Some(if e.key == "archive.comment" {
                        if kind == FileKind::Rar {
                            "rar comment writing not supported".into()
                        } else {
                            "7z archives do not support archive comments".into()
                        }
                    } else {
                        format!("field {:?} is read-only for {} archives", e.key, kind.as_str())
                    }),
                })
                .collect();
            Ok((bytes.to_vec(), outcomes))
        }
        other => Err(MetaError::new(
            ErrorCode::ProviderFailed,
            format!("archive provider cannot handle {} files", other.as_str()),
        )),
    }
}
