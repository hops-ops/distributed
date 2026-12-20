//! Shared identity errors.

use distributed::EventRecordError;

/// Domain rejection shared by identity aggregates.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IdentityError {
    #[error("{0}")]
    Rejected(String),
    #[error(transparent)]
    Event(#[from] EventRecordError),
}

impl IdentityError {
    pub fn rejected(message: impl Into<String>) -> Self {
        Self::Rejected(message.into())
    }
}

pub type IdentityResult<T> = std::result::Result<T, IdentityError>;

pub fn require_nonempty(value: &str, field: &str) -> IdentityResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Err(IdentityError::rejected(format!(
            "{field} must not be empty"
        )))
    } else {
        Ok(trimmed.to_string())
    }
}
