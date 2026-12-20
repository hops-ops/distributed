//! Durable saga-reply correlation for generation participants.
//!
//! A saga command may commit before the work it names has finished. The
//! participant stores the reply token and emits [`SagaReply`] in the same
//! transaction as the later completion or approval.

use std::collections::BTreeMap;

use distributed::microsvc::CausalCommandContext;
use distributed::outbox::OutboxMessage;
use distributed::saga::SagaReply;
use distributed::Aggregate;
use serde::{Deserialize, Serialize};

use crate::clock::rejected;

/// Stored reply token for a saga command that has not settled yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSagaReply {
    /// Saga command id.
    pub command_id: String,
    /// Reply destination and saga headers.
    pub metadata: BTreeMap<String, String>,
}

impl PendingSagaReply {
    /// Capture the saga token from a transport session, if this command was
    /// delivered by a saga.
    pub fn from_context<A>(
        ctx: &CausalCommandContext<'_, A>,
    ) -> Result<Option<Self>, distributed::microsvc::HandlerError>
    where
        A: Aggregate + Send + Sync + 'static,
    {
        match SagaReply::from_session(ctx.session()) {
            Ok(reply) => {
                let mut metadata = BTreeMap::new();
                for (key, value) in ctx.session().variables() {
                    metadata.insert(key.clone(), value.clone());
                }
                Ok(Some(Self {
                    command_id: reply.command_id().to_string(),
                    metadata,
                }))
            }
            Err(_) => Ok(None),
        }
    }

    /// Rebuild the reply builder.
    pub fn reply(&self) -> Result<SagaReply, distributed::microsvc::HandlerError> {
        SagaReply::from_parts(
            &self.command_id,
            self.metadata
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str())),
        )
        .map_err(|error| rejected(error.to_string()))
    }

    /// Successful settlement.
    pub fn succeeded(&self) -> Result<OutboxMessage, distributed::microsvc::HandlerError> {
        self.reply()?
            .succeeded(b"{}".to_vec())
            .map_err(|error| rejected(error.to_string()))
    }

    /// Failed settlement.
    pub fn failed(
        &self,
        reason: &str,
    ) -> Result<OutboxMessage, distributed::microsvc::HandlerError> {
        self.reply()?
            .failed(reason)
            .map_err(|error| rejected(error.to_string()))
    }
}
