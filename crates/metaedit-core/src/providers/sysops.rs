//! OS-level `file.*` mutations applied to the *final* output path after the
//! container bytes are written: rename/move, the read-only attribute and
//! exact-size truncation. Returns outcomes plus the (possibly new) path —
//! the engine reports it as `output_path` so callers can follow a rename.

use std::path::{Path, PathBuf};

use crate::model::{FieldEdit, FieldOutcome, FieldStatus};

/// Apply `file.*` edits to `path`. Returns (outcomes, final_path) — the
/// path changes when a rename/move succeeds.
pub fn apply(path: &Path, edits: &[FieldEdit]) -> (Vec<FieldOutcome>, PathBuf) {
    let mut outcomes = Vec::new();

    // Non-rename ops first, on the current path.
    for e in edits {
        match e.key.as_str() {
            "file.readonly" => outcomes.push(apply_readonly(path, e)),
            "file.size_bytes" | "file.size" => outcomes.push(apply_size(path, e)),
            "file.permissions" => outcomes.push(apply_permissions(path, e)),
            _ => {}
        }
    }

    // Resolve the combined rename target: directory move → extension →
    // name. A single fs::rename covers all three, so the outcomes share
    // one fate.
    let mut target = path.to_path_buf();
    let mut rename_edits: Vec<&FieldEdit> = Vec::new();
    let mut rename_rejected: Option<String> = None;
    for e in edits {
        match e.key.as_str() {
            "file.directory" => {
                if let Some(dir) = &e.value {
                    let name = target
                        .file_name()
                        .map(|n| n.to_os_string())
                        .unwrap_or_default();
                    target = PathBuf::from(dir).join(name);
                }
                rename_edits.push(e);
            }
            "file.extension" => {
                if let Some(ext) = &e.value {
                    let ext = ext.trim_start_matches('.');
                    if !valid_name_piece(ext) {
                        rename_rejected = Some(format!(
                            "invalid extension '{ext}' — no path separators or reserved characters"
                        ));
                    } else {
                        target.set_extension(ext);
                    }
                }
                rename_edits.push(e);
            }
            "file.name" => {
                if let Some(name) = &e.value {
                    if !valid_name_piece(name) {
                        rename_rejected = Some(format!(
                            "invalid file name '{name}' — no path separators or reserved characters"
                        ));
                    } else {
                        target.set_file_name(name);
                    }
                }
                rename_edits.push(e);
            }
            _ => {}
        }
    }

    let mut final_path = path.to_path_buf();
    let rename_attempted = rename_edits.iter().any(|e| e.value.is_some());
    if let Some(reason) = rename_rejected {
        for e in &rename_edits {
            if e.value.is_some() {
                outcomes.push(FieldOutcome {
                    key: e.key.clone(),
                    status: FieldStatus::Failed,
                    old: old_portion(path, &e.key),
                    new: e.value.clone(),
                    message: Some(reason.clone()),
                });
            }
        }
    } else if rename_attempted && target != *path {
        match move_file(path, &target) {
            Ok(()) => {
                final_path = target.clone();
                for e in &rename_edits {
                    outcomes.push(FieldOutcome {
                        key: e.key.clone(),
                        status: FieldStatus::Applied,
                        old: old_portion(path, &e.key),
                        new: e.value.clone(),
                        message: Some(format!("renamed to {}", target.display())),
                    });
                }
            }
            Err(err) => {
                for e in &rename_edits {
                    outcomes.push(FieldOutcome {
                        key: e.key.clone(),
                        status: FieldStatus::Failed,
                        old: old_portion(path, &e.key),
                        new: e.value.clone(),
                        message: Some(format!("rename failed: {err}")),
                    });
                }
            }
        }
    }
    // Removals on rename fields are meaningless — you can't strip a name.
    for e in &rename_edits {
        if e.value.is_none() {
            outcomes.push(FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old: old_portion(path, &e.key),
                new: None,
                message: Some("cannot remove the file's name/location".into()),
            });
        }
    }

    (outcomes, final_path)
}

/// Reject file names / extensions that would escape the target directory
/// or carry shell-hostile characters.
fn valid_name_piece(s: &str) -> bool {
    !s.is_empty()
        && !s
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        && s != "."
        && s != ".."
}

fn old_portion(path: &Path, key: &str) -> Option<String> {
    Some(match key {
        "file.name" => path.file_name()?.to_string_lossy().to_string(),
        "file.extension" => path.extension()?.to_string_lossy().to_string(),
        "file.directory" => path.parent()?.display().to_string(),
        "file.readonly" => path
            .metadata()
            .ok()
            .map(|m| m.permissions().readonly().to_string())?,
        "file.size_bytes" => path.metadata().ok()?.len().to_string(),
        _ => return None,
    })
}

/// Rename/move. `fs::rename` works across same-volume dirs; when it fails
/// (e.g. different volume on Windows), copy + delete as a fallback.
fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(from, to).or_else(|_| {
        std::fs::copy(from, to)?;
        std::fs::remove_file(from)
    })
}

fn apply_readonly(path: &Path, e: &FieldEdit) -> FieldOutcome {
    let old = path.metadata().ok().map(|m| m.permissions().readonly());
    // Removal = clearing the flag (a file must be writable or read-only).
    let target = e
        .value
        .as_deref()
        .map(|v| matches!(v.trim(), "true" | "1" | "yes" | "on"))
        .unwrap_or(false);
    match set_readonly(path, target) {
        Ok(()) => FieldOutcome {
            key: e.key.clone(),
            status: if old == Some(target) {
                FieldStatus::Unchanged
            } else {
                FieldStatus::Applied
            },
            old: old.map(|b| b.to_string()),
            new: Some(target.to_string()),
            message: None,
        },
        Err(err) => FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: old.map(|b| b.to_string()),
            new: Some(target.to_string()),
            message: Some(err.to_string()),
        },
    }
}

/// Toggle just the read-only bit. On Windows this is
/// FILE_ATTRIBUTE_READONLY on top of the other attributes; on Unix it
/// maps onto the write bits of the mode.
#[cfg(windows)]
fn set_readonly(path: &Path, readonly: bool) -> std::io::Result<()> {
    let mut perm = path.metadata()?.permissions();
    perm.set_readonly(readonly);
    std::fs::set_permissions(path, perm)
}

#[cfg(not(windows))]
fn set_readonly(path: &Path, readonly: bool) -> std::io::Result<()> {
    let mut perm = path.metadata()?.permissions();
    perm.set_readonly(readonly);
    std::fs::set_permissions(path, perm)
}

/// Parse `file.size` values: raw byte counts or human sizes like "1.2 MB".
pub(crate) fn parse_size_value(v: &str) -> Option<u64> {
    let s = v.trim();
    if let Ok(n) = s.parse::<u64>() {
        return Some(n);
    }
    let mut parts = s.split_whitespace();
    let num: f64 = parts.next()?.parse().ok()?;
    let unit = parts.next().unwrap_or("B").to_ascii_uppercase();
    let mult = match unit.as_str() {
        "B" | "BYTE" | "BYTES" => 1f64,
        "K" | "KB" | "KIB" => 1024.0,
        "M" | "MB" | "MIB" => 1024.0 * 1024.0,
        "G" | "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "T" | "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let n = (num * mult).round();
    (n >= 0.0 && n <= u64::MAX as f64).then_some(n as u64)
}

fn apply_size(path: &Path, e: &FieldEdit) -> FieldOutcome {
    let old = path.metadata().ok().map(|m| m.len());
    let Some(v) = &e.value else {
        return FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: old.map(|l| l.to_string()),
            new: None,
            message: Some("cannot remove file size".into()),
        };
    };
    let parsed = parse_size_value(v).ok_or(());
    match parsed {
        Ok(len) => match std::fs::File::options().write(true).open(path) {
            Ok(f) => match f.set_len(len) {
                Ok(()) => FieldOutcome {
                    key: e.key.clone(),
                    status: if old == Some(len) {
                        FieldStatus::Unchanged
                    } else {
                        FieldStatus::Applied
                    },
                    old: old.map(|l| l.to_string()),
                    new: Some(len.to_string()),
                    message: Some(if Some(len) < old {
                        "truncated — raw byte cut, may corrupt structured formats".into()
                    } else {
                        "extended with trailing zeroes".into()
                    }),
                },
                Err(err) => FieldOutcome {
                    key: e.key.clone(),
                    status: FieldStatus::Failed,
                    old: old.map(|l| l.to_string()),
                    new: Some(len.to_string()),
                    message: Some(err.to_string()),
                },
            },
            Err(err) => FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old: old.map(|l| l.to_string()),
                new: Some(len.to_string()),
                message: Some(err.to_string()),
            },
        },
        Err(_) => FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: old.map(|l| l.to_string()),
            new: e.value.clone(),
            message: Some("size must be bytes or a human size like '1.2 MB'".into()),
        },
    }
}

// ---------------------------------------------------------------------------
// file.permissions — OS attribute flags.
// ---------------------------------------------------------------------------

/// Parse a permission spec into flag mutations. Accepts the format the
/// reader emits ("Read & Write, hidden, archive") plus `+flag`/`-flag`
/// toggles ("+hidden -archive"). Unknown flags are rejected.
#[cfg(windows)]
fn parse_permissions_spec(v: &str) -> std::result::Result<Vec<(u32, bool)>, String> {
    const FLAGS: &[(&str, u32)] = &[
        ("read-only", 0x1),
        ("readonly", 0x1),
        ("hidden", 0x2),
        ("system", 0x4),
        ("archive", 0x20),
        ("normal", 0x80),
        ("temporary", 0x100),
        ("not content indexed", 0x2000),
        ("indexed", 0x2000), // -indexed clears, +indexed sets the not-indexed bit... handled below
    ];
    let mut ops: Vec<(u32, bool)> = Vec::new();
    let v = v.trim();
    if v.is_empty() {
        return Err("empty permissions spec".into());
    }
    // +/-flag toggle syntax wins when the whole spec uses it
    if v.starts_with('+') || v.starts_with('-') {
        for tok in v.split_whitespace() {
            let (set, name) = match tok.strip_prefix('+') {
                Some(n) => (true, n),
                None => match tok.strip_prefix('-') {
                    Some(n) => (false, n),
                    None => return Err(format!("bad flag token '{tok}'")),
                },
            };
            let name = name.to_ascii_lowercase();
            let Some((_, bit)) = FLAGS.iter().find(|(n, _)| *n == name) else {
                return Err(format!("unknown flag '{name}' — known: readonly hidden system archive temporary"));
            };
            if name == "indexed" {
                ops.push((*bit, !set)); // "+indexed" clears FILE_ATTRIBUTE_NOT_CONTENT_INDEXED
            } else {
                ops.push((*bit, set));
            }
        }
        return Ok(ops);
    }
    // Whole-string syntax: "Read & Write, hidden, archive"
    let mut saw_rw = false;
    for part in v.split(',') {
        let name = part.trim().to_ascii_lowercase();
        match name.as_str() {
            "read & write" | "read-write" | "rw" | "normal" => {
                ops.push((0x1, false));
                saw_rw = true;
            }
            "read-only" | "readonly" | "r" => {
                ops.push((0x1, true));
                saw_rw = true;
            }
            "hidden" => ops.push((0x2, true)),
            "system" => ops.push((0x4, true)),
            "archive" => ops.push((0x20, true)),
            "temporary" => ops.push((0x100, true)),
            "not content indexed" => ops.push((0x2000, true)),
            // flags we can read but must not try to set via attributes
            "compressed" | "encrypted" | "reparse point" => {
                return Err(format!(
                    "'{name}' can't be set via file attributes (needs a filesystem API)"
                ))
            }
            other => return Err(format!(
                "unknown flag '{other}' — e.g. \"Read & Write, hidden\" or \"+hidden -archive\""
            )),
        }
    }
    if !saw_rw {
        ops.push((0x1, false)); // unspecified → writable
    }
    Ok(ops)
}

#[cfg(windows)]
fn apply_permissions(path: &Path, e: &FieldEdit) -> FieldOutcome {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileAttributesW, SetFileAttributesW,
    };
    let old = path
        .metadata()
        .ok()
        .map(|m| crate::providers::fileinfo::permissions_string_pub(&m));
    let Some(v) = &e.value else {
        return FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old,
            new: None,
            message: Some("cannot remove file permissions".into()),
        };
    };
    let ops = match parse_permissions_spec(v) {
        Ok(o) => o,
        Err(msg) => {
            return FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old,
                new: e.value.clone(),
                message: Some(msg),
            }
        }
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut attrs = GetFileAttributesW(wide.as_ptr());
        if attrs == u32::MAX {
            return FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old,
                new: e.value.clone(),
                message: Some("GetFileAttributes failed".into()),
            };
        }
        for (bit, set) in &ops {
            if *set {
                attrs |= bit;
            } else {
                attrs &= !bit;
            }
        }
        if SetFileAttributesW(wide.as_ptr(), attrs) == 0 {
            return FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old,
                new: e.value.clone(),
                message: Some(format!("SetFileAttributes failed: {}", std::io::Error::last_os_error())),
            };
        }
    }
    FieldOutcome {
        key: e.key.clone(),
        status: FieldStatus::Applied,
        old,
        new: e.value.clone(),
        message: Some(format!("attributes → {v}")),
    }
}

/// Unix mode string — "644"/"0644"/"0660" → chmod.
#[cfg(unix)]
fn apply_permissions(path: &Path, e: &FieldEdit) -> FieldOutcome {
    use std::os::unix::fs::PermissionsExt;
    let old = path.metadata().ok().map(|m| format!("{:04o}", m.permissions().mode() & 0o7777));
    let Some(v) = &e.value else {
        return FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old,
            new: None,
            message: Some("cannot remove file permissions".into()),
        };
    };
    match u32::from_str_radix(v.trim(), 8) {
        Ok(mode) if mode <= 0o7777 => match std::fs::set_permissions(
            path,
            std::fs::Permissions::from_mode(mode),
        ) {
            Ok(()) => FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Applied,
                old,
                new: e.value.clone(),
                message: Some(format!("mode → {:04o}", mode)),
            },
            Err(err) => FieldOutcome {
                key: e.key.clone(),
                status: FieldStatus::Failed,
                old,
                new: e.value.clone(),
                message: Some(err.to_string()),
            },
        },
        _ => FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old,
            new: e.value.clone(),
            message: Some("mode must be octal like 644 or 0644".into()),
        },
    }
}

#[cfg(not(any(windows, unix)))]
fn apply_permissions(path: &Path, e: &FieldEdit) -> FieldOutcome {
    FieldOutcome {
        key: e.key.clone(),
        status: FieldStatus::Failed,
        old: None,
        new: e.value.clone(),
        message: Some("permissions editing not supported on this platform".into()),
    }
}
