//! Per-file state: open documents, compare sides, thumbnails.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use metaedit_core::{history_entries, inspect, FieldEdit, HistoryEntry, Inspection, MetaError};

pub(crate) fn differs(edit: &str, orig: Option<&str>) -> bool {
    edit != orig.unwrap_or("")
}

// ---------------------------------------------------------------------------
// theme
// ---------------------------------------------------------------------------


/// One half of the compare view — its own file, inspection and pending edits.
pub(crate) struct CompareSide {
    pub(crate) path: PathBuf,
    pub(crate) insp: Inspection,
    pub(crate) edits: HashMap<String, String>,
}

impl CompareSide {
    pub(crate) fn load(path: PathBuf) -> Result<Self, String> {
        let insp = inspect(&path).map_err(|e| format!("[{}] {}", e.code.as_str(), e.message))?;
        Ok(Self { path, insp, edits: HashMap::new() })
    }

    pub(crate) fn dirty_edits(&self) -> Vec<FieldEdit> {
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



/// One open file — everything a tab owns: inspection, pending edits,
/// history, thumbnail and the structure report.
pub(crate) struct Document {
    pub(crate) path: PathBuf,
    pub(crate) insp: Inspection,
    /// pending edits: key -> text shown in the field editor
    pub(crate) edits: HashMap<String, String>,
    /// keys the user marked for removal
    pub(crate) removed: HashSet<String>,
    /// original values for dirty diff
    pub(crate) original: HashMap<String, Option<String>>,
    pub(crate) history: Vec<HistoryEntry>,
    /// (bytes://uri, bytes) for the image preview when the kind is an image
    pub(crate) thumb: Option<(String, egui::load::Bytes)>,
    /// raw container structure (Structure mode)
    pub(crate) structure: Option<metaedit_core::StructureReport>,
}

impl Document {
    pub(crate) fn open(path: PathBuf) -> Result<Self, MetaError> {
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

    pub(crate) fn dirty_edits(&self) -> Vec<FieldEdit> {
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

    pub(crate) fn field_val(&self, key: &str) -> Option<&str> {
        self.insp
            .fields
            .iter()
            .find(|f| f.key == key)
            .and_then(|f| f.value.as_deref())
    }

    pub(crate) fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| self.path.display().to_string())
    }
}

/// File bytes for the egui image loader; None for non-image kinds or
/// files too large to be worth decoding.
pub(crate) fn load_thumb(path: &PathBuf, insp: &Inspection) -> Option<(String, egui::load::Bytes)> {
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

