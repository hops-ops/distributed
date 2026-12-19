//! Protocol decisions every store makes the same way.
//!
//! Each function is pure: a store fetches the durable facts it names, calls
//! it, and persists the answer. No store re-derives one of these rules.

use std::ops::ControlFlow;

use super::{
    checked_next, InputOrder, PartitionId, ProjectionCausationEvidenceBatch, ProjectionChange,
    ProjectionChangeCursor, ProjectionChangeRead, ProjectionCommitBatch, ProjectionCommitOutcome,
    ProjectionCommitResult, ProjectionEpoch, ProjectionFailure, ProjectionGeneration,
    ProjectionInputDisposition, ProjectionInputFingerprint, ProjectionModelOwnership,
    ProjectionObservationTarget, ProjectionProtocolError, ProjectionRecordExpectation,
    ProjectionRecordMetadata, ProjectionRecordScope, ProjectorTopologyId, RecordRevision,
    RecordTransition, StreamPosition, TrustedProjectionInput,
};
use crate::projection::ProjectionProgramId;

/// Stored protocol data that contradicts itself. Never caused by a caller.
pub(crate) fn corrupt_storage(message: impl Into<String>) -> ProjectionProtocolError {
    ProjectionProtocolError::StorageCorruption(message.into())
}

pub(crate) fn program_id_for_model(
    ownership: &[ProjectionModelOwnership],
    model: &str,
) -> Option<ProjectionProgramId> {
    ownership
        .iter()
        .find(|declaration| declaration.model == model)
        .and_then(|declaration| declaration.program_id)
}

/// The receipt a partition holds for one applied message id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoredReceipt {
    pub(crate) fingerprint: ProjectionInputFingerprint,
    pub(crate) causation_id: String,
    /// The last change applying the input produced.
    pub(crate) change: ProjectionChangeCursor,
}

/// Fence an input to its partition's active generation and stop state. A
/// partition with no durable state is at the initial generation, not stopped.
pub(crate) fn ensure_active_input(
    input: &TrustedProjectionInput,
    active_generation: ProjectionGeneration,
    stopped_failure_id: Option<&str>,
) -> Result<(), ProjectionProtocolError> {
    if input.generation != active_generation {
        return Err(ProjectionProtocolError::GenerationFenced {
            expected: active_generation.get(),
            actual: input.generation.get(),
        });
    }
    if let Some(failure_id) = stopped_failure_id {
        return Err(ProjectionProtocolError::PartitionStopped {
            failure_id: failure_id.to_string(),
        });
    }
    Ok(())
}

/// Classify an input of the active generation.
///
/// `receipt` is the partition's receipt for the input's message id, `head`
/// the newest position the partition applied from the input's stream, and
/// `pending_retry` the failure a repair of this partition retries first.
///
/// - a receipt makes it a `Duplicate`, whatever generation applied it;
/// - while a repair waits for its retried input, any other input is refused
///   (`PendingRetry`);
/// - otherwise, the retried input included, it is `Late` when older than the
///   head, and `Pending` when there is no head, it is newer, or it is the
///   head's version under another id (a derived occurrence and its parent
///   share a version). A retry never applies an input out of order.
pub(crate) fn classify_input(
    input: &TrustedProjectionInput,
    receipt: Option<&StoredReceipt>,
    head: Option<StreamPosition>,
    pending_retry: Option<&ProjectionFailure>,
) -> Result<ProjectionInputDisposition, ProjectionProtocolError> {
    if let Some(receipt) = receipt {
        if receipt.fingerprint != input.fingerprint || receipt.causation_id != input.causation_id {
            return Err(ProjectionProtocolError::MessageIdReuse {
                message_id: input.message_id.clone(),
            });
        }
        return Ok(ProjectionInputDisposition::Duplicate(
            receipt.change.clone(),
        ));
    }
    if let Some(failure) = pending_retry {
        validate_pending_retry(input, failure)?;
    }
    match (input.version.as_ref(), head) {
        (Some(version), Some(head)) if version.position() < head => {
            Ok(ProjectionInputDisposition::Late { head })
        }
        _ => Ok(ProjectionInputDisposition::Pending),
    }
}

/// Decide whether a commit applies its classified input, or the result it
/// stops with. A late input applies only to a snapshot program, and only
/// when every write it stages is fenced by its own version, so the stored
/// row versions prove each one superseded or newer. A late input of a
/// stream-ordered program, or one that stages an unfenced write, is an error
/// naming both versions, which the runtime records as `out_of_order_input`.
pub(crate) fn commit_step(
    disposition: ProjectionInputDisposition,
    batch: &ProjectionCommitBatch,
) -> Result<ControlFlow<ProjectionCommitResult>, ProjectionProtocolError> {
    match disposition {
        ProjectionInputDisposition::Duplicate(change) => Ok(ControlFlow::Break(
            ProjectionCommitResult::not_applied(ProjectionCommitOutcome::Duplicate, Some(change)),
        )),
        ProjectionInputDisposition::Pending => Ok(ControlFlow::Continue(())),
        ProjectionInputDisposition::Late { .. }
            if batch.order == InputOrder::Snapshot
                && batch.mutations.iter().all(|mutation| {
                    mutation.source_snapshot.is_some()
                        && mutation.source_snapshot.as_ref() == batch.input.version.as_ref()
                }) =>
        {
            Ok(ControlFlow::Continue(()))
        }
        ProjectionInputDisposition::Late { head } => Err(out_of_order(&batch.input, head)),
    }
}

/// A stream-ordered program's late input.
pub(crate) fn out_of_order(
    input: &TrustedProjectionInput,
    head: StreamPosition,
) -> ProjectionProtocolError {
    ProjectionProtocolError::OutOfOrderInput {
        input: input
            .version
            .as_ref()
            .map_or_else(|| "an unversioned input".to_string(), ToString::to_string),
        head,
    }
}

/// The new head of an input's stream once the input applies: the newer of
/// the stored head and the input's position. `None` when nothing changes.
pub(crate) fn advanced_head(
    input: &TrustedProjectionInput,
    head: Option<StreamPosition>,
) -> Option<StreamPosition> {
    let position = input.version.as_ref()?.position();
    match head {
        Some(head) if head >= position => None,
        _ => Some(position),
    }
}

/// After a repair, the new generation accepts first only the input whose
/// failure it retries, matched by message id.
pub(crate) fn validate_pending_retry(
    input: &TrustedProjectionInput,
    pending: &ProjectionFailure,
) -> Result<(), ProjectionProtocolError> {
    if pending.generation.checked_next()? != input.generation {
        return Err(corrupt_storage(format!(
            "pending retry failure generation {} does not precede active generation {}",
            pending.generation.get(),
            input.generation.get()
        )));
    }
    if pending.message_id != input.message_id {
        return Err(ProjectionProtocolError::PendingRetry {
            failure_id: pending.failure_id.clone(),
        });
    }
    if pending.input_fingerprint != input.fingerprint || pending.causation_id != input.causation_id
    {
        return Err(ProjectionProtocolError::MessageIdReuse {
            message_id: input.message_id.clone(),
        });
    }
    Ok(())
}

/// The code of the failure a stream-ordered projector records for an input
/// older than its stream's head.
pub(crate) const OUT_OF_ORDER_INPUT: &str = "out_of_order_input";

/// Decide the repair generation for the failure currently stopping a
/// partition. `failure` is the stored failure named `failure_id`, if any.
///
/// An `out_of_order_input` failure is not repairable: its input is older
/// than its stream's head, so a retry would still be late. Discarding the
/// input ([`plan_discard`]) or rebuilding the read model is the remedy.
pub(crate) fn plan_repair(
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    active_generation: ProjectionGeneration,
    stopped_failure_id: Option<&str>,
    failure_id: &str,
    failure: Option<&ProjectionFailure>,
) -> Result<ProjectionGeneration, ProjectionProtocolError> {
    let failure = stopping_failure(
        topology,
        partition,
        active_generation,
        stopped_failure_id,
        failure_id,
        failure,
    )?;
    if failure.failure_code == OUT_OF_ORDER_INPUT {
        return Err(ProjectionProtocolError::InvalidBatch(format!(
            "projection failure `{failure_id}` is {OUT_OF_ORDER_INPUT}: its input is older than \
             its stream's head and can never apply; discard the input or rebuild the read model \
             instead of repairing"
        )));
    }
    active_generation.checked_next()
}

/// What a discard of a stored failure's input does.
#[derive(Debug)]
pub(crate) enum DiscardPlan {
    /// Record a receipt for this input, as an applied input has, so a
    /// redelivery of it is a duplicate, and resume the partition.
    Discard(Box<TrustedProjectionInput>),
    /// An earlier discard of the input committed: the partition holds its
    /// receipt under the failure's own change. Nothing to write.
    Discarded,
}

/// The input a failure stopped its partition on, as a discard records it.
pub(crate) fn discarded_input(
    failure: &ProjectionFailure,
) -> Result<TrustedProjectionInput, ProjectionProtocolError> {
    TrustedProjectionInput::mint(
        failure.topology.clone(),
        failure.partition.clone(),
        failure.version.clone(),
        failure.input_fingerprint,
        failure.message_id.clone(),
        failure.causation_id.clone(),
        failure.generation,
    )
}

/// Discard the input the stored failure `failure_id` stopped this partition
/// on: the partition resumes without applying it. Its receipt's change is
/// the failure's own, which is how a discard that committed is told apart
/// from an input that applied (`receipt` is the partition's receipt for the
/// failure's message id). Refused, like a repair, unless that failure is the
/// one stopping the partition, or its discard already committed.
pub(crate) fn plan_discard(
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    active_generation: ProjectionGeneration,
    stopped_failure_id: Option<&str>,
    failure_id: &str,
    failure: Option<&ProjectionFailure>,
    receipt: Option<&StoredReceipt>,
) -> Result<DiscardPlan, ProjectionProtocolError> {
    if stopped_failure_id != Some(failure_id) {
        if let (Some(failure), Some(receipt)) = (failure, receipt) {
            if &failure.topology == topology
                && &failure.partition == partition
                && receipt.change == failure.change
                && receipt.fingerprint == failure.input_fingerprint
            {
                return Ok(DiscardPlan::Discarded);
            }
        }
    }
    let failure = stopping_failure(
        topology,
        partition,
        active_generation,
        stopped_failure_id,
        failure_id,
        failure,
    )?;
    if receipt.is_some() {
        return Err(corrupt_storage(format!(
            "stopped failure `{failure_id}` names an input with a receipt"
        )));
    }
    Ok(DiscardPlan::Discard(Box::new(discarded_input(failure)?)))
}

/// The stored failure `failure_id`, checked to be the one stopping this
/// partition under its active generation.
fn stopping_failure<'f>(
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    active_generation: ProjectionGeneration,
    stopped_failure_id: Option<&str>,
    failure_id: &str,
    failure: Option<&'f ProjectionFailure>,
) -> Result<&'f ProjectionFailure, ProjectionProtocolError> {
    match stopped_failure_id {
        Some(stopped) if stopped == failure_id => {}
        Some(stopped) => {
            return Err(ProjectionProtocolError::PartitionStopped {
                failure_id: stopped.to_string(),
            });
        }
        None => {
            return Err(ProjectionProtocolError::InvalidBatch(
                "projection partition is not stopped".into(),
            ));
        }
    }
    let failure = failure.ok_or_else(|| {
        corrupt_storage(format!(
            "stopped projection failure `{failure_id}` is missing"
        ))
    })?;
    if &failure.topology != topology || &failure.partition != partition {
        return Err(ProjectionProtocolError::ScopeMismatch {
            field: "projection repair failure",
        });
    }
    if failure.generation != active_generation {
        return Err(corrupt_storage(format!(
            "stopped failure generation {} differs from active generation {}",
            failure.generation.get(),
            active_generation.get()
        )));
    }
    Ok(failure)
}

/// A record's metadata and its physical row must agree before a mutation:
/// a live record has a row, a tombstone or unknown record has none. A row
/// without metadata in this partition belongs to someone else.
pub(crate) fn validate_physical_row(
    scope: &ProjectionRecordScope,
    current: Option<&ProjectionRecordMetadata>,
    row_exists: bool,
) -> Result<(), ProjectionProtocolError> {
    let live = current.is_some_and(|metadata| !metadata.tombstone);
    match (live, row_exists) {
        (false, true) => Err(ProjectionProtocolError::RecordAlreadyExists {
            model: scope.model().to_string(),
        }),
        (true, false) => Err(ProjectionProtocolError::RecordMissing {
            model: scope.model().to_string(),
        }),
        _ => Ok(()),
    }
}

/// The revision a mutation produces from the record's current metadata, and
/// whether it leaves a tombstone.
pub(crate) fn next_record(
    scope: &ProjectionRecordScope,
    expectation: &ProjectionRecordExpectation,
    kind: RecordTransition,
    current: Option<&ProjectionRecordMetadata>,
    source_snapshot: bool,
) -> Result<(RecordRevision, bool), ProjectionProtocolError> {
    let model = || scope.model().to_string();
    let advanced = |metadata: &ProjectionRecordMetadata| {
        Ok::<_, ProjectionProtocolError>(RecordRevision::new(
            scope.clone(),
            metadata.revision.incarnation(),
            checked_next(metadata.revision.revision(), "record revision")?,
        )?)
    };
    match (expectation, current, kind) {
        (ProjectionRecordExpectation::Missing, None, RecordTransition::Upsert) => {
            Ok((RecordRevision::new(scope.clone(), 1, 1)?, false))
        }
        (ProjectionRecordExpectation::Missing, None, RecordTransition::Delete) => {
            Ok((RecordRevision::new(scope.clone(), 1, 1)?, true))
        }
        (ProjectionRecordExpectation::Missing, Some(metadata), _) if metadata.tombstone => {
            Err(ProjectionProtocolError::RecordTombstoned { model: model() })
        }
        (ProjectionRecordExpectation::Missing, Some(_), _) => {
            Err(ProjectionProtocolError::RecordAlreadyExists { model: model() })
        }
        (ProjectionRecordExpectation::Exact(_), None, _) => {
            Err(ProjectionProtocolError::RecordMissing { model: model() })
        }
        (ProjectionRecordExpectation::Exact(expected), Some(metadata), _) => {
            if expected != &metadata.revision {
                return Err(revision_conflict(expected, &metadata.revision));
            }
            match kind {
                RecordTransition::Upsert if metadata.tombstone => {
                    Err(ProjectionProtocolError::RecordTombstoned { model: model() })
                }
                RecordTransition::Upsert => Ok((advanced(metadata)?, false)),
                RecordTransition::Delete if metadata.tombstone && !source_snapshot => {
                    Err(ProjectionProtocolError::RecordTombstoned { model: model() })
                }
                RecordTransition::Delete => Ok((advanced(metadata)?, true)),
                RecordTransition::Recreate if !metadata.tombstone => {
                    Err(ProjectionProtocolError::RecreateRequiresTombstone { model: model() })
                }
                RecordTransition::Recreate => Ok((
                    RecordRevision::new(
                        scope.clone(),
                        checked_next(metadata.revision.incarnation(), "record incarnation")?,
                        1,
                    )?,
                    false,
                )),
            }
        }
        (_, _, RecordTransition::Recreate) => Err(ProjectionProtocolError::InvalidBatch(
            "delete/recreate requires an exact record expectation".into(),
        )),
    }
}

fn revision_conflict(
    expected: &RecordRevision,
    actual: &RecordRevision,
) -> ProjectionProtocolError {
    ProjectionProtocolError::RecordRevisionConflict {
        model: expected.scope().model().to_string(),
        expected_incarnation: expected.incarnation(),
        expected_revision: expected.revision(),
        actual_incarnation: actual.incarnation(),
        actual_revision: actual.revision(),
    }
}

/// Resolve what an observation confirms: the record revision, and the change
/// that already publishes it when the same commit stages the record.
///
/// `record` is the target's metadata as this commit leaves it: the staged
/// metadata when the batch mutates the scope, the stored metadata otherwise.
/// An existing tombstone can be confirmed only when a source snapshot wrote
/// it, because only that tombstone is authoritative for a late input.
pub(crate) fn resolve_observation(
    target: &ProjectionObservationTarget,
    record: Option<&ProjectionRecordMetadata>,
) -> Result<(Option<RecordRevision>, Option<ProjectionChangeCursor>), ProjectionProtocolError> {
    match target {
        ProjectionObservationTarget::StagedRecord(scope) => {
            let staged = record.ok_or_else(|| {
                ProjectionProtocolError::InvalidBatch(format!(
                    "projection observation references unstaged model `{}`",
                    scope.model()
                ))
            })?;
            Ok((Some(staged.revision.clone()), Some(staged.change.clone())))
        }
        ProjectionObservationTarget::ExistingRecord(expected) => {
            let model = || expected.scope().model().to_string();
            let existing =
                record.ok_or_else(|| ProjectionProtocolError::RecordMissing { model: model() })?;
            if &existing.revision != expected {
                return Err(revision_conflict(expected, &existing.revision));
            }
            if existing.tombstone && existing.source_snapshot.is_none() {
                return Err(ProjectionProtocolError::RecordTombstoned { model: model() });
            }
            Ok((Some(expected.clone()), None))
        }
        ProjectionObservationTarget::Dependency(_) => Ok((None, None)),
    }
}

/// Decide a change read from the partition's durable window, given as
/// `(change epoch, change head, compacted through)`.
///
/// `Break` is the complete answer. `Continue(start)` asks the store for up to
/// `limit` changes after `start`, to be returned through [`change_page`].
#[cfg_attr(not(feature = "graphql"), allow(dead_code))]
pub(crate) fn change_read_window(
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    window: Option<(&ProjectionEpoch, u64, u64)>,
    after: Option<&ProjectionChangeCursor>,
    limit: usize,
) -> Result<ControlFlow<ProjectionChangeRead, u64>, ProjectionProtocolError> {
    let Some((change_epoch, change_head, compacted_through)) = window else {
        return Ok(ControlFlow::Break(match after {
            Some(_) => ProjectionChangeRead::ResetRequired {
                head: None,
                compacted_through: 0,
            },
            None => ProjectionChangeRead::Changes {
                head: None,
                compacted_through: 0,
                changes: Vec::new(),
            },
        }));
    };
    let head = change_log_head(topology, partition, change_epoch, change_head)?;
    let start = match after {
        None if compacted_through == 0 => Some(0),
        None => None,
        // `compacted_through` is the last removed change, so a cursor exactly
        // there resumes at the first retained change.
        Some(cursor)
            if cursor.topology() == topology
                && cursor.projection_partition() == partition
                && cursor.epoch() == change_epoch
                && (compacted_through..=change_head).contains(&cursor.position()) =>
        {
            Some(cursor.position())
        }
        Some(_) => None,
    };
    Ok(match start {
        None => ControlFlow::Break(ProjectionChangeRead::ResetRequired {
            head,
            compacted_through,
        }),
        Some(start) if limit == 0 || start == change_head => {
            ControlFlow::Break(ProjectionChangeRead::Changes {
                head,
                compacted_through,
                changes: Vec::new(),
            })
        }
        Some(start) => ControlFlow::Continue(start),
    })
}

/// Seal the page a store read after `start`. The retained log has no holes,
/// so the page is non-empty and contiguous from `start`.
#[cfg_attr(not(feature = "graphql"), allow(dead_code))]
pub(crate) fn change_page(
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    (change_epoch, change_head, compacted_through): (&ProjectionEpoch, u64, u64),
    start: u64,
    changes: Vec<ProjectionChange>,
) -> Result<ProjectionChangeRead, ProjectionProtocolError> {
    let mut expected = start;
    for change in &changes {
        expected = checked_next(expected, "projection change read")?;
        if change.cursor.position() != expected {
            return Err(corrupt_storage(format!(
                "projection change log expected position {expected} but found {}",
                change.cursor.position()
            )));
        }
    }
    if changes.is_empty() || expected > change_head {
        return Err(corrupt_storage(format!(
            "projection change log does not hold positions {}..={change_head}",
            checked_next(start, "projection change read")?
        )));
    }
    Ok(ProjectionChangeRead::Changes {
        head: change_log_head(topology, partition, change_epoch, change_head)?,
        compacted_through,
        changes,
    })
}

fn change_log_head(
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    change_epoch: &ProjectionEpoch,
    change_head: u64,
) -> Result<Option<ProjectionChangeCursor>, ProjectionProtocolError> {
    if change_head == 0 {
        return Ok(None);
    }
    Ok(Some(ProjectionChangeCursor::new(
        topology.clone(),
        partition.clone(),
        change_epoch.clone(),
        change_head,
    )?))
}

/// The one order causation evidence is returned in: canonical identity bytes,
/// which are the same on every store and independent of database collation.
pub(crate) fn sort_causation_evidence(batch: &mut ProjectionCausationEvidenceBatch) {
    batch.observations.sort_by_cached_key(|observation| {
        let scope = &observation.scope;
        (
            scope.topology().canonical_bytes(),
            scope.projection_partition().canonical_bytes().to_vec(),
            scope.model().to_string(),
            observation.kind.as_storage_str(),
            scope.canonical_key_bytes().to_vec(),
        )
    });
    batch
        .terminal_failure_topologies
        .sort_by_key(ProjectorTopologyId::canonical_bytes);
}
