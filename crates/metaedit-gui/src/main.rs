//! metaedit-gui — a clean desktop app for reading and editing file metadata.

// Release builds are pure-GUI: no console window. Debug builds keep the
// console so eprintln!/log output stays visible.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use poll_promise::Promise;
use egui::{
    pos2, vec2, Align, Align2, Area, Color32, CornerRadius, CursorIcon, Frame, Layout,
    PointerButton, Pos2, Rect, ResizeDirection, RichText, Sense, Shape, Stroke, Vec2,
    ViewportCommand,
};
use egui_phosphor::regular as ic;
use metaedit_core::{
    apply_edits, history_entries, inspect, restore_to, undo, EditOptions, EditReport, FieldEdit,
    HistoryEntry, Inspection, MetaError, MetaField,
};

/// An edit buffer and an original value differ — treating "" and None as
/// equal, since both mean "no value". (Without this, rendering an empty
/// field inserts "" into the edit map and it immediately looks modified.)
fn differs(edit: &str, orig: Option<&str>) -> bool {
    edit != orig.unwrap_or("")
}

// ---------------------------------------------------------------------------
// theme
// ---------------------------------------------------------------------------

mod theme {
    use super::*;

    pub const BG_DEEP: Color32 = Color32::from_rgb(11, 14, 20);
    pub const BG_PANEL: Color32 = Color32::from_rgb(16, 21, 30);
    pub const BG_RAISED: Color32 = Color32::from_rgb(22, 28, 40);
    pub const BG_HOVER: Color32 = Color32::from_rgb(30, 38, 54);
    pub const EDGE: Color32 = Color32::from_rgb(38, 47, 64);
    pub const TEXT: Color32 = Color32::from_rgb(223, 230, 239);
    pub const TEXT_DIM: Color32 = Color32::from_rgb(126, 140, 158);
    pub const ACCENT: Color32 = Color32::from_rgb(63, 213, 186); // teal
    pub const ACCENT_WARM: Color32 = Color32::from_rgb(238, 179, 99); // amber
    pub const DANGER: Color32 = Color32::from_rgb(240, 102, 112);
    pub const OK: Color32 = Color32::from_rgb(120, 210, 130);
    pub const VIOLET: Color32 = Color32::from_rgb(169, 148, 230);

    pub fn ns_color(ns: &str) -> Color32 {
        match ns {
            "exif" => ACCENT,
            "pdf" => ACCENT_WARM,
            "png" => VIOLET,
            "xmp" => Color32::from_rgb(240, 160, 190),
            "image" => Color32::from_rgb(240, 160, 190),
            "file" => Color32::from_rgb(150, 175, 140),
            "audio" => Color32::from_rgb(120, 200, 245),
            "video" => Color32::from_rgb(235, 130, 160),
            "office" => Color32::from_rgb(120, 160, 235),
            "epub" => Color32::from_rgb(200, 160, 110),
            "svg" => Color32::from_rgb(180, 210, 120),
            "archive" => Color32::from_rgb(210, 170, 80),
            "pe" => Color32::from_rgb(160, 160, 175),
            "font" => Color32::from_rgb(150, 190, 200),
            "fs" => Color32::from_rgb(140, 170, 210),
            _ => TEXT_DIM,
        }
    }

    pub fn apply(ctx: &egui::Context) {
        let mut v = egui::Visuals::dark();
        v.panel_fill = BG_DEEP;
        v.window_fill = BG_PANEL;
        v.extreme_bg_color = BG_DEEP;
        v.faint_bg_color = BG_RAISED;
        v.widgets.noninteractive.bg_fill = BG_PANEL;
        v.widgets.noninteractive.weak_bg_fill = BG_PANEL;
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.inactive.bg_fill = BG_RAISED;
        v.widgets.inactive.weak_bg_fill = BG_RAISED;
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.hovered.bg_fill = BG_HOVER;
        v.widgets.hovered.weak_bg_fill = BG_HOVER;
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.active.bg_fill = BG_HOVER;
        v.widgets.active.weak_bg_fill = BG_HOVER;
        v.widgets.active.fg_stroke = Stroke::new(1.0, ACCENT);
        v.widgets.open.bg_fill = BG_HOVER;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.25);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.window_stroke = Stroke::new(1.0, EDGE);
        v.window_shadow = egui::epaint::Shadow::NONE;
        v.popup_shadow = egui::epaint::Shadow::NONE;
        ctx.set_visuals(v);

        ctx.style_mut(|s| {
            s.spacing.item_spacing = Vec2::new(10.0, 8.0);
            s.spacing.button_padding = Vec2::new(14.0, 7.0);
            s.spacing.scroll = egui::style::ScrollStyle::thin();
            s.visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);
            s.visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
            s.visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
            s.visuals.widgets.active.corner_radius = CornerRadius::same(6);
            s.visuals.widgets.open.corner_radius = CornerRadius::same(6);
        });
    }
}

// ---------------------------------------------------------------------------
// app state
// ---------------------------------------------------------------------------

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    Edit,
    Compare,
    Structure,
}

/// One half of the compare view — its own file, inspection and pending edits.
struct CompareSide {
    path: PathBuf,
    insp: Inspection,
    edits: HashMap<String, String>,
}

impl CompareSide {
    fn load(path: PathBuf) -> Result<Self, String> {
        let insp = inspect(&path).map_err(|e| format!("[{}] {}", e.code.as_str(), e.message))?;
        Ok(Self { path, insp, edits: HashMap::new() })
    }

    fn dirty_edits(&self) -> Vec<FieldEdit> {
        self.edits
            .iter()
            .filter(|(k, v)| {
                let orig = self
                    .insp
                    .fields
                    .iter()
                    .find(|f| f.key == **k)
                    .and_then(|f| f.value.as_deref());
                differs(v, orig)
            })
            .map(|(k, v)| FieldEdit { key: k.clone(), value: Some(v.clone()) })
            .collect()
    }
}

/// Background work — file IO, metadata parsing, writes and native dialogs
/// all run off the UI thread via `poll_promise` so the interface never
/// stalls. Polled once per frame in `App::poll_jobs`.
enum Job {
    /// inspect + structure + history for a new tab
    OpenDoc {
        path: PathBuf,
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

enum PickPurpose {
    OpenTab,
    CmpLeft,
    CmpRight,
}

/// `apply_edits` report plus the re-opened document (Ok even when the
/// reopen itself fails — the save already happened).
struct SaveOutcome {
    report: EditReport,
    doc: Result<Document, MetaError>,
}

/// One open file — everything a tab owns: inspection, pending edits,
/// history, thumbnail and the structure report.
struct Document {
    path: PathBuf,
    insp: Inspection,
    /// pending edits: key -> text shown in the field editor
    edits: HashMap<String, String>,
    /// keys the user marked for removal
    removed: HashSet<String>,
    /// original values for dirty diff
    original: HashMap<String, Option<String>>,
    history: Vec<HistoryEntry>,
    /// (bytes://uri, bytes) for the image preview when the kind is an image
    thumb: Option<(String, egui::load::Bytes)>,
    /// raw container structure (Structure mode)
    structure: Option<metaedit_core::StructureReport>,
}

impl Document {
    fn open(path: PathBuf) -> Result<Self, MetaError> {
        let insp = inspect(&path)?;
        Ok(Self {
            original: insp
                .fields
                .iter()
                .map(|f| (f.key.clone(), f.value.clone()))
                .collect(),
            thumb: load_thumb(&path, &insp),
            structure: metaedit_core::analyze_structure(&path).ok(),
            history: history_entries(&path).unwrap_or_default(),
            insp,
            path,
            edits: HashMap::new(),
            removed: HashSet::new(),
        })
    }

    fn dirty_edits(&self) -> Vec<FieldEdit> {
        let mut out: Vec<FieldEdit> = self
            .removed
            .iter()
            .map(|k| FieldEdit { key: k.clone(), value: None })
            .collect();
        for (k, v) in &self.edits {
            let orig = self.original.get(k).cloned().unwrap_or(None);
            if differs(v, orig.as_deref()) {
                out.push(FieldEdit { key: k.clone(), value: Some(v.clone()) });
            }
        }
        out
    }

    fn field_val(&self, key: &str) -> Option<&str> {
        self.insp
            .fields
            .iter()
            .find(|f| f.key == key)
            .and_then(|f| f.value.as_deref())
    }

    fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

struct App {
    /// open documents — each is a tab
    docs: Vec<Document>,
    active: Option<usize>,
    /// tab index whose close button is "armed" (dirty tab needs a 2nd click)
    armed_close: Option<usize>,
    mode: Mode,
    cmp_left: Option<CompareSide>,
    cmp_right: Option<CompareSide>,
    filter: String,
    show_readonly: bool,
    status: Option<(String, bool, Instant)>, // (message, is_error, since)
    /// recent files, most recent first (persisted)
    recent: Vec<PathBuf>,
    preview_open: bool,
    /// in-flight background jobs (loads, saves, dialogs)
    jobs: Vec<Job>,
    /// last known maximized state — a change requests a repaint to clear
    /// stale swapchain frames on borderless windows
    was_maximized: bool,
    /// DWM corner/shadow styling applied once after the window exists.
    dwm_styled: bool,
    /// content transform vs. stored-declaration patch — applies to every
    /// save (see metaedit_core::EditMode).
    edit_mode: metaedit_core::EditMode,
}

fn recent_store_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("metaedit")
        .join("recent.json")
}

fn load_recent() -> Vec<PathBuf> {
    std::fs::read_to_string(recent_store_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn persist_recent(recent: &[PathBuf]) {
    let p = recent_store_path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string(&recent) {
        let _ = std::fs::write(&p, s);
    }
}

/// File bytes for the egui image loader; None for non-image kinds or
/// files too large to be worth decoding.
fn load_thumb(path: &PathBuf, insp: &Inspection) -> Option<(String, egui::load::Bytes)> {
    let is_image = matches!(
        insp.kind,
        metaedit_core::FileKind::Jpeg
            | metaedit_core::FileKind::Png
            | metaedit_core::FileKind::WebP
            | metaedit_core::FileKind::Gif
            | metaedit_core::FileKind::Tiff
    );
    if !is_image || insp.size_bytes > 64 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let uri = format!("bytes://{}", path.display());
    Some((uri, egui::load::Bytes::Shared(Arc::from(bytes.as_slice()))))
}

/// The fonts bundled with egui lack symbol glyphs (◈ ● ⚠ …), which render
/// as squares. Load a symbol-rich system font as a *fallback* — it is
/// appended last in each family, so it only fills in missing glyphs.
fn install_symbol_font(fonts: &mut egui::FontDefinitions) {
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
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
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
        };
        // `metaedit-gui <file>` opens the file straight into a tab — also the
        // hook for a future file-association.
        if let Some(p) = std::env::args_os().nth(1) {
            let p = PathBuf::from(p);
            if p.is_file() {
                app.open_doc(p);
            }
        }
        app
    }

    fn set_status(&mut self, msg: impl Into<String>, is_err: bool) {
        self.status = Some((msg.into(), is_err, Instant::now()));
    }

    fn active_doc(&self) -> Option<&Document> {
        self.active.and_then(|i| self.docs.get(i))
    }

    fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.active.and_then(|i| self.docs.get_mut(i))
    }

    /// Open a file in a tab — focuses the existing tab when already open.
    /// The load itself runs on a worker thread (`Job::OpenDoc`).
    fn open_doc(&mut self, path: PathBuf) {
        if let Some(i) = self.docs.iter().position(|d| d.path == path) {
            self.focus_tab(i);
            return;
        }
        if self.jobs.iter().any(|j| matches!(j, Job::OpenDoc { path: p, .. } if *p == path)) {
            return; // already loading
        }
        let p2 = path.clone();
        let promise = Promise::spawn_thread("open-doc", move || Document::open(p2));
        self.jobs.push(Job::OpenDoc { path, promise });
        self.set_status("Loading…", false);
    }

    fn focus_tab(&mut self, i: usize) {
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
    fn try_close_tab(&mut self, i: usize) {
        let dirty = self
            .docs
            .get(i)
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
    fn open_dialog(&mut self) {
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
    fn pick_compare_file(&mut self, left: bool) {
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

    fn load_compare_side(&mut self, left: bool, path: PathBuf) {
        let promise = Promise::spawn_thread("cmp-load", move || CompareSide::load(path));
        self.jobs.push(Job::CmpLoad { left, promise });
        self.set_status("Loading…", false);
    }

    fn save_compare_side(&mut self, left: bool) {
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

    fn save(&mut self) {
        let Some(i) = self.active else { return };
        let edits = self.docs[i].dirty_edits();
        if edits.is_empty() {
            self.set_status("Nothing to save", false);
            return;
        }
        let path = self.docs[i].path.clone();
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

    fn copy_json(&mut self, ctx: &egui::Context) {
        let Some(insp) = self.active_doc().map(|d| &d.insp) else { return };
        match serde_json::to_string_pretty(insp) {
            Ok(s) => {
                ctx.copy_text(s);
                self.set_status("Inspection JSON copied to clipboard", false);
            }
            Err(e) => self.set_status(format!("serialize failed: {e}"), true),
        }
    }

    fn export_json(&mut self) {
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

    fn reveal_in_folder(&self) {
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

    fn do_undo(&mut self) {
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

    fn do_restore(&mut self, id: u64) {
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
    fn poll_jobs(&mut self, ctx: &egui::Context) {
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
                Job::OpenDoc { path, promise } => {
                    match promise.block_and_take() {
                        Ok(doc) => {
                            self.docs.push(doc);
                            self.active = Some(self.docs.len() - 1);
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
                            if let Some(pos) = self.docs.iter().position(|d| d.path == path) {
                                self.docs[pos] = doc;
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
                                if let Some(pos) =
                                    self.docs.iter().position(|d| d.path == orig_path)
                                {
                                    self.docs[pos] = doc;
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

// ---------------------------------------------------------------------------
// UI
// ---------------------------------------------------------------------------

/// The accent-diamond mark — drawn, not a glyph.
fn paint_mark(painter: &egui::Painter, c: egui::Pos2, r: f32, core_r: f32, core_col: Color32) {
    let diamond = |rr: f32, col: Color32| {
        Shape::convex_polygon(
            vec![
                c + vec2(0.0, -rr),
                c + vec2(rr, 0.0),
                c + vec2(0.0, rr),
                c + vec2(-rr, 0.0),
            ],
            col,
            Stroke::NONE,
        )
    };
    painter.add(diamond(r, theme::ACCENT));
    painter.add(diamond(core_r, core_col));
}

// ---------------------------------------------------------------------------
// custom title bar (decorations=false)
// ---------------------------------------------------------------------------

/// Custom-drawn window title bar: mark + wordmark, a drag zone, and
/// minimize/maximize/close buttons — the window chrome is ours.
fn title_bar(app: &App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("titlebar")
        .exact_height(34.0)
        .frame(
            Frame::new()
                .fill(theme::BG_DEEP)
                .inner_margin(egui::Margin::symmetric(10, 0)),
        )
        .show(ctx, |ui| {
            // Canonical pattern (egui custom_window_frame example): register
            // the drag interact on the WHOLE bar rect first; the window
            // buttons are allocated afterwards so they win clicks at their
            // spots, while every other pixel (labels, logo, gaps) drags.
            let bar_rect = ui.max_rect().expand2(vec2(10.0, 0.0));
            let bar_resp =
                ui.interact(bar_rect, egui::Id::new("titlebar_drag"), Sense::click_and_drag());
            if bar_resp.drag_started_by(PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if bar_resp.double_clicked() {
                let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
            }

            // hairline separator under the bar
            let sep = ui.max_rect();
            ui.painter().hline(
                sep.x_range(),
                sep.max.y - 0.5,
                Stroke::new(1.0, theme::EDGE),
            );
            ui.horizontal(|ui| {
                // Tight wordmark: mark + "meta" + accent "edit", baseline-aligned.
                ui.spacing_mut().item_spacing.x = 3.0;
                let (mrect, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                paint_mark(ui.painter(), mrect.center(), 7.5, 3.2, theme::BG_DEEP);
                ui.add_space(1.0);
                ui.label(
                    RichText::new("meta").size(14.0).color(theme::TEXT).strong(),
                );
                ui.label(
                    RichText::new("edit").size(14.0).color(theme::ACCENT).strong(),
                );

                // right-aligned window controls
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if win_btn(ui, ic::X, true, "Close") {
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    let max_icon = if maximized { ic::COPY } else { ic::SQUARE };
                    let max_tip = if maximized { "Restore" } else { "Maximize" };
                    if win_btn(ui, max_icon, false, max_tip) {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                    }
                    if win_btn(ui, ic::MINUS, false, "Minimize") {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                });
            });
        });
    let _ = app;
}

/// One title-bar window button — custom hover (close turns danger-red).
fn win_btn(ui: &mut egui::Ui, icon: &str, danger: bool, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 34.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            CornerRadius::ZERO,
            if danger { theme::DANGER } else { theme::BG_HOVER },
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(12.0),
        if resp.hovered() && danger {
            Color32::WHITE
        } else {
            theme::TEXT_DIM
        },
    );
    resp.on_hover_text(tip).clicked()
}

/// Invisible resize strips around the window edges — borderless windows
/// need these since the OS no longer provides frame resizing. Pattern from
/// egui_desktop::render_resize_handles: an Area pinned at the edge with
/// `set_min_size` + `allocate_space`, then `ui.interact` on the allocated
/// (relative) rect — NOT `allocate_rect` with absolute coords, which the
/// Area's clipping rect can swallow.
fn resize_zones(ctx: &egui::Context) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let s = ctx.content_rect();
    if s.width() < 100.0 || s.height() < 100.0 {
        return;
    }
    let t = 8.0; // edge thickness
    let c = t * 1.5; // corner size
    use ResizeDirection as D;
    let zones = [
        // (pos, size, cursor, direction)
        (s.min, vec2(s.width(), t), CursorIcon::ResizeVertical, D::North),
        (pos2(s.min.x, s.max.y - t), vec2(s.width(), t), CursorIcon::ResizeVertical, D::South),
        (s.min, vec2(t, s.height()), CursorIcon::ResizeHorizontal, D::West),
        (pos2(s.max.x - t, s.min.y), vec2(t, s.height()), CursorIcon::ResizeHorizontal, D::East),
        (s.min, vec2(c, c), CursorIcon::ResizeNwSe, D::NorthWest),
        (pos2(s.max.x - c, s.min.y), vec2(c, c), CursorIcon::ResizeNeSw, D::NorthEast),
        (pos2(s.min.x, s.max.y - c), vec2(c, c), CursorIcon::ResizeNeSw, D::SouthWest),
        (s.max - vec2(c, c), vec2(c, c), CursorIcon::ResizeNwSe, D::SouthEast),
    ];
    for (i, (pos, size, cursor, dir)) in zones.into_iter().enumerate() {
        // Default Order — above panels, below Foreground popups/menus.
        Area::new(egui::Id::new(("winresize", i)))
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_min_size(size);
                let (_id, allocated) = ui.allocate_space(size);
                let resp =
                    ui.interact(allocated, egui::Id::new(("winresize_h", i)), Sense::click_and_drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(cursor);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                }
            });
    }
}

fn top_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("topbar")
        .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(18, 10)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                for (label, m, tip) in [
                    ("Edit", Mode::Edit, "Inspect and edit one file"),
                    ("Compare", Mode::Compare, "Two files side by side — push values either way"),
                    ("Structure", Mode::Structure, "Raw container layout: chunks, markers, hidden data"),
                ] {
                    let active = app.mode == m;
                    let btn = egui::Button::new(
                        RichText::new(label)
                            .size(12.0)
                            .color(if active { theme::BG_DEEP } else { theme::TEXT_DIM })
                            .strong(),
                    )
                    .fill(if active { theme::ACCENT } else { theme::BG_RAISED });
                    if ui.add(btn).on_hover_text(tip).clicked() {
                        app.mode = m;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if app.mode != Mode::Compare
                        && ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Open file…").color(theme::BG_DEEP).strong(),
                                )
                                .fill(theme::ACCENT),
                            )
                            .on_hover_text("Pick a file (JPEG, PNG, WebP, TIFF, PDF)")
                            .clicked()
                    {
                        app.open_dialog();
                    }
                });
            });

            // tab strip — one chip per open document
            if !app.docs.is_empty() {
                ui.add_space(6.0);
                let mut focus: Option<usize> = None;
                let mut close: Option<usize> = None;
                let mut plus = false;
                ui.horizontal(|ui| {
                    for (i, d) in app.docs.iter().enumerate() {
                        let is_active = app.active == Some(i);
                        let armed = app.armed_close == Some(i);
                        let dirty = !d.dirty_edits().is_empty();
                        let name: String = {
                            let n = d.file_name();
                            if n.chars().count() > 24 {
                                format!("{}…", n.chars().take(23).collect::<String>())
                            } else {
                                n
                            }
                        };
                        Frame::new()
                            .fill(if is_active { theme::BG_HOVER } else { theme::BG_RAISED })
                            .stroke(Stroke::new(
                                1.0,
                                if is_active {
                                    theme::ACCENT.gamma_multiply(0.55)
                                } else {
                                    theme::EDGE
                                },
                            ))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let resp = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(&name)
                                                .size(12.0)
                                                .color(if is_active {
                                                    theme::TEXT
                                                } else {
                                                    theme::TEXT_DIM
                                                })
                                                .strong(),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(d.path.display().to_string());
                                if resp.clicked() {
                                    focus = Some(i);
                                }
                                if resp.middle_clicked() {
                                    close = Some(i);
                                }
                                if dirty {
                                    ui.label(
                                        RichText::new("●").size(8.0).color(theme::ACCENT_WARM),
                                    )
                                    .on_hover_text("unsaved changes");
                                }
                                let xcol = if armed { theme::DANGER } else { theme::TEXT_DIM };
                                let x = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(ic::X).size(9.5).color(xcol),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(if armed {
                                        "pending edits — click again to discard"
                                    } else {
                                        "close tab (Ctrl+W / middle click)"
                                    });
                                if x.clicked() {
                                    close = Some(i);
                                }
                            });
                        ui.add_space(4.0);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(ic::PLUS).size(12.0).color(theme::TEXT_DIM),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Open another file")
                        .clicked()
                    {
                        plus = true;
                    }
                });
                if let Some(i) = focus {
                    app.focus_tab(i);
                }
                if let Some(i) = close {
                    app.try_close_tab(i);
                }
                if plus {
                    app.open_dialog();
                }
            }
        });
}

fn kind_badge(ui: &mut egui::Ui, kind: metaedit_core::FileKind) {
    let (txt, color) = match kind.as_str() {
        "jpeg" => ("JPEG", theme::ACCENT),
        "png" => ("PNG", theme::VIOLET),
        "webp" => ("WEBP", theme::ACCENT),
        "tiff" => ("TIFF", theme::ACCENT),
        "gif" => ("GIF", theme::VIOLET),
        "pdf" => ("PDF", theme::ACCENT_WARM),
        other => (other, theme::TEXT_DIM),
    };
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(txt.to_uppercase()).size(11.0).color(color).strong());
        });
}

fn left_panel(app: &mut App, ctx: &egui::Context) {
    egui::SidePanel::left("left")
        .default_width(300.0)
        .resizable(true)
        .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::same(16)))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("left-panel")
                .auto_shrink([false; 2])
                .show(ui, |ui| {
            ui.label(RichText::new("FILE").size(11.0).color(theme::TEXT_DIM).strong());
            ui.add_space(4.0);
            if let Some(doc) = app.active_doc() {
                let name = doc.file_name();
                let kind = doc.insp.kind;
                let size_bytes = doc.insp.size_bytes;
                let path_disp = doc.path.display().to_string();
                let mime = doc
                    .field_val("file.mime_type")
                    .unwrap_or("-")
                    .to_string();
                let size = doc
                    .field_val("file.size")
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("{size_bytes} bytes"));
                let dims = match (doc.field_val("image.width"), doc.field_val("image.height")) {
                    (Some(w), Some(h)) => Some(format!("{w} × {h}px")),
                    _ => None,
                };
                let facts: Vec<String> = [
                    dims,
                    doc.field_val("image.color_type").map(|s| s.to_string()),
                    doc.field_val("image.compression").map(|s| s.to_string()),
                    doc.field_val("pdf.page_count").map(|p| format!("{p} pages")),
                ]
                .into_iter()
                .flatten()
                .collect();
                let thumb = doc.thumb.clone();
                let mut open_preview = false;
                let mut reveal = false;
                Frame::new()
                    .fill(theme::BG_RAISED)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(RichText::new(name).size(15.0).color(theme::TEXT).strong());
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            kind_badge(ui, kind);
                            ui.label(
                                RichText::new(format!("{mime} · {size}"))
                                    .size(11.5)
                                    .color(theme::TEXT_DIM),
                            );
                        });
                        if !facts.is_empty() {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(facts.join("  ·  "))
                                    .size(11.0)
                                    .color(theme::TEXT_DIM),
                            );
                        }
                        if let Some((uri, bytes)) = &thumb {
                            ui.add_space(6.0);
                            let img = egui::Image::from_bytes(uri.clone(), bytes.clone())
                                .max_size(Vec2::new(252.0, 150.0))
                                .sense(Sense::click());
                            let resp = ui.add(img).on_hover_text("Click to enlarge");
                            if resp.clicked() {
                                open_preview = true;
                            }
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if thumb.is_some()
                                && ui
                                    .button(
                                        RichText::new(format!("{}  Preview", ic::EYE)).size(11.5),
                                    )
                                    .clicked()
                            {
                                open_preview = true;
                            }
                            if ui
                                .button(
                                    RichText::new(format!("{}  Open folder", ic::FOLDER_OPEN))
                                        .size(11.5),
                                )
                                .on_hover_text("Reveal in the OS file manager")
                                .clicked()
                            {
                                reveal = true;
                            }
                        });
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(path_disp)
                                .size(10.5)
                                .color(theme::TEXT_DIM),
                        );
                    });
                if open_preview {
                    app.preview_open = true;
                }
                if reveal {
                    app.reveal_in_folder();
                }
            } else {
                Frame::new()
                    .fill(theme::BG_RAISED)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                RichText::new("Drop a file here\nor click “Open file…”")
                                    .size(13.0)
                                    .color(theme::TEXT_DIM),
                            );
                        });
                    });
            }

            if !app.recent.is_empty() {
                ui.add_space(14.0);
                ui.label(RichText::new("RECENT").size(11.0).color(theme::TEXT_DIM).strong());
                ui.add_space(4.0);
                let open_paths: Vec<PathBuf> =
                    app.docs.iter().map(|d| d.path.clone()).collect();
                let mut clicked: Option<PathBuf> = None;
                for p in &app.recent {
                    if open_paths.contains(p) {
                        continue;
                    }
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| p.display().to_string());
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(name).size(12.0).color(theme::TEXT),
                            )
                            .frame(false),
                        )
                        .on_hover_text(p.display().to_string())
                        .clicked()
                    {
                        clicked = Some(p.clone());
                    }
                }
                if let Some(p) = clicked {
                    app.open_doc(p);
                }
            }

            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("HISTORY").size(11.0).color(theme::TEXT_DIM).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_undo = app
                        .active_doc()
                        .map(|d| d.history.iter().rev().any(|e| e.backup.is_some()))
                        .unwrap_or(false);
                    if ui
                        .add_enabled(
                            can_undo,
                            egui::Button::new(
                                RichText::new(format!("{}  Undo", ic::ARROW_COUNTER_CLOCKWISE))
                                    .size(12.0),
                            ),
                        )
                        .clicked()
                    {
                        app.do_undo();
                    }
                });
            });
            ui.add_space(6.0);

            {
                let mut restore_id = None;
                match app.active_doc() {
                    Some(doc) if !doc.history.is_empty() => {
                        for e in doc.history.iter().rev() {
                            if let Some(id) = history_row(ui, e) {
                                restore_id = Some(id);
                            }
                        }
                    }
                    _ => {
                        ui.label(
                            RichText::new("No changes recorded yet.")
                                .size(12.0)
                                .color(theme::TEXT_DIM),
                        );
                    }
                }
                if let Some(id) = restore_id {
                    app.do_restore(id);
                }
            }
            });
        });
}

fn history_row(ui: &mut egui::Ui, e: &HistoryEntry) -> Option<u64> {
    let mut restore = None;
    Frame::new()
        .fill(theme::BG_RAISED)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (tag, color) = match e.action.as_str() {
                    "edit" => ("edit", theme::ACCENT),
                    "undo" => ("undo", theme::ACCENT_WARM),
                    "restore" => ("restore", theme::VIOLET),
                    other => (other, theme::TEXT_DIM),
                };
                ui.label(RichText::new(format!("#{id}", id = e.id)).size(12.0).color(color).strong().monospace());
                ui.label(RichText::new(tag).size(11.0).color(color));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if e.backup.is_some()
                        && ui
                            .button(
                                RichText::new(format!("{} restore", ic::CLOCK_COUNTER_CLOCKWISE))
                                    .size(11.0)
                                    .color(theme::ACCENT),
                            )
                            .on_hover_text("Restore this snapshot")
                            .clicked()
                    {
                        restore = Some(e.id);
                    }
                });
            });
            ui.label(
                RichText::new(e.timestamp.format("%Y-%m-%d %H:%M").to_string())
                    .size(10.5)
                    .color(theme::TEXT_DIM),
            );
            if !e.note.is_empty() {
                ui.label(
                    RichText::new(&e.note)
                        .size(11.0)
                        .color(theme::TEXT)
                        .monospace(),
                );
            }
        });
    ui.add_space(6.0);
    restore
}

fn field_row(ui: &mut egui::Ui, f: &MetaField, doc: &mut Document) {
    ui.horizontal(|ui| {
        // key / label column
        ui.vertical(|ui| {
            ui.set_min_width(210.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(&f.label).size(13.0).color(theme::TEXT));
                let edited = doc
                    .edits
                    .get(&f.key)
                    .map(|v| differs(v, doc.original.get(&f.key).and_then(|o| o.as_deref())))
                    .unwrap_or(false);
                if edited && !doc.removed.contains(&f.key) {
                    ui.label(
                        RichText::new("modified")
                            .size(9.5)
                            .color(theme::ACCENT_WARM)
                            .strong(),
                    );
                }
            });
            ui.label(
                RichText::new(&f.key).size(10.5).color(theme::TEXT_DIM).monospace(),
            );
        });

        ui.add_space(8.0);

        // value column
        let is_removed = doc.removed.contains(&f.key);
        if f.writable {
            let text = doc
                .edits
                .entry(f.key.clone())
                .or_insert_with(|| f.value.clone().unwrap_or_default());
            match f.value_kind {
                metaedit_core::ValueKind::Boolean => {
                    let mut v = matches!(text.trim(), "true" | "1" | "yes" | "on");
                    let resp = ui.checkbox(&mut v, "");
                    if resp.changed() {
                        *text = v.to_string();
                        doc.removed.remove(&f.key);
                    }
                    ui.label(
                        RichText::new(if v { "true" } else { "false" })
                            .size(11.5)
                            .color(theme::TEXT_DIM)
                            .monospace(),
                    );
                }
                metaedit_core::ValueKind::Raw => {
                    let resp = ui.add(
                        egui::TextEdit::multiline(text)
                            .desired_width(340.0)
                            .desired_rows(4)
                            .font(egui::TextStyle::Monospace)
                            .text_color(if is_removed { theme::TEXT_DIM } else { theme::TEXT })
                            .hint_text(f.example.clone().unwrap_or_default()),
                    );
                    if resp.changed() {
                        doc.removed.remove(&f.key);
                    }
                    if resp.hovered() && f.description.is_some() {
                        resp.on_hover_text(f.description.clone().unwrap());
                    }
                }
                _ => {
                    let resp = ui.add(
                        egui::TextEdit::singleline(text)
                            .desired_width(300.0)
                            .font(egui::TextStyle::Monospace)
                            .text_color(if is_removed { theme::TEXT_DIM } else { theme::TEXT })
                            .hint_text(f.example.clone().unwrap_or_default()),
                    );
                    if resp.changed() {
                        doc.removed.remove(&f.key);
                    }
                    if resp.hovered() && f.description.is_some() {
                        resp.on_hover_text(f.description.clone().unwrap());
                    }
                }
            }
            if f.value_kind == metaedit_core::ValueKind::DateTime
                && ui
                    .button(RichText::new(ic::CLOCK).size(12.0).color(theme::ACCENT))
                    .on_hover_text("Fill with the current local time")
                    .clicked()
            {
                doc.edits.insert(
                    f.key.clone(),
                    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                );
                doc.removed.remove(&f.key);
            }
            // remove / restore button
            if is_removed {
                if ui
                    .button(
                        RichText::new(format!("{} restore", ic::ARROW_COUNTER_CLOCKWISE))
                            .size(11.0)
                            .color(theme::ACCENT),
                    )
                    .on_hover_text("Cancel removal")
                    .clicked()
                {
                    doc.removed.remove(&f.key);
                }
            } else if ui
                .button(
                    RichText::new(format!("{} clear", ic::TRASH))
                        .size(11.0)
                        .color(theme::DANGER),
                )
                .on_hover_text("Mark field for removal")
                .clicked()
            {
                doc.removed.insert(f.key.clone());
            }
            if is_removed {
                ui.label(RichText::new("will be removed").size(11.0).color(theme::DANGER));
            }
        } else {
            ui.add(
                egui::TextEdit::singleline(&mut f.value.clone().unwrap_or_default())
                    .desired_width(300.0)
                    .font(egui::TextStyle::Monospace)
                    .text_color(theme::TEXT_DIM)
                    .interactive(false),
            );
            ui.label(RichText::new("read-only").size(10.5).color(theme::TEXT_DIM));
        }

        // copy current value to clipboard
        let copy_val = if f.writable {
            doc.edits.get(&f.key).cloned().or_else(|| f.value.clone())
        } else {
            f.value.clone()
        };
        if let Some(v) = copy_val {
            if !v.is_empty()
                && ui
                    .button(RichText::new(ic::COPY).size(12.0).color(theme::TEXT_DIM))
                    .on_hover_text("Copy value")
                    .clicked()
            {
                ui.ctx().copy_text(v);
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:?}", f.value_kind).to_lowercase())
                    .size(10.5)
                    .color(theme::TEXT_DIM),
            );
        });
    });
}

fn center_panel(app: &mut App, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(Frame::new().fill(theme::BG_DEEP).inner_margin(egui::Margin::same(18)))
        .show(ctx, |ui| match app.mode {
            Mode::Edit => edit_view(ui, app),
            Mode::Compare => compare_view(ui, app),
            Mode::Structure => structure_view(ui, app),
        });
}

/// Segmented auto/content/patch picker — one pill, three intents.
/// `auto` keeps today's behavior; `content` forces the real transform;
/// `patch` rewrites only the stored declaration.
///
/// Painted manually (alloc + painter) rather than widgets-inside-a-Frame:
/// `Frame::show` inside a `right_to_left` layout collapses to zero size.
fn mode_picker(ui: &mut egui::Ui, mode: &mut metaedit_core::EditMode) {
    use metaedit_core::EditMode;
    const SEGS: &[(EditMode, &str, &str)] = &[
        (
            EditMode::Auto,
            "auto",
            "Per-field default — transform the content where a transform exists, \
             patch stored declarations otherwise",
        ),
        (
            EditMode::Content,
            "content",
            "Make the file really become the value — resize / re-encode / transcode \
             the actual bytes",
        ),
        (
            EditMode::Patch,
            "patch only",
            "Rewrite the stored declaration and leave content untouched — the file \
             reports a value it may not physically hold (dims, durations, stats)",
        ),
    ];

    let font = egui::FontId::proportional(11.0);
    const PAD_X: f32 = 10.0;
    const INSET: f32 = 3.0;
    let galley_sizes: Vec<Vec2> = SEGS
        .iter()
        .map(|(_, label, _)| {
            ui.painter()
                .layout_no_wrap(label.to_string(), font.clone(), theme::TEXT)
                .size()
        })
        .collect();
    let seg_h = galley_sizes.iter().map(|s| s.y).fold(0.0, f32::max) + 8.0;
    let pill_w = galley_sizes.iter().map(|s| s.x + PAD_X * 2.0).sum::<f32>()
        + (SEGS.len() - 1) as f32
        + INSET * 2.0;
    let pill_h = seg_h + INSET * 2.0;

    let (rect, _) = ui.allocate_exact_size(Vec2::new(pill_w, pill_h), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, CornerRadius::same(9), theme::BG_PANEL);
    p.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0, theme::EDGE),
        egui::StrokeKind::Inside,
    );

    let mut x = rect.min.x + INSET;
    for ((m, label, tip), gs) in SEGS.iter().zip(galley_sizes.iter()) {
        let seg_w = gs.x + PAD_X * 2.0;
        let seg = Rect::from_min_size(
            Pos2::new(x, rect.min.y + INSET),
            Vec2::new(seg_w, seg_h),
        );
        let resp = ui
            .interact(seg, ui.id().with(*label), egui::Sense::click())
            .on_hover_text(*tip);
        let active = *mode == *m;
        if active {
            p.rect_filled(seg, CornerRadius::same(7), theme::ACCENT);
        } else if resp.hovered() {
            p.rect_filled(seg, CornerRadius::same(7), theme::BG_HOVER);
        }
        if resp.clicked() {
            *mode = *m;
        }
        p.text(
            seg.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            if active { theme::BG_DEEP } else { theme::TEXT_DIM },
        );
        x += seg_w + 1.0;
        // hairline separator between segments
        if (x - INSET) < rect.max.x - 1.0 {
            p.vline(
                x - 0.5,
                (seg.min.y + 3.0)..=(seg.max.y - 3.0),
                Stroke::new(1.0, theme::EDGE),
            );
        }
    }
}

fn edit_view(ui: &mut egui::Ui, app: &mut App) {
    // toolbar
    ui.horizontal(|ui| {
                ui.label(
                    RichText::new("METADATA")
                        .size(11.0)
                        .color(theme::TEXT_DIM)
                        .strong(),
                );
                ui.add_space(12.0);
                mode_picker(ui, &mut app.edit_mode);
                ui.add_space(12.0);
                ui.add(
                    egui::TextEdit::singleline(&mut app.filter)
                        .desired_width(200.0)
                        .hint_text(format!("{}  Filter by key or label…", ic::MAGNIFYING_GLASS)),
                );
                ui.checkbox(&mut app.show_readonly, "show read-only");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let dirty = app
                        .active_doc()
                        .map(|d| d.dirty_edits())
                        .unwrap_or_default();
                    let save = ui.add_enabled(
                        !dirty.is_empty(),
                        egui::Button::new(
                            RichText::new(format!("{}  Save changes", ic::FLOPPY_DISK))
                                .color(theme::BG_DEEP)
                                .strong(),
                        )
                        .fill(if !dirty.is_empty() { theme::ACCENT } else { theme::BG_RAISED }),
                    );
                    if save.clicked() {
                        app.save();
                    }
                    if !dirty.is_empty() {
                        let tip = dirty
                            .iter()
                            .map(|e| match &e.value {
                                Some(v) => format!("{} = {}", e.key, v),
                                None => format!("{}  (remove)", e.key),
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        ui.label(
                            RichText::new(format!("● {} pending", dirty.len()))
                                .size(11.5)
                                .color(theme::ACCENT_WARM),
                        )
                        .on_hover_text(tip);
                    }
                    ui.add_space(6.0);
                    if app.active_doc().is_some() {
                        if ui
                            .button(
                                RichText::new(format!("{}  Copy JSON", ic::CLIPBOARD_TEXT))
                                    .size(11.5),
                            )
                            .on_hover_text("Copy the full inspection as JSON")
                            .clicked()
                        {
                            app.copy_json(ui.ctx());
                        }
                        if ui
                            .button(RichText::new(format!("{}  Export…", ic::EXPORT)).size(11.5))
                            .on_hover_text("Write the inspection JSON to a file")
                            .clicked()
                        {
                            app.export_json();
                        }
                    }
                });
            });
            ui.add_space(10.0);

            let filter = app.filter.clone();
            let show_readonly = app.show_readonly;
            let Some(doc) = app.active_doc_mut() else {
                // empty state
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(ic::DIAMONDS_FOUR).size(42.0).color(theme::EDGE));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("No file open")
                            .size(18.0)
                            .color(theme::TEXT_DIM),
                    );
                    ui.label(
                        RichText::new("JPEG · PNG · WebP · TIFF · GIF · PDF")
                            .size(12.0)
                            .color(theme::EDGE),
                    );
                });
                return;
            };

            if !doc.insp.warnings.is_empty() {
                for w in doc.insp.warnings.clone() {
                    ui.label(
                        RichText::new(format!("{}  {w}", ic::WARNING))
                            .size(11.5)
                            .color(theme::ACCENT_WARM),
                    );
                }
                ui.add_space(6.0);
            }

            // group fields by namespace, preserving order
            let mut groups: Vec<(String, Vec<MetaField>)> = Vec::new();
            for f in &doc.insp.fields {
                if !filter.is_empty()
                    && !f.key.to_lowercase().contains(&filter.to_lowercase())
                    && !f.label.to_lowercase().contains(&filter.to_lowercase())
                {
                    continue;
                }
                if !show_readonly && !f.writable {
                    continue;
                }
                if let Some((_, v)) = groups.iter_mut().find(|(n, _)| n == &f.namespace) {
                    v.push(f.clone());
                } else {
                    groups.push((f.namespace.clone(), vec![f.clone()]));
                }
            }

            egui::ScrollArea::vertical().show(ui, |ui| {
                for (ns, fields) in groups {
                    let color = theme::ns_color(&ns);
                    Frame::new()
                        .fill(theme::BG_PANEL)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(14))
                        .show(ui, |ui| {
                            egui::CollapsingHeader::new(
                                RichText::new(format!(
                                    "{}   ({} fields)",
                                    ns.to_uppercase(),
                                    fields.len()
                                ))
                                .size(12.0)
                                .color(color)
                                .strong()
                                .monospace(),
                            )
                            .id_salt(format!("ns-{ns}"))
                            .default_open(true)
                            .show(ui, |ui| {
                                ui.add_space(6.0);
                                for f in &fields {
                                    field_row(ui, f, doc);
                                    ui.add_space(2.0);
                                }
                            });
                        });
                    ui.add_space(10.0);
                }
            });
}

// ---------------------------------------------------------------------------
// compare mode
// ---------------------------------------------------------------------------

/// What a compare column wants the app to do after rendering (avoids holding
/// two mutable borrows of App while also calling its methods).
#[derive(Clone, Copy)]
enum CmpAction {
    Open(bool),
    Close(bool),
    Save(bool),
    Undo(bool),
    Swap,
}

fn compare_view(ui: &mut egui::Ui, app: &mut App) {
    let mut actions: Vec<CmpAction> = Vec::new();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("COMPARE")
                .size(11.0)
                .color(theme::TEXT_DIM)
                .strong(),
        );
        ui.label(
            RichText::new(format!(
                "{} / {} pushes a value into the other file's pending edits — shared rows, one scroll",
                ic::ARROW_RIGHT,
                ic::ARROW_LEFT
            ))
            .size(11.0)
            .color(theme::EDGE),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let both = app.cmp_left.is_some() && app.cmp_right.is_some();
            if ui
                .add_enabled(
                    both,
                    egui::Button::new(RichText::new(format!("{}  swap", ic::SWAP)).size(11.5)),
                )
                .on_hover_text("Swap left and right files")
                .clicked()
            {
                actions.push(CmpAction::Swap);
            }
        });
    });
    ui.add_space(10.0);

    // side headers — one per half, scroll-independent
    ui.columns(2, |cols| {
        cmp_side_header(&mut cols[0], &app.cmp_left, true, &mut actions);
        cmp_side_header(&mut cols[1], &app.cmp_right, false, &mut actions);
    });

    if app.cmp_left.is_none() && app.cmp_right.is_none() {
        ui.add_space(50.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(ic::ARROWS_LEFT_RIGHT)
                    .size(34.0)
                    .color(theme::EDGE),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("load two files — drop each on its half")
                    .size(13.0)
                    .color(theme::TEXT_DIM),
            );
        });
    } else {
        ui.add_space(8.0);
        cmp_rows(ui, &mut app.cmp_left, &mut app.cmp_right);
    }

    for action in actions {
        match action {
            CmpAction::Open(left) => app.pick_compare_file(left),
            CmpAction::Close(left) => {
                if left {
                    app.cmp_left = None;
                } else {
                    app.cmp_right = None;
                }
            }
            CmpAction::Save(left) => app.save_compare_side(left),
            CmpAction::Undo(left) => {
                let r = {
                    let Some(side) =
                        (if left { &mut app.cmp_left } else { &mut app.cmp_right })
                    else {
                        continue;
                    };
                    let path = side.path.clone();
                    match undo(&path) {
                        Ok(_) => {
                            if let Ok(i) = inspect(&path) {
                                side.insp = i;
                            }
                            side.edits.clear();
                            Ok("Undid last change".to_string())
                        }
                        Err(e) => Err(format!("[{}] {}", e.code.as_str(), e.message)),
                    }
                };
                match r {
                    Ok(m) => app.set_status(m, false),
                    Err(m) => app.set_status(m, true),
                }
            }
            CmpAction::Swap => std::mem::swap(&mut app.cmp_left, &mut app.cmp_right),
        }
    }
}

/// One side's header card — or a drop target when empty.
fn cmp_side_header(
    ui: &mut egui::Ui,
    side: &Option<CompareSide>,
    left: bool,
    actions: &mut Vec<CmpAction>,
) {
    let Some(s) = side else {
        Frame::new()
            .fill(theme::BG_PANEL)
            .stroke(Stroke::new(1.0, theme::EDGE))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(14, 18))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(ic::FOLDER_DOTTED)
                            .size(18.0)
                            .color(theme::EDGE),
                    );
                    ui.label(
                        RichText::new(if left {
                            "drop left file here"
                        } else {
                            "drop right file here"
                        })
                        .size(12.5)
                        .color(theme::TEXT_DIM),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .button(RichText::new(format!("{}  Open…", ic::FOLDER_OPEN)).size(11.5))
                            .clicked()
                        {
                            actions.push(CmpAction::Open(left));
                        }
                    });
                });
            });
        return;
    };

    let dirty = s.dirty_edits().len();
    let name = s
        .path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let kind = s.insp.kind;
    let path_disp = s.path.display().to_string();
    Frame::new()
        .fill(theme::BG_PANEL)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                kind_badge(ui, kind);
                ui.label(RichText::new(name).size(14.0).color(theme::TEXT).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(RichText::new(ic::X).size(11.0).color(theme::TEXT_DIM))
                        .on_hover_text("Close this side")
                        .clicked()
                    {
                        actions.push(CmpAction::Close(left));
                    }
                    let save = ui.add_enabled(
                        dirty > 0,
                        egui::Button::new(
                            RichText::new(format!("{} Save", ic::FLOPPY_DISK))
                                .color(theme::BG_DEEP)
                                .strong(),
                        )
                        .fill(if dirty > 0 { theme::ACCENT } else { theme::BG_RAISED }),
                    );
                    if save.clicked() {
                        actions.push(CmpAction::Save(left));
                    }
                    if ui
                        .button(
                            RichText::new(ic::ARROW_COUNTER_CLOCKWISE)
                                .size(11.0)
                                .color(theme::TEXT_DIM),
                        )
                        .on_hover_text("Undo last recorded change to this file")
                        .clicked()
                    {
                        actions.push(CmpAction::Undo(left));
                    }
                    if dirty > 0 {
                        ui.label(
                            RichText::new(format!("● {dirty}"))
                                .size(11.5)
                                .color(theme::ACCENT_WARM),
                        );
                    }
                });
            });
            ui.label(
                RichText::new(path_disp)
                    .size(10.5)
                    .color(theme::TEXT_DIM)
                    .monospace(),
            );
        });
}

/// Renders one side's value cell — editable when the field is writable on
/// that side, dimmed read-only text otherwise, "not present" when the key
/// doesn't exist in that file at all.
fn cmp_value_cell(
    ui: &mut egui::Ui,
    side: Option<&mut CompareSide>,
    f: Option<&MetaField>,
    val_w: f32,
) {
    match (side, f) {
        (Some(s), Some(f)) if f.writable => {
            let text = s
                .edits
                .entry(f.key.clone())
                .or_insert_with(|| f.value.clone().unwrap_or_default());
            ui.add(
                egui::TextEdit::singleline(text)
                    .desired_width(val_w)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(f.example.clone().unwrap_or_default()),
            );
        }
        (_, Some(f)) => {
            let v = f.value.clone().unwrap_or_default();
            ui.label(
                RichText::new(if v.is_empty() { "—".into() } else { v })
                    .size(12.0)
                    .color(theme::TEXT_DIM)
                    .monospace(),
            );
        }
        _ => {
            ui.label(
                RichText::new("not present")
                    .size(11.0)
                    .italics()
                    .color(theme::EDGE),
            );
        }
    }
}

/// The unified field table: every row contains BOTH sides' cells, so the
/// two halves can never scroll out of sync — there is only one ScrollArea.
/// Keys are the ordered union of both files' fields; a field missing on one
/// side renders an empty cell there.
fn cmp_rows(
    ui: &mut egui::Ui,
    left: &mut Option<CompareSide>,
    right: &mut Option<CompareSide>,
) {
    let mut keys: Vec<String> = Vec::new();
    for side in [left.as_ref(), right.as_ref()].into_iter().flatten() {
        for f in &side.insp.fields {
            if !keys.contains(&f.key) {
                keys.push(f.key.clone());
            }
        }
    }

    let label_w = 150.0f32;
    let arrows_w = 92.0f32;
    let val_w = ((ui.available_width() - label_w * 2.0 - arrows_w - 60.0) / 2.0).max(110.0);

    let mut last_ns = String::new();
    egui::ScrollArea::vertical()
        .id_salt("cmp-rows")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for key in &keys {
                let lf = left
                    .as_ref()
                    .and_then(|s| s.insp.fields.iter().find(|f| &f.key == key))
                    .cloned();
                let rf = right
                    .as_ref()
                    .and_then(|s| s.insp.fields.iter().find(|f| &f.key == key))
                    .cloned();
                let ns = key.split('.').next().unwrap_or("");
                if ns != last_ns {
                    last_ns = ns.to_string();
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(last_ns.to_uppercase())
                            .size(10.0)
                            .color(theme::ns_color(&last_ns))
                            .strong()
                            .monospace(),
                    );
                }
                // currently-shown text per side (edit buffer, else original)
                let shown = |side: &Option<CompareSide>, f: &Option<MetaField>| {
                    side.as_ref()
                        .and_then(|s| s.edits.get(key).cloned())
                        .or_else(|| f.as_ref().and_then(|g| g.value.clone()))
                        .unwrap_or_default()
                };
                let shown_l = shown(left, &lf);
                let shown_r = shown(right, &rf);
                let mark_diff =
                    lf.is_some() && rf.is_some() && !shown_l.is_empty() && !shown_r.is_empty()
                        && shown_l != shown_r;

                ui.horizontal(|ui| {
                    // left label + key
                    let (lt, lk) = match &lf {
                        Some(f) => (f.label.clone(), f.key.clone()),
                        None => (key.clone(), String::new()),
                    };
                    ui.vertical(|ui| {
                        ui.set_min_width(label_w);
                        ui.set_max_width(label_w);
                        ui.label(RichText::new(lt).size(12.0).color(theme::TEXT));
                        if !lk.is_empty() {
                            ui.label(
                                RichText::new(lk).size(9.5).color(theme::TEXT_DIM).monospace(),
                            );
                        }
                    });
                    ui.add_space(6.0);
                    cmp_value_cell(ui, left.as_mut(), lf.as_ref(), val_w);
                    // center column: transfer arrows + diff marker
                    ui.vertical_centered(|ui| {
                        ui.set_min_width(arrows_w);
                        ui.horizontal(|ui| {
                            let can_lr =
                                rf.as_ref().map(|g| g.writable).unwrap_or(false) && !shown_l.is_empty();
                            if ui
                                .add_enabled(
                                    can_lr,
                                    egui::Button::new(
                                        RichText::new(ic::ARROW_RIGHT).size(12.0),
                                    )
                                    .frame_when_inactive(false),
                                )
                                .on_hover_text("Push left value → right's pending edits")
                                .clicked()
                            {
                                if let Some(r) = right.as_mut() {
                                    r.edits.insert(key.clone(), shown_l.clone());
                                }
                            }
                            if mark_diff {
                                ui.label(
                                    RichText::new(ic::NOT_EQUALS)
                                        .size(11.0)
                                        .color(theme::ACCENT_WARM),
                                )
                                .on_hover_text("values differ between the two files");
                            }
                            let can_rl =
                                lf.as_ref().map(|g| g.writable).unwrap_or(false) && !shown_r.is_empty();
                            if ui
                                .add_enabled(
                                    can_rl,
                                    egui::Button::new(
                                        RichText::new(ic::ARROW_LEFT).size(12.0),
                                    )
                                    .frame_when_inactive(false),
                                )
                                .on_hover_text("Push right value → left's pending edits")
                                .clicked()
                            {
                                if let Some(l) = left.as_mut() {
                                    l.edits.insert(key.clone(), shown_r.clone());
                                }
                            }
                        });
                    });
                    cmp_value_cell(ui, right.as_mut(), rf.as_ref(), val_w);
                    ui.add_space(6.0);
                    // right label + key
                    let (rt, rk) = match &rf {
                        Some(f) => (f.label.clone(), f.key.clone()),
                        None => (key.clone(), String::new()),
                    };
                    ui.vertical(|ui| {
                        ui.set_min_width(label_w);
                        ui.set_max_width(label_w);
                        ui.label(RichText::new(rt).size(12.0).color(theme::TEXT));
                        if !rk.is_empty() {
                            ui.label(
                                RichText::new(rk).size(9.5).color(theme::TEXT_DIM).monospace(),
                            );
                        }
                    });
                });
                ui.add_space(2.0);
                ui.separator();
                ui.add_space(2.0);
            }
        });
}

// ---------------------------------------------------------------------------
// structure mode
// ---------------------------------------------------------------------------

fn structure_view(ui: &mut egui::Ui, app: &mut App) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("STRUCTURE")
                .size(11.0)
                .color(theme::TEXT_DIM)
                .strong(),
        );
        ui.label(
            RichText::new("physical container layout — switch to Edit to modify values")
                .size(11.0)
                .color(theme::EDGE),
        );
    });
    ui.add_space(10.0);

    let Some(rep) = app.active_doc().and_then(|d| d.structure.as_ref()) else {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(ic::DIAMONDS_FOUR).size(42.0).color(theme::EDGE));
            ui.add_space(8.0);
            ui.label(
                RichText::new("No file open")
                    .size(18.0)
                    .color(theme::TEXT_DIM),
            );
        });
        return;
    };

    // summary card
    Frame::new()
        .fill(theme::BG_PANEL)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                kind_badge(ui, rep.kind);
                ui.label(
                    RichText::new(format!("{} bytes", rep.size_bytes))
                        .size(12.0)
                        .color(theme::TEXT_DIM)
                        .monospace(),
                );
                ui.label(
                    RichText::new(format!("{} segments", rep.segments.len()))
                        .size(12.0)
                        .color(theme::TEXT_DIM),
                );
                if rep.trailing_bytes > 0 {
                    ui.label(
                        RichText::new(format!("{} {} byte(s) after logical end", ic::WARNING, rep.trailing_bytes))
                            .size(12.0)
                            .color(theme::ACCENT_WARM)
                            .strong(),
                    );
                }
            });
            if !rep.warnings.is_empty() {
                ui.add_space(6.0);
                for w in &rep.warnings {
                    ui.label(
                        RichText::new(format!("{}  {w}", ic::WARNING))
                            .size(11.5)
                            .color(theme::ACCENT_WARM),
                    );
                }
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new("red = bad CRC · dim = ancillary/optional · violet = unknown type")
                    .size(10.5)
                    .color(theme::EDGE),
            );
        });
    ui.add_space(8.0);

    egui::ScrollArea::vertical().id_salt("struct-scroll").show(ui, |ui| {
        egui::Grid::new("struct-grid")
            .striped(true)
            .num_columns(5)
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                // header
                for h in ["OFFSET", "LEN", "TYPE", "CRC", "DESCRIPTION"] {
                    ui.label(RichText::new(h).size(10.0).color(theme::TEXT_DIM).strong());
                }
                ui.end_row();
                for s in &rep.segments {
                    let bad_crc = s.crc_ok == Some(false);
                    let unknown = s.description.contains("unknown");
                    let color = if bad_crc {
                        theme::DANGER
                    } else if unknown {
                        theme::VIOLET
                    } else if s.critical {
                        theme::TEXT
                    } else {
                        theme::TEXT_DIM
                    };
                    ui.label(
                        RichText::new(format!("{:#08x}", s.offset))
                            .size(11.5)
                            .color(theme::TEXT_DIM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(s.length.to_string())
                            .size(11.5)
                            .color(theme::TEXT_DIM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(&s.kind)
                            .size(11.5)
                            .color(color)
                            .strong()
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(match s.crc_ok {
                            Some(true) => "ok",
                            Some(false) => "BAD",
                            None => "—",
                        })
                        .size(11.5)
                        .color(match s.crc_ok {
                            Some(false) => theme::DANGER,
                            Some(true) => theme::OK,
                            None => theme::TEXT_DIM,
                        })
                        .monospace(),
                    );
                    let mut desc = s.description.clone();
                    if let Some(p) = &s.preview {
                        desc.push_str(&format!("  —  {p}"));
                    }
                    ui.label(RichText::new(desc).size(11.5).color(color));
                    ui.end_row();
                }
                if rep.trailing_bytes > 0 {
                    ui.label(
                        RichText::new("…")
                            .size(11.5)
                            .color(theme::ACCENT_WARM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new(rep.trailing_bytes.to_string())
                            .size(11.5)
                            .color(theme::ACCENT_WARM)
                            .monospace(),
                    );
                    ui.label(
                        RichText::new("TRAILING")
                            .size(11.5)
                            .color(theme::ACCENT_WARM)
                            .strong()
                            .monospace(),
                    );
                    ui.label(RichText::new("—").size(11.5).color(theme::TEXT_DIM));
                    ui.label(
                        RichText::new("bytes after the logical end — invisible to normal readers")
                            .size(11.5)
                            .color(theme::ACCENT_WARM),
                    );
                    ui.end_row();
                }
            });
    });
}

fn status_bar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::bottom("status")
        .frame(Frame::new().fill(theme::BG_PANEL).inner_margin(egui::Margin::symmetric(18, 8)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                // in-flight background work indicator
                if !app.jobs.is_empty() {
                    ui.add(egui::Spinner::new().size(12.0).color(theme::ACCENT));
                    ui.label(
                        RichText::new(format!("{} working", app.jobs.len()))
                            .size(11.0)
                            .color(theme::TEXT_DIM),
                    );
                    ui.separator();
                }
                // Expire non-error messages after ~7s with a fade-out.
                if let Some((_msg, is_err, since)) = &app.status {
                    let elapsed = since.elapsed().as_secs_f32();
                    if !*is_err && elapsed > 7.0 {
                        app.status = None;
                    }
                    if let Some((msg, is_err, since)) = &app.status {
                        let fade = if *is_err {
                            1.0
                        } else {
                            (1.0 - (since.elapsed().as_secs_f32() - 5.0).max(0.0) / 2.0).max(0.15)
                        };
                        ui.label(
                            RichText::new(msg)
                                .size(12.0)
                                .color((if *is_err { theme::DANGER } else { theme::OK })
                                    .gamma_multiply(fade)),
                        );
                        ctx.request_repaint_after(std::time::Duration::from_millis(250));
                    }
                }
                if app.status.is_none() {
                    ui.label(
                        RichText::new("ready — every change is recorded and can be undone")
                            .size(12.0)
                            .color(theme::TEXT_DIM),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(p) = app.active_doc().map(|d| &d.path) {
                        ui.label(
                            RichText::new(p.display().to_string())
                                .size(11.0)
                                .color(theme::TEXT_DIM)
                                .monospace(),
                        );
                    }
                });
            });
        });
}

/// Ask DWM for rounded corners and a real drop shadow on our borderless
/// window — Windows 11 honors DWMWA_WINDOW_CORNER_PREFERENCE; extending
/// a 1px invisible frame margin brings the shadow back. No-op elsewhere.
#[cfg(windows)]
fn style_native_window(frame: &eframe::Frame) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE,
        DWMWCP_ROUND,
    };
    use windows_sys::Win32::UI::Controls::MARGINS;
    let Ok(handle) = frame.window_handle() else { return };
    let RawWindowHandle::Win32(w) = handle.as_raw() else { return };
    let hwnd = w.hwnd.get() as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let pref: i32 = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &pref as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        );
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

#[cfg(not(windows))]
fn style_native_window(_frame: &eframe::Frame) {}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // fold in finished background jobs first so the frame draws fresh
        self.poll_jobs(ctx);

        // One-time: ask DWM for rounded corners + a real drop shadow on
        // the borderless window (Windows 11; silently no-ops elsewhere).
        if !self.dwm_styled {
            self.dwm_styled = true;
            style_native_window(frame);
        }

        // Windows 11 DWM quirk: restoring a borderless window from maximized
        // can leave a stale swapchain frame — repaint on the transition.
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized != self.was_maximized {
            self.was_maximized = maximized;
            ctx.request_repaint();
        }

        // drag & drop — in compare mode the drop position picks the side,
        // otherwise each dropped file becomes (or focuses) a tab
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(f) = dropped.first() {
            if let Some(p) = &f.path {
                if self.mode == Mode::Compare {
                    let center_x = ctx.content_rect().center().x;
                    let x = ctx
                        .input(|i| i.pointer.interact_pos().map(|p| p.x))
                        .unwrap_or(center_x - 1.0);
                    self.load_compare_side(x < center_x, p.clone());
                } else {
                    self.open_doc(p.clone());
                }
            }
        }
        // file hovering: status hint + translucent drop overlay with an accent frame
        let hovering = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering {
            self.set_status(
                if self.mode == Mode::Compare {
                    "Drop on the half you want to load"
                } else {
                    "Drop to open"
                },
                false,
            );
            let rect = ctx.content_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("drop-overlay"),
            ));
            painter.rect_filled(
                rect,
                CornerRadius::ZERO,
                theme::BG_DEEP.linear_multiply(0.55),
            );
            painter.rect_stroke(
                rect.shrink(8.0),
                CornerRadius::same(14),
                Stroke::new(2.0, theme::ACCENT),
                egui::StrokeKind::Inside,
            );
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if self.mode == Mode::Compare {
                    "drop on a half to load that side"
                } else {
                    "drop to open"
                },
                egui::FontId::proportional(22.0),
                theme::ACCENT,
            );
            ctx.request_repaint();
        }

        // keyboard shortcuts — skipped while a text field owns the keyboard
        if !ctx.wants_keyboard_input() {
            let (open, save, undo_k, close, next, prev) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::O) && i.modifiers.command,
                    i.key_pressed(egui::Key::S) && i.modifiers.command,
                    i.key_pressed(egui::Key::Z) && i.modifiers.command,
                    i.key_pressed(egui::Key::W) && i.modifiers.command,
                    i.key_pressed(egui::Key::Tab)
                        && i.modifiers.command
                        && !i.modifiers.shift,
                    i.key_pressed(egui::Key::Tab)
                        && i.modifiers.command
                        && i.modifiers.shift,
                )
            });
            if open && self.mode == Mode::Edit {
                self.open_dialog();
            }
            if save && self.mode == Mode::Edit {
                self.save();
            }
            if undo_k && self.mode == Mode::Edit {
                self.do_undo();
            }
            if close && self.mode == Mode::Edit {
                if let Some(i) = self.active {
                    self.try_close_tab(i);
                }
            }
            if (next || prev) && !self.docs.is_empty() {
                let n = self.docs.len();
                let cur = self.active.unwrap_or(0);
                self.focus_tab(if next { (cur + 1) % n } else { (cur + n - 1) % n });
            }
        }

        // image preview window — shows the active tab's thumbnail
        if self.preview_open {
            let thumb = self.active_doc().and_then(|d| d.thumb.clone());
            if let Some((uri, bytes)) = thumb {
                let mut open = self.preview_open;
                egui::Window::new("Preview")
                    .id(egui::Id::new("img-preview"))
                    .open(&mut open)
                    .default_size([640.0, 480.0])
                    .resizable(true)
                    .show(ctx, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.add(
                                egui::Image::from_bytes(uri.clone(), bytes.clone())
                                    .fit_to_exact_size(ui.available_size()),
                            );
                        });
                    });
                self.preview_open = open;
            } else {
                self.preview_open = false;
            }
        }

        title_bar(self, ctx);
        top_bar(self, ctx);
        status_bar(self, ctx);
        // Compare needs the full window width; Edit/Structure keep the sidebar.
        if self.mode != Mode::Compare {
            left_panel(self, ctx);
        }
        center_panel(self, ctx);
        resize_zones(ctx);

        // Window border: a 1px hairline along the outer edge gives the
        // borderless window a defined silhouette against same-colored
        // backgrounds. Hidden while maximized (the screen edge is enough).
        if !maximized {
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("window-border"),
            ));
            painter.rect_stroke(
                ctx.content_rect().shrink(0.5),
                CornerRadius::ZERO,
                Stroke::new(1.0, theme::EDGE),
                egui::StrokeKind::Outside,
            );
        }
    }
}

/// Taskbar/window icon generated in code — dark rounded square holding the
/// same accent-diamond mark as the top bar. No asset files needed.
fn app_icon() -> Arc<egui::IconData> {
    const S: usize = 64;
    let c = S as f32 / 2.0;
    let mut rgba = vec![0u8; S * S * 4];
    let bg = theme::BG_PANEL.to_array();
    let acc = theme::ACCENT.to_array();
    let dark = theme::BG_DEEP.to_array();
    for y in 0..S {
        for x in 0..S {
            let (fx, fy) = (x as f32 + 0.5 - c, y as f32 + 0.5 - c);
            // signed distance to a rounded box, half-extent 32, radius 14
            let (qx, qy) = (fx.abs() - 18.0, fy.abs() - 18.0);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 14.0;
            if d > 0.0 {
                continue; // transparent corner
            }
            let m = fx.abs() + fy.abs(); // manhattan distance → diamond
            let col = if m <= 9.0 {
                dark
            } else if m <= 22.0 {
                acc
            } else {
                bg
            };
            let i = (y * S + x) * 4;
            rgba[i..i + 4].copy_from_slice(&col);
        }
    }
    Arc::new(egui::IconData {
        rgba,
        width: S as u32,
        height: S as u32,
    })
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("metaedit")
            .with_decorations(false)
            .with_inner_size([1240.0, 760.0])
            .with_min_inner_size([900.0, 560.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "metaedit",
        opts,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
