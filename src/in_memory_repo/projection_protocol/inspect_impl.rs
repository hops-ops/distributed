use super::*;
use crate::projection_protocol::{
    change_page, change_read_window, ProjectionChangeRead, ProjectionProtocolInspect,
    RevisionComparison,
};

impl ProjectionProtocolInspect for InMemoryRepository {
    fn projection_checkpoint<'a>(
        &'a self,
        cursor_scope: &'a ProjectionInputCursor,
        generation: ProjectionGeneration,
    ) -> impl Future<Output = Result<Option<ProjectionCheckpoint>, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let protocol = self
                .projection_protocol
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("projection checkpoint read"))?;
            let Some((input, change)) = protocol
                .inputs
                .get(&InputKey::new(cursor_scope, generation))
            else {
                return Ok(None);
            };
            if matches!(
                cursor_scope.compare_position(&input.cursor),
                RevisionComparison::Incomparable
            ) {
                return Err(ProjectionProtocolError::IncomparableInput);
            }
            Ok(Some(ProjectionCheckpoint::new(
                input.cursor.clone(),
                change.clone(),
                input.gap_free,
            )?))
        }
    }

    fn projection_record<'a>(
        &'a self,
        scope: &'a ProjectionRecordScope,
    ) -> impl Future<Output = Result<Option<ProjectionRecordMetadata>, ProjectionProtocolError>>
           + Send
           + 'a {
        async move {
            let protocol = self
                .projection_protocol
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("projection record read"))?;
            Ok(protocol.records.get(scope).cloned())
        }
    }

    fn projection_observation<'a>(
        &'a self,
        causation_id: &'a str,
        scope: &'a ProjectionRecordScope,
        kind: ProjectionObservationKind,
    ) -> impl Future<Output = Result<Option<ProjectionObservation>, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let protocol = self
                .projection_protocol
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("projection observation read"))?;
            Ok(protocol
                .observations
                .get(&ObservationKey {
                    causation_id: causation_id.to_string(),
                    scope: scope.clone(),
                    kind,
                })
                .cloned())
        }
    }

    fn projection_changes<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        after: Option<&'a ProjectionChangeCursor>,
        limit: usize,
    ) -> impl Future<Output = Result<ProjectionChangeRead, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let protocol = self
                .projection_protocol
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("projection changes read"))?;
            let state = protocol
                .partitions
                .get(&PartitionKey::new(topology, partition));
            let window = state.map(|state| {
                (
                    &state.change_epoch,
                    state.change_head,
                    state.compacted_through,
                )
            });
            let start = match change_read_window(topology, partition, window, after, limit)? {
                std::ops::ControlFlow::Break(read) => return Ok(read),
                std::ops::ControlFlow::Continue(start) => start,
            };
            let (state, window) = state
                .zip(window)
                .expect("a change read past its window decision has a partition");
            let changes = state
                .changes
                .range((std::ops::Bound::Excluded(start), std::ops::Bound::Unbounded))
                .take(limit)
                .map(|(_, change)| change.clone())
                .collect();
            change_page(topology, partition, window, start, changes)
        }
    }

    fn compact_projection_changes<'a>(
        &'a self,
        through: &'a ProjectionChangeCursor,
    ) -> impl Future<Output = Result<u64, ProjectionProtocolError>> + Send + 'a {
        async move {
            let mut protocol = self
                .projection_protocol
                .write()
                .map_err(|_| RepositoryError::LockPoisoned("projection changes compaction"))?;
            let key = PartitionKey::new(through.topology(), through.projection_partition());
            let Some(partition) = protocol.partitions.get(&key) else {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot compact an unknown projection partition".into(),
                ));
            };
            if through.epoch() != &partition.change_epoch {
                return Err(ProjectionProtocolError::ScopeMismatch {
                    field: "projection compaction epoch",
                });
            }
            if through.position() > partition.change_head {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot compact beyond the projection change head".into(),
                ));
            }
            protocol.compact_changes_through(&key, through.position())
        }
    }

    fn projection_failure<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<Option<ProjectionFailure>, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let protocol = self
                .projection_protocol
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("projection failure read"))?;
            Ok(protocol
                .failures
                .get(failure_id)
                .filter(|failure| {
                    failure.input.topology() == topology
                        && failure.input.projection_partition() == partition
                })
                .cloned())
        }
    }
}
