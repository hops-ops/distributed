//! Transport error classification.
//!
//! Transport adapters and the runner that drives them need a shared way
//! to say whether a failure is worth retrying. [`TransportError`] carries that
//! classification so the runner can decide between negative-acknowledging a
//! message for redelivery (retryable) and handing it to the configured
//! [`FailurePolicy`](super::FailurePolicy) (permanent).

use std::error::Error;
use std::fmt;

/// Whether a [`TransportError`] should be retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TransportErrorKind {
    /// A transient failure. The message should be redelivered and retried.
    ///
    /// Unknown outcomes (for example, a publish whose acknowledgement was lost)
    /// are retryable: duplicate delivery is acceptable under at-least-once
    /// semantics, but silently dropping the work is not.
    Retryable,
    /// A deterministic failure. Retrying the same message as-is will not help,
    /// so the runner consults the failure policy (dead-letter, park,
    /// log-and-ack, or stop) instead of redelivering forever.
    Permanent,
}

impl TransportErrorKind {
    /// Whether this kind is retryable.
    pub fn is_retryable(self) -> bool {
        matches!(self, TransportErrorKind::Retryable)
    }

    /// Whether this kind is permanent.
    pub fn is_permanent(self) -> bool {
        matches!(self, TransportErrorKind::Permanent)
    }

    /// `"retryable"` or `"permanent"`.
    pub fn as_str(self) -> &'static str {
        match self {
            TransportErrorKind::Retryable => "retryable",
            TransportErrorKind::Permanent => "permanent",
        }
    }
}

/// An error raised by a transport adapter or runner, classified as retryable or
/// permanent.
///
/// The classification is the contract the runner relies on; the message and
/// optional source are for diagnostics, logging, and dead-letter metadata.
#[derive(Debug)]
pub struct TransportError {
    kind: TransportErrorKind,
    message: String,
    source: Option<Box<dyn Error + Send + Sync>>,
    retain_and_stop: bool,
}

impl TransportError {
    /// Create a retryable transport error.
    pub fn retryable(message: impl Into<String>) -> Self {
        Self {
            kind: TransportErrorKind::Retryable,
            message: message.into(),
            source: None,
            retain_and_stop: false,
        }
    }

    /// Create a permanent transport error.
    pub fn permanent(message: impl Into<String>) -> Self {
        Self {
            kind: TransportErrorKind::Permanent,
            message: message.into(),
            source: None,
            retain_and_stop: false,
        }
    }

    /// Create a transport error with an explicit classification.
    pub fn new(kind: TransportErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source: None,
            retain_and_stop: false,
        }
    }

    /// Attach an underlying source error for diagnostics.
    pub fn with_source(mut self, source: impl Error + Send + Sync + 'static) -> Self {
        self.source = Some(Box::new(source));
        self
    }

    /// Mark a durably recorded terminal delivery that must remain at its exact
    /// source position while the consumer stops for operator repair.
    pub(crate) fn retain_and_stop(mut self) -> Self {
        self.retain_and_stop = true;
        self
    }

    pub(crate) fn should_retain_and_stop(&self) -> bool {
        self.retain_and_stop
    }

    /// The retry classification of this error.
    pub fn kind(&self) -> TransportErrorKind {
        self.kind
    }

    /// Whether this error is retryable.
    pub fn is_retryable(&self) -> bool {
        self.kind.is_retryable()
    }

    /// Whether this error is permanent.
    pub fn is_permanent(&self) -> bool {
        self.kind.is_permanent()
    }

    /// The human-readable message, without the classification prefix.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Build a retryable [`TransportError`] from an operation `context` and the
/// failing error, formatted as `"{context}: {err}"`.
///
/// Transport adapters call this at every fallible step (publish, ack, decode,
/// subscribe) so the redelivery-vs-policy decision and the message format stay
/// consistent across NATS, Kafka, and RabbitMQ.
#[cfg(any(feature = "nats", feature = "kafka", feature = "rabbitmq"))]
pub(crate) fn retryable(context: &str, err: impl fmt::Display) -> TransportError {
    TransportError::retryable(format!("{context}: {err}"))
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "transport error ({}): {}",
            self.kind.as_str(),
            self.message
        )
    }
}

impl Error for TransportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source
            .as_ref()
            .map(|source| source.as_ref() as &(dyn Error + 'static))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retryable_and_permanent_classify_themselves() {
        let retry = TransportError::retryable("connection reset");
        assert!(retry.is_retryable());
        assert!(!retry.is_permanent());
        assert_eq!(retry.kind(), TransportErrorKind::Retryable);

        let permanent = TransportError::permanent("bad payload");
        assert!(permanent.is_permanent());
        assert!(!permanent.is_retryable());
        assert_eq!(permanent.kind(), TransportErrorKind::Permanent);
    }

    #[test]
    fn display_includes_classification_and_message() {
        assert_eq!(
            TransportError::retryable("lease lost").to_string(),
            "transport error (retryable): lease lost"
        );
        assert_eq!(
            TransportError::permanent("decode failed").to_string(),
            "transport error (permanent): decode failed"
        );
    }

    #[test]
    fn with_source_is_exposed_through_error_trait() {
        let inner = std::io::Error::new(std::io::ErrorKind::TimedOut, "timed out");
        let err = TransportError::retryable("publish timed out").with_source(inner);
        assert!(err.source().is_some());
        assert_eq!(err.message(), "publish timed out");
    }
}
