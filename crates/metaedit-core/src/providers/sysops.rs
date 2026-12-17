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
            "file.size_bytes" => outcomes.push(apply_size(path, e)),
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
    let parsed: Result<u64, _> = v.trim().parse();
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
                        "truncated".into()
                    } else {
                        "extended with zeroes".into()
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
            message: Some("size_bytes must be a non-negative integer".into()),
        },
    }
}
