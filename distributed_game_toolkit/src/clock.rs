//! Host-clock helpers for commands that stamp times.

use std::time::SystemTime;

use distributed::microsvc::{CausalCommandContext, HandlerError};
use distributed::Aggregate;

/// Rejection helper matching `distributed_game` cell handlers.
pub fn rejected(message: impl std::fmt::Display) -> HandlerError {
    HandlerError::Rejected(message.to_string())
}

/// Host clock as Unix milliseconds. Requires [`distributed::schedule::Capability::Clock`].
pub fn now_ms<A>(ctx: &CausalCommandContext<'_, A>) -> Result<u64, HandlerError>
where
    A: Aggregate + Send + Sync + 'static,
{
    ctx.now()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|now| now.as_millis() as u64)
        .map_err(|_| rejected("host clock is before the Unix epoch"))
}
