use super::*;

#[expect(
    clippy::too_many_arguments,
    reason = "the persisted change record keeps each protocol identity and optional evidence field explicit"
)]
pub(super) fn allocate_change(
    state: &mut PartitionState,
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    kind: ProjectionChangeKind,
    causation_id: String,
    observation_kind: Option<ProjectionObservationKind>,
    scope: Option<ProjectionRecordScope>,
    revision: Option<RecordRevision>,
    failure_id: Option<String>,
    program_id: Option<ProjectionProgramId>,
) -> Result<ProjectionChange, ProjectionProtocolError> {
    state.change_head = checked_next(state.change_head, "projection change")?;
    Ok(ProjectionChange {
        cursor: ProjectionChangeCursor::new(
            topology.clone(),
            partition.clone(),
            state.change_epoch.clone(),
            state.change_head,
        )?,
        kind,
        causation_id,
        observation_kind,
        scope,
        revision,
        failure_id,
        program_id,
    })
}

pub(super) fn decode_source_snapshot(
    value: Option<String>,
) -> Result<Option<crate::projection_protocol::StreamVersion>, ProjectionProtocolError> {
    value
        .map(|value| {
            if value.len() > 16384 {
                return Err(corrupt_storage(
                    "source snapshot exceeds bounded metadata size",
                ));
            }
            let snapshot: crate::projection_protocol::StreamVersion = serde_json::from_str(&value)
                .map_err(|error| corrupt_storage(format!("decode source snapshot: {error}")))?;
            snapshot
                .validate_stored()
                .map_err(|error| corrupt_storage(error.to_string()))?;
            Ok(snapshot)
        })
        .transpose()
}

/// The columns [`SqlxRepository::decode_failure_row`] reads.
const FAILURE_COLUMNS: &str = "failure_id, message_id, input_hash, causation_id, \
     generation, stream_version, failure_code, failure_bytes, failure_hash, change_epoch, \
     change_position, input_message, input_payload";

impl<DB> SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    /// Bind each declared model to its table in this partition.
    ///
    /// The partition's existing bindings are one statement; the caller holds the
    /// partition lock, so nothing else adds one meanwhile.
    pub(super) async fn ensure_partition_ownership_in_tx(
        tx: &mut Transaction<'_, DB>,
        verified: &VerifiedRegistrations,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        ownership: &[ProjectionModelOwnership],
    ) -> Result<(), ProjectionProtocolError> {
        let mut bound_query = QueryBuilder::<DB>::new(
            "SELECT model_name, table_name FROM projection_model_ownership",
        );
        push_partition_filter(&mut bound_query, topology, partition);
        let mut bound = Vec::new();
        for row in bound_query
            .build()
            .fetch_all(&mut **tx)
            .await
            .map_err(|error| {
                protocol_storage_error::<DB>("load projection model ownership", error)
            })?
        {
            let model: String = row.field("model_name", "decode projection model ownership")?;
            let table: String = row.field("table_name", "decode projection table ownership")?;
            bound.push((model, table));
        }

        for declaration in ownership {
            Self::verify_registered_model_in_tx(tx, verified, topology, declaration).await?;
            if let Some((_, table)) = bound.iter().find(|(model, _)| model == &declaration.model) {
                if table != &declaration.table {
                    return Err(ProjectionProtocolError::InvalidBatch(format!(
                        "projection model `{}` is already bound to table `{table}`",
                        declaration.model
                    )));
                }
                continue;
            }
            if let Some((model, _)) = bound.iter().find(|(_, table)| table == &declaration.table) {
                return Err(ProjectionProtocolError::InvalidBatch(format!(
                    "projection table `{}` is already bound to model `{model}`",
                    declaration.table
                )));
            }

            let mut insert = QueryBuilder::<DB>::new(
                "INSERT INTO projection_model_ownership \
             (topology_hash, partition_hash, model_name, table_name) VALUES (",
            );
            push_partition_values(&mut insert, topology, partition);
            insert.push(", ");
            insert.push_bind(declaration.model.as_str());
            insert.push(", ");
            insert.push_bind(declaration.table.as_str());
            insert.push(") ON CONFLICT (topology_hash, partition_hash, model_name) DO NOTHING");
            let result = insert.build().execute(&mut **tx).await.map_err(|error| {
                protocol_storage_error::<DB>("insert projection model ownership", error)
            })?;
            if DB::rows_affected(&result) != 1 {
                return Err(corrupt_storage(
                    "projection ownership changed while its partition lock was held",
                ));
            }
            bound.push((declaration.model.clone(), declaration.table.clone()));
        }
        Ok(())
    }

    /// The topology registered `declaration`'s model for its table.
    async fn verify_registered_model_in_tx(
        tx: &mut Transaction<'_, DB>,
        verified: &VerifiedRegistrations,
        topology: &ProjectorTopologyId,
        declaration: &ProjectionModelOwnership,
    ) -> Result<(), ProjectionProtocolError> {
        if verified.contains(topology, Some(declaration)) {
            return Ok(());
        }
        let topology_hash = topology.digest();
        let mut registered = QueryBuilder::<DB>::new(
            "SELECT topology_bytes, table_name FROM projection_registered_models \
         WHERE topology_hash = ",
        );
        registered.push_bind(topology_hash.as_slice());
        registered.push(" AND model_name = ");
        registered.push_bind(declaration.model.as_str());
        let Some(row) = registered
            .build()
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| {
                protocol_storage_error::<DB>("verify causal projection registration", error)
            })?
        else {
            return Err(ProjectionProtocolError::InvalidBatch(format!(
                "projection model `{}` was not registered before projector traffic",
                declaration.model
            )));
        };
        let registered_topology: Vec<u8> =
            row.field("topology_bytes", "decode causal projection registration")?;
        verify_bytes(
            &registered_topology,
            &topology.canonical_bytes(),
            "registered projector topology",
        )?;
        let registered_table: String =
            row.field("table_name", "decode causal projection registration")?;
        if registered_table != declaration.table {
            return Err(ProjectionProtocolError::InvalidBatch(format!(
                "projection model `{}` was registered for table `{registered_table}`, not `{}`",
                declaration.model, declaration.table
            )));
        }
        verified.insert(topology, Some(declaration));
        Ok(())
    }

    pub(super) async fn verify_registered_topology_in_tx(
        tx: &mut Transaction<'_, DB>,
        verified: &VerifiedRegistrations,
        topology: &ProjectorTopologyId,
    ) -> Result<(), ProjectionProtocolError> {
        if verified.contains(topology, None) {
            return Ok(());
        }
        let topology_hash = topology.digest();
        let mut builder = QueryBuilder::<DB>::new(
            "SELECT topology_bytes FROM projection_registered_models WHERE topology_hash = ",
        );
        builder.push_bind(topology_hash.as_slice());
        builder.push(" LIMIT 1");
        let Some(row) = builder
            .build()
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| {
                protocol_storage_error::<DB>("verify registered projector topology", error)
            })?
        else {
            return Err(ProjectionProtocolError::InvalidBatch(format!(
                "projector topology `{}` has no registered model set",
                topology.name()
            )));
        };
        let topology_bytes: Vec<u8> =
            row.field("topology_bytes", "decode registered projector topology")?;
        verify_bytes(
            &topology_bytes,
            &topology.canonical_bytes(),
            "registered projector topology",
        )?;
        verified.insert(topology, None);
        Ok(())
    }

    /// The stored record rows of `scopes`, keyed by model and key digest.
    ///
    /// One statement per bind-limit chunk. Every scope belongs to `topology` and
    /// `partition`; rows are decoded by [`Self::decode_record_row`] where each is used.
    pub(super) async fn record_rows_in_tx(
        tx: &mut Transaction<'_, DB>,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        scopes: &[&ProjectionRecordScope],
    ) -> Result<HashMap<(String, Vec<u8>), DB::Row>, ProjectionProtocolError> {
        let mut rows = HashMap::with_capacity(scopes.len());
        for chunk in scopes.chunks((DB::MAX_BIND_PARAMS - 2) / 2) {
            let mut builder = QueryBuilder::<DB>::new(
            "SELECT model_name, canonical_key_bytes, canonical_key_hash, incarnation, revision, \
             tombstone, change_epoch, change_position, source_snapshot \
             FROM projection_records",
        );
            push_partition_filter(&mut builder, topology, partition);
            builder.push(" AND (model_name, canonical_key_hash) IN (");
            builder.push_values(chunk, |mut key, scope| {
                key.push_bind(scope.model());
                key.push_bind(scope.key_digest().as_slice());
            });
            builder.push(")");
            for row in builder
                .build()
                .fetch_all(&mut **tx)
                .await
                .map_err(|error| protocol_storage_error::<DB>("load projection record", error))?
            {
                let model: String = row.field("model_name", "decode projection record model")?;
                let key_hash: Vec<u8> =
                    row.field("canonical_key_hash", "decode projection record key hash")?;
                rows.insert((model, key_hash), row);
            }
        }
        Ok(rows)
    }

    /// The row [`Self::record_rows_in_tx`] loaded for `scope`, decoded and verified.
    pub(super) fn stored_record(
        rows: &HashMap<(String, Vec<u8>), DB::Row>,
        scope: &ProjectionRecordScope,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<Option<StoredRecord>, ProjectionProtocolError> {
        rows.get(&(scope.model().to_string(), scope.key_digest().to_vec()))
            .map(|row| Self::decode_record_row(row, scope, expected_change_epoch))
            .transpose()
    }

    pub(super) async fn record_in_tx(
        tx: &mut Transaction<'_, DB>,
        scope: &ProjectionRecordScope,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<Option<StoredRecord>, ProjectionProtocolError> {
        let rows =
            Self::record_rows_in_tx(tx, scope.topology(), scope.projection_partition(), &[scope])
                .await?;
        Self::stored_record(&rows, scope, expected_change_epoch)
    }

    pub(super) fn decode_record_row(
        row: &DB::Row,
        scope: &ProjectionRecordScope,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<StoredRecord, ProjectionProtocolError> {
        let key_bytes: Vec<u8> =
            row.field("canonical_key_bytes", "decode projection record key bytes")?;
        let stored_key_hash: Vec<u8> =
            row.field("canonical_key_hash", "decode projection record key hash")?;
        verify_bytes(
            &key_bytes,
            scope.canonical_key_bytes(),
            "projection record key",
        )?;
        verify_digest(
            &stored_key_hash,
            scope.key_digest(),
            "projection record key",
        )?;
        let incarnation = from_i64::<DB>(
            row.field("incarnation", "decode record incarnation")?,
            "record incarnation",
        )?;
        let revision = from_i64::<DB>(
            row.field("revision", "decode record revision")?,
            "record revision",
        )?;
        let tombstone_value: i64 = row.field("tombstone", "decode record tombstone")?;
        let tombstone = match tombstone_value {
            0 => false,
            1 => true,
            value => {
                return Err(corrupt_storage(format!(
                    "record tombstone contains invalid value {value}"
                )))
            }
        };
        let change_epoch: String = row.field("change_epoch", "decode record change epoch")?;
        let change_epoch = ProjectionEpoch::new(change_epoch)?;
        if &change_epoch != expected_change_epoch {
            return Err(corrupt_storage(
                "projection record change epoch differs from its partition",
            ));
        }
        let change_position = from_i64::<DB>(
            row.field("change_position", "decode record change position")?,
            "record change position",
        )?;
        Ok(StoredRecord {
            metadata: ProjectionRecordMetadata {
                source_snapshot: decode_source_snapshot(
                    row.field("source_snapshot", "decode source snapshot")?,
                )?,
                revision: RecordRevision::new(scope.clone(), incarnation, revision)?,
                tombstone,
                change: ProjectionChangeCursor::new(
                    scope.topology().clone(),
                    scope.projection_partition().clone(),
                    change_epoch,
                    change_position,
                )?,
            },
        })
    }

    /// Append `changes`, one statement per bind-limit chunk.
    pub(super) async fn insert_changes_in_tx(
        tx: &mut Transaction<'_, DB>,
        changes: &[ProjectionChange],
    ) -> Result<(), ProjectionProtocolError> {
        for chunk in changes.chunks(DB::MAX_BIND_PARAMS / 14) {
            let mut builder = QueryBuilder::<DB>::new(
                "INSERT INTO projection_changes \
             (topology_hash, partition_hash, change_epoch, change_position, change_kind, \
             causation_id, model_name, scope_kind, canonical_key_bytes, canonical_key_hash, \
             incarnation, revision, failure_id, program_id) VALUES ",
            );
            for (index, change) in chunk.iter().enumerate() {
                let cursor = &change.cursor;
                let position = to_i64::<DB>(cursor.position(), "projection change position")?;
                builder.push(if index == 0 { "(" } else { ", (" });
                push_partition_values(
                    &mut builder,
                    cursor.topology(),
                    cursor.projection_partition(),
                );
                builder.push(", ");
                builder.push_bind(cursor.epoch().as_str());
                builder.push(", ");
                builder.push_bind(position);
                builder.push(", ");
                builder.push_bind(change.kind.as_storage_str());
                builder.push(", ");
                builder.push_bind(change.causation_id.as_str());
                builder.push(", ");
                if let Some(scope) = &change.scope {
                    builder.push_bind(scope.model());
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(kind) = change.observation_kind {
                    builder.push_bind(kind.as_storage_str());
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(scope) = &change.scope {
                    builder.push_bind(scope.canonical_key_bytes());
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(scope) = &change.scope {
                    let key_hash = scope.key_digest();
                    builder.push_bind(key_hash.as_slice());
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(revision) = &change.revision {
                    builder.push_bind(to_i64::<DB>(
                        revision.incarnation(),
                        "projection record incarnation",
                    )?);
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(revision) = &change.revision {
                    builder.push_bind(to_i64::<DB>(
                        revision.revision(),
                        "projection record revision",
                    )?);
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(failure_id) = &change.failure_id {
                    builder.push_bind(failure_id.as_str());
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                let program_id_value = change.program_id.map(|program_id| program_id.to_string());
                if let Some(program_id) = program_id_value.as_deref() {
                    builder.push_bind(program_id);
                } else {
                    builder.push("NULL");
                }
                builder.push(")");
            }
            builder
                .build()
                .execute(&mut **tx)
                .await
                .map_err(|error| protocol_storage_error::<DB>("append projection change", error))?;
        }
        Ok(())
    }

    /// Store `records`, one statement per bind-limit chunk. No scope repeats.
    pub(super) async fn upsert_records_in_tx(
        tx: &mut Transaction<'_, DB>,
        records: &[ProjectionRecordMetadata],
    ) -> Result<(), ProjectionProtocolError> {
        for chunk in records.chunks(DB::MAX_BIND_PARAMS / 11) {
            let mut builder = QueryBuilder::<DB>::new(
                "INSERT INTO projection_records \
             (topology_hash, partition_hash, model_name, canonical_key_bytes, canonical_key_hash, \
             incarnation, revision, tombstone, change_epoch, change_position, source_snapshot) \
             VALUES ",
            );
            for (index, metadata) in chunk.iter().enumerate() {
                let scope = metadata.revision.scope();
                let key_hash = scope.key_digest();
                builder.push(if index == 0 { "(" } else { ", (" });
                push_partition_values(&mut builder, scope.topology(), scope.projection_partition());
                builder.push(", ");
                builder.push_bind(scope.model());
                builder.push(", ");
                builder.push_bind(scope.canonical_key_bytes());
                builder.push(", ");
                builder.push_bind(key_hash.as_slice());
                builder.push(", ");
                builder.push_bind(to_i64::<DB>(
                    metadata.revision.incarnation(),
                    "projection record incarnation",
                )?);
                builder.push(", ");
                builder.push_bind(to_i64::<DB>(
                    metadata.revision.revision(),
                    "projection record revision",
                )?);
                builder.push(", ");
                builder.push_bind(i64::from(metadata.tombstone));
                builder.push(", ");
                builder.push_bind(metadata.change.epoch().as_str());
                builder.push(", ");
                builder.push_bind(to_i64::<DB>(
                    metadata.change.position(),
                    "projection record change position",
                )?);
                builder.push(", ");
                let source_json = metadata
                    .source_snapshot
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .map_err(|error| corrupt_storage(format!("encode source snapshot: {error}")))?;
                if let Some(value) = &source_json {
                    builder.push_bind(value.as_str());
                } else {
                    builder.push("NULL");
                }
                builder.push(")");
            }
            builder.push(
                " ON CONFLICT (topology_hash, partition_hash, model_name, canonical_key_hash) \
             DO UPDATE SET canonical_key_bytes = excluded.canonical_key_bytes, \
             incarnation = excluded.incarnation, revision = excluded.revision, \
             tombstone = excluded.tombstone, change_epoch = excluded.change_epoch, \
             change_position = excluded.change_position, \
             source_snapshot = excluded.source_snapshot",
            );
            builder
                .build()
                .execute(&mut **tx)
                .await
                .map_err(|error| protocol_storage_error::<DB>("store projection record", error))?;
        }
        Ok(())
    }

    pub(super) fn decode_observation_row(
        row: &DB::Row,
        causation_id: &str,
        scope: &ProjectionRecordScope,
        kind: ProjectionObservationKind,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<ProjectionObservation, ProjectionProtocolError> {
        let key_bytes: Vec<u8> =
            row.field("canonical_key_bytes", "decode observation key bytes")?;
        let stored_key_hash: Vec<u8> =
            row.field("canonical_key_hash", "decode observation key hash")?;
        verify_bytes(
            &key_bytes,
            scope.canonical_key_bytes(),
            "projection observation key",
        )?;
        verify_digest(
            &stored_key_hash,
            scope.key_digest(),
            "projection observation key",
        )?;
        let incarnation: Option<i64> =
            row.field("incarnation", "decode observation incarnation")?;
        let revision: Option<i64> = row.field("revision", "decode observation revision")?;
        let revision = match (kind, incarnation, revision) {
            (ProjectionObservationKind::Record, Some(incarnation), Some(revision)) => {
                Some(RecordRevision::new(
                    scope.clone(),
                    from_i64::<DB>(incarnation, "observation record incarnation")?,
                    from_i64::<DB>(revision, "observation record revision")?,
                )?)
            }
            (ProjectionObservationKind::Dependency, None, None) => None,
            _ => {
                return Err(corrupt_storage(
                    "projection observation kind/revision shape is inconsistent",
                ))
            }
        };
        let change_epoch: String = row.field("change_epoch", "decode observation change epoch")?;
        let change_epoch = ProjectionEpoch::new(change_epoch)?;
        if &change_epoch != expected_change_epoch {
            return Err(corrupt_storage(
                "projection observation change epoch differs from its partition",
            ));
        }
        let change_position = from_i64::<DB>(
            row.field("change_position", "decode observation change position")?,
            "observation change position",
        )?;
        let program_id =
            decode_program_id(row.field("program_id", "decode observation program identity")?)?;
        Ok(ProjectionObservation {
            causation_id: causation_id.to_string(),
            kind,
            revision,
            scope: scope.clone(),
            change: ProjectionChangeCursor::new(
                scope.topology().clone(),
                scope.projection_partition().clone(),
                change_epoch,
                change_position,
            )?,
            program_id,
        })
    }

    /// The stored observation rows of `causation_id` for `requests`, keyed by
    /// model, kind and key digest. One statement per bind-limit chunk.
    pub(super) async fn observation_rows_in_tx(
        tx: &mut Transaction<'_, DB>,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        causation_id: &str,
        requests: &[(&ProjectionRecordScope, ProjectionObservationKind)],
    ) -> Result<HashMap<(String, String, Vec<u8>), DB::Row>, ProjectionProtocolError> {
        let mut rows = HashMap::with_capacity(requests.len());
        for chunk in requests.chunks((DB::MAX_BIND_PARAMS - 3) / 3) {
            let mut builder = QueryBuilder::<DB>::new(
                "SELECT model_name, scope_kind, canonical_key_bytes, canonical_key_hash, \
             incarnation, revision, change_epoch, change_position, program_id \
             FROM projection_observations",
            );
            push_partition_filter(&mut builder, topology, partition);
            builder.push(" AND causation_id = ");
            builder.push_bind(causation_id);
            builder.push(" AND (model_name, scope_kind, canonical_key_hash) IN (");
            builder.push_values(chunk, |mut key, (scope, kind)| {
                key.push_bind(scope.model());
                key.push_bind(kind.as_storage_str());
                key.push_bind(scope.key_digest().as_slice());
            });
            builder.push(")");
            for row in builder
                .build()
                .fetch_all(&mut **tx)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("load projection observation", error)
                })?
            {
                let model: String = row.field("model_name", "decode observation model")?;
                let kind: String = row.field("scope_kind", "decode observation kind")?;
                let key_hash: Vec<u8> =
                    row.field("canonical_key_hash", "decode observation key hash")?;
                rows.insert((model, kind, key_hash), row);
            }
        }
        Ok(rows)
    }

    /// The row [`Self::observation_rows_in_tx`] loaded for one request, decoded and
    /// verified.
    pub(super) fn stored_observation(
        rows: &HashMap<(String, String, Vec<u8>), DB::Row>,
        causation_id: &str,
        scope: &ProjectionRecordScope,
        kind: ProjectionObservationKind,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<Option<ProjectionObservation>, ProjectionProtocolError> {
        rows.get(&(
            scope.model().to_string(),
            kind.as_storage_str().to_string(),
            scope.key_digest().to_vec(),
        ))
        .map(|row| {
            Self::decode_observation_row(row, causation_id, scope, kind, expected_change_epoch)
        })
        .transpose()
    }

    pub(super) async fn observation_in_tx(
        tx: &mut Transaction<'_, DB>,
        causation_id: &str,
        scope: &ProjectionRecordScope,
        kind: ProjectionObservationKind,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<Option<ProjectionObservation>, ProjectionProtocolError> {
        let rows = Self::observation_rows_in_tx(
            tx,
            scope.topology(),
            scope.projection_partition(),
            causation_id,
            &[(scope, kind)],
        )
        .await?;
        Self::stored_observation(&rows, causation_id, scope, kind, expected_change_epoch)
    }

    /// Insert `observations`, one statement per bind-limit chunk.
    pub(super) async fn insert_observations_in_tx(
        tx: &mut Transaction<'_, DB>,
        observations: &[ProjectionObservation],
    ) -> Result<(), ProjectionProtocolError> {
        for chunk in observations.chunks(DB::MAX_BIND_PARAMS / 12) {
            let mut builder = QueryBuilder::<DB>::new(
                "INSERT INTO projection_observations \
             (topology_hash, partition_hash, causation_id, model_name, scope_kind, \
             canonical_key_bytes, canonical_key_hash, incarnation, revision, \
             change_epoch, change_position, program_id) VALUES ",
            );
            for (index, observation) in chunk.iter().enumerate() {
                let scope = &observation.scope;
                let key_hash = scope.key_digest();
                builder.push(if index == 0 { "(" } else { ", (" });
                push_partition_values(&mut builder, scope.topology(), scope.projection_partition());
                builder.push(", ");
                builder.push_bind(observation.causation_id.as_str());
                builder.push(", ");
                builder.push_bind(scope.model());
                builder.push(", ");
                builder.push_bind(observation.kind.as_storage_str());
                builder.push(", ");
                builder.push_bind(scope.canonical_key_bytes());
                builder.push(", ");
                builder.push_bind(key_hash.as_slice());
                builder.push(", ");
                if let Some(revision) = &observation.revision {
                    builder.push_bind(to_i64::<DB>(
                        revision.incarnation(),
                        "observation record incarnation",
                    )?);
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                if let Some(revision) = &observation.revision {
                    builder.push_bind(to_i64::<DB>(
                        revision.revision(),
                        "observation record revision",
                    )?);
                } else {
                    builder.push("NULL");
                }
                builder.push(", ");
                builder.push_bind(observation.change.epoch().as_str());
                builder.push(", ");
                builder.push_bind(to_i64::<DB>(
                    observation.change.position(),
                    "observation change position",
                )?);
                builder.push(", ");
                let program_id_value = observation
                    .program_id
                    .map(|program_id| program_id.to_string());
                if let Some(program_id) = program_id_value.as_deref() {
                    builder.push_bind(program_id);
                } else {
                    builder.push("NULL");
                }
                builder.push(")");
            }
            builder.build().execute(&mut **tx).await.map_err(|error| {
                protocol_storage_error::<DB>("insert projection observation", error)
            })?;
        }
        Ok(())
    }

    pub(super) async fn update_partition_head_in_tx(
        tx: &mut Transaction<'_, DB>,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        change_head: u64,
        clear_pending_retry: Option<&str>,
    ) -> Result<(), ProjectionProtocolError> {
        let mut builder =
            QueryBuilder::<DB>::new("UPDATE projection_partitions SET change_head = ");
        builder.push_bind(to_i64::<DB>(change_head, "projection change head")?);
        if clear_pending_retry.is_some() {
            builder.push(", pending_retry_failure_id = NULL");
        }
        push_partition_filter(&mut builder, topology, partition);
        if let Some(failure_id) = clear_pending_retry {
            builder.push(" AND pending_retry_failure_id = ");
            builder.push_bind(failure_id);
        }
        let result = builder.build().execute(&mut **tx).await.map_err(|error| {
            protocol_storage_error::<DB>("advance projection change head", error)
        })?;
        if DB::rows_affected(&result) != 1 {
            return Err(corrupt_storage(
                "projection partition or pending retry fence changed while its lock was held",
            ));
        }
        Ok(())
    }

    pub(super) async fn retain_projection_change_suffix_in_tx(
        tx: &mut Transaction<'_, DB>,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        state: &PartitionState,
        retention: ProjectionChangeRetention,
    ) -> Result<u64, ProjectionProtocolError> {
        let target = state.compacted_through.max(
            state
                .change_head
                .saturating_sub(retention.max_retained_changes()),
        );
        if target <= state.compacted_through {
            return Ok(state.compacted_through);
        }

        let old_watermark =
            to_i64::<DB>(state.compacted_through, "projection compaction watermark")?;
        let target_watermark = to_i64::<DB>(target, "projection compaction watermark")?;
        let mut delete = QueryBuilder::<DB>::new("DELETE FROM projection_changes");
        push_partition_filter(&mut delete, topology, partition);
        delete.push(" AND change_epoch = ");
        delete.push_bind(state.change_epoch.as_str());
        delete.push(" AND change_position > ");
        delete.push_bind(old_watermark);
        delete.push(" AND change_position <= ");
        delete.push_bind(target_watermark);
        let result = delete.build().execute(&mut **tx).await.map_err(|error| {
            protocol_storage_error::<DB>("retain projection change suffix", error)
        })?;
        let expected_removed = target - state.compacted_through;
        if DB::rows_affected(&result) != expected_removed {
            return Err(corrupt_storage(format!(
                "projection retention expected to remove {expected_removed} changes but removed {}",
                DB::rows_affected(&result)
            )));
        }

        let mut update =
            QueryBuilder::<DB>::new("UPDATE projection_partitions SET compacted_through = ");
        update.push_bind(target_watermark);
        push_partition_filter(&mut update, topology, partition);
        update.push(" AND change_epoch = ");
        update.push_bind(state.change_epoch.as_str());
        update.push(" AND compacted_through = ");
        update.push_bind(old_watermark);
        update.push(" AND change_head = ");
        update.push_bind(to_i64::<DB>(state.change_head, "projection change head")?);
        let result = update.build().execute(&mut **tx).await.map_err(|error| {
            protocol_storage_error::<DB>("advance projection retention watermark", error)
        })?;
        if DB::rows_affected(&result) != 1 {
            return Err(corrupt_storage(
                "projection partition changed while retaining its change suffix",
            ));
        }
        Ok(target)
    }

    fn decode_failure_row(
        row: &DB::Row,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<StoredFailure, ProjectionProtocolError> {
        let input_hash = decode_digest(
            row.field("input_hash", "decode failure input hash")?,
            "projection input",
        )?;
        let version =
            decode_source_snapshot(row.field("stream_version", "decode failure stream version")?)?;
        let failure_bytes: Vec<u8> =
            row.field("failure_bytes", "decode projection failure bytes")?;
        let failure_digest = decode_digest(
            row.field("failure_hash", "decode projection failure hash")?,
            "projection failure",
        )?;
        if ProjectionFailureBatch::fingerprint_bytes(&failure_bytes) != failure_digest {
            return Err(corrupt_storage(
                "projection failure bytes do not match their stored digest",
            ));
        }
        let change_epoch: String = row.field("change_epoch", "decode failure change epoch")?;
        let change_epoch = ProjectionEpoch::new(change_epoch)?;
        if &change_epoch != expected_change_epoch {
            return Err(corrupt_storage(
                "projection failure change epoch differs from its partition",
            ));
        }
        let change_position = from_i64::<DB>(
            row.field("change_position", "decode failure change position")?,
            "failure change position",
        )?;
        let generation = ProjectionGeneration::new(from_i64::<DB>(
            row.field("generation", "decode failure generation")?,
            "projection failure generation",
        )?)?;
        let input_message: Option<String> =
            row.field("input_message", "decode failure input message")?;
        let input_payload: Option<Vec<u8>> =
            row.field("input_payload", "decode failure input payload")?;
        let input_message = match (input_message, input_payload) {
            (Some(json), Some(payload)) => {
                let mut message =
                    serde_json::from_str::<crate::bus::Message>(&json).map_err(|error| {
                        corrupt_storage(format!("decode failure input message: {error}"))
                    })?;
                message.payload = payload;
                Some(message)
            }
            (None, None) => None,
            _ => {
                return Err(corrupt_storage(
                    "projection failure keeps half of its input message",
                ))
            }
        };
        Ok(StoredFailure {
            failure: ProjectionFailure {
                failure_id: row.field("failure_id", "decode projection failure ID")?,
                topology: topology.clone(),
                partition: partition.clone(),
                version,
                input_fingerprint: ProjectionInputFingerprint::from_digest(input_hash),
                message_id: row.field("message_id", "decode failure message ID")?,
                causation_id: row.field("causation_id", "decode failure causation ID")?,
                generation,
                failure_code: row.field("failure_code", "decode projection failure code")?,
                failure_bytes,
                failure_digest,
                change: ProjectionChangeCursor::new(
                    topology.clone(),
                    partition.clone(),
                    change_epoch,
                    change_position,
                )?,
                input_message,
            },
        })
    }

    pub(super) async fn failure_in_tx(
        tx: &mut Transaction<'_, DB>,
        topology: &ProjectorTopologyId,
        partition: &PartitionId,
        failure_id: &str,
        expected_change_epoch: &ProjectionEpoch,
    ) -> Result<Option<StoredFailure>, ProjectionProtocolError> {
        let mut builder =
            QueryBuilder::<DB>::new(format!("SELECT {FAILURE_COLUMNS} FROM projection_failures"));
        push_partition_filter(&mut builder, topology, partition);
        builder.push(" AND failure_id = ");
        builder.push_bind(failure_id);
        let row = builder
            .build()
            .fetch_optional(&mut **tx)
            .await
            .map_err(|error| protocol_storage_error::<DB>("load projection failure", error))?;
        row.map(|row| Self::decode_failure_row(&row, topology, partition, expected_change_epoch))
            .transpose()
    }

    pub(super) async fn insert_failure_in_tx(
        tx: &mut Transaction<'_, DB>,
        batch: &ProjectionFailureBatch,
        change: &ProjectionChangeCursor,
    ) -> Result<(), ProjectionProtocolError> {
        let input = &batch.input;
        let input_hash = input.fingerprint.digest();
        let version = input
            .version
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|error| corrupt_storage(format!("encode failure stream version: {error}")))?;
        // The payload goes in its own bytes column, as a dead letter keeps it;
        // the rest of the message is JSON.
        let input_message = batch
            .input_message
            .as_ref()
            .map(|message| {
                serde_json::to_string(&crate::bus::Message {
                    payload: Vec::new(),
                    ..message.clone()
                })
            })
            .transpose()
            .map_err(|error| corrupt_storage(format!("encode failure input message: {error}")))?;
        let mut builder = QueryBuilder::<DB>::new(
            "INSERT INTO projection_failures \
         (topology_hash, partition_hash, failure_id, message_id, input_hash, causation_id, \
         generation, stream_version, failure_code, failure_bytes, failure_hash, change_epoch, \
         change_position, input_message, input_payload) VALUES (",
        );
        push_partition_values(&mut builder, &input.topology, &input.partition);
        builder.push(", ");
        builder.push_bind(batch.failure_id.as_str());
        builder.push(", ");
        builder.push_bind(input.message_id.as_str());
        builder.push(", ");
        builder.push_bind(input_hash.as_slice());
        builder.push(", ");
        builder.push_bind(input.causation_id.as_str());
        builder.push(", ");
        builder.push_bind(to_i64::<DB>(
            input.generation.get(),
            "projection failure generation",
        )?);
        builder.push(", ");
        match &version {
            Some(version) => builder.push_bind(version.as_str()),
            None => builder.push("NULL"),
        };
        builder.push(", ");
        builder.push_bind(batch.failure_code.as_str());
        builder.push(", ");
        builder.push_bind(batch.failure_bytes.as_slice());
        builder.push(", ");
        builder.push_bind(batch.failure_digest.as_slice());
        builder.push(", ");
        builder.push_bind(change.epoch().as_str());
        builder.push(", ");
        builder.push_bind(to_i64::<DB>(
            change.position(),
            "projection failure change position",
        )?);
        builder.push(", ");
        match &input_message {
            Some(message) => builder.push_bind(message.as_str()),
            None => builder.push("NULL"),
        };
        builder.push(", ");
        match &batch.input_message {
            Some(message) => builder.push_bind(message.payload.as_slice()),
            None => builder.push("NULL"),
        };
        builder.push(") ON CONFLICT DO NOTHING");
        let result =
            builder.build().execute(&mut **tx).await.map_err(|error| {
                protocol_storage_error::<DB>("insert projection failure", error)
            })?;
        if DB::rows_affected(&result) != 1 {
            return Err(corrupt_storage(
                "projection failure collided while its partition lock was held",
            ));
        }
        Ok(())
    }

    pub(super) async fn stop_partition_in_tx(
        tx: &mut Transaction<'_, DB>,
        batch: &ProjectionFailureBatch,
        change_head: u64,
    ) -> Result<(), ProjectionProtocolError> {
        let mut builder =
            QueryBuilder::<DB>::new("UPDATE projection_partitions SET change_head = ");
        builder.push_bind(to_i64::<DB>(change_head, "projection change head")?);
        builder.push(", pending_retry_failure_id = NULL, stop_failure_id = ");
        builder.push_bind(batch.failure_id.as_str());
        push_partition_filter(&mut builder, &batch.input.topology, &batch.input.partition);
        let result =
            builder.build().execute(&mut **tx).await.map_err(|error| {
                protocol_storage_error::<DB>("stop projection partition", error)
            })?;
        if DB::rows_affected(&result) != 1 {
            return Err(corrupt_storage(
                "projection partition disappeared while recording its failure",
            ));
        }
        Ok(())
    }
}
