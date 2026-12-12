use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::Value;

use crate::bus::{Message, TransportErrorKind};
use crate::dead_letters::DeadLetter;
use crate::microsvc::dead_letters::ErasedDeadLetterStore;
use crate::projection_protocol::{
    out_of_order, CompiledProjectionTopology, InputOrder, ProjectionCommitBatch,
    ProjectionGeneration, ProjectionInputDisposition, ProjectionModelOwnership,
    ProjectionProtocolError, ProjectionProtocolStore, ProjectionWorkspace, ProjectorTopologyId,
    TrustedProjectionInput, OUT_OF_ORDER_INPUT,
};

use super::super::dependencies::CausalProjectionRouteDependencies;
use super::super::HandlerError;
use super::context::{unavailable_workspace, CausalProjectorContext};
use super::errors::{
    handle_projector_error, projection_error_is_retryable, record_terminal_protocol_failure,
    terminal_recorded,
};
use super::handle::ProjectionRepairHandle;
use super::input::ProjectorInput;
use super::registration::ProjectorHandlerFn;
#[cfg(feature = "graphql")]
use super::registration::{ModeledProjection, ModeledProjectorHandlerFn};

pub(in crate::microsvc) type ProjectorDispatchFuture<'a> =
    Pin<Box<dyn Future<Output = Result<(), HandlerError>> + Send + 'a>>;
pub(in crate::microsvc) type ProjectorRepairFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<ProjectionGeneration>, HandlerError>> + Send + 'a>>;
pub(in crate::microsvc) type ProjectorRepairLookupFuture<'a> =
    Pin<Box<dyn Future<Output = Result<bool, HandlerError>> + Send + 'a>>;
pub(in crate::microsvc) type ProjectorStoppedFuture<'a> = Pin<
    Box<
        dyn Future<Output = Result<Vec<(ProjectionRepairHandle, String)>, HandlerError>>
            + Send
            + 'a,
    >,
>;

pub(in crate::microsvc) type ProjectorDiscardFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Option<String>, HandlerError>> + Send + 'a>>;

/// Where a projector records the input an operator discards: the service's
/// dead-letter store, as a dead letter of the projector's own consumer.
pub(in crate::microsvc) struct DiscardedInputRecord<'a> {
    pub(in crate::microsvc) records: &'a dyn ErasedDeadLetterStore,
    /// The consumer group with the projector's scope, as the runner names
    /// it in a dead letter.
    pub(in crate::microsvc) consumer: String,
    /// The projector's consumer scope.
    pub(in crate::microsvc) subscriber: String,
}

/// Discard the input that the failure `handle` names stopped a partition of
/// `compiled` on, if `store` holds that failure for this topology. Returns
/// the id of the dead letter the input is recorded as.
///
/// No input is passed over unrecorded: the delivered message is written as
/// a dead letter first, its reason naming the failure (for an
/// `out_of_order_input`, both versions), and only then does the store record
/// the input's receipt and resume the partition, in one transaction. The
/// dead letter is marked discarded last. Nothing is recorded unless the
/// failure still stops its partition, or its discard already committed.
///
/// Running the discard again finishes one that stopped part-way: before the
/// store step it records the same dead letter again (its id is the
/// failure's) and resumes the partition; after it, the store reports the
/// discard done and the dead letter is marked discarded.
async fn discard_stopped_input<S: ProjectionProtocolStore>(
    store: &S,
    compiled: &CompiledProjectionTopology,
    handle: &ProjectionRepairHandle,
    record: &DiscardedInputRecord<'_>,
) -> Result<Option<String>, HandlerError> {
    let Some(location) = store
        .projection_failure_location(handle.failure_id())
        .await?
    else {
        return Ok(None);
    };
    if &location.topology != compiled.topology() {
        return Ok(None);
    }
    let failure = store
        .projection_failure(&location.topology, &location.partition, handle.failure_id())
        .await?
        .ok_or_else(|| {
            ProjectionProtocolError::StorageCorruption(format!(
                "located projection failure `{handle}` is missing"
            ))
        })?;
    let message = failure.input_message.clone().ok_or_else(|| {
        ProjectionProtocolError::InvalidBatch(format!(
            "projection failure `{handle}` was recorded without its message, so its input \
             cannot be discarded; repair it or rebuild the read model"
        ))
    })?;
    let id = format!("projection-discard:{}", failure.failure_id);
    let stopping = store
        .stopped_projection_failures(compiled.topology())
        .await?
        .iter()
        .any(|stopped| stopped.failure_id == failure.failure_id);
    if !stopping {
        // Refused unless an earlier discard of it committed, whose dead
        // letter that discard recorded first.
        store
            .discard_projection_input(&location.topology, &location.partition, handle.failure_id())
            .await?;
        record.records.discard(&id).await?;
        return Ok(Some(id));
    }
    let dead = DeadLetter {
        message,
        reason: format!(
            "discarded by an operator: projection `{}` stopped on it with {}: {}",
            compiled.topology().name(),
            failure.failure_code,
            String::from_utf8_lossy(&failure.failure_bytes),
        ),
        consumer: record.consumer.clone(),
        subscriber: Some(record.subscriber.clone()),
        error_kind: TransportErrorKind::Permanent,
        // The failure does not count deliveries; it took at least one.
        attempts: 1,
        failed_at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            }),
    };
    record.records.record(&id, &dead).await?;
    store
        .register_projection_models(compiled.topology(), compiled.ownership())
        .await?;
    store
        .discard_projection_input(&location.topology, &location.partition, handle.failure_id())
        .await?;
    record.records.discard(&id).await?;
    Ok(Some(id))
}

/// The repair handle and failure code of each failure stopping `topology`
/// in `store`.
async fn stopped_failures<S: ProjectionProtocolStore>(
    store: &S,
    topology: &ProjectorTopologyId,
) -> Result<Vec<(ProjectionRepairHandle, String)>, HandlerError> {
    Ok(store
        .stopped_projection_failures(topology)
        .await?
        .into_iter()
        .map(|stopped| {
            (
                ProjectionRepairHandle::for_failure(stopped.failure_id),
                stopped.failure_code,
            )
        })
        .collect())
}

/// Whether the projector runs on `input`: not when it is applied already. A
/// late input runs in a snapshot program, whose rows prove it superseded; in
/// a stream-ordered one it is the recorded failure `out_of_order_input`.
async fn runs_on<S: ProjectionProtocolStore>(
    store: &S,
    message: &Message,
    input: &TrustedProjectionInput,
    order: InputOrder,
    final_attempt: bool,
) -> Result<bool, HandlerError> {
    match store.projection_input_disposition(input).await? {
        ProjectionInputDisposition::Pending => Ok(true),
        ProjectionInputDisposition::Duplicate(_) => Ok(false),
        ProjectionInputDisposition::Late { .. } if order == InputOrder::Snapshot => Ok(true),
        ProjectionInputDisposition::Late { head } => record_terminal_protocol_failure(
            store,
            message,
            input.clone(),
            OUT_OF_ORDER_INPUT,
            out_of_order(input, head),
            final_attempt,
        )
        .await
        .map(|()| false),
    }
}

/// Commit `batch`, recording a terminal failure of `failure_input` under
/// `code` when the commit cannot apply and redelivery will not change that.
async fn commit<S: ProjectionProtocolStore>(
    store: &S,
    message: &Message,
    batch: ProjectionCommitBatch,
    failure_input: TrustedProjectionInput,
    code: &'static str,
    final_attempt: bool,
) -> Result<(), HandlerError> {
    match store.commit_projection(batch).await {
        Ok(_) => Ok(()),
        Err(ProjectionProtocolError::PartitionStopped { failure_id }) => {
            Err(terminal_recorded(&failure_input.topology, failure_id))
        }
        Err(error) if projection_error_is_retryable(&error) => Err(error.into()),
        Err(error) => {
            let code = if matches!(error, ProjectionProtocolError::OutOfOrderInput { .. }) {
                OUT_OF_ORDER_INPUT
            } else {
                code
            };
            record_terminal_protocol_failure(
                store,
                message,
                failure_input,
                code,
                error,
                final_attempt,
            )
            .await
        }
    }
}

pub(in crate::microsvc) trait ErasedProjectorHandler<D>: Send + Sync {
    fn dispatch<'a>(
        &'a self,
        dependencies: &'a D,
        message: &'a Message,
        final_attempt: bool,
    ) -> ProjectorDispatchFuture<'a>;

    fn compiled(&self) -> &CompiledProjectionTopology;

    /// Whether the projector folds each stream in its order: it then needs
    /// a bus that delivers in order ([`MessageRouter::ordered`]). A snapshot
    /// projector takes any order.
    ///
    /// [`MessageRouter::ordered`]: crate::bus::MessageRouter::ordered
    fn stream_ordered(&self) -> bool;

    fn bootstrap<'a>(&'a self, dependencies: &'a D) -> ProjectorDispatchFuture<'a>;

    fn repair<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
    ) -> ProjectorRepairFuture<'a>;

    fn locates_failure<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
    ) -> ProjectorRepairLookupFuture<'a>;

    /// Discard the input the failure `handle` names stopped this projector
    /// on, recording it in `record`; `None` when the failure is not this
    /// projector's.
    fn discard<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
        record: &'a DiscardedInputRecord<'a>,
    ) -> ProjectorDiscardFuture<'a>;

    /// The failures stopping this projector's partitions now.
    fn stopped<'a>(&'a self, dependencies: &'a D) -> ProjectorStoppedFuture<'a>;
}

#[derive(Clone)]
pub(in crate::microsvc) struct ProjectorRegistration {
    pub(in crate::microsvc) topology: ProjectorTopologyId,
    pub(in crate::microsvc) ownership: Vec<ProjectionModelOwnership>,
    /// The event names the projector consumes.
    pub(in crate::microsvc) events: Vec<String>,
    /// See [`ErasedProjectorHandler::stream_ordered`].
    pub(in crate::microsvc) stream_ordered: bool,
}

pub(super) struct RegisteredProjector<I> {
    pub(super) compiled: CompiledProjectionTopology,
    pub(super) handle: Arc<ProjectorHandlerFn<I>>,
}

#[cfg(feature = "graphql")]
pub(in crate::microsvc) struct RegisteredModeledProjector {
    pub(in crate::microsvc) compiled: CompiledProjectionTopology,
    pub(in crate::microsvc) executor: crate::projection::lower::ProjectionServerExecutorDescriptor,
    pub(in crate::microsvc) handle: Option<Arc<ModeledProjectorHandlerFn>>,
}

#[cfg(feature = "graphql")]
impl<D> ErasedProjectorHandler<D> for RegisteredModeledProjector
where
    D: CausalProjectionRouteDependencies + Send + Sync + 'static,
{
    fn compiled(&self) -> &CompiledProjectionTopology {
        &self.compiled
    }

    fn stream_ordered(&self) -> bool {
        !self.executor.source_snapshots()
    }

    fn bootstrap<'a>(&'a self, dependencies: &'a D) -> ProjectorDispatchFuture<'a> {
        Box::pin(async move {
            dependencies
                .__causal_projection_store()
                .register_projection_models(self.compiled.topology(), self.compiled.ownership())
                .await?;
            Ok(())
        })
    }

    fn repair<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
    ) -> ProjectorRepairFuture<'a> {
        Box::pin(async move {
            let store = dependencies.__causal_projection_store();
            let Some(location) = store
                .projection_failure_location(handle.failure_id())
                .await?
            else {
                return Ok(None);
            };
            if &location.topology != self.compiled.topology() {
                return Ok(None);
            }
            store
                .register_projection_models(self.compiled.topology(), self.compiled.ownership())
                .await?;
            let generation = store
                .repair_projection(&location.topology, &location.partition, handle.failure_id())
                .await?;
            Ok(Some(generation))
        })
    }

    fn discard<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
        record: &'a DiscardedInputRecord<'a>,
    ) -> ProjectorDiscardFuture<'a> {
        Box::pin(discard_stopped_input(
            dependencies.__causal_projection_store(),
            &self.compiled,
            handle,
            record,
        ))
    }

    fn locates_failure<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
    ) -> ProjectorRepairLookupFuture<'a> {
        Box::pin(async move {
            let location = dependencies
                .__causal_projection_store()
                .projection_failure_location(handle.failure_id())
                .await?;
            Ok(location
                .as_ref()
                .is_some_and(|location| &location.topology == self.compiled.topology()))
        })
    }

    fn stopped<'a>(&'a self, dependencies: &'a D) -> ProjectorStoppedFuture<'a> {
        Box::pin(stopped_failures(
            dependencies.__causal_projection_store(),
            self.compiled.topology(),
        ))
    }

    fn dispatch<'a>(
        &'a self,
        dependencies: &'a D,
        message: &'a Message,
        final_attempt: bool,
    ) -> ProjectorDispatchFuture<'a> {
        Box::pin(async move {
            let store = dependencies.__causal_projection_store();
            let Some(input) =
                ProjectorInput::admit(store, &self.compiled, message, final_attempt).await?
            else {
                return Ok(());
            };
            let occurrence = &input.occurrence;
            if !self.executor.matches(occurrence) {
                // Name-based transports may fan one event name to descriptors
                // with distinct versions/schemas. A well-formed occurrence
                // outside this exact selector set is not this projector's.
                return Ok(());
            }
            let lowered = match self.executor.plan(occurrence) {
                Ok(lowered) => lowered,
                Err(error) => {
                    return input
                        .refuse(
                            store,
                            &self.compiled,
                            HandlerError::Other(Box::new(error)),
                            final_attempt,
                        )
                        .await
                }
            };
            let order = if lowered.resolved.source_snapshots() {
                InputOrder::Snapshot
            } else {
                InputOrder::Stream
            };
            let partition_value =
                crate::projection::executor::resolved_partition_json(lowered.resolved.partition())?;
            let projection_partition = self
                .compiled
                .codec()
                .encode_partition(partition_value.as_ref())
                .map_err(|error| {
                    ProjectionProtocolError::InvalidBatch(format!(
                        "modeled causal projector partition could not be encoded: {error}"
                    ))
                })?;
            let trusted = input
                .trusted(store, &self.compiled, projection_partition)
                .await?;
            if !runs_on(store, message, &trusted, order, final_attempt).await? {
                return Ok(());
            }
            let failure_input = trusted.clone();
            let workspace = ProjectionWorkspace::new_with_program_id(
                self.compiled.codec(),
                partition_value,
                trusted,
                Some(self.executor.program_id),
            )?
            .with_order(order);
            let (context, workspace) =
                CausalProjectorContext::new(message, D::Store::clone(store), workspace);
            if let Some(handle) = &self.handle {
                let (projection, applied) =
                    ModeledProjection::new(self.executor.program_id, lowered);
                if let Err(error) = handle(context, projection).await {
                    return handle_projector_error(
                        store,
                        message,
                        failure_input,
                        "modeled_handler",
                        error,
                        final_attempt,
                    )
                    .await;
                }
                if !applied.load(std::sync::atomic::Ordering::Acquire) {
                    return handle_projector_error(
                        store,
                        message,
                        failure_input,
                        "modeled_handler",
                        HandlerError::Rejected(
                            "modeled projector handler returned without applying its projection"
                                .into(),
                        ),
                        final_attempt,
                    )
                    .await;
                }
            } else if let Err(error) = context.apply_portable(lowered).await {
                return handle_projector_error(
                    store,
                    message,
                    failure_input,
                    "modeled_apply",
                    error,
                    final_attempt,
                )
                .await;
            }
            let workspace = workspace
                .lock()
                .map_err(|_| unavailable_workspace("seal modeled projection batch"))?
                .take()
                .ok_or_else(|| unavailable_workspace("seal modeled projection batch"))?;
            let batch = match workspace.into_batch() {
                Ok(batch) => batch,
                Err(error) => {
                    return record_terminal_protocol_failure(
                        store,
                        message,
                        failure_input,
                        "modeled_workspace_seal",
                        error,
                        final_attempt,
                    )
                    .await
                }
            };
            commit(
                store,
                message,
                batch,
                failure_input,
                "modeled_commit_projection",
                final_attempt,
            )
            .await
        })
    }
}

impl<D, I> ErasedProjectorHandler<D> for RegisteredProjector<I>
where
    D: CausalProjectionRouteDependencies + Send + Sync + 'static,
    I: serde::de::DeserializeOwned + Send + 'static,
{
    fn compiled(&self) -> &CompiledProjectionTopology {
        &self.compiled
    }

    /// A closure projector's inputs are stream-ordered.
    fn stream_ordered(&self) -> bool {
        true
    }

    fn bootstrap<'a>(&'a self, dependencies: &'a D) -> ProjectorDispatchFuture<'a> {
        Box::pin(async move {
            dependencies
                .__causal_projection_store()
                .register_projection_models(self.compiled.topology(), self.compiled.ownership())
                .await?;
            Ok(())
        })
    }

    fn repair<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
    ) -> ProjectorRepairFuture<'a> {
        Box::pin(async move {
            let store = dependencies.__causal_projection_store();
            let Some(location) = store
                .projection_failure_location(handle.failure_id())
                .await?
            else {
                return Ok(None);
            };
            if &location.topology != self.compiled.topology() {
                return Ok(None);
            }
            store
                .register_projection_models(self.compiled.topology(), self.compiled.ownership())
                .await?;
            let generation = store
                .repair_projection(&location.topology, &location.partition, handle.failure_id())
                .await?;
            Ok(Some(generation))
        })
    }

    fn discard<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
        record: &'a DiscardedInputRecord<'a>,
    ) -> ProjectorDiscardFuture<'a> {
        Box::pin(discard_stopped_input(
            dependencies.__causal_projection_store(),
            &self.compiled,
            handle,
            record,
        ))
    }

    fn locates_failure<'a>(
        &'a self,
        dependencies: &'a D,
        handle: &'a ProjectionRepairHandle,
    ) -> ProjectorRepairLookupFuture<'a> {
        Box::pin(async move {
            let location = dependencies
                .__causal_projection_store()
                .projection_failure_location(handle.failure_id())
                .await?;
            Ok(location
                .as_ref()
                .is_some_and(|location| &location.topology == self.compiled.topology()))
        })
    }

    fn stopped<'a>(&'a self, dependencies: &'a D) -> ProjectorStoppedFuture<'a> {
        Box::pin(stopped_failures(
            dependencies.__causal_projection_store(),
            self.compiled.topology(),
        ))
    }

    fn dispatch<'a>(
        &'a self,
        dependencies: &'a D,
        message: &'a Message,
        final_attempt: bool,
    ) -> ProjectorDispatchFuture<'a> {
        Box::pin(async move {
            let store = dependencies.__causal_projection_store();
            let Some(input) =
                ProjectorInput::admit(store, &self.compiled, message, final_attempt).await?
            else {
                return Ok(());
            };
            // The handler's input is the occurrence's body; a partition path
            // reads the body too.
            let body = match input.occurrence.decode_body::<Value>() {
                Ok(body) => body,
                Err(error) => {
                    return input
                        .refuse(
                            store,
                            &self.compiled,
                            HandlerError::DecodeFailed(error.to_string()),
                            final_attempt,
                        )
                        .await
                }
            };
            let partition_value = match self.compiled.partition().resolve(&body) {
                Ok(partition) => partition,
                Err(error) => {
                    return input
                        .refuse(store, &self.compiled, error.into(), final_attempt)
                        .await
                }
            };
            let projection_partition = self
                .compiled
                .codec()
                .encode_partition(partition_value.as_ref())
                .map_err(|error| {
                    ProjectionProtocolError::InvalidBatch(format!(
                        "causal projector partition could not be encoded: {error}"
                    ))
                })?;
            let trusted = input
                .trusted(store, &self.compiled, projection_partition)
                .await?;
            // A closure handler folds its inputs in stream order.
            if !runs_on(store, message, &trusted, InputOrder::Stream, final_attempt).await? {
                return Ok(());
            }
            let failure_input = trusted.clone();
            let typed = match serde_json::from_value::<I>(body) {
                Ok(typed) => typed,
                Err(error) => {
                    return handle_projector_error(
                        store,
                        message,
                        failure_input,
                        "typed_decode",
                        HandlerError::from(error),
                        final_attempt,
                    )
                    .await
                }
            };
            let workspace =
                ProjectionWorkspace::new(self.compiled.codec(), partition_value, trusted)?;
            let (context, workspace) =
                CausalProjectorContext::new(message, D::Store::clone(store), workspace);
            if let Err(error) = (self.handle)(context, typed).await {
                return handle_projector_error(
                    store,
                    message,
                    failure_input,
                    "handler_error",
                    error,
                    final_attempt,
                )
                .await;
            }
            let workspace = workspace
                .lock()
                .map_err(|_| unavailable_workspace("seal projection batch"))?
                .take()
                .ok_or_else(|| unavailable_workspace("seal projection batch"))?;
            let batch = match workspace.into_batch() {
                Ok(batch) => batch,
                Err(error) => {
                    return record_terminal_protocol_failure(
                        store,
                        message,
                        failure_input,
                        "workspace_seal",
                        error,
                        final_attempt,
                    )
                    .await
                }
            };
            commit(
                store,
                message,
                batch,
                failure_input,
                "commit_projection",
                final_attempt,
            )
            .await
        })
    }
}
