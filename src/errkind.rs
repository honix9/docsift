//! Canonical error categories persisted to `files.error_kind`.

use std::fmt;

/// Stable error categories defined by the product specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// Filesystem read, permission, or device I/O error.
    Io,
    /// Malformed or unreadable file format error.
    Parse,
    /// Operation or extractor subprocess exceeded its deadline.
    Timeout,
    /// Binary, oversized, or unconfigured file format.
    Unsupported,
    /// Unexpected crash or internal invariant violation.
    Internal,
}

impl ErrorKind {
    /// Returns the canonical lowercase database representation of this error kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Io => "io",
            Self::Parse => "parse",
            Self::Timeout => "timeout",
            Self::Unsupported => "unsupported",
            Self::Internal => "internal",
        }
    }
}

/// Structured application error pairing an [`ErrorKind`] with a readable message.
#[derive(Debug)]
pub struct AppError {
    /// Machine-readable error category.
    pub kind: ErrorKind,
    /// Human-readable description of the failure.
    pub message: String,
    source: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl AppError {
    /// Constructs a classified error without an underlying source error.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source: None,
        }
    }

    /// Constructs a classified error wrapping an underlying source error.
    pub fn with_source(
        kind: ErrorKind,
        message: impl Into<String>,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            source: Some(Box::new(source)),
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.source {
            Some(src) => write!(f, "{}: {}: {}", self.kind.as_str(), self.message, src),
            None => write!(f, "{}: {}", self.kind.as_str(), self.message),
        }
    }
}

impl std::error::Error for AppError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source
            .as_deref()
            .map(|err| err as &(dyn std::error::Error + 'static))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn classified_error_roundtrip() {
        let io_err = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "access denied");
        let err = AppError::with_source(ErrorKind::Io, "open file failed", io_err);

        assert_eq!(err.kind.as_str(), "io");
        assert!(err.source().is_some());
        assert!(err.to_string().contains("io: open file failed"));
        assert_eq!(ErrorKind::Unsupported.as_str(), "unsupported");
    }
}
