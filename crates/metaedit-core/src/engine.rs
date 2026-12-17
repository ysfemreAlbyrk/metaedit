//! Orchestration: inspect, apply edits (in-place → copy fallback), history.

use std::path::{Path, PathBuf};

use crate::detect::{detect_kind, FileKind};
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::*;
use crate::providers::{self, fsmeta};
use crate::schema;

#[derive(Debug, Clone)]
pub struct EditOptions {
    /// Write the edited file here instead of in place.
    pub output: Option<PathBuf>,
    /// When in-place persistence fails, fall back to writing a sibling copy
    /// (and when `output` is set, this flag is implicit).
    pub copy_on_failure: bool,
    /// Compute outcomes without touching the filesystem.
    pub dry_run: bool,
    /// Record the mutation in per-file history.
    pub record_history: bool,
    /// Content transform vs. stored-declaration patch — see `EditMode`.
    pub mode: EditMode,
}

impl Default for EditOptions {
    fn default() -> Self {
        Self {
            output: None,
            copy_on_failure: true,
            dry_run: false,
            record_history: true,
            mode: EditMode::Auto,
        }
    }
}

// ---------------------------------------------------------------------------
// inspect
// ---------------------------------------------------------------------------

pub fn inspect(path: &Path) -> Result<Inspection> {
    if !path.exists() {
        return Err(MetaError::new(
            ErrorCode::FileNotFound,
            format!("{} does not exist", path.display()),
        )
        .with_hint("check the path; on Windows use quotes if it contains spaces"));
    }
    let kind = detect_kind(path);
    let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let mut fields = Vec::new();
    let mut warnings = Vec::new();

    match providers::read_embedded(kind, path) {
        Ok(providers::EmbeddedRead::Image(img)) => {
            fields.extend(img.fields);
            warnings.extend(img.warnings);
        }
        Ok(providers::EmbeddedRead::Fields(f)) => fields.extend(f),
        Err(e) => warnings.push(format!("{}: {}", e.code.as_str(), e.message)),
    }

    // computed file.* / image.* facts
    fields.extend(providers::fileinfo::read(path, kind));

    // filesystem fields last (always present)
    fields.extend(fsmeta::read(path));

    // absent-schema fill for kinds with providers
    if kind.has_provider() {
        for spec in schema::fields_for_kind(kind) {
            if spec.key.starts_with("fs.") {
                continue;
            }
            if !fields.iter().any(|f| f.key == spec.key) {
                fields.push(MetaField::absent(spec));
            }
        }
    }

    // dedup by key — real values were emitted before any absent fills
    {
        let mut seen = std::collections::HashSet::new();
        fields.retain(|f| seen.insert(f.key.clone()));
    }

    fields.sort_by(|a, b| {
        let rank = |ns: &str| match ns {
            "exif" => 0,
            "png" => 1,
            "pdf" => 2,
            "xmp" => 3,
            "image" => 4,
            "file" => 5,
            "audio" | "video" | "office" | "epub" | "svg" => 6,
            "archive" | "pe" | "font" => 7,
            "fs" => 8,
            _ => 9,
        };
        rank(&a.namespace)
            .cmp(&rank(&b.namespace))
            .then(a.key.cmp(&b.key))
    });

    Ok(Inspection {
        path: path.to_path_buf(),
        kind,
        size_bytes,
        fields,
        warnings,
    })
}

// ---------------------------------------------------------------------------
// apply_edits
// ---------------------------------------------------------------------------

/// Suggest a near-miss key for error messages.
fn suggest_key(key: &str) -> Option<String> {
    let mut best: Option<(&'static str, usize)> = None;
    for f in schema::all_fields() {
        let d = levenshtein(key, f.key);
        if d <= 3 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
            best = Some((f.key, d));
        }
    }
    best.map(|(k, _)| k.to_string())
}

fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = std::cmp::min(
                std::cmp::min(row[j] + 1, cur + 1),
                prev + usize::from(ca != cb),
            );
            prev = cur;
        }
    }
    row[b.len()]
}

fn validate_edits(kind: FileKind, edits: &[FieldEdit]) -> Result<()> {
    for e in edits {
        match schema::field_spec(&e.key) {
            None => {
                let mut err = MetaError::new(
                    ErrorCode::UnknownField,
                    format!("unknown field {:?} — run `metaedit schema` to list valid keys", e.key),
                );
                if let Some(s) = suggest_key(&e.key) {
                    err = err.with_hint(format!("did you mean {s:?}?"));
                }
                return Err(err);
            }
            Some(spec) if !spec.kinds.is_empty() && !spec.kinds.contains(&kind) => {
                return Err(MetaError::new(
                    ErrorCode::FieldNotWritable,
                    format!("field {:?} does not apply to {} files", e.key, kind.as_str()),
                )
                .with_hint(format!(
                    "run `metaedit schema --kind {}` to see valid keys",
                    kind.as_str()
                )));
            }
            Some(spec) if !spec.writable => {
                return Err(MetaError::new(
                    ErrorCode::FieldNotWritable,
                    format!("field {:?} is read-only", e.key),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

fn auto_copy_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..1000u32 {
        let candidate = path.with_file_name(format!("{stem}.copy{i}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    path.with_file_name(format!("{stem}.copy{ext}"))
}

pub fn apply_edits(path: &Path, edits: &[FieldEdit], opts: &EditOptions) -> Result<EditReport> {
    if edits.is_empty() {
        return Err(MetaError::new(ErrorCode::InvalidValue, "no edits requested"));
    }
    if !path.exists() {
        return Err(MetaError::new(
            ErrorCode::FileNotFound,
            format!("{} does not exist", path.display()),
        ));
    }
    let kind = detect_kind(path);
    validate_edits(kind, edits)?;

    let (fs, rest): (Vec<FieldEdit>, Vec<FieldEdit>) = edits
        .iter()
        .cloned()
        .partition(|e| e.key.starts_with("fs."));
    // On images, file.size/file.size_bytes re-encode toward the target
    // byte count (truncating mid-image would corrupt it) — those edits
    // go through the embedded pipeline, not sysops.
    let size_via_content = matches!(
        kind,
        FileKind::Jpeg | FileKind::Png | FileKind::WebP | FileKind::Tiff | FileKind::Gif
    );
    // In patch mode `file.size` can't be faked on ANY kind — it isn't a
    // stored declaration anywhere, just the filesystem's byte count.
    // Images get the same message from the embedded path; intercept it
    // here so non-image kinds don't hit sysops' raw set_len.
    let (rest, size_rejects): (Vec<FieldEdit>, Vec<FieldEdit>) = rest
        .into_iter()
        .partition(|e| {
            !(opts.mode == EditMode::Patch
                && matches!(e.key.as_str(), "file.size" | "file.size_bytes"))
        });
    let (file_ops, embedded): (Vec<FieldEdit>, Vec<FieldEdit>) =
        rest.into_iter().partition(|e| {
            e.key.starts_with("file.")
                && !matches!(e.key.as_str(), "file.mime_type" | "file.type")
                && !(size_via_content
                    && matches!(e.key.as_str(), "file.size" | "file.size_bytes"))
        });

    let mut outcomes: Vec<FieldOutcome> = Vec::new();
    let mut new_bytes: Option<Vec<u8>> = None;
    let mut file_ops = file_ops;

    if !embedded.is_empty() {
        let bytes = std::fs::read(path).map_err(|e| MetaError::io(e, path))?;
        let (b, o, new_kind) = providers::apply_embedded(kind, &bytes, &embedded, opts.mode)?;
        outcomes.extend(o);
        new_bytes = Some(b);
        // A transcode changes what the file *is* — rename the extension to
        // match unless the user already picked one.
        if let Some(nk) = new_kind {
            if !file_ops.iter().any(|e| e.key == "file.extension" || e.key == "file.name") {
                file_ops.push(FieldEdit {
                    key: "file.extension".into(),
                    value: Some(crate::providers::fileinfo::canonical_extension(nk).into()),
                });
            }
        }
    }

    for e in &size_rejects {
        outcomes.push(FieldOutcome {
            key: e.key.clone(),
            status: FieldStatus::Failed,
            old: None,
            new: e.value.clone(),
            message: Some(
                "file size isn't stored inside the file — the OS reports the real byte \
                 count, so it can't be declared falsely (content/auto mode re-encodes or \
                 truncates instead)"
                    .into(),
            ),
        });
    }

    if opts.dry_run {
        // Report what *would* happen, including simulated fs/file outcomes.
        let mut dry = outcomes;
        for e in &fs {
            dry.push(FieldOutcome {
                key: e.key.clone(),
                status: if e.value.is_some() {
                    FieldStatus::Applied
                } else {
                    FieldStatus::Failed
                },
                old: fsmeta::get(path, &e.key),
                new: e.value.clone(),
                message: e.value.is_none().then(|| "timestamps cannot be removed".into()),
            });
        }
        for e in &file_ops {
            dry.push(FieldOutcome {
                key: e.key.clone(),
                status: if e.value.is_some() {
                    FieldStatus::Applied
                } else {
                    FieldStatus::Failed
                },
                old: None,
                new: e.value.clone(),
                message: None,
            });
        }
        return Ok(EditReport {
            path: path.to_path_buf(),
            strategy: if opts.output.is_some() { Strategy::Copy } else { Strategy::InPlace },
            output_path: opts.output.clone().unwrap_or_else(|| path.to_path_buf()),
            outcomes: dry,
            history_id: None,
            dry_run: true,
        });
    }

    // -- Persist -------------------------------------------------------------
    let explicit_copy = opts.output.is_some();
    let mut strategy = if explicit_copy { Strategy::Copy } else { Strategy::InPlace };
    let mut output_path = opts.output.clone().unwrap_or_else(|| path.to_path_buf());
    let mut history_entry: Option<crate::history::HistoryEntry> = None;

    // For in-place edits, snapshot BEFORE writing; the log entry is only
    // appended once the write actually succeeds.
    let pending_backup: Option<String> = if !explicit_copy && opts.record_history {
        let id = crate::history::next_id_for(path)?;
        crate::history::snapshot(path, id).ok()
    } else {
        None
    };

    if let Some(bytes) = &new_bytes {
        if let Err(e) = write_bytes(&output_path, bytes) {
            if !explicit_copy && opts.copy_on_failure {
                // Fallback: original stays untouched, write a sibling copy.
                output_path = auto_copy_path(path);
                strategy = Strategy::Copy;
                write_bytes(&output_path, bytes).map_err(|e2| {
                    MetaError::io(e2, &output_path)
                        .with_hint("also failed to write in place: {e}")
                })?;
            } else {
                return Err(MetaError::io(e, &output_path));
            }
        }
    } else if explicit_copy {
        // fs-only edits with --output: copy the file, then set times on the copy.
        std::fs::copy(path, &output_path).map_err(|e| MetaError::io(e, &output_path))?;
    }

    // -- fs.* edits on the final target ---------------------------------------
    let mut fs_outcomes = fsmeta::apply(&output_path, &fs);
    let any_fs_failed = fs_outcomes.iter().any(|o| o.status == FieldStatus::Failed);

    // If fs ops failed on an in-place target, honor copy fallback: duplicate
    // the current output and set times on the copy instead.
    if any_fs_failed && !explicit_copy && opts.copy_on_failure && strategy == Strategy::InPlace {
        let copy_path = auto_copy_path(path);
        let bytes = new_bytes.unwrap_or_else(|| std::fs::read(path).unwrap_or_default());
        if write_bytes(&copy_path, &bytes).is_ok() {
            let retried = fsmeta::apply(&copy_path, &fs);
            if !retried.iter().any(|o| o.status == FieldStatus::Failed) {
                for (o, r) in fs_outcomes.iter_mut().zip(retried) {
                    let prev = o.message.clone().unwrap_or_default();
                    *o = FieldOutcome {
                        message: Some(format!(
                            "in-place failed ({prev}); applied on copy {}",
                            copy_path.display()
                        )),
                        ..r
                    };
                }
                strategy = Strategy::Copy;
                output_path = copy_path;
            }
        }
    }
    outcomes.extend(fs_outcomes);

    // -- file.* ops on the final target (may rename/move it) ---------------
    if !file_ops.is_empty() {
        let (file_outcomes, final_path) = providers::sysops::apply(&output_path, &file_ops);
        outcomes.extend(file_outcomes);
        output_path = final_path;
    }

    if opts.record_history {
        let note = if strategy == Strategy::Copy {
            format!("{} → wrote copy {}", summarize(edits), output_path.display())
        } else {
            summarize(edits)
        };
        // For in-place edits the backup holds the pre-edit state; for copies
        // the original is untouched so no backup is needed.
        let backup = if strategy == Strategy::InPlace {
            pending_backup
        } else {
            None
        };
        history_entry = Some(crate::history::record_edit(path, edits, backup, &note)?);
    }

    Ok(EditReport {
        path: path.to_path_buf(),
        strategy,
        output_path,
        outcomes,
        history_id: history_entry.map(|e| e.id),
        dry_run: false,
    })
}

fn summarize(edits: &[FieldEdit]) -> String {
    edits
        .iter()
        .map(|e| match &e.value {
            Some(v) => format!("{} = {v:?}", e.key),
            None => format!("{} removed", e.key),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    // Write to a sibling temp file then rename over the target, so a crash
    // mid-write can't leave a half-written file.
    let tmp = path.with_extension("metaedit-tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path).or_else(|_| {
        // Windows rename fails when destination exists.
        std::fs::remove_file(path)?;
        std::fs::rename(&tmp, path)
    })
}
