use super::*;

impl<DB> ProjectionProtocolStore for SqlxRepository<DB>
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
    async fn projection_rebuild_records(
        &self,
        context: &crate::projection::rebuild::RebuildContext,
    ) -> Result<Vec<ProjectionRecordMetadata>, ProjectionProtocolError> {
        self.snapshot_rebuild_records(context).await
    }

    async fn commit_projection_rebuild(
        &self,
        plan: crate::projection::rebuild::SnapshotProjectionRebuildPlan,
    ) -> Result<usize, ProjectionProtocolError> {
        self.apply_snapshot_rebuild(plan).await
    }

    fn register_projection_models<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        ownership: &'a [ProjectionModelOwnership],
    ) -> impl Future<Output = Result<(), ProjectionProtocolError>> + Send + 'a {
        async move {
            if ownership.is_empty() {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "projection startup registration requires at least one owned model".into(),
                ));
            }
            crate::projection_protocol::validate_ownership_batch(ownership)?;

            // Registration reads the table fences before it creates them.
            let mut tx = self
                .pool()
                .begin_with(DB::BEGIN_READ_THEN_WRITE)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("begin projection registration", error)
                })?;
            let ownership_tables = ownership
                .iter()
                .map(|declaration| declaration.table.clone())
                .collect::<BTreeSet<_>>();
            lock_projection_table_ownership_fences_in_tx(
                &mut tx,
                &ownership_tables,
                DB::OWNERSHIP_FENCE_REGISTRATION_LOCK,
            )
            .await?;
            let topology_hash = topology.digest();
            let topology_bytes = topology.canonical_bytes();
            for declaration in ownership {
                let mut global = QueryBuilder::<DB>::new(
                    "SELECT model_name FROM projection_causal_tables WHERE table_name = ",
                );
                global.push_bind(declaration.table.as_str());
                let existing = global
                    .build()
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|error| {
                        protocol_storage_error::<DB>(
                            "load global causal projection registration",
                            error,
                        )
                    })?;
                if let Some(row) = existing {
                    let model: String = row.try_get("model_name").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode global causal projection registration",
                            error,
                        )
                    })?;
                    if model != declaration.model {
                        return Err(ProjectionProtocolError::InvalidBatch(format!(
                            "projection table `{}` is globally registered for model `{model}`",
                            declaration.table
                        )));
                    }
                } else {
                    let mut legacy_rows = QueryBuilder::<DB>::new("SELECT 1 FROM ");
                    legacy_rows.push(quote_identifier(&declaration.table));
                    legacy_rows.push(" LIMIT 1");
                    if legacy_rows
                        .build()
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|error| {
                            protocol_storage_error::<DB>(
                                "verify empty table before causal registration",
                                error,
                            )
                        })?
                        .is_some()
                    {
                        return Err(ProjectionProtocolError::InvalidBatch(format!(
                            "cannot causally register table `{}` because it already contains unverified legacy rows",
                            declaration.table
                        )));
                    }
                    let mut insert = QueryBuilder::<DB>::new(
                        "INSERT INTO projection_causal_tables (table_name, model_name) VALUES (",
                    );
                    insert.push_bind(declaration.table.as_str());
                    insert.push(", ");
                    insert.push_bind(declaration.model.as_str());
                    insert.push(") ON CONFLICT (table_name) DO NOTHING");
                    insert.build().execute(&mut *tx).await.map_err(|error| {
                        protocol_storage_error::<DB>(
                            "insert global causal projection registration",
                            error,
                        )
                    })?;
                    let mut verify = QueryBuilder::<DB>::new(
                        "SELECT model_name FROM projection_causal_tables WHERE table_name = ",
                    );
                    verify.push_bind(declaration.table.as_str());
                    let row = verify
                        .build()
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|error| {
                            protocol_storage_error::<DB>(
                                "verify global causal projection registration",
                                error,
                            )
                        })?
                        .ok_or_else(|| {
                            corrupt_storage(
                                "global causal projection registration disappeared after insert",
                            )
                        })?;
                    let model: String = row.try_get("model_name").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode global causal projection registration",
                            error,
                        )
                    })?;
                    if model != declaration.model {
                        return Err(ProjectionProtocolError::InvalidBatch(format!(
                            "projection table `{}` is globally registered for model `{model}`",
                            declaration.table
                        )));
                    }
                }

                let mut physical_owner = QueryBuilder::<DB>::new(
                    "SELECT topology_bytes, topology_hash, model_name \
                     FROM projection_registered_models WHERE table_name = ",
                );
                physical_owner.push_bind(declaration.table.as_str());
                if let Some(row) = physical_owner
                    .build()
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(|error| {
                        protocol_storage_error::<DB>(
                            "load authoritative projection table owner",
                            error,
                        )
                    })?
                {
                    let owner_hash: Vec<u8> = row.try_get("topology_hash").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode authoritative projection table owner",
                            error,
                        )
                    })?;
                    let owner_model: String = row.try_get("model_name").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode authoritative projection table owner",
                            error,
                        )
                    })?;
                    if owner_hash != topology_hash || owner_model != declaration.model {
                        return Err(ProjectionProtocolError::InvalidBatch(format!(
                            "projection table `{}` is authoritatively owned by another topology/model",
                            declaration.table
                        )));
                    }
                    let owner_bytes: Vec<u8> = row.try_get("topology_bytes").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode authoritative projection topology bytes",
                            error,
                        )
                    })?;
                    verify_bytes(
                        &owner_bytes,
                        &topology_bytes,
                        "authoritative projector topology",
                    )?;
                    continue;
                }

                let mut registered = QueryBuilder::<DB>::new(
                    "SELECT topology_bytes, table_name FROM projection_registered_models \
                     WHERE topology_hash = ",
                );
                registered.push_bind(topology_hash.as_slice());
                registered.push(" AND model_name = ");
                registered.push_bind(declaration.model.as_str());
                if let Some(row) =
                    registered
                        .build()
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|error| {
                            protocol_storage_error::<DB>(
                                "load topology projection registration",
                                error,
                            )
                        })?
                {
                    let bytes: Vec<u8> = row.try_get("topology_bytes").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode topology projection registration",
                            error,
                        )
                    })?;
                    verify_bytes(&bytes, &topology_bytes, "registered projector topology")?;
                    let table: String = row.try_get("table_name").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode topology projection registration",
                            error,
                        )
                    })?;
                    if table != declaration.table {
                        return Err(ProjectionProtocolError::InvalidBatch(format!(
                            "projection model `{}` is already registered for table `{table}`",
                            declaration.model
                        )));
                    }
                    continue;
                }

                let mut insert = QueryBuilder::<DB>::new(
                    "INSERT INTO projection_registered_models \
                     (topology_bytes, topology_hash, model_name, table_name) VALUES (",
                );
                insert.push_bind(topology_bytes.as_slice());
                insert.push(", ");
                insert.push_bind(topology_hash.as_slice());
                insert.push(", ");
                insert.push_bind(declaration.model.as_str());
                insert.push(", ");
                insert.push_bind(declaration.table.as_str());
                insert.push(") ON CONFLICT DO NOTHING");
                let result = insert.build().execute(&mut *tx).await.map_err(|error| {
                    protocol_storage_error::<DB>("insert topology projection registration", error)
                })?;
                if DB::rows_affected(&result) != 1 {
                    let mut verify = QueryBuilder::<DB>::new(
                        "SELECT topology_bytes, table_name FROM projection_registered_models \
                         WHERE topology_hash = ",
                    );
                    verify.push_bind(topology_hash.as_slice());
                    verify.push(" AND model_name = ");
                    verify.push_bind(declaration.model.as_str());
                    let row = verify
                        .build()
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(|error| {
                            protocol_storage_error::<DB>(
                                "verify concurrent topology projection registration",
                                error,
                            )
                        })?
                        .ok_or_else(|| {
                            ProjectionProtocolError::InvalidBatch(format!(
                                "projection table `{}` was concurrently registered to another model",
                                declaration.table
                            ))
                        })?;
                    let bytes: Vec<u8> = row.try_get("topology_bytes").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode concurrent topology projection registration",
                            error,
                        )
                    })?;
                    verify_bytes(&bytes, &topology_bytes, "registered projector topology")?;
                    let table: String = row.try_get("table_name").map_err(|error| {
                        protocol_storage_error::<DB>(
                            "decode concurrent topology projection registration",
                            error,
                        )
                    })?;
                    if table != declaration.table {
                        return Err(ProjectionProtocolError::InvalidBatch(format!(
                            "projection model `{}` was concurrently registered for table `{table}`",
                            declaration.model
                        )));
                    }
                }
            }
            tx.commit().await.map_err(|error| {
                protocol_storage_error::<DB>("commit projection registration", error)
            })
        }
    }

    fn commit_projection(
        &self,
        batch: ProjectionCommitBatch,
    ) -> impl Future<Output = Result<ProjectionCommitResult, ProjectionProtocolError>> + Send + '_
    {
        async move {
            batch.validate()?;
            let write_plan = TableWritePlan::new(
                batch
                    .mutations
                    .iter()
                    .map(|mutation| mutation.mutation.clone())
                    .collect(),
            );
            write_plan.validate()?;

            let topology = batch.input.topology.clone();
            let partition = batch.input.partition.clone();
            // The registered topology is read before the partition lock is
            // written.
            let mut tx = self
                .pool()
                .begin_with(DB::BEGIN_READ_THEN_WRITE)
                .await
                .map_err(|error| protocol_storage_error::<DB>("begin projection commit", error))?;
            verify_registered_topology_in_tx(&mut tx, self.verified_registrations(), &topology)
                .await?;
            let mut state = lock_partition_in_tx(&mut tx, &topology, &partition).await?;
            ensure_active_input(
                &batch.input,
                state.active_generation,
                state.stopped_failure_id.as_deref(),
            )?;
            let (disposition, stored_head) =
                input_disposition_in_tx(&mut tx, &batch.input, &state).await?;
            if let ControlFlow::Break(result) = commit_step(disposition, &batch)? {
                return Ok(result);
            }
            let head = advanced_head(&batch.input, stored_head);
            ensure_partition_ownership_in_tx(
                &mut tx,
                self.verified_registrations(),
                &topology,
                &partition,
                &batch.ownership,
            )
            .await?;

            for mutation in &batch.mutations {
                if mutation.mutation.table_name()
                    != batch
                        .ownership
                        .iter()
                        .find(|owned| owned.model == mutation.scope.model())
                        .map(|owned| owned.table.as_str())
                        .unwrap_or_default()
                    || table_model_name(&mutation.mutation) != mutation.scope.model()
                {
                    return Err(ProjectionProtocolError::InvalidBatch(format!(
                        "projection mutation for model `{}` does not target its registered table",
                        mutation.scope.model()
                    )));
                }
            }

            let mut records = Vec::with_capacity(batch.mutations.len());
            let mut records_by_scope = HashMap::with_capacity(batch.mutations.len());
            let mut changes =
                Vec::with_capacity(batch.mutations.len() + batch.observations.len().max(1));
            // Every record and observation the batch touches, in one
            // statement each; nothing below writes either table before the
            // rows are used.
            let mut record_scopes = batch
                .mutations
                .iter()
                .map(|mutation| &mutation.scope)
                .collect::<Vec<_>>();
            record_scopes.extend(batch.observations.iter().filter_map(|request| {
                matches!(
                    request.target,
                    ProjectionObservationTarget::ExistingRecord(_)
                )
                .then(|| request.scope())
            }));
            let record_rows =
                record_rows_in_tx(&mut tx, &topology, &partition, &record_scopes).await?;
            let observation_rows = observation_rows_in_tx(
                &mut tx,
                &topology,
                &partition,
                &batch.input.causation_id,
                &batch
                    .observations
                    .iter()
                    .map(|request| (request.scope(), request.kind))
                    .collect::<Vec<_>>(),
            )
            .await?;
            for mutation in &batch.mutations {
                let current =
                    stored_record::<DB>(&record_rows, &mutation.scope, &state.change_epoch)?
                        .map(|record| record.metadata);
                validate_physical_row(
                    &mutation.scope,
                    current.as_ref(),
                    physical_row_exists_in_tx(&mut tx, &mutation.mutation).await?,
                )?;
                let (revision, tombstone) = next_record(
                    &mutation.scope,
                    &mutation.expectation,
                    mutation.kind,
                    current.as_ref(),
                    mutation.source_snapshot.is_some(),
                )?;
                crate::projection_protocol::validate_snapshot_write(
                    current.as_ref(),
                    mutation.source_snapshot.as_ref(),
                )?;
                let change = allocate_change(
                    &mut state,
                    &topology,
                    &partition,
                    change_kind_for_mutation(mutation.kind),
                    batch.input.causation_id.clone(),
                    None,
                    Some(mutation.scope.clone()),
                    Some(revision.clone()),
                    None,
                    program_id_for_model(&batch.ownership, mutation.scope.model()),
                )?;
                let metadata = ProjectionRecordMetadata {
                    revision,
                    tombstone,
                    change: change.cursor.clone(),
                    source_snapshot: mutation.source_snapshot.clone(),
                };
                records_by_scope.insert(mutation.scope.clone(), metadata.clone());
                records.push(metadata);
                changes.push(change);
            }

            let mut observations = Vec::with_capacity(batch.observations.len());
            for request in &batch.observations {
                let scope = request.scope().clone();
                let stored = match (&request.target, records_by_scope.get(&scope)) {
                    (ProjectionObservationTarget::ExistingRecord(_), None) => {
                        stored_record::<DB>(&record_rows, &scope, &state.change_epoch)?
                            .map(|record| record.metadata)
                    }
                    _ => None,
                };
                let (revision, staged_change) = resolve_observation(
                    &request.target,
                    records_by_scope.get(&scope).or(stored.as_ref()),
                )?;
                if stored_observation::<DB>(
                    &observation_rows,
                    &batch.input.causation_id,
                    &scope,
                    request.kind,
                    &state.change_epoch,
                )?
                .is_some()
                {
                    // Causation observations are immutable earliest evidence.
                    // A later input carrying the same exact observation key
                    // neither rewrites its revision nor emits a duplicate
                    // change.
                    continue;
                }

                let change_cursor = if let Some(change) = staged_change {
                    change
                } else {
                    let change = allocate_change(
                        &mut state,
                        &topology,
                        &partition,
                        ProjectionChangeKind::Observation,
                        batch.input.causation_id.clone(),
                        Some(request.kind),
                        Some(scope.clone()),
                        revision.clone(),
                        None,
                        program_id_for_model(&batch.ownership, scope.model()),
                    )?;
                    let cursor = change.cursor.clone();
                    changes.push(change);
                    cursor
                };
                let program_id = program_id_for_model(&batch.ownership, scope.model());
                observations.push(ProjectionObservation {
                    causation_id: batch.input.causation_id.clone(),
                    kind: request.kind,
                    revision,
                    scope,
                    change: change_cursor,
                    program_id,
                });
            }

            if changes.is_empty() {
                changes.push(allocate_change(
                    &mut state,
                    &topology,
                    &partition,
                    ProjectionChangeKind::Checkpoint,
                    batch.input.causation_id.clone(),
                    None,
                    None,
                    None,
                    None,
                    None,
                )?);
            }
            let final_change = changes
                .last()
                .expect("a successful projection commit always allocates a change")
                .cursor
                .clone();

            apply_read_model_write_plan_in_tx(&mut tx, write_plan).await?;
            insert_changes_in_tx(&mut tx, &changes).await?;
            upsert_records_in_tx(&mut tx, &records).await?;
            insert_observations_in_tx(&mut tx, &observations).await?;
            insert_input_receipt_in_tx(&mut tx, &batch.input, &final_change).await?;
            if let Some(head) = head {
                store_stream_head_in_tx(&mut tx, &batch.input, head).await?;
            }
            update_partition_head_in_tx(
                &mut tx,
                &topology,
                &partition,
                state.change_head,
                state.pending_retry_failure_id.as_deref(),
            )
            .await?;
            retain_projection_change_suffix_in_tx(
                &mut tx,
                &topology,
                &partition,
                &state,
                self.projection_change_retention(),
            )
            .await?;

            let mut changed_tables = batch
                .mutations
                .iter()
                .map(|mutation| mutation.mutation.table_name().to_string())
                .collect::<BTreeSet<_>>();
            changed_tables.insert(PROJECTION_CHANGE_NOTIFY_TABLE.to_string());
            if self.projection_notify_enabled() {
                DB::push_change_notify(&mut *tx, &changed_tables).await?;
            }
            tx.commit().await.map_err(|error| {
                protocol_storage_error::<DB>("commit projection transaction", error)
            })?;
            self.publish_read_model_change(crate::read_model::ReadModelChange {
                tables: changed_tables,
            });
            Ok(ProjectionCommitResult {
                outcome: ProjectionCommitOutcome::Applied,
                change: Some(final_change),
                records,
                changes,
            })
        }
    }

    fn record_projection_failure(
        &self,
        batch: ProjectionFailureBatch,
    ) -> impl Future<Output = Result<ProjectionFailure, ProjectionProtocolError>> + Send + '_ {
        async move {
            batch.validate()?;
            let topology = batch.input.topology.clone();
            let partition = batch.input.partition.clone();
            let mut tx = self
                .pool()
                .begin_with(DB::BEGIN_READ_THEN_WRITE)
                .await
                .map_err(|error| protocol_storage_error::<DB>("begin projection failure", error))?;
            verify_registered_topology_in_tx(&mut tx, self.verified_registrations(), &topology)
                .await?;
            let mut state = lock_partition_in_tx(&mut tx, &topology, &partition).await?;
            ensure_active_input(&batch.input, state.active_generation, None)?;
            if let Some(stopped) = &state.stopped_failure_id {
                let existing =
                    failure_in_tx(&mut tx, &topology, &partition, stopped, &state.change_epoch)
                        .await?
                        .ok_or_else(|| {
                            corrupt_storage(format!(
                                "stopped projection failure `{stopped}` is missing"
                            ))
                        })?;
                return if failure_matches_batch(&existing.failure, &batch) {
                    Ok(existing.failure)
                } else {
                    Err(ProjectionProtocolError::PartitionStopped {
                        failure_id: stopped.clone(),
                    })
                };
            }
            let mut failure_id_query =
                QueryBuilder::<DB>::new("SELECT 1 FROM projection_failures WHERE failure_id = ");
            failure_id_query.push_bind(batch.failure_id.as_str());
            failure_id_query.push(" LIMIT 1");
            if failure_id_query
                .build()
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("check projection failure ID", error)
                })?
                .is_some()
            {
                return Err(ProjectionProtocolError::InvalidBatch(format!(
                    "projection failure ID `{}` is already bound to another failure",
                    batch.failure_id
                )));
            }

            if let (ProjectionInputDisposition::Duplicate(_), _) =
                input_disposition_in_tx(&mut tx, &batch.input, &state).await?
            {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot record terminal failure for an already processed input".into(),
                ));
            }
            let change = allocate_change(
                &mut state,
                &topology,
                &partition,
                ProjectionChangeKind::Failure,
                batch.input.causation_id.clone(),
                None,
                None,
                None,
                Some(batch.failure_id.clone()),
                None,
            )?;
            insert_changes_in_tx(&mut tx, std::slice::from_ref(&change)).await?;
            insert_failure_in_tx(&mut tx, &batch, &change.cursor).await?;
            stop_partition_in_tx(&mut tx, &batch, state.change_head).await?;
            retain_projection_change_suffix_in_tx(
                &mut tx,
                &topology,
                &partition,
                &state,
                self.projection_change_retention(),
            )
            .await?;

            let changed_tables = BTreeSet::from([PROJECTION_CHANGE_NOTIFY_TABLE.to_string()]);
            if self.projection_notify_enabled() {
                DB::push_change_notify(&mut *tx, &changed_tables).await?;
            }
            let failure = ProjectionFailure {
                failure_id: batch.failure_id,
                topology: batch.input.topology,
                partition: batch.input.partition,
                version: batch.input.version,
                input_fingerprint: batch.input.fingerprint,
                message_id: batch.input.message_id,
                causation_id: batch.input.causation_id,
                generation: batch.input.generation,
                failure_code: batch.failure_code,
                failure_bytes: batch.failure_bytes,
                failure_digest: batch.failure_digest,
                change: change.cursor,
                input_message: batch.input_message,
            };
            tx.commit().await.map_err(|error| {
                protocol_storage_error::<DB>("commit projection failure", error)
            })?;
            self.publish_read_model_change(crate::read_model::ReadModelChange {
                tables: changed_tables,
            });
            Ok(failure)
        }
    }

    fn projection_input_disposition<'a>(
        &'a self,
        input: &'a TrustedProjectionInput,
    ) -> impl Future<Output = Result<ProjectionInputDisposition, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let mut tx = self
                .pool()
                .begin_with(DB::BEGIN_READ_SNAPSHOT)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("begin projection input disposition read", error)
                })?;

            let result = async {
                verify_registered_topology_in_tx(
                    &mut tx,
                    self.verified_registrations(),
                    &input.topology,
                )
                .await?;
                let Some(state) =
                    load_partition_in_tx(&mut tx, &input.topology, &input.partition).await?
                else {
                    ensure_active_input(input, ProjectionGeneration::initial(), None)?;
                    return Ok(ProjectionInputDisposition::Pending);
                };
                ensure_active_input(
                    input,
                    state.active_generation,
                    state.stopped_failure_id.as_deref(),
                )?;
                verify_generation_exists_in_tx(
                    &mut tx,
                    &input.topology,
                    &input.partition,
                    input.generation,
                )
                .await?;
                input_disposition_in_tx(&mut tx, input, &state)
                    .await
                    .map(|(disposition, _)| disposition)
            }
            .await;

            match result {
                Ok(disposition) => {
                    tx.commit().await.map_err(|error| {
                        protocol_storage_error::<DB>(
                            "commit projection input disposition read",
                            error,
                        )
                    })?;
                    Ok(disposition)
                }
                Err(error) => {
                    tx.rollback().await.map_err(|rollback_error| {
                        protocol_storage_error::<DB>(
                            "roll back failed projection input disposition read",
                            rollback_error,
                        )
                    })?;
                    Err(error)
                }
            }
        }
    }

    fn projection_query_snapshot<'a>(
        &'a self,
        request: &'a ProjectionQuerySnapshotRequest,
    ) -> impl Future<Output = Result<ProjectionQuerySnapshot, ProjectionProtocolError>> + Send + 'a
    {
        read_projection_query_snapshot_in_executor(self.pool(), request)
    }

    fn projection_execution_snapshot_batch<'a>(
        &'a self,
        request: &'a ProjectionExecutionSnapshotBatchRequest,
    ) -> impl Future<Output = Result<ProjectionExecutionSnapshotBatch, ProjectionProtocolError>>
           + Send
           + 'a {
        let request = request.clone();
        async move {
            request.validate()?;
            with_projection_read_snapshot(self.pool(), move |connection| {
                Box::pin(async move {
                    read_projection_execution_snapshot_batch_in_executor::<DB>(connection, &request)
                        .await
                })
            })
            .await
        }
    }

    fn projection_causation_evidence<'a>(
        &'a self,
        request: &'a ProjectionCausationEvidenceRequest,
    ) -> impl Future<Output = Result<ProjectionCausationEvidenceBatch, ProjectionProtocolError>>
           + Send
           + 'a {
        let request = request.clone();
        async move {
            request.validate()?;
            with_projection_read_snapshot(self.pool(), move |connection| {
                Box::pin(async move {
                    read_projection_causation_evidence_in_executor::<DB>(connection, &request).await
                })
            })
            .await
        }
    }

    fn projection_partition_runtime_state<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
    ) -> impl Future<Output = Result<Option<ProjectionPartitionRuntimeState>, ProjectionProtocolError>>
           + Send
           + 'a {
        load_partition_runtime_state(self.pool(), topology, partition)
    }

    fn repair_projection<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<ProjectionGeneration, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let mut tx = self
                .pool()
                .begin_with(DB::BEGIN_READ_THEN_WRITE)
                .await
                .map_err(|error| protocol_storage_error::<DB>("begin projection repair", error))?;
            let Some(state) = lock_existing_partition_in_tx(&mut tx, topology, partition).await?
            else {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot repair an unknown projection partition".into(),
                ));
            };
            let failure = failure_in_tx(
                &mut tx,
                topology,
                partition,
                failure_id,
                &state.change_epoch,
            )
            .await?;
            let next_generation = plan_repair(
                topology,
                partition,
                state.active_generation,
                state.stopped_failure_id.as_deref(),
                failure_id,
                failure.as_ref().map(|stored| &stored.failure),
            )?;
            verify_generation_exists_in_tx(&mut tx, topology, partition, state.active_generation)
                .await?;
            let topology_hash = topology.digest();
            let partition_hash = partition.digest();
            let old_generation =
                to_i64::<DB>(state.active_generation.get(), "projection generation")?;
            let next_generation_value =
                to_i64::<DB>(next_generation.get(), "projection generation")?;

            let mut existing = QueryBuilder::<DB>::new(
                "SELECT 1 FROM projection_generations WHERE topology_hash = ",
            );
            existing.push_bind(topology_hash.as_slice());
            existing.push(" AND partition_hash = ");
            existing.push_bind(partition_hash.as_slice());
            existing.push(" AND generation = ");
            existing.push_bind(next_generation_value);
            existing.push(" LIMIT 1");
            if existing
                .build()
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("check projection repair generation", error)
                })?
                .is_some()
            {
                return Err(corrupt_storage(format!(
                    "projection repair generation {} already exists",
                    next_generation.get()
                )));
            }
            let mut retry_link = QueryBuilder::<DB>::new(
                "SELECT generation FROM projection_generations WHERE topology_hash = ",
            );
            retry_link.push_bind(topology_hash.as_slice());
            retry_link.push(" AND partition_hash = ");
            retry_link.push_bind(partition_hash.as_slice());
            retry_link.push(" AND retry_of_failure_id = ");
            retry_link.push_bind(failure_id);
            retry_link.push(" LIMIT 1");
            if retry_link
                .build()
                .fetch_optional(&mut *tx)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("check projection repair failure link", error)
                })?
                .is_some()
            {
                return Err(corrupt_storage(format!(
                    "stopped failure `{failure_id}` already has a repair generation"
                )));
            }

            let mut insert_generation = QueryBuilder::<DB>::new(
                "INSERT INTO projection_generations \
                 (topology_hash, partition_hash, generation, retry_of_generation, \
                 retry_of_failure_id) VALUES (",
            );
            insert_generation.push_bind(topology_hash.as_slice());
            insert_generation.push(", ");
            insert_generation.push_bind(partition_hash.as_slice());
            insert_generation.push(", ");
            insert_generation.push_bind(next_generation_value);
            insert_generation.push(", ");
            insert_generation.push_bind(old_generation);
            insert_generation.push(", ");
            insert_generation.push_bind(failure_id);
            insert_generation.push(")");
            insert_generation
                .build()
                .execute(&mut *tx)
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("insert projection repair generation", error)
                })?;

            let mut activate =
                QueryBuilder::<DB>::new("UPDATE projection_partitions SET active_generation = ");
            activate.push_bind(next_generation_value);
            activate.push(", pending_retry_failure_id = ");
            activate.push_bind(failure_id);
            activate.push(", stop_failure_id = NULL WHERE topology_hash = ");
            activate.push_bind(topology_hash.as_slice());
            activate.push(" AND partition_hash = ");
            activate.push_bind(partition_hash.as_slice());
            activate.push(" AND active_generation = ");
            activate.push_bind(old_generation);
            activate.push(" AND stop_failure_id = ");
            activate.push_bind(failure_id);
            let result = activate.build().execute(&mut *tx).await.map_err(|error| {
                protocol_storage_error::<DB>("activate projection repair generation", error)
            })?;
            if DB::rows_affected(&result) != 1 {
                return Err(corrupt_storage(
                    "projection stop fence changed while its partition lock was held",
                ));
            }
            tx.commit()
                .await
                .map_err(|error| protocol_storage_error::<DB>("commit projection repair", error))?;
            Ok(next_generation)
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

    fn discard_projection_input<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<ProjectionFailure, ProjectionProtocolError>> + Send + 'a {
        async move {
            let mut tx = self
                .pool()
                .begin_with(DB::BEGIN_READ_THEN_WRITE)
                .await
                .map_err(|error| protocol_storage_error::<DB>("begin projection discard", error))?;
            let Some(state) = lock_existing_partition_in_tx(&mut tx, topology, partition).await?
            else {
                return Err(ProjectionProtocolError::InvalidBatch(
                    "cannot discard an input of an unknown projection partition".into(),
                ));
            };
            let failure = failure_in_tx(
                &mut tx,
                topology,
                partition,
                failure_id,
                &state.change_epoch,
            )
            .await?
            .map(|stored| stored.failure);
            let receipt = match &failure {
                Some(failure) => receipt_in_tx(&mut tx, &discarded_input(failure)?, &state).await?,
                None => None,
            };
            let plan = plan_discard(
                topology,
                partition,
                state.active_generation,
                state.stopped_failure_id.as_deref(),
                failure_id,
                failure.as_ref(),
                receipt.as_ref(),
            )?;
            let failure = failure.expect("plan_discard found the failure");
            let DiscardPlan::Discard(input) = plan else {
                return Ok(failure);
            };
            insert_input_receipt_in_tx(&mut tx, &input, &failure.change).await?;

            let mut resume = QueryBuilder::<DB>::new(
                "UPDATE projection_partitions SET stop_failure_id = NULL WHERE topology_hash = ",
            );
            resume.push_bind(topology.digest().as_slice());
            resume.push(" AND partition_hash = ");
            resume.push_bind(partition.digest().as_slice());
            resume.push(" AND stop_failure_id = ");
            resume.push_bind(failure_id);
            let result = resume.build().execute(&mut *tx).await.map_err(|error| {
                protocol_storage_error::<DB>("resume projection partition", error)
            })?;
            if DB::rows_affected(&result) != 1 {
                return Err(corrupt_storage(
                    "projection stop fence changed while its partition lock was held",
                ));
            }
            tx.commit().await.map_err(|error| {
                protocol_storage_error::<DB>("commit projection discard", error)
            })?;
            Ok(failure)
        }
    }

    fn projection_failure_location<'a>(
        &'a self,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<Option<ProjectionFailureLocation>, ProjectionProtocolError>>
           + Send
           + 'a {
        async move {
            let mut builder = QueryBuilder::<DB>::new(
                "SELECT partition.topology_bytes, partition.topology_hash, \
                 partition.partition_bytes, partition.partition_hash \
                 FROM projection_failures failure \
                 INNER JOIN projection_partitions partition \
                 ON partition.topology_hash = failure.topology_hash \
                 AND partition.partition_hash = failure.partition_hash \
                 WHERE failure.failure_id = ",
            );
            builder.push_bind(failure_id);
            let Some(row) = builder
                .build()
                .fetch_optional(self.pool())
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("resolve projection failure location", error)
                })?
            else {
                return Ok(None);
            };

            let topology_bytes: Vec<u8> = row.try_get("topology_bytes").map_err(|error| {
                protocol_storage_error::<DB>("decode repair topology bytes", error)
            })?;
            let topology = ProjectorTopologyId::from_canonical_bytes(&topology_bytes)?;
            let topology_hash: Vec<u8> = row.try_get("topology_hash").map_err(|error| {
                protocol_storage_error::<DB>("decode repair topology hash", error)
            })?;
            verify_digest(
                &topology_hash,
                topology.digest(),
                "projection repair topology",
            )?;

            let partition_bytes: Vec<u8> = row.try_get("partition_bytes").map_err(|error| {
                protocol_storage_error::<DB>("decode repair partition bytes", error)
            })?;
            let partition = PartitionId::new(partition_bytes)?;
            let partition_hash: Vec<u8> = row.try_get("partition_hash").map_err(|error| {
                protocol_storage_error::<DB>("decode repair partition hash", error)
            })?;
            verify_digest(
                &partition_hash,
                partition.digest(),
                "projection repair partition",
            )?;

            Ok(Some(ProjectionFailureLocation {
                topology,
                partition,
            }))
        }
    }

    fn stopped_projection_failures<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
    ) -> impl Future<Output = Result<Vec<StoppedProjectionFailure>, ProjectionProtocolError>> + Send + 'a
    {
        async move {
            let topology_hash = topology.digest();
            // `projection_partitions_stopped_idx` holds only stopped
            // partitions, so this reads those and nothing else.
            let mut builder = QueryBuilder::<DB>::new(
                "SELECT partition.stop_failure_id, failure.failure_code \
                 FROM projection_partitions partition \
                 LEFT JOIN projection_failures failure \
                 ON failure.failure_id = partition.stop_failure_id \
                 WHERE partition.stop_failure_id IS NOT NULL \
                 AND partition.topology_hash = ",
            );
            builder.push_bind(topology_hash.as_slice());
            builder.push(" ORDER BY partition.stop_failure_id");
            builder
                .build()
                .fetch_all(self.pool())
                .await
                .map_err(|error| {
                    protocol_storage_error::<DB>("list stopped projection failures", error)
                })?
                .iter()
                .map(|row| {
                    let decode = |error| {
                        protocol_storage_error::<DB>("decode stopped projection failure", error)
                    };
                    let failure_id: String = row.try_get("stop_failure_id").map_err(decode)?;
                    let failure_code: Option<String> =
                        row.try_get("failure_code").map_err(decode)?;
                    let failure_code = failure_code.ok_or_else(|| {
                        ProjectionProtocolError::StorageCorruption(
                            "a stopped partition names a failure that is not stored".into(),
                        )
                    })?;
                    Ok(StoppedProjectionFailure {
                        failure_id,
                        failure_code,
                    })
                })
                .collect()
        }
    }
}
