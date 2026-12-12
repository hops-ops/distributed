use crate::bus::{Message, MessageKind};
use crate::domain_event::DomainEventOccurrence;
use crate::projection_protocol::{
    CompiledProjectionTopology, PartitionId, ProjectionInputFingerprint, ProjectionProtocolStore,
    StreamVersion, TrustedProjectionInput,
};

use super::super::HandlerError;
use super::errors::{preflight_runtime_state, record_ingress_failure};

/// One projector input: the canonical domain occurrence a delivery carries,
/// checked against its transport envelope.
///
/// Every projector, modeled or closure, consumes exactly this. The occurrence
/// is the authority: its id is the message id, its event name is the
/// message name and its causation is the message's causation.
pub(super) struct ProjectorInput<'a> {
    pub(super) message: &'a Message,
    pub(super) message_id: &'a str,
    pub(super) causation_id: &'a str,
    pub(super) occurrence: DomainEventOccurrence,
}

impl<'a> ProjectorInput<'a> {
    /// Admit `message` as an input of the projector `compiled`.
    ///
    /// A delivery without the kind, message id or causation id a failure
    /// record needs is refused unrecorded
    /// ([`HandlerError::UnqualifiedProjectionDelivery`]): the consumer
    /// retains it and stops. A delivery that can be identified but does not
    /// carry a canonical occurrence agreeing with its envelope is a recorded
    /// ingress failure, and the returned error names its repair handle;
    /// `None` when an operator discarded that input, which settles it.
    pub(super) async fn admit<S: ProjectionProtocolStore>(
        store: &S,
        compiled: &CompiledProjectionTopology,
        message: &'a Message,
        final_attempt: bool,
    ) -> Result<Option<Self>, HandlerError> {
        let unqualified = |reason: &str| {
            HandlerError::UnqualifiedProjectionDelivery(format!(
                "causal projector `{}` {reason}",
                compiled.topology().name()
            ))
        };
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
                record_ingress_failure(
                    store,
                    compiled,
                    message,
                    message_id,
                    causation_id,
                    error,
                    final_attempt,
                )
                .await?;
                return Ok(None);
            }
        };
        Ok(Some(Self {
            message,
            message_id,
            causation_id,
            occurrence,
        }))
    }

    /// Record `error` as this input's ingress failure: the input is
    /// identified, but the projector cannot place it in a partition. `Ok`
    /// when an operator discarded the input, which settles it.
    pub(super) async fn refuse<S: ProjectionProtocolStore>(
        &self,
        store: &S,
        compiled: &CompiledProjectionTopology,
        error: HandlerError,
        final_attempt: bool,
    ) -> Result<(), HandlerError> {
        record_ingress_failure(
            store,
            compiled,
            self.message,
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

impl ProjectorInput<'_> {
    /// Mint this input for `partition` of the projector `compiled`, under the
    /// partition's active generation. Refused with the recorded failure the
    /// partition waits behind, when it is stopped or retries another input.
    pub(super) async fn trusted<S: ProjectionProtocolStore>(
        &self,
        store: &S,
        compiled: &CompiledProjectionTopology,
        partition: PartitionId,
    ) -> Result<TrustedProjectionInput, HandlerError> {
        let version = StreamVersion::from_occurrence(&self.occurrence)?;
        let fingerprint =
            ProjectionInputFingerprint::of_input(&self.message.payload, self.causation_id);
        // Idempotent global ownership bootstrap precedes every partition read
        // and handler invocation. Adapters make repeated exact registration
        // cheap and reject any conflicting owner.
        store
            .register_projection_models(compiled.topology(), compiled.ownership())
            .await?;
        let runtime_state = store
            .projection_partition_runtime_state(compiled.topology(), &partition)
            .await?;
        let generation = preflight_runtime_state(
            runtime_state.as_ref(),
            compiled.topology(),
            fingerprint,
            self.message_id,
            self.causation_id,
        )?;
        Ok(TrustedProjectionInput::mint(
            compiled.topology().clone(),
            partition,
            Some(version),
            fingerprint,
            self.message_id,
            self.causation_id,
            generation,
        )?)
    }
}
