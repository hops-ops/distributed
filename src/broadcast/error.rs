//! Errors from channel authorization, subscribe, and the wire protocol.

use std::fmt;

/// Failure authorizing, subscribing, or decoding a broadcast frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BroadcastError {
    /// The channel name is empty, too long, or uses a reserved character.
    InvalidChannel(String),
    /// The caller is not allowed to subscribe to this channel.
    Denied {
        /// Channel the caller asked for.
        channel: String,
        /// Why the authorizer refused.
        reason: String,
    },
    /// A client frame was not valid JSON or missed a required field.
    InvalidFrame(String),
    /// The hub has no route or history for an operation that needs one.
    UnknownChannel(String),
    /// The hub is already holding [`crate::broadcast::DEFAULT_MAX_CHANNELS`] channels.
    TooManyChannels,
    /// This connection already holds the per-connection subscription cap.
    TooManySubscriptions,
}

impl BroadcastError {
    /// HTTP status for this error at the WebSocket/SSE edge.
    pub fn status_code(&self) -> u16 {
        match self {
            Self::InvalidChannel(_) | Self::InvalidFrame(_) => 400,
            Self::Denied { .. } => 403,
            Self::UnknownChannel(_) => 404,
            Self::TooManyChannels | Self::TooManySubscriptions => 429,
        }
    }
}

impl fmt::Display for BroadcastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidChannel(reason) => write!(f, "invalid channel: {reason}"),
            Self::Denied { channel, reason } => {
                write!(f, "subscription to `{channel}` denied: {reason}")
            }
            Self::InvalidFrame(reason) => write!(f, "invalid frame: {reason}"),
            Self::UnknownChannel(channel) => write!(f, "unknown channel `{channel}`"),
            Self::TooManyChannels => write!(f, "hub channel limit reached"),
            Self::TooManySubscriptions => write!(f, "connection subscription limit reached"),
        }
    }
}

impl std::error::Error for BroadcastError {}
