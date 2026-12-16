use serde::Serialize;
use thiserror::Error;

/// Stable, machine-readable error codes. These are part of the public contract
/// for CLI consumers (including AI agents) and should only ever grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    FileNotFound,
    FileNotReadable,
    FileNotWritable,
    UnsupportedFileType,
    CorruptFile,
    UnknownField,
    FieldNotWritable,
    InvalidValue,
    WriteFailed,
    ProviderFailed,
    HistoryEmpty,
    HistoryCorrupt,
    RestoreTargetMissing,
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        // Stable wire format used in --json output and `error[CODE]` prefixes.
        match self {
            Self::FileNotFound => "FILE_NOT_FOUND",
            Self::FileNotReadable => "FILE_NOT_READABLE",
            Self::FileNotWritable => "FILE_NOT_WRITABLE",
            Self::UnsupportedFileType => "UNSUPPORTED_FILE_TYPE",
            Self::CorruptFile => "CORRUPT_FILE",
            Self::UnknownField => "UNKNOWN_FIELD",
            Self::FieldNotWritable => "FIELD_NOT_WRITABLE",
            Self::InvalidValue => "INVALID_VALUE",
            Self::WriteFailed => "WRITE_FAILED",
            Self::ProviderFailed => "PROVIDER_FAILED",
            Self::HistoryEmpty => "HISTORY_EMPTY",
            Self::HistoryCorrupt => "HISTORY_CORRUPT",
            Self::RestoreTargetMissing => "RESTORE_TARGET_MISSING",
            Self::Internal => "INTERNAL",
        }
    }
}

#[derive(Debug, Error)]
pub struct MetaError {
    pub code: ErrorCode,
    pub message: String,
    /// Actionable next step for the caller. Especially useful for AI agents.
    pub hint: Option<String>,
}

impl std::fmt::Display for MetaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl MetaError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn io(err: std::io::Error, path: &std::path::Path) -> Self {
        use std::io::ErrorKind::*;
        let code = match err.kind() {
            NotFound => ErrorCode::FileNotFound,
            PermissionDenied => ErrorCode::FileNotWritable,
            _ => ErrorCode::WriteFailed,
        };
        MetaError::new(code, format!("{}: {}", path.display(), err))
    }
}

pub type Result<T> = std::result::Result<T, MetaError>;
