use super::*;
use crate::projection_protocol::ProjectionProtocolInspect;

impl<DB> ProjectionProtocolInspect for SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    for<'c> &'c Pool<DB>: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    fn projection_checkpoint<'a>(
        &'a self,
        cursor_scope: &'a ProjectionInputCursor,
        generation: ProjectionGeneration,
    ) -> impl Future<Output = Result<Option<ProjectionCheckpoint>, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let probe = TrustedProjectionInput {
                cursor: cursor_scope.clone(),
                fingerprint: ProjectionInputFingerprint::from_digest([0; 32]),
                message_id: String::new(),
                causation_id: String::new(),
                generation,
                gap_free: false,
            };
            let mut tx = self.pool().begin().await.map_err(|error| {
                protocol_storage_error::<DB>("begin projection checkpoint read", error)
            })?;
            let Some(stored) = current_input_cursor_in_tx(&mut tx, &probe).await? else {
                return Ok(None);
            };
            // The head is read after the checkpoint it bounds: a commit landing
            // between the two reads can only move the head forward.
            let Some(state) = load_partition_in_tx(
                &mut tx,
                cursor_scope.topology(),
                cursor_scope.projection_partition(),
            )
            .await?
            else {
                return Err(corrupt_storage(
                    "projection checkpoint exists without partition state",
                ));
            };
            verify_stored_change(&state, &stored.change)?;
            if stored.source_epoch != *cursor_scope.epoch() {
                return Err(ProjectionProtocolError::IncomparableInput);
            }
            Ok(Some(checkpoint_from_stored(
                cursor_scope,
                stored.source_epoch,
                stored.source_position,
                stored.change,
                stored.gap_free,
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
            let Some(state) =
                load_partition(self.pool(), scope.topology(), scope.projection_partition()).await?
            else {
                return Ok(None);
            };
            let mut tx = self.pool().begin().await.map_err(|error| {
                protocol_storage_error::<DB>("begin projection record read", error)
            })?;
            Ok(record_in_tx(&mut tx, scope, &state.change_epoch)
                .await?
                .map(|record| record.metadata))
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
            let Some(state) =
                load_partition(self.pool(), scope.topology(), scope.projection_partition()).await?
            else {
                return Ok(None);
            };
            let mut tx = self.pool().begin().await.map_err(|error| {
                protocol_storage_error::<DB>("begin projection observation read", error)
            })?;
            observation_in_tx(&mut tx, causation_id, scope, kind, &state.change_epoch).await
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
        let topology = topology.clone();
        let partition = partition.clone();
        let after = after.cloned();
        async move {
            read_projection_changes_in_snapshot(
                self.pool(),
                topology,
                partition,
                after,
                limit,
                std::future::ready(()),
            )
            .await
        }
    }

    fn compact_projection_changes<'a>(
        &'a self,
        through: &'a ProjectionChangeCursor,
    ) -> impl Future<Output = Result<u64, ProjectionProtocolError>> + Send + 'a {
        async move {
            let topology = through.topology();
            let partition = through.projection_partition();
            let mut tx = self.pool().begin().await.map_err(|error| {
                protocol_storage_error::<DB>("begin projection change compaction", error)
            })?;
            let Some(state) = lock_existing_partition_in_tx(&mut tx, topology, partition).await?
            else {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot compact an unknown projection partition".into(),
                ));
            };
            if through.epoch() != &state.change_epoch {
                return Err(ProjectionProtocolError::ScopeMismatch {
                    field: "projection compaction epoch",
                });
            }
            if through.position() > state.change_head {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot compact beyond the projection change head".into(),
                ));
            }
            if through.position() <= state.compacted_through {
                return Ok(state.compacted_through);
            }
            let topology_hash = topology.digest();
            let partition_hash = partition.digest();
            let through_position =
                to_i64::<DB>(through.position(), "projection compaction position")?;
            let mut exact =
                QueryBuilder::<DB>::new("SELECT 1 FROM projection_changes WHERE topology_hash = ");
            exact.push_bind(topology_hash.as_slice());
            exact.push(" AND partition_hash = ");
            exact.push_bind(partition_hash.as_slice());
            exact.push(" AND change_epoch = ");
            exact.push_bind(state.change_epoch.as_str());
            exact.push(" AND change_position = ");
            exact.push_bind(through_position);
            exact.push(" LIMIT 1");
            if exact
                .build()
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("verify projection compaction cursor", error)
                })?
                .is_none()
            {
                return Err(corrupt_storage(format!(
                    "projection compaction cursor {} is missing",
                    through.position()
                )));
            }

            let mut delete =
                QueryBuilder::<DB>::new("DELETE FROM projection_changes WHERE topology_hash = ");
            delete.push_bind(topology_hash.as_slice());
            delete.push(" AND partition_hash = ");
            delete.push_bind(partition_hash.as_slice());
            delete.push(" AND change_epoch = ");
            delete.push_bind(state.change_epoch.as_str());
            delete.push(" AND change_position <= ");
            delete.push_bind(through_position);
            let result = delete.build().execute(&mut *tx).await.map_err(|error| {
                protocol_storage_error::<DB>("compact projection changes", error)
            })?;
            let expected_removed = through.position() - state.compacted_through;
            if DB::rows_affected(&result) != expected_removed {
                return Err(corrupt_storage(format!(
                    "projection compaction expected to remove {expected_removed} changes but removed {}",
                    DB::rows_affected(&result)
                )));
            }

            let mut watermark =
                QueryBuilder::<DB>::new("UPDATE projection_partitions SET compacted_through = ");
            watermark.push_bind(through_position);
            watermark.push(" WHERE topology_hash = ");
            watermark.push_bind(topology_hash.as_slice());
            watermark.push(" AND partition_hash = ");
            watermark.push_bind(partition_hash.as_slice());
            let result = watermark.build().execute(&mut *tx).await.map_err(|error| {
                protocol_storage_error::<DB>("advance projection compaction watermark", error)
            })?;
            if DB::rows_affected(&result) != 1 {
                return Err(corrupt_storage(
                    "projection partition disappeared during compaction",
                ));
            }
            tx.commit().await.map_err(|error| {
                protocol_storage_error::<DB>("commit projection change compaction", error)
            })?;
            Ok(through.position())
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
            let Some(state) = load_partition(self.pool(), topology, partition).await? else {
                return Ok(None);
            };
            let mut tx = self.pool().begin().await.map_err(|error| {
                protocol_storage_error::<DB>("begin projection failure read", error)
            })?;
            Ok(failure_in_tx(
                &mut tx,
                topology,
                partition,
                failure_id,
                &state.change_epoch,
            )
            .await?
            .map(|stored| stored.failure))
        }
    }
}

fn checkpoint_from_stored(
    cursor_scope: &ProjectionInputCursor,
    source_epoch: ProjectionEpoch,
    source_position: u64,
    change: ProjectionChangeCursor,
    gap_free: bool,
) -> Result<ProjectionCheckpoint, ProjectionProtocolError> {
    ProjectionCheckpoint::new(
        ProjectionInputCursor::new(
            cursor_scope.topology().clone(),
            cursor_scope.projection_partition().clone(),
            cursor_scope.source().clone(),
            source_epoch,
            source_position,
        )?,
        change,
        gap_free,
    )
    .map_err(ProjectionProtocolError::from)
}
