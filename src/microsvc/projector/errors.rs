use sha2::{Digest, Sha256};

use crate::bus::Message;
use crate::projection_protocol::{
    CompiledProjectionTopology, PartitionId, ProjectionFailureBatch, ProjectionGeneration,
    ProjectionInputDisposition, ProjectionInputFingerprint, ProjectionPartitionRuntimeState,
    ProjectionProtocolError, ProjectionProtocolStore, ProjectorTopologyId, TrustedProjectionInput,
};

use super::super::HandlerError;
use super::handle::ProjectionRepairHandle;

/// Record `error` as the ingress failure of a delivery the projector could
/// not place in a partition. An error, the input not applied, unless an
/// operator discarded this input already: then the ingress partition holds
/// its receipt and the delivery is settled (`Ok`), as a duplicate is.
pub(super) async fn record_ingress_failure<S>(
    store: &S,
    compiled: &CompiledProjectionTopology,
    message: &Message,
    message_id: &str,
    causation_id: &str,
    error: HandlerError,
    final_attempt: bool,
) -> Result<(), HandlerError>
where
    S: ProjectionProtocolStore,
{
    let input = ingress_input(store, compiled, message, message_id, causation_id).await?;
    if let ProjectionInputDisposition::Duplicate(_) =
        store.projection_input_disposition(&input).await?
    {
        return Ok(());
    }
    handle_projector_error(
        store,
        message,
        input,
        "ingress_partition",
        error,
        final_attempt,
    )
    .await
}

/// The trusted input an ingress failure is recorded against, in the
/// projector's dedicated ingress-failure partition. It has no stream
/// version: its occurrence is what could not be read.
async fn ingress_input<S>(
    store: &S,
    compiled: &CompiledProjectionTopology,
    message: &Message,
    message_id: &str,
    causation_id: &str,
) -> Result<TrustedProjectionInput, HandlerError>
where
    S: ProjectionProtocolStore,
{
    let partition =
        PartitionId::new(b"distributed.projection.ingress-failure-partition.v1\0".to_vec())
            .map_err(ProjectionProtocolError::from)?;
    let fingerprint = ProjectionInputFingerprint::of_input(&message.payload, causation_id);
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
        message_id,
        causation_id,
    )?;
    Ok(TrustedProjectionInput::mint(
        compiled.topology().clone(),
        partition,
        None,
        fingerprint,
        message_id,
        causation_id,
        generation,
    )?)
}

/// The generation an input of a partition in `state` runs under, or the
/// recorded failure it waits behind: the one stopping the partition, or the
/// one a repair retries first, matched by message id.
pub(super) fn preflight_runtime_state(
    state: Option<&ProjectionPartitionRuntimeState>,
    topology: &ProjectorTopologyId,
    fingerprint: ProjectionInputFingerprint,
    message_id: &str,
    causation_id: &str,
) -> Result<ProjectionGeneration, HandlerError> {
    let Some(state) = state else {
        return Ok(ProjectionGeneration::initial());
    };
    if let Some(failure_id) = &state.stopped_failure_id {
        return Err(terminal_recorded(topology, failure_id.clone()));
    }
    if let Some(pending) = &state.pending_retry {
        if pending.message_id != message_id
            || pending.input_fingerprint != fingerprint
            || pending.causation_id != causation_id
        {
            return Err(terminal_recorded(topology, pending.failure_id.clone()));
        }
    }
    Ok(state.active_generation)
}

/// Record `error` as the terminal failure of `input`, unless it is retryable
/// and this is not the delivery's `final_attempt`: then it is returned for
/// the consumer to redeliver. A retryable failure on the final attempt is
/// recorded like a permanent one, so the projector stops on its input
/// instead of the input being given up on and passed. `Ok` only when the
/// input turns out to be processed already (an operator discarded it while
/// this delivery ran): it is settled like a duplicate.
pub(super) async fn handle_projector_error<S>(
    store: &S,
    message: &Message,
    input: TrustedProjectionInput,
    code: &'static str,
    error: HandlerError,
    final_attempt: bool,
) -> Result<(), HandlerError>
where
    S: ProjectionProtocolStore,
{
    if error.is_projection_retryable() && !final_attempt {
        return Err(error);
    }
    let detail = error.to_string();
    record_terminal_failure(store, message, input, code, detail.as_bytes()).await
}

pub(super) async fn record_terminal_protocol_failure<S>(
    store: &S,
    message: &Message,
    input: TrustedProjectionInput,
    code: &'static str,
    error: ProjectionProtocolError,
    final_attempt: bool,
) -> Result<(), HandlerError>
where
    S: ProjectionProtocolStore,
{
    if let ProjectionProtocolError::PartitionStopped { failure_id } = error {
        return Err(terminal_recorded(&input.topology, failure_id));
    }
    if projection_error_is_retryable(&error) && !final_attempt {
        return Err(error.into());
    }
    let detail = error.to_string();
    record_terminal_failure(store, message, input, code, detail.as_bytes()).await
}

async fn record_terminal_failure<S>(
    store: &S,
    message: &Message,
    input: TrustedProjectionInput,
    code: &'static str,
    detail: &[u8],
) -> Result<(), HandlerError>
where
    S: ProjectionProtocolStore,
{
    const MAX_FAILURE_DETAIL_BYTES: usize = 1024 * 1024;

    let failure_id = deterministic_failure_id(&input);
    let topology = input.topology.clone();
    let detail = if detail.len() > MAX_FAILURE_DETAIL_BYTES {
        &detail[..MAX_FAILURE_DETAIL_BYTES]
    } else {
        detail
    };
    let batch =
        ProjectionFailureBatch::new(input.clone(), failure_id.clone(), code, detail.to_vec())?
            .with_input_message(message.clone());
    match store.record_projection_failure(batch).await {
        Ok(_) => Err(terminal_recorded(&topology, failure_id)),
        // Another worker can durably stop this partition between our preflight
        // and failure write. Stopping behind that failure is the same required
        // outcome as observing it in preflight.
        Err(ProjectionProtocolError::PartitionStopped { failure_id }) => {
            Err(terminal_recorded(&topology, failure_id))
        }
        // An operator discarded this very input since the delivery's
        // preflight: its failure id is taken and its receipt is stored. The
        // input is settled, as a redelivery of it would be.
        Err(error) => match store.projection_input_disposition(&input).await {
            Ok(ProjectionInputDisposition::Duplicate(_)) => Ok(()),
            _ => Err(error.into()),
        },
    }
}

pub(super) fn terminal_recorded(
    topology: &ProjectorTopologyId,
    failure_id: String,
) -> HandlerError {
    HandlerError::ProjectionTerminalRecorded {
        projection: topology.name().to_owned(),
        repair: ProjectionRepairHandle::for_failure(failure_id),
    }
}

/// The failure id of `input` in its generation: its partition and message
/// id, so every delivery of one input fails under one id.
fn deterministic_failure_id(input: &TrustedProjectionInput) -> String {
    let mut digest = Sha256::new();
    digest.update(b"distributed.causal-projector.failure-id.v2\0");
    for part in [
        input.topology.canonical_bytes().as_slice(),
        input.partition.canonical_bytes(),
        input.message_id.as_bytes(),
    ] {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part);
    }
    digest.update(input.generation.get().to_be_bytes());
    crate::hex_lower(&digest.finalize())
}

pub(in crate::microsvc) fn projection_error_is_retryable(error: &ProjectionProtocolError) -> bool {
    use crate::lock::RetryClass;
    use crate::table::TableStoreError;

    match error {
        ProjectionProtocolError::Repository(error) => error.is_retryable(),
        ProjectionProtocolError::Table(TableStoreError::ConcurrencyConflict { .. })
        | ProjectionProtocolError::Table(TableStoreError::NotFound { .. })
        | ProjectionProtocolError::RecordRevisionConflict { .. }
        | ProjectionProtocolError::GenerationFenced { .. }
        // The retried input may simply not have been redelivered yet.
        | ProjectionProtocolError::PendingRetry { .. } => true,
        ProjectionProtocolError::Table(TableStoreError::BackendStorage { retryable, .. }) => {
            *retryable
        }
        ProjectionProtocolError::Table(TableStoreError::Lock(error)) => {
            error.kind() == RetryClass::Retryable
        }
        ProjectionProtocolError::Validation(_)
        | ProjectionProtocolError::Table(_)
        | ProjectionProtocolError::InvalidBatch(_)
        // Redelivery reads the same damaged storage; a repair has to change it.
        | ProjectionProtocolError::StorageCorruption(_)
        | ProjectionProtocolError::ScopeMismatch { .. }
        | ProjectionProtocolError::OutOfOrderInput { .. }
        | ProjectionProtocolError::MessageIdReuse { .. }
        | ProjectionProtocolError::PartitionStopped { .. }
        | ProjectionProtocolError::RecordMissing { .. }
        | ProjectionProtocolError::RecordAlreadyExists { .. }
        | ProjectionProtocolError::RecordTombstoned { .. }
        | ProjectionProtocolError::RecreateRequiresTombstone { .. }
        | ProjectionProtocolError::CausalWriteRequired { .. }
        | ProjectionProtocolError::PositionOverflow { .. } => false,
    }
}
