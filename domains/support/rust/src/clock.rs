//! Host-clock helpers for commands that stamp times.

use distributed::microsvc::{CausalCommandContext, HandlerError};
use distributed::Aggregate;

/// Convert a domain rejection into a handler error.
pub fn rejected(message: impl std::fmt::Display) -> HandlerError {
    HandlerError::Rejected(message.to_string())
}

/// Host clock as Unix milliseconds. Requires [`distributed::schedule::Capability::Clock`].
pub fn now_ms<A>(ctx: &CausalCommandContext<'_, A>) -> Result<u64, HandlerError>
where
    A: Aggregate + Send + Sync + 'static,
{
    crate::time::unix_ms(ctx.now()?)
        .map(|ms| ms as u64)
        .map_err(rejected)
}
