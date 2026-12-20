//! Asset registry errors.

use std::fmt;

/// Failure classification for storage and registry operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssetErrorKind {
    /// Bad input or a hash mismatch. Retrying the same input will not help.
    Invalid,
    /// The caller is not allowed to perform the operation.
    Forbidden,
    /// Object storage is unreachable or timed out. Retry later.
    Unavailable,
    /// The requested asset, pack or object is missing.
    NotFound,
}

/// An asset registry error.
#[derive(Debug, Clone)]
pub struct AssetError {
    kind: AssetErrorKind,
    message: String,
}

impl AssetError {
    /// Invalid input or a verification failure.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: AssetErrorKind::Invalid,
            message: message.into(),
        }
    }

    /// Authorization failure.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self {
            kind: AssetErrorKind::Forbidden,
            message: message.into(),
        }
    }

    /// Transient storage failure.
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self {
            kind: AssetErrorKind::Unavailable,
            message: message.into(),
        }
    }

    /// Missing object or record.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            kind: AssetErrorKind::NotFound,
            message: message.into(),
        }
    }

    /// Classification.
    pub fn kind(&self) -> AssetErrorKind {
        self.kind
    }

    /// Diagnostic message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            AssetErrorKind::Invalid => "invalid",
            AssetErrorKind::Forbidden => "forbidden",
            AssetErrorKind::Unavailable => "unavailable",
            AssetErrorKind::NotFound => "not found",
        };
        write!(f, "asset error ({kind}): {}", self.message)
    }
}

impl std::error::Error for AssetError {}
