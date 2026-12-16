//! Per-file modification history, like a tiny local git log.
//!
//! Layout under the user data dir:
//!   metaedit/history/<file-hash>/
//!       log.jsonl          one entry per line, append-only
//!       backups/<id>.bin   pre-mutation snapshot of the file
//!
//! Every mutation (set / undo / restore) first snapshots the current state,
//! so any step is itself undoable.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{ErrorCode, MetaError, Result};
use crate::model::FieldEdit;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// Sequential id within this file's history.
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    /// Absolute path of the file this history belongs to.
    pub file: PathBuf,
    /// "edit" | "undo" | "restore"
    pub action: String,
    /// The edits applied, if this was an "edit".
    #[serde(default)]
    pub ops: Vec<FieldEdit>,
    /// Snapshot taken *before* this entry's mutation; absent for edits that
    /// produced a copy without touching the original.
    #[serde(default)]
    pub backup: Option<String>,
    /// For "restore": which entry's backup was restored.
    #[serde(default)]
    pub restored_from: Option<u64>,
    /// Human summary of what changed.
    #[serde(default)]
    pub note: String,
}

fn root_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("metaedit")
        .join("history")
}

/// Stable identity for a file path (survives renames of the log dir).
pub fn file_key(path: &Path) -> String {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut h = Sha256::new();
    h.update(abs.to_string_lossy().to_lowercase().as_bytes());
    hex::encode(h.finalize())[..16].to_string()
}

fn entry_dir(path: &Path) -> PathBuf {
    root_dir().join(file_key(path))
}

fn log_path(path: &Path) -> PathBuf {
    entry_dir(path).join("log.jsonl")
}

fn backup_dir(path: &Path) -> PathBuf {
    entry_dir(path).join("backups")
}

/// Read all history entries for `path` (empty vec when none).
pub fn entries(path: &Path) -> Result<Vec<HistoryEntry>> {
    let log = log_path(path);
    if !log.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&log).map_err(|e| MetaError::io(e, &log))?;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<HistoryEntry>(line) {
            Ok(e) => out.push(e),
            Err(e) => {
                return Err(MetaError::new(
                    ErrorCode::HistoryCorrupt,
                    format!("corrupt history line {}: {e}", i + 1),
                )
                .with_hint(format!("inspect {}", log.display())))
            }
        }
    }
    Ok(out)
}

fn next_id(entries: &[HistoryEntry]) -> u64 {
    entries.iter().map(|e| e.id).max().unwrap_or(0) + 1
}

/// The id the next entry will get — call before snapshotting.
pub fn next_id_for(path: &Path) -> Result<u64> {
    Ok(next_id(&entries(path)?))
}

/// Snapshot `path` into the backups dir under entry `id`; returns the
/// backup file name.
pub fn snapshot(path: &Path, id: u64) -> Result<String> {
    let dir = backup_dir(path);
    fs::create_dir_all(&dir).map_err(|e| MetaError::io(e, &dir))?;
    let name = format!("{id:06}.bin");
    let dst = dir.join(&name);
    fs::copy(path, &dst).map_err(|e| MetaError::io(e, path))?;
    Ok(name)
}

/// Append a fully-formed entry to the log.
pub fn commit(path: &Path, entry: HistoryEntry) -> Result<HistoryEntry> {
    append(path, &entry)?;
    Ok(entry)
}

/// Build an entry for `path` (canonicalizes the stored path).
pub fn make_entry(
    path: &Path,
    id: u64,
    action: &str,
    ops: Vec<FieldEdit>,
    backup: Option<String>,
    restored_from: Option<u64>,
    note: &str,
) -> HistoryEntry {
    HistoryEntry {
        id,
        timestamp: Utc::now(),
        file: fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        action: action.into(),
        ops,
        backup,
        restored_from,
        note: note.to_string(),
    }
}

fn append(path: &Path, entry: &HistoryEntry) -> Result<()> {
    let dir = entry_dir(path);
    fs::create_dir_all(&dir).map_err(|e| MetaError::io(e, &dir))?;
    let log = log_path(path);
    use std::io::Write;
    let mut f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .map_err(|e| MetaError::io(e, &log))?;
    let line = serde_json::to_string(entry)
        .map_err(|e| MetaError::new(ErrorCode::Internal, e.to_string()))?;
    writeln!(f, "{line}").map_err(|e| MetaError::io(e, &log))?;
    Ok(())
}

/// Record a completed edit: snapshots nothing (the caller already
/// snapshotted before mutating) and appends the entry.
/// `backup` should be the name returned by [`snapshot`] taken pre-mutation.
pub fn record_edit(path: &Path, ops: &[FieldEdit], backup: Option<String>, note: &str) -> Result<HistoryEntry> {
    let all = entries(path)?;
    let id = next_id(&all);
    let entry = HistoryEntry {
        id,
        timestamp: Utc::now(),
        file: fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        action: "edit".into(),
        ops: ops.to_vec(),
        backup,
        restored_from: None,
        note: note.to_string(),
    };
    append(path, &entry)?;
    Ok(entry)
}

fn record_internal(path: &Path, action: &str, restored_from: Option<u64>, note: &str) -> Result<HistoryEntry> {
    let all = entries(path)?;
    let id = next_id(&all);
    let backup = if path.exists() {
        Some(snapshot(path, id)?)
    } else {
        None
    };
    let entry = HistoryEntry {
        id,
        timestamp: Utc::now(),
        file: fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        action: action.into(),
        ops: Vec::new(),
        backup,
        restored_from,
        note: note.to_string(),
    };
    append(path, &entry)?;
    Ok(entry)
}

/// Restore the file to the state captured by `entry`'s backup.
fn restore_backup(path: &Path, entry: &HistoryEntry) -> Result<()> {
    let Some(name) = &entry.backup else {
        return Err(MetaError::new(
            ErrorCode::RestoreTargetMissing,
            format!("history entry {} has no backup snapshot", entry.id),
        ));
    };
    let src = backup_dir(path).join(name);
    if !src.exists() {
        return Err(MetaError::new(
            ErrorCode::RestoreTargetMissing,
            format!("backup file {} is missing", src.display()),
        ));
    }
    fs::copy(&src, path).map_err(|e| MetaError::io(e, path))?;
    Ok(())
}

/// Undo the most recent mutating entry — i.e. restore the newest backup.
pub fn undo(path: &Path) -> Result<HistoryEntry> {
    let all = entries(path)?;
    let Some(last) = all.iter().rev().find(|e| e.backup.is_some()) else {
        return Err(MetaError::new(
            ErrorCode::HistoryEmpty,
            "no restorable history entries for this file",
        )
        .with_hint("run `metaedit set` first — only mutating operations produce backups"));
    };
    let target_id = last.id;
    restore_backup(path, last)?;
    record_internal(
        path,
        "undo",
        Some(target_id),
        &format!("restored pre-state of entry {target_id}"),
    )
}

/// Restore to the backup captured by a specific entry id.
pub fn restore_to(path: &Path, id: u64) -> Result<HistoryEntry> {
    let all = entries(path)?;
    let Some(entry) = all.iter().find(|e| e.id == id) else {
        return Err(MetaError::new(
            ErrorCode::HistoryEmpty,
            format!("no history entry with id {id}"),
        ));
    };
    restore_backup(path, entry)?;
    record_internal(
        path,
        "restore",
        Some(id),
        &format!("restored backup of entry {id}"),
    )
}

/// Where history for `path` is stored (for `metaedit history --dir`).
pub fn history_dir(path: &Path) -> PathBuf {
    entry_dir(path)
}
