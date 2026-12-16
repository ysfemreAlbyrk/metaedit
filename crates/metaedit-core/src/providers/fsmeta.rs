//! Filesystem timestamps: modified / accessed / created.

use chrono::{DateTime, Local};
use std::path::Path;

use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField, ValueKind};
use crate::schema::{format_display_datetime, parse_datetime};

const NS_CREATED: &str = "fs.created";
const NS_MODIFIED: &str = "fs.modified";
const NS_ACCESSED: &str = "fs.accessed";

fn meta_field(key: &str, label: &str, dt: Option<DateTime<Local>>, writable: bool) -> MetaField {
    let spec = crate::schema::field_spec(key);
    MetaField {
        key: key.to_string(),
        namespace: "fs".to_string(),
        label: label.to_string(),
        value: dt.map(|d| format_display_datetime(&d.naive_local())),
        raw: None,
        writable,
        value_kind: ValueKind::DateTime,
        description: spec.map(|s| s.description.to_string()),
        example: spec.and_then(|s| s.example.map(|e| e.to_string())),
        exif_ifd: None,
    }
}

/// Read fs.* fields for `path`.
pub fn read(path: &Path) -> Vec<MetaField> {
    let mut out = Vec::with_capacity(3);
    match std::fs::metadata(path) {
        Ok(md) => {
            out.push(meta_field(
                NS_CREATED,
                "Created Time",
                md.created().ok().map(DateTime::from),
                cfg!(windows),
            ));
            out.push(meta_field(
                NS_MODIFIED,
                "Modified Time",
                md.modified().ok().map(DateTime::from),
                true,
            ));
            out.push(meta_field(
                NS_ACCESSED,
                "Accessed Time",
                md.accessed().ok().map(DateTime::from),
                true,
            ));
        }
        Err(_) => {
            for (k, l) in [
                (NS_CREATED, "Created Time"),
                (NS_MODIFIED, "Modified Time"),
                (NS_ACCESSED, "Accessed Time"),
            ] {
                out.push(meta_field(k, l, None, k != NS_CREATED));
            }
        }
    }
    out
}

/// Current values for history diffs.
pub fn get(path: &Path, key: &str) -> Option<String> {
    let md = std::fs::metadata(path).ok()?;
    let pick = match key {
        NS_CREATED => md.created().ok(),
        NS_MODIFIED => md.modified().ok(),
        NS_ACCESSED => md.accessed().ok(),
        _ => return None,
    }?;
    let dt: DateTime<Local> = pick.into();
    Some(format_display_datetime(&dt.naive_local()))
}

/// Apply fs.* edits directly to `path` (used for the in-place strategy).
pub fn apply(path: &Path, edits: &[FieldEdit]) -> Vec<FieldOutcome> {
    edits.iter().map(|e| apply_one(path, e)).collect()
}

fn apply_one(path: &Path, edit: &FieldEdit) -> FieldOutcome {
    let old = get(path, &edit.key);
    let fail = |msg: String| FieldOutcome {
        key: edit.key.clone(),
        status: FieldStatus::Failed,
        old: old.clone(),
        new: edit.value.clone(),
        message: Some(msg),
    };

    let key = edit.key.as_str();
    match edit.value.as_deref() {
        // "removing" a timestamp is meaningless; treat as failed politely.
        None => fail("timestamps cannot be removed".into()),
        Some(raw) => {
            let dt = match parse_datetime(raw) {
                Ok(dt) => dt,
                Err(e) => return fail(e.message),
            };
            // User input is local wall-clock time.
            use chrono::TimeZone;
            let local = match Local.from_local_datetime(&dt) {
                chrono::LocalResult::Single(d) | chrono::LocalResult::Ambiguous(d, _) => d,
                chrono::LocalResult::None => {
                    return fail(format!("{raw:?} is not representable in local time"))
                }
            };
            let secs = local.timestamp();
            let nanos = local.timestamp_subsec_nanos();
            let ft = filetime::FileTime::from_unix_time(secs, nanos);
            let res = match key {
                NS_MODIFIED | NS_ACCESSED => {
                    let md = std::fs::metadata(path);
                    let (atime, mtime) = match key {
                        NS_MODIFIED => (
                            md.as_ref()
                                .ok()
                                .map(|m| filetime::FileTime::from_last_access_time(m))
                                .unwrap_or(ft),
                            ft,
                        ),
                        _ => (
                            ft,
                            md.ok()
                                .map(|m| filetime::FileTime::from_last_modification_time(&m))
                                .unwrap_or(ft),
                        ),
                    };
                    filetime::set_file_times(path, atime, mtime).map_err(|e| e.to_string())
                }
                NS_CREATED => set_created(path, secs, nanos),
                _ => return fail(format!("unknown fs field {key:?}")),
            };
            match res {
                Ok(()) => FieldOutcome {
                    key: edit.key.clone(),
                    status: FieldStatus::Applied,
                    old,
                    new: Some(crate::schema::format_display_datetime(&dt)),
                    message: None,
                },
                Err(msg) => fail(msg),
            }
        }
    }
}

#[cfg(windows)]
fn set_created(path: &Path, secs: i64, nanos: u32) -> std::result::Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, SetFileTime, FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
        OPEN_EXISTING,
    };

    // FILETIME ticks: 100ns intervals since 1601-01-01 UTC.
    let ticks = (secs + 11_644_473_600) as u64 * 10_000_000 + (nanos / 100) as u64;
    let creation = FILETIME {
        dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };

    // Passing NULL for atime/mtime to SetFileTime leaves them untouched on
    // most filesystems, but NTFS may zero them — so we re-read and pass the
    // current values explicitly.
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            FILE_WRITE_ATTRIBUTES,
            windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ
                | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE
                | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        );
        if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Err("CreateFileW failed (need write permission on the file)".into());
        }
        let mut cur_access = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut cur_write = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut cur_create = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let _ = windows_sys::Win32::Storage::FileSystem::GetFileTime(
            handle,
            &mut cur_create,
            &mut cur_access,
            &mut cur_write,
        );
        let ok = SetFileTime(handle, &creation, &cur_access, &cur_write);
        CloseHandle(handle);
        if ok == 0 {
            return Err("SetFileTime failed".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn set_created(_path: &Path, _secs: i64, _nanos: u32) -> std::result::Result<(), String> {
    Err("setting creation time is only supported on Windows".into())
}
