//! MCP server, authentication and dispatch errors.

use distributed::microsvc::CausalDispatchError;

/// Failure while building or serving an [`crate::McpServer`].
#[derive(Debug, thiserror::Error)]
pub enum McpError {
    /// The builder was given an invalid registration.
    #[error("{0}")]
    Invalid(String),
    /// The caller could not be authenticated.
    #[error("unauthorized")]
    Unauthorized,
    /// The caller is authenticated but lacks the required permission.
    #[error("forbidden")]
    Forbidden,
    /// JSON-RPC parse failure.
    #[error("parse error")]
    Parse,
    /// JSON-RPC request is malformed.
    #[error("{0}")]
    InvalidRequest(String),
    /// Unknown JSON-RPC method.
    #[error("method not found")]
    MethodNotFound,
    /// Method parameters are missing or the wrong shape.
    #[error("{0}")]
    InvalidParams(String),
    /// Named tool or resource is not registered, or is hidden from this caller
    /// after the permission check already ran.
    #[error("{0}")]
    NotFound(String),
    /// Command, query or resource handler failed.
    #[error("{0}")]
    Failed(String),
}

impl McpError {
    /// JSON-RPC error code for this failure.
    pub fn jsonrpc_code(&self) -> i64 {
        match self {
            Self::Parse => -32700,
            Self::InvalidRequest(_) => -32600,
            Self::MethodNotFound => -32601,
            Self::InvalidParams(_) => -32602,
            Self::Unauthorized => -32001,
            Self::Forbidden => -32003,
            Self::NotFound(_) => -32004,
            Self::Invalid(_) | Self::Failed(_) => -32000,
        }
    }

    /// Map a command-host failure onto an MCP error without leaking internals.
    pub fn from_dispatch(error: CausalDispatchError) -> Self {
        match error {
            CausalDispatchError::Unauthorized => Self::Unauthorized,
            CausalDispatchError::Forbidden => Self::Forbidden,
            other => Self::Failed(other.client_message()),
        }
    }
}

/// Authentication failure at the MCP edge.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum McpAuthError {
    /// No credential was presented.
    #[error("missing credential")]
    Missing,
    /// The credential was present but not accepted.
    #[error("invalid credential")]
    Invalid,
    /// The credential mapped to a principal that cannot dispatch commands.
    #[error("{0}")]
    Principal(String),
}
