//! Commerce domain errors.

use distributed::EventRecordError;

/// Domain rejection shared by commerce aggregates and workflows.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommerceError {
    /// The command or webhook was rejected by a domain invariant.
    #[error("{0}")]
    Rejected(String),
    /// The actor is not allowed to act on this tenant.
    #[error("{0}")]
    Forbidden(String),
    /// Event recording failed.
    #[error(transparent)]
    Event(#[from] EventRecordError),
}

impl CommerceError {
    /// Build a rejected-command error.
    pub fn rejected(message: impl Into<String>) -> Self {
        Self::Rejected(message.into())
    }

    /// Build an authorization error.
    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::Forbidden(message.into())
    }
}

/// Result alias for commerce operations.
pub type CommerceResult<T> = std::result::Result<T, CommerceError>;

/// Trim `value` and reject it when empty.
pub fn require_nonempty(value: &str, field: &str) -> CommerceResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(CommerceError::rejected(format!(
            "{field} must not be empty"
        )))
    } else {
        Ok(trimmed.to_string())
    }
}
