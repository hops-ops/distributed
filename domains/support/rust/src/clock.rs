//! Host-clock helpers for commands that stamp times.

use distributed::microsvc::{CausalCommandContext, HandlerError};
use distributed::saga::SagaReply;
use distributed::Aggregate;
use serde::Serialize;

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

/// Stage a saga reply when this command was delivered by a saga.
pub fn saga_reply_message<A, T>(
    ctx: &CausalCommandContext<'_, A>,
    state: &T,
    failure: Option<String>,
) -> Result<Option<distributed::outbox::OutboxMessage>, HandlerError>
where
    A: Aggregate + Send + Sync + 'static,
    T: Serialize,
{
    let Ok(reply) = SagaReply::from_session(ctx.session()) else {
        return Ok(None);
    };
    let message = match failure {
        Some(reason) => reply.failed(reason),
        None => reply.succeeded(serde_json::to_vec(state).map_err(rejected)?),
    }
    .map_err(|e| rejected(e.to_string()))?;
    Ok(Some(message))
}
