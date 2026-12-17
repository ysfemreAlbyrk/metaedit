//! Application state — tabs, background jobs, dialogs, persistence.

use std::path::PathBuf;
use std::time::{Duration, Instant};
use std::sync::Arc;

use eframe::egui;
use metaedit_core::{
    apply_edits, inspect, restore_to, undo, EditOptions, EditReport, Inspection, MetaError,
};
use poll_promise::Promise;

use crate::document::{CompareSide, Document};
use crate::theme;

#[derive(PartialEq, Eq, Clone, Copy)]
pub(crate) enum Mode {
    Edit,
    Compare,
    Structure,
}

/// all run off the UI thread via `poll_promise` so the interface never
/// stalls. Polled once per frame in `App::poll_jobs`.
pub(crate) enum Job {
    /// inspect + structure + history for a new tab — `slot` replaces a
    /// blank tab instead of appending when set
    OpenDoc {
        path: PathBuf,
        slot: Option<usize>,
        promise: Promise<Result<Document, MetaError>>,
    },
    /// replace an existing doc in place (undo/restore follow-ups)
    Reload {
        path: PathBuf,
        note: String,
        promise: Promise<Result<Document, MetaError>>,
    },
    /// apply_edits then reopen the (possibly renamed) file
    Save {
        orig_path: PathBuf,
        promise: Promise<Result<SaveOutcome, MetaError>>,
    },
    CmpLoad {
        left: bool,
        promise: Promise<Result<CompareSide, String>>,
    },
    CmpSave {
        left: bool,
        promise: Promise<Result<(EditReport, Inspection), MetaError>>,
    },
    /// native file dialog — blocks its own thread, not the UI
    Pick {
        purpose: PickPurpose,
        promise: Promise<Option<PathBuf>>,
    },
    /// pick a destination and write JSON inside the worker thread
    Export {
        promise: Promise<Result<Option<PathBuf>, String>>,
    },
}

pub(crate) enum PickPurpose {
    OpenTab,
    CmpLeft,
    CmpRight,
}

/// `apply_edits` report plus the re-opened document (Ok even when the
/// reopen itself fails — the save already happened).
pub(crate) struct SaveOutcome {
    pub(crate) report: EditReport,
    pub(crate) doc: Result<Document, MetaError>,
}


pub(crate) struct App {
    /// open tabs — `None` is a blank (empty) tab
    pub(crate) docs: Vec<Option<Document>>,
    pub(crate) active: Option<usize>,
    /// tab index whose close button is "armed" (dirty tab needs a 2nd click)
    pub(crate) armed_close: Option<usize>,
    pub(crate) mode: Mode,
    pub(crate) cmp_left: Option<CompareSide>,
    pub(crate) cmp_right: Option<CompareSide>,
    pub(crate) filter: String,
    pub(crate) show_readonly: bool,
    pub(crate) status: Option<(String, bool, Instant)>, // (message, is_error, since)
    /// recent files, most recent first (persisted)
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) preview_open: bool,
    /// in-flight background jobs (loads, saves, dialogs)
    pub(crate) jobs: Vec<Job>,
    /// last known maximized state — a change requests a repaint to clear
    /// stale swapchain frames on borderless windows
    pub(crate) was_maximized: bool,
    /// DWM corner/shadow styling applied once after the window exists.
    pub(crate) dwm_styled: bool,
    /// content transform vs. stored-declaration patch — applies to every
    /// save (see metaedit_core::EditMode).
    pub(crate) edit_mode: metaedit_core::EditMode,
    /// compare shows only rows whose two sides differ
    pub(crate) cmp_only_diff: bool,
    /// the open tab's file was auto-loaded into compare's left side —
    /// one-time convenience, so a deliberate close doesn't reseed
    pub(crate) cmp_seeded: bool,
}

pub(crate) fn recent_store_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("metaedit")
        .join("recent.json")
}

pub(crate) fn load_recent() -> Vec<PathBuf> {
    std::fs::read_to_string(recent_store_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub(crate) fn persist_recent(recent: &[PathBuf]) {
    let p = recent_store_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string(&recent) {
        let _ = std::fs::write(&p, s);
    }
}

/// The fonts bundled with egui lack symbol glyphs (◈ ● ⚠ …), which render
/// as squares. Load a symbol-rich system font as a *fallback* — it is
/// appended last in each family, so it only fills in missing glyphs.
pub(crate) fn install_symbol_font(fonts: &mut egui::FontDefinitions) {
    let candidates: &[&str] = &[
        // Windows — Segoe UI Symbol covers geometric shapes, arrows, dingbats, math
        "C:/Windows/Fonts/seguisym.ttf",
        "C:/Windows/Fonts/segoeui.ttf",
        // macOS
        "/System/Library/Fonts/Supplemental/Symbols.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        // Linux
        "/usr/share/fonts/opentype/noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
    ];
    for path in candidates {
        let Ok(bytes) = std::fs::read(path) else { continue };
        fonts.font_data.insert(
            "symbols".into(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            fonts
                .families
                .entry(family)
                .or_default()
                .push("symbols".into());
        }
        return;
    }
}


impl App {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let mut fonts = egui::FontDefinitions::default();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        install_symbol_font(&mut fonts);
        cc.egui_ctx.set_fonts(fonts);
        let mut app = Self {
            docs: Vec::new(),
            active: None,
            armed_close: None,
            mode: Mode::Edit,
            cmp_left: None,
            cmp_right: None,
            filter: String::new(),
            show_readonly: true,
            status: None,
            recent: load_recent(),
            preview_open: false,
            jobs: Vec::new(),
            was_maximized: false,
            dwm_styled: false,
            edit_mode: metaedit_core::EditMode::Auto,
            cmp_only_diff: false,
            cmp_seeded: false,
        };
        // `metaedit-gui <file>… [--mode edit|compare|structure]` — files open
        // into tabs; in compare mode the first two positionals preload the
        // left/right panes. Also the hook for a future file-association.
        let mut mode = None;
        let mut files: Vec<PathBuf> = Vec::new();
        let mut args = std::env::args_os().skip(1);
        while let Some(a) = args.next() {
            if a == "--mode" {
                mode = args.next().map(|v| v.to_string_lossy().to_string());
            } else {
                files.push(PathBuf::from(a));
            }
        }
        match mode.as_deref() {
            Some("compare") => {
                app.mode = Mode::Compare;
                if let Some(p) = files.first() {
                    app.load_compare_side(true, p.clone());
                }
                if let Some(p) = files.get(1) {
                    app.load_compare_side(false, p.clone());
                }
            }
            _ => {
                if let Some("structure") = mode.as_deref() {
                    app.mode = Mode::Structure;
                }
                for p in files {
                    if p.is_file() {
                        app.open_doc(p);
                    }
                }
            }
        }
        app
    }

    pub(crate) fn set_status(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status = Some((msg.into(), is_err, Instant::now()));
    }

    pub(crate) fn active_doc(&self) -> Option<&Document> {
        self.active
            .and_then(|i| self.docs.get(i))
            .and_then(|d| d.as_ref())
    }

    pub(crate) fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.active
            .and_then(|i| self.docs.get_mut(i))
            .and_then(|d| d.as_mut())
    }

    /// A blank tab — "new page" that a file can be opened into later.
    pub(crate) fn new_tab(&mut self) {
        self.docs.push(None);
        self.active = Some(self.docs.len() - 1);
        self.armed_close = None;
        self.preview_open = false;
        if self.mode == Mode::Compare {
            self.mode = Mode::Edit;
        }
    }

    /// Open a file in a tab — focuses the existing tab when already open.
    /// A blank active tab is filled in place rather than pushing another tab.
    /// The load itself runs on a worker thread (`Job::OpenDoc`).
    pub(crate) fn open_doc(&mut self, path: PathBuf) {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| matches!(d, Some(d) if d.path == path))
        {
            self.focus_tab(i);
            return;
        }
        if self.jobs.iter().any(|j| matches!(j, Job::OpenDoc { path: p, .. } if *p == path)) {
            return; // already loading
        }
        let slot = self
            .active
            .filter(|&i| self.docs.get(i).is_some_and(|d| d.is_none()));
        let p2 = path.clone();
        let promise = Promise::spawn_thread("open-doc", move || Document::open(p2));
        self.jobs.push(Job::OpenDoc { path, slot, promise });
        self.set_status("Loading…", false);
    }

    pub(crate) fn focus_tab(&mut self, i: usize) {
        self.active = Some(i);
        self.armed_close = None;
        self.preview_open = false;
        // tabs are single-file contexts — focus exits Compare
        if self.mode == Mode::Compare {
            self.mode = Mode::Edit;
        }
    }

    /// Close tab i. A tab with pending edits needs a confirming second
    /// click — the first "arms" the ✕ instead of discarding silently.
    pub(crate) fn try_close_tab(&mut self, i: usize) {
        let dirty = self
            .docs
            .get(i)
            .and_then(|d| d.as_ref())
            .map(|d| !d.dirty_edits().is_empty())
            .unwrap_or(false);
        if dirty && self.armed_close != Some(i) {
            self.armed_close = Some(i);
            return;
        }
        self.docs.remove(i);
        self.armed_close = None;
        self.preview_open = false;
        self.active = match self.active {
            Some(a) if a > i => Some(a - 1),
            Some(a) if a == i => {
                if self.docs.is_empty() {
                    None
                } else {
                    Some(i.min(self.docs.len() - 1))
                }
            }
            other => other,
        };
    }

    /// Spawn the native open dialog on a worker thread — `pick_file`
    /// blocks, and blocking the UI thread freezes the whole window.
    pub(crate) fn open_dialog(&mut self) {
        let promise = Promise::spawn_thread("pick-file", || {
            rfd::FileDialog::new()
                .add_filter(
                    "All supported",
                    &[
                        "jpg", "jpeg", "png", "webp", "tif", "tiff", "gif", "pdf", "mp3", "flac",
                        "ogg", "opus", "m4a", "wav", "mp4", "m4v", "mov", "mkv", "webm", "avi",
                        "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "zip", "rar", "7z",
                        "exe", "dll", "ttf", "otf", "ttc", "svg",
                    ],
                )
                .add_filter("All files", &["*"])
                .pick_file()
        });
        self.jobs.push(Job::Pick { purpose: PickPurpose::OpenTab, promise });
    }

    /// Same dialog routed to a compare side.
    pub(crate) fn pick_compare_file(&mut self, left: bool) {
        let promise = Promise::spawn_thread("pick-file-cmp", || {
            rfd::FileDialog::new()
                .add_filter("All files", &["*"])
                .pick_file()
        });
        self.jobs.push(Job::Pick {
            purpose: if left { PickPurpose::CmpLeft } else { PickPurpose::CmpRight },
            promise,
        });
    }

    pub(crate) fn load_compare_side(&mut self, left: bool, path: PathBuf) {
        let promise = Promise::spawn_thread("cmp-load", move || CompareSide::load(path));
        self.jobs.push(Job::CmpLoad { left, promise });
        self.set_status("Loading…", false);
    }

    pub(crate) fn save_compare_side(&mut self, left: bool) {
        let Some(side) = (if left { &self.cmp_left } else { &self.cmp_right }) else {
            return;
        };
        let edits = side.dirty_edits();
        if edits.is_empty() {
            self.set_status("Nothing to save", false);
            return;
        }
        let path = side.path.clone();
        let mode = self.edit_mode;
        let promise = Promise::spawn_thread("cmp-save", move || {
            let report = apply_edits(
                &path,
                &edits,
                &EditOptions { mode, ..EditOptions::default() },
            )?;
            // `file.name`/`file.directory` edits move the file — reopen
            // wherever it ended up.
            let insp = inspect(&report.output_path)?;
            Ok((report, insp))
        });
        self.jobs.push(Job::CmpSave { left, promise });
        self.set_status("Saving…", false);
    }

    pub(crate) fn save(&mut self) {
        let Some(doc) = self.active_doc() else { return };
        let edits = doc.dirty_edits();
        if edits.is_empty() {
            self.set_status("Nothing to save", false);
            return;
        }
        let path = doc.path.clone();
        let orig = path.clone();
        let mode = self.edit_mode;
        let promise = Promise::spawn_thread("save", move || {
            let report = apply_edits(
                &path,
                &edits,
                &EditOptions { mode, ..EditOptions::default() },
            )?;
            // `file.name`/`file.directory` edits move the file — reopen
            // wherever it ended up so the tab keeps tracking it.
            let reopen = if path.exists() { path.clone() } else { report.output_path.clone() };
            Ok(SaveOutcome { report, doc: Document::open(reopen) })
        });
        self.jobs.push(Job::Save { orig_path: orig, promise });
        self.set_status("Saving…", false);
    }

    pub(crate) fn copy_json(&mut self, ctx: &egui::Context) {
        let Some(insp) = self.active_doc().map(|d| &d.insp) else { return };
        match serde_json::to_string_pretty(insp) {
            Ok(s) => {
                ctx.copy_text(s);
                self.set_status("Inspection JSON copied to clipboard", false);
            }
            Err(e) => self.set_status(format!("serialize failed: {e}"), true),
        }
    }

    pub(crate) fn export_json(&mut self) {
        let Some(insp) = self.active_doc().map(|d| &d.insp) else { return };
        let default = format!(
            "{}.metadata.json",
            insp.path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into())
        );
        let json = match serde_json::to_string_pretty(insp) {
            Ok(s) => s,
            Err(e) => {
                self.set_status(format!("serialize failed: {e}"), true);
                return;
            }
        };
        let promise = Promise::spawn_thread("export-json", move || {
            let Some(out) = rfd::FileDialog::new()
                .add_filter("JSON", &["json"])
                .set_file_name(&default)
                .save_file()
            else {
                return Ok(None);
            };
            std::fs::write(&out, json).map_err(|e| e.to_string())?;
            Ok(Some(out))
        });
        self.jobs.push(Job::Export { promise });
    }

    pub(crate) fn reveal_in_folder(&self) {
        let Some(path) = self.active_doc().map(|d| &d.path) else { return };
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .spawn();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if let Some(parent) = path.parent() {
                let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
            }
        }
    }

    pub(crate) fn do_undo(&mut self) {
        let Some(path) = self.active_doc().map(|d| d.path.clone()) else { return };
        let p2 = path.clone();
        let promise = Promise::spawn_thread("undo", move || {
            undo(&p2)?;
            Document::open(p2)
        });
        self.jobs.push(Job::Reload {
            path,
            note: "Undid last change".into(),
            promise,
        });
    }

    pub(crate) fn do_restore(&mut self, id: u64) {
        let Some(path) = self.active_doc().map(|d| d.path.clone()) else { return };
        let p2 = path.clone();
        let promise = Promise::spawn_thread("restore", move || {
            restore_to(&p2, id)?;
            Document::open(p2)
        });
        self.jobs.push(Job::Reload {
            path,
            note: format!("Restored snapshot of entry #{id}"),
            promise,
        });
    }

    /// Drain finished background jobs — called once per frame. Ready
    /// promises are consumed and their results applied to app state.
    pub(crate) fn poll_jobs(&mut self, ctx: &egui::Context) {
        if self.jobs.is_empty() {
            return;
        }
        // keep repainting while work is in flight so results land promptly
        ctx.request_repaint_after(Duration::from_millis(50));
        let mut i = 0;
        while i < self.jobs.len() {
            let ready = match &self.jobs[i] {
                Job::OpenDoc { promise, .. } => promise.ready().is_some(),
                Job::Reload { promise, .. } => promise.ready().is_some(),
                Job::Save { promise, .. } => promise.ready().is_some(),
                Job::CmpLoad { promise, .. } => promise.ready().is_some(),
                Job::CmpSave { promise, .. } => promise.ready().is_some(),
                Job::Pick { promise, .. } => promise.ready().is_some(),
                Job::Export { promise } => promise.ready().is_some(),
            };
            if !ready {
                i += 1;
                continue;
            }
            match self.jobs.swap_remove(i) {
                Job::OpenDoc { path, slot, promise } => {
                    match promise.block_and_take() {
                        Ok(doc) => {
                            // fill the blank tab in place when one was open
                            if let Some(s) =
                                slot.filter(|&s| self.docs.get(s).is_some_and(|d| d.is_none()))
                            {
                                self.docs[s] = Some(doc);
                                self.active = Some(s);
                            } else {
                                self.docs.push(Some(doc));
                                self.active = Some(self.docs.len() - 1);
                            }
                            self.armed_close = None;
                            self.preview_open = false;
                            self.recent.retain(|p| *p != path);
                            self.recent.insert(0, path);
                            self.recent.truncate(8);
                            persist_recent(&self.recent);
                            self.set_status("File loaded", false);
                        }
                        Err(e) => self
                            .set_status(format!("[{}] {}", e.code.as_str(), e.message), true),
                    }
                }
                Job::Reload { path, note, promise } => {
                    match promise.block_and_take() {
                        Ok(doc) => {
                            if let Some(pos) = self
                                .docs
                                .iter()
                                .position(|d| matches!(d, Some(d) if d.path == path))
                            {
                                self.docs[pos] = Some(doc);
                            }
                            self.set_status(note, false);
                        }
                        Err(e) => self
                            .set_status(format!("[{}] {}", e.code.as_str(), e.message), true),
                    }
                }
                Job::Save { orig_path, promise } => {
                    match promise.block_and_take() {
                        Ok(out) => {
                            let failed: Vec<String> = out
                                .report
                                .outcomes
                                .iter()
                                .filter(|o| o.status == metaedit_core::FieldStatus::Failed)
                                .map(|o| {
                                    format!(
                                        "{} ({})",
                                        o.key,
                                        o.message.clone().unwrap_or_default()
                                    )
                                })
                                .collect();
                            let msg = if failed.is_empty() {
                                match out.report.strategy {
                                    metaedit_core::Strategy::InPlace => {
                                        "Saved in place".to_string()
                                    }
                                    metaedit_core::Strategy::Copy => format!(
                                        "In-place failed — wrote copy: {}",
                                        out.report.output_path.display()
                                    ),
                                }
                            } else {
                                format!(
                                    "Saved, but {} field(s) failed: {}",
                                    failed.len(),
                                    failed.join(", ")
                                )
                            };
                            if let Ok(doc) = out.doc {
                                if let Some(pos) = self
                                    .docs
                                    .iter()
                                    .position(|d| matches!(d, Some(d) if d.path == orig_path))
                                {
                                    self.docs[pos] = Some(doc);
                                }
                            }
                            self.set_status(msg, !failed.is_empty());
                        }
                        Err(e) => self
                            .set_status(format!("[{}] {}", e.code.as_str(), e.message), true),
                    }
                }
                Job::CmpLoad { left, promise } => {
                    match promise.block_and_take() {
                        Ok(side) => {
                            if left {
                                self.cmp_left = Some(side);
                            } else {
                                self.cmp_right = Some(side);
                            }
                            self.set_status("File loaded", false);
                        }
                        Err(m) => self.set_status(m, true),
                    }
                }
                Job::CmpSave { left, promise } => {
                    match promise.block_and_take() {
                        Ok((report, insp)) => {
                            let side =
                                if left { &mut self.cmp_left } else { &mut self.cmp_right };
                            if let Some(s) = side {
                                s.insp = insp;
                                s.path = report.output_path.clone();
                                s.edits.clear();
                            }
                            let failed: Vec<String> = report
                                .outcomes
                                .iter()
                                .filter(|o| o.status == metaedit_core::FieldStatus::Failed)
                                .map(|o| o.key.clone())
                                .collect();
                            let (msg, err) = if failed.is_empty() {
                                ("Saved".to_string(), false)
                            } else {
                                (
                                    format!(
                                        "Saved, {} field(s) failed: {}",
                                        failed.len(),
                                        failed.join(", ")
                                    ),
                                    true,
                                )
                            };
                            self.set_status(msg, err);
                        }
                        Err(e) => self
                            .set_status(format!("[{}] {}", e.code.as_str(), e.message), true),
                    }
                }
                Job::Pick { purpose, promise } => {
                    if let Some(path) = promise.block_and_take() {
                        match purpose {
                            PickPurpose::OpenTab => self.open_doc(path),
                            PickPurpose::CmpLeft => self.load_compare_side(true, path),
                            PickPurpose::CmpRight => self.load_compare_side(false, path),
                        }
                    }
                }
                Job::Export { promise } => match promise.block_and_take() {
                    Ok(Some(out)) => {
                        self.set_status(format!("Exported {}", out.display()), false)
                    }
                    Ok(None) => {}
                    Err(e) => self.set_status(format!("export failed: {e}"), true),
                },
            }
        }
    }
}
