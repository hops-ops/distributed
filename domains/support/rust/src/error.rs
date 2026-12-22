//! Shared toolkit errors.

use distributed::EventRecordError;

/// Domain rejection shared by toolkit aggregates.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ToolkitError {
    #[error("{0}")]
    Rejected(String),
    #[error(transparent)]
    Event(#[from] EventRecordError),
}

impl ToolkitError {
    pub fn rejected(message: impl Into<String>) -> Self {
        Self::Rejected(message.into())
    }
}

pub type ToolkitResult<T> = std::result::Result<T, ToolkitError>;

pub fn require_nonempty(value: &str, field: &str) -> ToolkitResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(ToolkitError::rejected(format!("{field} must not be empty")))
    } else {
        Ok(trimmed.to_string())
    }
}
