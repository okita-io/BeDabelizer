//! Stable error and alert codes.

use std::fmt;

/// Process and alert codes. `as_str` is the stable identifier used in reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    ParamInvalid,
    NoProducer,
    BindingBroken,
    MaskStale,
    BackendMissing,
    UnknownFn,
    FileMissing,
    Decode,
    Encode,
    OutOfBounds,
    BackendFailed,
    BackendTimeout,
    Io,
    TooLarge,
    Cancelled,
    Alerts,
    NoSave,
    Usage,
    Setup,
}

impl ErrorCode {
    /// Stable code string, for example `E_PARAM_INVALID`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ParamInvalid => "E_PARAM_INVALID",
            Self::NoProducer => "E_NO_PRODUCER",
            Self::BindingBroken => "E_BINDING_BROKEN",
            Self::MaskStale => "E_MASK_STALE",
            Self::BackendMissing => "E_BACKEND_MISSING",
            Self::UnknownFn => "E_UNKNOWN_FN",
            Self::FileMissing => "E_FILE_MISSING",
            Self::Decode => "E_DECODE",
            Self::Encode => "E_ENCODE",
            Self::OutOfBounds => "E_OUT_OF_BOUNDS",
            Self::BackendFailed => "E_BACKEND_FAILED",
            Self::BackendTimeout => "E_BACKEND_TIMEOUT",
            Self::Io => "E_IO",
            Self::TooLarge => "E_TOO_LARGE",
            Self::Cancelled => "E_CANCELLED",
            Self::Alerts => "E_ALERTS",
            Self::NoSave => "E_NO_SAVE",
            Self::Usage => "E_USAGE",
            Self::Setup => "E_SETUP",
        }
    }

    /// Short human description of the code, before any line-specific detail.
    #[must_use]
    pub fn summary(self) -> &'static str {
        match self {
            Self::ParamInvalid => "a parameter is invalid",
            Self::NoProducer => "a required input has no producer above this line",
            Self::BindingBroken => "an input binding does not point at a valid producer",
            Self::MaskStale => "a mask was made for a different image size",
            Self::BackendMissing => "the operation's backend is not installed",
            Self::UnknownFn => "the operation is not in the registry",
            Self::FileMissing => "a file parameter does not exist",
            Self::Decode => "the image could not be decoded",
            Self::Encode => "the image could not be encoded",
            Self::OutOfBounds => "a geometry parameter falls outside the image",
            Self::BackendFailed => "an external backend failed",
            Self::BackendTimeout => "an external backend timed out",
            Self::Io => "a file could not be read or written",
            Self::TooLarge => "the image exceeds the pixel limit",
            Self::Cancelled => "the run was cancelled",
            Self::Alerts => "the stack has alerts",
            Self::NoSave => "the stack has no Save line",
            Self::Usage => "the command was used incorrectly",
            Self::Setup => "the run is not set up correctly",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Recoverable engine failure with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct EngineError {
    pub code: ErrorCode,
    pub message: String,
}

impl EngineError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn param(key: &str, detail: impl Into<String>) -> Self {
        Self::new(
            ErrorCode::ParamInvalid,
            format!("parameter \"{key}\" {}", detail.into()),
        )
    }
}

pub type Result<T> = std::result::Result<T, EngineError>;

/// A reason a stack line cannot run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub line_id: String,
    pub position: usize,
    pub code: ErrorCode,
    pub message: String,
}

impl Alert {
    #[must_use]
    pub fn new(
        line_id: impl Into<String>,
        position: usize,
        code: ErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            line_id: line_id.into(),
            position,
            code,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_a_stable_string_and_summary() {
        let codes = [
            ErrorCode::ParamInvalid,
            ErrorCode::NoProducer,
            ErrorCode::BindingBroken,
            ErrorCode::MaskStale,
            ErrorCode::BackendMissing,
            ErrorCode::UnknownFn,
            ErrorCode::FileMissing,
            ErrorCode::Decode,
            ErrorCode::Encode,
            ErrorCode::OutOfBounds,
            ErrorCode::BackendFailed,
            ErrorCode::BackendTimeout,
            ErrorCode::Io,
            ErrorCode::TooLarge,
            ErrorCode::Cancelled,
            ErrorCode::Alerts,
            ErrorCode::NoSave,
            ErrorCode::Usage,
            ErrorCode::Setup,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for code in codes {
            assert!(code.as_str().starts_with('E'));
            assert!(!code.summary().is_empty());
            assert!(seen.insert(code.as_str()));
        }
    }
}
