//! metaedit-core: engine for reading and writing file metadata.
//!
//! Supports EXIF (JPEG, PNG, WebP, TIFF read), PNG text chunks, PDF document
//! info, and filesystem timestamps. Every mutation can be recorded in a
//! per-file history so users can undo or restore earlier states.

pub mod detect;
pub mod engine;
pub mod error;
pub mod history;
pub mod model;
pub mod providers;
pub mod schema;
pub mod structure;
mod struct_audio;
mod struct_font;
mod struct_pe;
mod struct_rar7z;
mod struct_svg;
mod struct_video;
mod struct_zip;

pub use detect::{detect_kind, FileKind};
pub use engine::{apply_edits, inspect, EditOptions};
pub use error::{ErrorCode, MetaError};
pub use history::{entries as history_entries, restore_to, undo, HistoryEntry};
pub use model::*;
pub use schema::{all_fields, field_spec, fields_for_kind, FieldSpec};
pub use structure::{analyze as analyze_structure, Segment, StructureReport};
