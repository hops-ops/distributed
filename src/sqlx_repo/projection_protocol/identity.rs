//! An input's receipt and its stream's head: the durable facts the shared
//! [`classify_input`] decides from, and the writes that record an applied
//! input.

use super::*;

pub(super) fn verify_stored_change(
    state: &PartitionState,
    change: &ProjectionChangeCursor,
) -> Result<(), ProjectionProtocolError> {
    if change.epoch() != &state.change_epoch || change.position() > state.change_head {
        return Err(corrupt_storage(
            "stored projection outcome change is outside its partition head",
        ));
    }
    Ok(())
}

/// The partition's receipt for the input's message id.
pub(super) async fn receipt_in_tx<DB>(
    tx: &mut Transaction<'_, DB>,
    input: &TrustedProjectionInput,
    state: &PartitionState,
) -> Result<Option<StoredReceipt>, ProjectionProtocolError>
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
    let topology_hash = input.topology.digest();
    let partition_hash = input.partition.digest();
    let mut builder = QueryBuilder::<DB>::new(
        "SELECT input_hash, causation_id, change_epoch, change_position \
         FROM projection_input_receipts WHERE topology_hash = ",
    );
    builder.push_bind(topology_hash.as_slice());
    builder.push(" AND partition_hash = ");
    builder.push_bind(partition_hash.as_slice());
    builder.push(" AND message_id = ");
    builder.push_bind(input.message_id.as_str());
    let Some(row) = builder
        .build()
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| protocol_storage_error::<DB>("load projection input receipt", error))?
    else {
        return Ok(None);
    };
    let fingerprint = decode_digest(
        row.try_get("input_hash")
            .map_err(|error| protocol_storage_error::<DB>("decode receipt input hash", error))?,
        "projection input",
    )?;
    let change_epoch: String = row
        .try_get("change_epoch")
        .map_err(|error| protocol_storage_error::<DB>("decode receipt change epoch", error))?;
    let change = ProjectionChangeCursor::new(
        input.topology.clone(),
        input.partition.clone(),
        ProjectionEpoch::new(change_epoch)?,
        from_i64::<DB>(
            row.try_get("change_position").map_err(|error| {
                protocol_storage_error::<DB>("decode receipt change position", error)
            })?,
            "receipt change position",
        )?,
    )?;
    verify_stored_change(state, &change)?;
    Ok(Some(StoredReceipt {
        fingerprint: ProjectionInputFingerprint::from_digest(fingerprint),
        causation_id: row
            .try_get("causation_id")
            .map_err(|error| protocol_storage_error::<DB>("decode receipt causation ID", error))?,
        change,
    }))
}

/// The newest position the partition applied from `version`'s stream; none
/// for an unversioned input.
pub(super) async fn stream_head_in_tx<DB>(
    tx: &mut Transaction<'_, DB>,
    topology: &ProjectorTopologyId,
    partition: &PartitionId,
    version: Option<&StreamVersion>,
) -> Result<Option<StreamPosition>, ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let Some(version) = version else {
        return Ok(None);
    };
    let topology_hash = topology.digest();
    let partition_hash = partition.digest();
    let stream_hash = version.stream_digest();
    let mut builder = QueryBuilder::<DB>::new(
        "SELECT stream_bytes, sequence, publication_ordinal \
         FROM projection_stream_heads WHERE topology_hash = ",
    );
    builder.push_bind(topology_hash.as_slice());
    builder.push(" AND partition_hash = ");
    builder.push_bind(partition_hash.as_slice());
    builder.push(" AND stream_hash = ");
    builder.push_bind(stream_hash.as_slice());
    let Some(row) = builder
        .build()
        .fetch_optional(&mut **tx)
        .await
        .map_err(|error| protocol_storage_error::<DB>("load projection stream head", error))?
    else {
        return Ok(None);
    };
    let stream_bytes: Vec<u8> = row
        .try_get("stream_bytes")
        .map_err(|error| protocol_storage_error::<DB>("decode stream head bytes", error))?;
    if stream_bytes != version.stream_bytes() {
        return Err(corrupt_storage(
            "projection stream head hash lookup resolved another stream",
        ));
    }
    let sequence = from_i64::<DB>(
        row.try_get("sequence")
            .map_err(|error| protocol_storage_error::<DB>("decode stream head sequence", error))?,
        "stream head sequence",
    )?;
    let ordinal = u32::try_from(from_i64::<DB>(
        row.try_get("publication_ordinal").map_err(|error| {
            protocol_storage_error::<DB>("decode stream head publication ordinal", error)
        })?,
        "stream head publication ordinal",
    )?)
    .map_err(|_| corrupt_storage("stream head publication ordinal is out of range"))?;
    Ok(Some(StreamPosition::new(sequence, ordinal)))
}

/// Classify an input of the locked (or snapshot-read) partition `state`,
/// with the head of its stream the classification read.
pub(super) async fn input_disposition_in_tx<DB>(
    tx: &mut Transaction<'_, DB>,
    input: &TrustedProjectionInput,
    state: &PartitionState,
) -> Result<(ProjectionInputDisposition, Option<StreamPosition>), ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Option<String>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let receipt = receipt_in_tx(tx, input, state).await?;
    let head = stream_head_in_tx(
        tx,
        &input.topology,
        &input.partition,
        input.version.as_ref(),
    )
    .await?;
    let pending_retry = match &state.pending_retry_failure_id {
        Some(failure_id) => Some(
            failure_in_tx(
                tx,
                &input.topology,
                &input.partition,
                failure_id,
                &state.change_epoch,
            )
            .await?
            .ok_or_else(|| {
                corrupt_storage(format!(
                    "pending projection retry failure `{failure_id}` is missing"
                ))
            })?,
        ),
        None => None,
    };
    let disposition = classify_input(
        input,
        receipt.as_ref(),
        head,
        pending_retry.as_ref().map(|stored| &stored.failure),
    )?;
    Ok((disposition, head))
}

/// Record that the input applied, its last change being `change`.
pub(super) async fn insert_input_receipt_in_tx<DB>(
    tx: &mut Transaction<'_, DB>,
    input: &TrustedProjectionInput,
    change: &ProjectionChangeCursor,
) -> Result<(), ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
{
    let topology_hash = input.topology.digest();
    let partition_hash = input.partition.digest();
    let input_hash = input.fingerprint.digest();
    let mut builder = QueryBuilder::<DB>::new(
        "INSERT INTO projection_input_receipts \
         (topology_hash, partition_hash, message_id, input_hash, causation_id, \
         change_epoch, change_position) VALUES (",
    );
    builder.push_bind(topology_hash.as_slice());
    builder.push(", ");
    builder.push_bind(partition_hash.as_slice());
    builder.push(", ");
    builder.push_bind(input.message_id.as_str());
    builder.push(", ");
    builder.push_bind(input_hash.as_slice());
    builder.push(", ");
    builder.push_bind(input.causation_id.as_str());
    builder.push(", ");
    builder.push_bind(change.epoch().as_str());
    builder.push(", ");
    builder.push_bind(to_i64::<DB>(
        change.position(),
        "projection change position",
    )?);
    builder.push(") ON CONFLICT DO NOTHING");
    let result =
        builder.build().execute(&mut **tx).await.map_err(|error| {
            protocol_storage_error::<DB>("insert projection input receipt", error)
        })?;
    if DB::rows_affected(&result) != 1 {
        return Err(corrupt_storage(
            "projection input receipt collided while its partition lock was held",
        ));
    }
    Ok(())
}

/// Move the head of the input's stream to `position`.
pub(super) async fn store_stream_head_in_tx<DB>(
    tx: &mut Transaction<'_, DB>,
    input: &TrustedProjectionInput,
    position: StreamPosition,
) -> Result<(), ProjectionProtocolError>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
{
    let version = input
        .version
        .as_ref()
        .ok_or_else(|| corrupt_storage("an unversioned input has no stream head"))?;
    let topology_hash = input.topology.digest();
    let partition_hash = input.partition.digest();
    let stream_hash = version.stream_digest();
    let stream_bytes = version.stream_bytes();
    let mut builder = QueryBuilder::<DB>::new(
        "INSERT INTO projection_stream_heads \
         (topology_hash, partition_hash, stream_hash, stream_bytes, sequence, \
         publication_ordinal) VALUES (",
    );
    builder.push_bind(topology_hash.as_slice());
    builder.push(", ");
    builder.push_bind(partition_hash.as_slice());
    builder.push(", ");
    builder.push_bind(stream_hash.as_slice());
    builder.push(", ");
    builder.push_bind(stream_bytes.as_slice());
    builder.push(", ");
    builder.push_bind(to_i64::<DB>(position.sequence(), "stream head sequence")?);
    builder.push(", ");
    builder.push_bind(i64::from(position.publication_ordinal()));
    // Monotonic on its own: an older position never replaces a newer one,
    // whether or not the caller holds the partition lock.
    builder.push(
        ") ON CONFLICT (topology_hash, partition_hash, stream_hash) DO UPDATE SET \
         sequence = excluded.sequence, publication_ordinal = excluded.publication_ordinal \
         WHERE excluded.sequence > projection_stream_heads.sequence \
         OR (excluded.sequence = projection_stream_heads.sequence \
         AND excluded.publication_ordinal > projection_stream_heads.publication_ordinal)",
    );
    builder
        .build()
        .execute(&mut **tx)
        .await
        .map_err(|error| protocol_storage_error::<DB>("store projection stream head", error))?;
    Ok(())
}
