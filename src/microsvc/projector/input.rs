use crate::bus::{Message, MessageKind, OrderedDelivery};
use crate::domain_event::DomainEventOccurrence;
use crate::projection_protocol::{CompiledProjectionTopology, ProjectionProtocolStore};

use super::super::HandlerError;
use super::errors::record_ingress_failure;

/// One projector input: the canonical domain occurrence a delivery carries,
/// checked against its transport envelope.
///
/// Every projector, modeled or closure, consumes exactly this. The occurrence
/// is the authority: its id is the message id, its event name is the
/// message name and its causation is the message's causation.
pub(super) struct ProjectorInput<'a> {
    pub(super) message: &'a Message,
    pub(super) ordered: &'a OrderedDelivery,
    pub(super) message_id: &'a str,
    pub(super) causation_id: &'a str,
    pub(super) occurrence: DomainEventOccurrence,
}

impl<'a> ProjectorInput<'a> {
    /// Admit `message` as an input of the projector `compiled`.
    ///
    /// A delivery without the ordering evidence, kind, message id or causation
    /// id a failure record needs is refused unrecorded
    /// ([`HandlerError::UnqualifiedProjectionDelivery`]): the consumer
    /// retains it and stops. A delivery that can be identified but does not
    /// carry a canonical occurrence agreeing with its envelope is a recorded
    /// ingress failure, and the returned error names its repair handle.
    pub(super) async fn admit<S: ProjectionProtocolStore>(
        store: &S,
        compiled: &CompiledProjectionTopology,
        message: &'a Message,
        ordered: Option<&'a OrderedDelivery>,
        final_attempt: bool,
    ) -> Result<Self, HandlerError> {
        let unqualified = |reason: &str| {
            HandlerError::UnqualifiedProjectionDelivery(format!(
                "causal projector `{}` {reason}",
                compiled.topology().name()
            ))
        };
        let ordered = ordered
            .ok_or_else(|| unqualified("requires adapter-authenticated ordered delivery"))?;
        if message.kind != MessageKind::Event {
            return Err(unqualified("accepts only event deliveries"));
        }
        let message_id = message
            .id()
            .ok_or_else(|| unqualified("delivery is missing a stable message ID"))?;
        let causation_id = message
            .causation_id()
            .ok_or_else(|| unqualified("delivery is missing a causation ID"))?;
        let occurrence = match occurrence_of(message, message_id, causation_id) {
            Ok(occurrence) => occurrence,
            Err(error) => {
                return Err(record_ingress_failure(
                    store,
                    compiled,
                    message,
                    ordered,
                    message_id,
                    causation_id,
                    error,
                    final_attempt,
                )
                .await)
            }
        };
        Ok(Self {
            message,
            ordered,
            message_id,
            causation_id,
            occurrence,
        })
    }

    /// Record `error` as this input's ingress failure: the input is
    /// identified, but the projector cannot place it in a partition.
    pub(super) async fn refuse<S: ProjectionProtocolStore>(
        &self,
        store: &S,
        compiled: &CompiledProjectionTopology,
        error: HandlerError,
        final_attempt: bool,
    ) -> HandlerError {
        record_ingress_failure(
            store,
            compiled,
            self.message,
            self.ordered,
            self.message_id,
            self.causation_id,
            error,
            final_attempt,
        )
        .await
    }
}

/// The canonical occurrence in `message`'s payload, if it is one and it
/// agrees with the envelope. The same bytes never decode, so a failure here
/// is deterministic.
pub(super) fn occurrence_of(
    message: &Message,
    message_id: &str,
    causation_id: &str,
) -> Result<DomainEventOccurrence, HandlerError> {
    let occurrence =
        DomainEventOccurrence::from_canonical_bytes(&message.payload).map_err(|error| {
            HandlerError::DecodeFailed(format!("domain occurrence could not be decoded: {error}"))
        })?;
    let disagreement = if occurrence.id() != message_id {
        Some("its id is not the message id")
    } else if occurrence.descriptor().name != message.name {
        Some("its event name is not the message name")
    } else if occurrence.causation_id() != Some(causation_id) {
        Some("its causation id is not the message's")
    } else {
        None
    };
    match disagreement {
        None => Ok(occurrence),
        Some(reason) => Err(HandlerError::DecodeFailed(format!(
            "domain occurrence differs from its transport envelope: {reason}"
        ))),
    }
}
