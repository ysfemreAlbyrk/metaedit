use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::detect::FileKind;

/// Expected shape of a field's value, used for validation and documentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    /// Free-form text.
    Text,
    /// List of strings joined with ", ".
    TextList,
    /// Accepts "YYYY-MM-DD[ HH:MM[:SS]]", ISO-8601, or EXIF "YYYY:MM:DD HH:MM:SS".
    DateTime,
    Integer,
    Decimal,
    /// "num/den" or a decimal number.
    Rational,
    /// Decimal degrees, e.g. "40.7128" (negative for S/W).
    GpsCoord,
    /// Meters above sea level; negative = below.
    GpsAltitude,
    Boolean,
    /// Raw data, not editable through the value API.
    Raw,
}

/// One metadata field as surfaced to users.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaField {
    /// Stable dot-namespaced key, e.g. "exif.datetime_original".
    pub key: String,
    pub namespace: String,
    pub label: String,
    /// Canonical display value; `None` when the field is absent.
    pub value: Option<String>,
    /// Raw provider representation when it differs from `value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    pub writable: bool,
    pub value_kind: ValueKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    /// Which IFD this EXIF field lives in; None for non-EXIF fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exif_ifd: Option<String>,
}

impl MetaField {
    pub fn absent(spec: &crate::schema::FieldSpec) -> Self {
        Self {
            key: spec.key.to_string(),
            namespace: spec.namespace().to_string(),
            label: spec.label.to_string(),
            value: None,
            raw: None,
            writable: spec.writable,
            value_kind: spec.value_kind,
            description: Some(spec.description.to_string()),
            example: spec.example.map(|s| s.to_string()),
            exif_ifd: spec.exif_ifd.map(|s| s.to_string()),
        }
    }
}

/// Result of `metaedit inspect`.
#[derive(Debug, Clone, Serialize)]
pub struct Inspection {
    pub path: PathBuf,
    pub kind: FileKind,
    pub size_bytes: u64,
    pub fields: Vec<MetaField>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// A single requested edit. `value: None` removes the field.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldEdit {
    pub key: String,
    pub value: Option<String>,
}

/// How an edit is realized on disk.
///
/// Some fields are *stored declarations* (PNG IHDR dims, MP4 `mvhd`
/// duration, app.xml statistics) — patching them changes what the file
/// *reports* while its bytes stay put. Others have no stored form at all
/// (`file.size` is the filesystem's own accounting) and can only be made
/// true by transforming content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditMode {
    /// Per-field default: content transforms where they exist
    /// (image resize/transcode, file-size refit); stored fields are
    /// patched in place.
    #[default]
    Auto,
    /// Force the content transform — re-encode pixels so the file really
    /// *becomes* the requested value.
    Content,
    /// Patch the stored declaration only; content is untouched. Fields
    /// with nothing stored inside the file fail with an explanation
    /// instead of silently corrupting it.
    Patch,
}

impl EditMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Content => "content",
            Self::Patch => "patch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldStatus {
    Applied,
    Removed,
    Unchanged,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct FieldOutcome {
    pub key: String,
    pub status: FieldStatus,
    pub old: Option<String>,
    pub new: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// How the edit was persisted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// Original file modified in place (preferred).
    InPlace,
    /// Original untouched; edited copy written elsewhere (fallback).
    Copy,
}

#[derive(Debug, Clone, Serialize)]
pub struct EditReport {
    pub path: PathBuf,
    pub strategy: Strategy,
    /// Where the edited bytes live. Equals `path` for in-place edits.
    pub output_path: PathBuf,
    pub outcomes: Vec<FieldOutcome>,
    /// History entry id; `None` when nothing was persisted (dry run/failure).
    pub history_id: Option<u64>,
    pub dry_run: bool,
}

impl EditReport {
    pub fn ok(&self) -> bool {
        self.outcomes
            .iter()
            .all(|o| o.status != FieldStatus::Failed)
    }
}
