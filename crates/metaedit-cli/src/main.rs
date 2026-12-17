use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgAction, Parser, Subcommand};
use metaedit_core::{
    apply_edits, history_entries, inspect, restore_to, schema, undo, EditOptions, FieldEdit,
    MetaError,
};

mod docs;

const LONG_ABOUT: &str = "\
metaedit — read and write file metadata.

SUPPORTED FIELDS (namespaces)
  exif.*   EXIF tags in JPEG, PNG (eXIf chunk), WebP, TIFF
  png.*    PNG textual chunks (tEXt/iTXt)
  pdf.*    PDF Info dictionary (title, author, dates, page count, ...)
  file.*   computed file facts (name, size, type, MIME, permissions)
  image.*  pixel structure (dimensions, bit depth, color, interlace, compression)
  fs.*     filesystem timestamps (modified, accessed, created*)
           * fs.created is writable on Windows only

KEY RULES
  - Every field has a stable dotted key. Run `metaedit schema` (or
    `metaedit schema --kind jpeg`) to get the full list with types,
    examples and applicability.
  - Datetimes accept 'YYYY-MM-DD HH:MM:SS', ISO-8601, EXIF or PDF formats.
  - GPS fields take decimal degrees ('41.0082'); negative = S/W.
  - Rationals accept '1/125' or decimals ('5.6').

EDIT SEMANTICS
  - In-place editing is the default. If writing in place fails and
    --no-copy is NOT set, a sibling copy is produced
    ('name.copy1.ext') with the desired metadata instead of failing.
  - Every mutation is recorded in per-file history
    (`metaedit history FILE`); restore with `metaedit undo` or
    `metaedit restore FILE ID`.

EXIT CODES
  0  success (all fields applied, or dry run computed)
  1  hard error (file unreadable, bad arguments, history missing)
  4  partial failure (some fields failed; inspect `outcomes`)

OUTPUT
  Human-readable tables by default. `--json` prints a single JSON
  object to stdout; errors always go to stderr as
  `error[CODE]: message` (+ `hint:` line when available), or as
  {\"error\": {...}} under --json. Error codes are stable:
  FILE_NOT_FOUND, FILE_NOT_READABLE, FILE_NOT_WRITABLE,
  UNSUPPORTED_FILE_TYPE, CORRUPT_FILE, UNKNOWN_FIELD,
  FIELD_NOT_WRITABLE, INVALID_VALUE, WRITE_FAILED, PROVIDER_FAILED,
  HISTORY_EMPTY, HISTORY_CORRUPT, RESTORE_TARGET_MISSING, INTERNAL.";

#[derive(Parser)]
#[command(
    name = "metaedit",
    version,
    about = "Read and write file metadata (EXIF, PDF info, PNG text, filesystem times)",
    long_about = LONG_ABOUT,
    propagate_version = true
)]
struct Cli {
    /// Emit machine-readable JSON on stdout (and JSON errors on stderr).
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show all metadata fields of a file (found fields plus writable-but-empty ones).
    Inspect {
        /// File to inspect.
        file: PathBuf,
        /// Only show fields whose key contains this substring.
        #[arg(long)]
        filter: Option<String>,
    },
    /// Print the value of a single field key.
    Get {
        file: PathBuf,
        /// Field key, e.g. exif.datetime_original
        key: String,
    },
    /// List every known field with type, writability and examples.
    Schema {
        /// Restrict to fields valid for this file kind
        /// (jpeg, png, webp, tiff, gif, pdf).
        #[arg(long)]
        kind: Option<String>,
        /// Only writable fields.
        #[arg(long)]
        writable: bool,
    },
    /// Modify fields of a file.
    Set {
        file: PathBuf,
        /// key=value assignments; repeatable.
        #[arg(short = 's', long = "set", value_name = "KEY=VALUE", action = ArgAction::Append)]
        sets: Vec<String>,
        /// Remove a field entirely; repeatable.
        #[arg(long = "remove", value_name = "KEY", action = ArgAction::Append)]
        removes: Vec<String>,
        /// Write the edited file to this path instead of editing in place.
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Never fall back to writing a sibling copy; fail instead.
        #[arg(long)]
        no_copy: bool,
        /// Compute and show outcomes without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Do not record this mutation in file history.
        #[arg(long)]
        no_history: bool,
        /// How edits are realized: 'content' re-encodes/resizes so the file
        /// really becomes the value; 'patch' rewrites only the stored
        /// declaration and leaves bytes untouched; 'auto' (default) picks
        /// per field.
        #[arg(long, value_name = "MODE", default_value = "auto", value_parser = ["auto", "content", "patch"])]
        mode: String,
    },
    /// Show the modification history of a file.
    History {
        file: PathBuf,
        /// Print the directory where backups/log are stored.
        #[arg(long)]
        dir: bool,
    },
    /// Restore the file to its state before the most recent mutation.
    Undo { file: PathBuf },
    /// Restore the file to the snapshot captured by a history entry id.
    Restore {
        file: PathBuf,
        /// History entry id (see `metaedit history FILE`).
        id: u64,
    },
    /// Generate a self-contained HTML reference (commands, fields, JSON contract).
    Docs {
        /// Where to write the HTML file (default: ./metaedit-docs.html).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Print the HTML to stdout instead of writing a file.
        #[arg(long)]
        stdout: bool,
    },
    /// Dump the raw container structure (chunks/segments/objects) and anomalies
    /// like bad CRCs or data hidden after the logical end of the file.
    Structure {
        file: PathBuf,
    },
}

// ---------------------------------------------------------------------------

fn json_error(err: &MetaError) -> String {
    serde_json::json!({
        "error": {
            "code": err.code.as_str(),
            "message": err.message,
            "hint": err.hint,
        }
    })
    .to_string()
}

fn report_error(err: &MetaError, json: bool) {
    if json {
        eprintln!("{}", json_error(err));
    } else {
        eprintln!("error[{}]: {}", err.code.as_str(), err.message);
        if let Some(h) = &err.hint {
            eprintln!("hint: {h}");
        }
    }
}

fn print_fields(fields: &[metaedit_core::MetaField]) {
    if fields.is_empty() {
        println!("(no metadata)");
        return;
    }
    let key_w = fields.iter().map(|f| f.key.len()).max().unwrap_or(4).max(4);
    let lbl_w = fields.iter().map(|f| f.label.len()).max().unwrap_or(5).max(5);
    println!(
        "{:<key_w$}  {:<lbl_w$}  {:<4}  VALUE",
        "KEY", "LABEL", "W?",
    );
    for f in fields {
        let v = f.value.as_deref().unwrap_or("-");
        let v = if v.len() > 80 { format!("{}…", &v[..80]) } else { v.to_string() };
        println!(
            "{:<key_w$}  {:<lbl_w$}  {:<4}  {}",
            f.key,
            f.label,
            if f.writable { "rw" } else { "ro" },
            v
        );
    }
}

fn cmd_inspect(file: PathBuf, filter: Option<String>, json: bool) -> Result<(), MetaError> {
    let insp = inspect(&file)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&insp).unwrap());
        return Ok(());
    }
    println!(
        "file: {}  kind: {}  size: {} bytes",
        insp.path.display(),
        insp.kind.as_str(),
        insp.size_bytes
    );
    if !insp.warnings.is_empty() {
        for w in &insp.warnings {
            println!("warning: {w}");
        }
    }
    let fields: Vec<_> = match &filter {
        Some(flt) => insp
            .fields
            .iter()
            .filter(|f| f.key.contains(flt.as_str()))
            .cloned()
            .collect(),
        None => insp.fields,
    };
    print_fields(&fields);
    Ok(())
}

fn cmd_get(file: PathBuf, key: String, json: bool) -> Result<(), MetaError> {
    let insp = inspect(&file)?;
    let f = insp.fields.iter().find(|f| f.key == key);
    match f {
        Some(field) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"key": key, "value": field.value})
                );
            } else {
                println!("{}", field.value.as_deref().unwrap_or(""));
            }
            Ok(())
        }
        None => {
            let mut err = MetaError::new(
                metaedit_core::ErrorCode::UnknownField,
                format!("no field {key:?} on {}", file.display()),
            );
            if let Some(alt) = insp
                .fields
                .iter()
                .map(|f| f.key.clone())
                .find(|k| k.contains(key.trim_start_matches("exif.")))
            {
                err = err.with_hint(format!("did you mean {alt:?}? run `metaedit schema` for the full list"));
            }
            Err(err)
        }
    }
}

fn cmd_schema(kind: Option<String>, writable: bool, json: bool) -> Result<(), MetaError> {
    let kind = match kind.as_deref().map(|k| k.to_ascii_lowercase()) {
        None => None,
        Some(k) => Some(match k.as_str() {
            "jpeg" | "jpg" => metaedit_core::FileKind::Jpeg,
            "png" => metaedit_core::FileKind::Png,
            "webp" => metaedit_core::FileKind::WebP,
            "tiff" | "tif" => metaedit_core::FileKind::Tiff,
            "gif" => metaedit_core::FileKind::Gif,
            "pdf" => metaedit_core::FileKind::Pdf,
            other => {
                return Err(MetaError::new(
                    metaedit_core::ErrorCode::InvalidValue,
                    format!("unknown kind {other:?}"),
                )
                .with_hint("valid kinds: jpeg, png, webp, tiff, gif, pdf"))
            }
        }),
    };

    let specs: Vec<&schema::FieldSpec> = schema::all_fields()
        .iter()
        .filter(|s| kind.map(|k| s.kinds.is_empty() || s.kinds.contains(&k)).unwrap_or(true))
        .filter(|s| !writable || s.writable)
        .collect();

    if json {
        let arr: Vec<_> = specs
            .iter()
            .map(|s| {
                serde_json::json!({
                    "key": s.key,
                    "label": s.label,
                    "namespace": s.namespace(),
                    "writable": s.writable,
                    "value_kind": s.value_kind,
                    "description": s.description,
                    "example": s.example,
                    "kinds": s.kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&arr).unwrap());
        return Ok(());
    }

    println!("{:<26} {:<12} {:<4} DESCRIPTION", "KEY", "TYPE", "RW");
    for s in &specs {
        let kinds = if s.kinds.is_empty() {
            "all".to_string()
        } else {
            s.kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(",")
        };
        println!(
            "{:<26} {:<12} {:<4} {} [{}]",
            s.key,
            format!("{:?}", s.value_kind).to_lowercase(),
            if s.writable { "rw" } else { "ro" },
            s.description,
            kinds,
        );
        if let Some(ex) = s.example {
            println!("{:<26} {:<12} {:<4}   example: {ex}", "", "", "");
        }
    }
    Ok(())
}

struct SetArgs {
    file: PathBuf,
    sets: Vec<String>,
    removes: Vec<String>,
    output: Option<PathBuf>,
    no_copy: bool,
    dry_run: bool,
    no_history: bool,
    mode: String,
}

fn run_set(a: SetArgs) -> Result<(metaedit_core::EditReport, i32), MetaError> {
    let mut edits: Vec<FieldEdit> = Vec::new();
    for kv in &a.sets {
        let Some((k, v)) = kv.split_once('=') else {
            return Err(MetaError::new(
                metaedit_core::ErrorCode::InvalidValue,
                format!("expected KEY=VALUE, got {kv:?}"),
            )
            .with_hint("example: --set exif.make=Canon"));
        };
        edits.push(FieldEdit {
            key: k.trim().to_string(),
            value: Some(v.to_string()),
        });
    }
    for k in &a.removes {
        edits.push(FieldEdit {
            key: k.trim().to_string(),
            value: None,
        });
    }
    if edits.is_empty() {
        return Err(MetaError::new(
            metaedit_core::ErrorCode::InvalidValue,
            "nothing to do: pass at least one --set KEY=VALUE or --remove KEY",
        ));
    }
    let mode = match a.mode.as_str() {
        "content" => metaedit_core::EditMode::Content,
        "patch" => metaedit_core::EditMode::Patch,
        _ => metaedit_core::EditMode::Auto,
    };
    let opts = EditOptions {
        output: a.output,
        copy_on_failure: !a.no_copy,
        dry_run: a.dry_run,
        record_history: !a.no_history,
        mode,
    };
    let report = apply_edits(&a.file, &edits, &opts)?;
    let exit = if report.ok() { 0 } else { 4 };
    Ok((report, exit))
}

fn print_report(report: &metaedit_core::EditReport, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(report).unwrap());
        return;
    }
    println!(
        "file: {}  strategy: {}  → {}",
        report.path.display(),
        match report.strategy {
            metaedit_core::Strategy::InPlace => "in_place",
            metaedit_core::Strategy::Copy => "copy",
        },
        report.output_path.display()
    );
    for o in &report.outcomes {
        let status = match o.status {
            metaedit_core::FieldStatus::Applied => "applied",
            metaedit_core::FieldStatus::Removed => "removed",
            metaedit_core::FieldStatus::Unchanged => "unchanged",
            metaedit_core::FieldStatus::Failed => "FAILED",
        };
        match &o.old {
            Some(old) => println!("  {:<10} {}: {} → {}", status, o.key, old, o.new.as_deref().unwrap_or("∅")),
            None => println!("  {:<10} {}: {}", status, o.key, o.new.as_deref().unwrap_or("∅")),
        }
        if let Some(m) = &o.message {
            println!("             note: {m}");
        }
    }
    if let Some(id) = report.history_id {
        println!("history entry: #{id} (undo with `metaedit undo`)");
    }
    if report.dry_run {
        println!("(dry run — nothing was written)");
    }
}

fn cmd_history(file: PathBuf, dir: bool, json: bool) -> Result<(), MetaError> {
    if dir {
        println!("{}", metaedit_core::history::history_dir(&file).display());
        return Ok(());
    }
    let entries = history_entries(&file)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&entries).unwrap());
        return Ok(());
    }
    if entries.is_empty() {
        println!("no history for {}", file.display());
        return Ok(());
    }
    println!("{:<4} {:<20} {:<8} NOTE", "ID", "TIME (UTC)", "ACTION");
    for e in &entries {
        println!(
            "{:<4} {:<20} {:<8} {}",
            e.id,
            e.timestamp.format("%Y-%m-%d %H:%M:%S"),
            e.action,
            e.note
        );
    }
    Ok(())
}

fn cmd_structure(file: PathBuf, json: bool) -> Result<(), MetaError> {
    let rep = metaedit_core::analyze_structure(&file)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&rep).unwrap());
        return Ok(());
    }
    println!(
        "file: {}  kind: {}  size: {} bytes",
        rep.path.display(),
        rep.kind.as_str(),
        rep.size_bytes
    );
    println!("{:<10} {:<8} {:<12} {:<6} DESCRIPTION", "OFFSET", "LENGTH", "TYPE", "CRC");
    for s in &rep.segments {
        let crc = s
            .crc_ok
            .map(|ok| if ok { "ok" } else { "BAD" })
            .unwrap_or("-");
        let mut line = format!(
            "{:<10} {:<8} {:<12} {:<6} {}",
            format!("{:#x}", s.offset),
            s.length,
            s.kind,
            crc,
            s.description
        );
        if let Some(p) = &s.preview {
            line.push_str(&format!("  | {p}"));
        }
        println!("{line}");
    }
    if rep.trailing_bytes > 0 {
        println!("trailing: {} byte(s) after logical end", rep.trailing_bytes);
    }
    for w in &rep.warnings {
        println!("warning: {w}");
    }
    Ok(())
}

fn cmd_docs(output: Option<PathBuf>, stdout: bool) -> Result<(), MetaError> {
    let html = docs::render(env!("CARGO_PKG_VERSION"));
    if stdout {
        println!("{html}");
        return Ok(());
    }
    let out = output.unwrap_or_else(|| PathBuf::from("metaedit-docs.html"));
    std::fs::write(&out, html).map_err(|e| MetaError::io(e, &out))?;
    println!("wrote {}", out.display());
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;

    let result: Result<i32, MetaError> = match cli.cmd {
        Cmd::Inspect { file, filter } => cmd_inspect(file, filter, json).map(|_| 0),
        Cmd::Get { file, key } => cmd_get(file, key, json).map(|_| 0),
        Cmd::Schema { kind, writable } => cmd_schema(kind, writable, json).map(|_| 0),
        Cmd::Set {
            file,
            sets,
            removes,
            output,
            no_copy,
            dry_run,
            no_history,
            mode,
        } => run_set(SetArgs {
            file,
            sets,
            removes,
            output,
            no_copy,
            dry_run,
            no_history,
            mode,
        })
        .map(|(report, code)| {
            print_report(&report, json);
            code
        }),
        Cmd::History { file, dir } => cmd_history(file, dir, json).map(|_| 0),
        Cmd::Docs { output, stdout } => cmd_docs(output, stdout).map(|_| 0),
        Cmd::Structure { file } => cmd_structure(file, json).map(|_| 0),
        Cmd::Undo { file } => undo(&file).map(|e| {
            if json {
                println!("{}", serde_json::to_string_pretty(&e).unwrap());
            } else {
                println!("undid entry #{} — {}", e.restored_from.unwrap_or(0), e.note);
            }
            0
        }),
        Cmd::Restore { file, id } => restore_to(&file, id).map(|e| {
            if json {
                println!("{}", serde_json::to_string_pretty(&e).unwrap());
            } else {
                println!("restored snapshot of entry #{id} (entry #{} recorded)", e.id);
            }
            0
        }),
    };

    match result {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            report_error(&e, json);
            ExitCode::from(1)
        }
    }
}
