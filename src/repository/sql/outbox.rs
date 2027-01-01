//! Delivery rows shared by native SQL and cell-local SQL. Transactions belong
//! to the caller, so these inserts join the command's event and receipt writes.

#[cfg(any(
    feature = "sqlite",
    all(feature = "cloudflare-workers", target_arch = "wasm32")
))]
use super::timestamp_micros;
use super::{json_error, signed, unsigned, SqlBind, SqlExecutor, SqlPart, SqlRow, Statement};
use crate::outbox::{OutboxMessage, OutboxMessageStatus};
use crate::outbox_worker::store::ensure_active_claim;
#[cfg(any(
    feature = "sqlite",
    all(feature = "cloudflare-workers", target_arch = "wasm32")
))]
use crate::outbox_worker::ClaimOutboxMessages;
use crate::outbox_worker::{OutboxBacklogStats, OutboxClaimRef};
use crate::repository::RepositoryError;
use std::borrow::Cow;
use std::time::{Duration, SystemTime};

fn optional(value: Option<SqlBind<'_>>) -> SqlPart<'_> {
    value
        .map(SqlPart::Bind)
        .unwrap_or_else(|| SqlPart::Sql("NULL".into()))
}

/// Insert `messages` in the caller's transaction, at most
/// `max_bind_params` bindings per statement.
///
/// A message whose id is already stored is skipped when it is the same
/// message ([`OutboxMessage::is_same_message`]): an external fact relayed
/// twice while the first is still in the outbox. A stored row that failed
/// (gave up publishing) is put back in the queue: the producer offers the
/// message again. Any other message under a stored id is
/// [`RepositoryError::DuplicateOutboxMessage`]. A row a
/// concurrent transaction inserts first is compared once it commits
/// (`ON CONFLICT DO NOTHING` waits for it).
///
/// A chunk is read back by primary key when its insert skipped a row, or
/// always where the executor's row count is not exact.
pub(crate) async fn insert<E: SqlExecutor>(
    executor: &mut E,
    messages: &[OutboxMessage],
    max_bind_params: usize,
) -> Result<(), RepositoryError> {
    for (statement, chunk) in insert_plans(messages, max_bind_params)? {
        let written = executor.execute(statement).await?;
        if !E::EXACT_ROW_COUNT || written != chunk.len() as u64 {
            confirm_stored(executor, chunk).await?;
        }
    }
    Ok(())
}

/// The insert statements of `messages`, each with the messages it writes,
/// binding at most `max_bind_params` values (twenty per row).
fn insert_plans(
    messages: &[OutboxMessage],
    max_bind_params: usize,
) -> Result<Vec<(Statement<'_>, &[OutboxMessage])>, RepositoryError> {
    const COLUMNS: usize = 20;
    if max_bind_params < COLUMNS {
        return Err(RepositoryError::Model(
            "SQL executor cannot bind one outbox row".into(),
        ));
    }
    messages
        .chunks(max_bind_params / COLUMNS)
        .map(|chunk| Ok((insert_statement(chunk)?, chunk)))
        .collect()
}

/// Every message of `chunk` is stored as itself.
async fn confirm_stored<E: SqlExecutor>(
    executor: &mut E,
    chunk: &[OutboxMessage],
) -> Result<(), RepositoryError> {
    let mut query = Statement::new("SELECT ")
        .sql(E::OUTBOX_SELECT)
        .sql(" FROM outbox_messages WHERE message_id IN (");
    for (index, message) in chunk.iter().enumerate() {
        if index != 0 {
            query.push(", ");
        }
        query.push_bind(message.id());
    }
    query.push(")");
    let stored = executor
        .query(query)
        .await?
        .into_iter()
        .map(|row| from_row(row).map(|stored| (stored.id.clone(), stored)))
        .collect::<Result<std::collections::HashMap<_, _>, _>>()?;
    for message in chunk {
        let Some(stored) = stored
            .get(message.id())
            .filter(|stored| stored.is_same_message(message))
        else {
            return Err(RepositoryError::DuplicateOutboxMessage {
                id: message.id().to_string(),
            });
        };
        if stored.status == OutboxMessageStatus::Failed {
            executor
                .execute(requeue_statement::<E>(message.id(), crate::time::now())?)
                .await?;
        }
    }
    Ok(())
}

/// One multi-row insert of `chunk`, skipping ids already stored. Payloads
/// are borrowed; optional NULLs are SQL literals, never stringified values
/// or untyped driver bindings.
fn insert_statement(chunk: &[OutboxMessage]) -> Result<Statement<'_>, RepositoryError> {
    let mut statement = Statement::new("INSERT INTO outbox_messages (message_id, event_type, payload, payload_codec, payload_codec_version, destination, metadata, status, created_at, next_available_at, claimed_by, claimed_until, attempts, last_error, source_aggregate_type, source_aggregate_id, source_sequence, source_ordinal, correlation_id, causation_id) VALUES ");
    for (index, message) in chunk.iter().enumerate() {
        if index != 0 {
            statement.push(", ");
        }
        statement.push("(");
        let values = [
            Some(SqlBind::from(message.id())),
            Some(SqlBind::from(message.event_type.as_str())),
            Some(SqlBind::Bytes(Cow::Borrowed(&message.payload))),
            Some(SqlBind::from(message.payload_codec.as_str())),
            Some(SqlBind::Integer(i64::from(message.payload_codec_version))),
            message.destination.as_deref().map(SqlBind::from),
            Some(SqlBind::Metadata(
                serde_json::to_string(&message.metadata).map_err(json_error)?,
            )),
            Some(SqlBind::from(message.status.as_str())),
            Some(SqlBind::timestamp(message.created_at)?),
            // A new row is claimable at once; only a release delays it.
            Some(SqlBind::timestamp(message.created_at)?),
            message.worker_id.as_deref().map(SqlBind::from),
            message.leased_until.map(SqlBind::timestamp).transpose()?,
            Some(SqlBind::Integer(i64::from(message.attempts))),
            message.last_error.as_deref().map(SqlBind::from),
            message.source_aggregate_type.as_deref().map(SqlBind::from),
            message.source_aggregate_id.as_deref().map(SqlBind::from),
            message
                .source_sequence
                .map(|value| signed(value, "outbox source sequence").map(SqlBind::Integer))
                .transpose()?,
            Some(SqlBind::Integer(i64::from(message.source_ordinal))),
            message.correlation_id().map(SqlBind::from),
            message.causation_id().map(SqlBind::from),
        ];
        for (column, value) in values.into_iter().enumerate() {
            if column != 0 {
                statement.push(", ");
            }
            statement.part(optional(value));
        }
        statement.push(")");
    }
    statement.push(" ON CONFLICT (message_id) DO NOTHING");
    Ok(statement)
}

pub(crate) fn from_row(row: impl SqlRow) -> Result<OutboxMessage, RepositoryError> {
    let status_text = row.text("status")?;
    let status = status_text
        .parse::<OutboxMessageStatus>()
        .map_err(|_| RepositoryError::Model(format!("outbox status `{status_text}` is invalid")))?;
    let mut metadata: std::collections::HashMap<String, String> =
        serde_json::from_str(&row.text("metadata")?).map_err(json_error)?;
    for column in ["correlation_id", "causation_id"] {
        if let Some(value) = row.optional_text(column)? {
            metadata.insert(column.into(), value);
        }
    }
    let created_at = row.timestamp("created_at")?;
    // Only a release with a backoff moves `next_available_at` past creation.
    let available_at = Some(row.timestamp("next_available_at")?).filter(|at| *at > created_at);
    Ok(OutboxMessage {
        id: row.text("message_id")?,
        event_type: row.text("event_type")?,
        payload: row.bytes("payload")?,
        payload_codec: row.text("payload_codec")?,
        payload_codec_version: u16::try_from(row.integer("payload_codec_version")?)
            .map_err(|_| RepositoryError::Model("invalid outbox payload codec version".into()))?,
        status,
        metadata,
        created_at,
        worker_id: row.optional_text("claimed_by")?,
        leased_until: row.optional_timestamp("claimed_until")?,
        attempts: u32::try_from(row.integer("attempts")?)
            .map_err(|_| RepositoryError::Model("invalid outbox attempts".into()))?,
        last_error: row.optional_text("last_error")?,
        destination: row.optional_text("destination")?,
        source_aggregate_type: row.optional_text("source_aggregate_type")?,
        source_aggregate_id: row.optional_text("source_aggregate_id")?,
        source_sequence: row
            .optional_integer("source_sequence")?
            .map(|value| unsigned(value, "outbox source sequence"))
            .transpose()?,
        source_ordinal: u32::try_from(row.integer("source_ordinal")?)
            .map_err(|_| RepositoryError::Model("invalid outbox source ordinal".into()))?,
        available_at,
    })
}

/// Rows a claim may take at `now`: pending and due, or in flight with an
/// expired lease. The leading term is the claim index's own WHERE clause,
/// which SQLite needs to see verbatim before it uses that index.
#[cfg(any(
    feature = "sqlite",
    all(feature = "cloudflare-workers", target_arch = "wasm32")
))]
fn claimable(statement: &mut Statement<'_>, now: i64) {
    statement.push(
        "status IN ('pending', 'in_flight') AND ((status = 'pending' AND next_available_at <= ",
    );
    statement.push_bind(now);
    statement.push(") OR (status = 'in_flight' AND (claimed_until IS NULL OR claimed_until <= ");
    statement.push_bind(now);
    statement.push(")))");
}

#[cfg(any(
    feature = "sqlite",
    all(feature = "cloudflare-workers", target_arch = "wasm32")
))]
fn destination(statement: &mut Statement<'_>, request: &ClaimOutboxMessages) {
    if let Some(destination) = request.destination.as_deref() {
        statement.push(" AND destination = ");
        statement.push_bind(destination);
    }
}

/// The claim's stream-order term for the row named `row`: a row of a stream
/// is claimable only when no earlier row of its stream (by source sequence,
/// then ordinal) is left in the outbox, other than the rows this claim has
/// already taken (`{except}`, a condition on `earlier.message_id` that each
/// store fills in, or nothing). A stream is the rows of one source with one
/// destination, so a send to one queue never waits for a row bound
/// elsewhere (`COALESCE` makes no destination one value, as the stream index
/// has it). Published rows are deleted, so an earlier row still here is
/// pending, in flight or failed, and the rows behind it wait for it. Rows of
/// no stream, or with no source sequence, are not held.
pub(crate) const STREAM_ORDER: &str = "({row}.source_aggregate_type IS NULL OR NOT EXISTS (\
     SELECT 1 FROM outbox_messages AS earlier \
     WHERE earlier.source_aggregate_type = {row}.source_aggregate_type \
     AND earlier.source_aggregate_id = {row}.source_aggregate_id \
     AND COALESCE(earlier.destination, '') = COALESCE({row}.destination, '') \
     AND (earlier.source_sequence, earlier.source_ordinal) \
     < ({row}.source_sequence, {row}.source_ordinal){except}))";

/// [`STREAM_ORDER`] for SQLite, excepting the rows `held` by this claim.
/// The ids go in as one JSON array bind, since a cell's SQLite takes at most
/// 100 bound values per statement.
#[cfg(any(
    feature = "sqlite",
    all(feature = "cloudflare-workers", target_arch = "wasm32")
))]
fn in_stream_order(statement: &mut Statement<'_>, held: &[&str]) -> Result<(), RepositoryError> {
    let term = STREAM_ORDER.replace("{row}", "outbox_messages");
    let (head, tail) = term.split_once("{except}").expect("an except slot");
    statement.push(format!(" AND {head}"));
    if !held.is_empty() {
        statement.push(" AND earlier.message_id NOT IN (SELECT value FROM json_each(");
        let held = serde_json::to_string(held)
            .map_err(|error| RepositoryError::Model(error.to_string()))?;
        statement.push_bind(SqlBind::Text(held));
        statement.push("))");
    }
    statement.push(tail.to_string());
    Ok(())
}

/// SQLite has no row-lock/SKIP LOCKED claim. Both SQLx SQLite and cells use
/// this candidate scan plus conditional update in a caller-owned transaction.
///
/// A claim runs in rounds: each takes the claimable rows (for a stream, the
/// first row not yet claimed), so the next round may take the rows behind
/// the ones it took. It stops when the batch is full or a round takes no
/// row of a stream.
#[cfg(any(
    feature = "sqlite",
    all(feature = "cloudflare-workers", target_arch = "wasm32")
))]
pub(crate) async fn claim_sqlite<E: SqlExecutor>(
    executor: &mut E,
    request: ClaimOutboxMessages,
    now: SystemTime,
) -> Result<Vec<OutboxMessage>, RepositoryError> {
    if request.batch_size == 0 {
        return Ok(Vec::new());
    }
    let deadline = now
        .checked_add(request.lease)
        .ok_or_else(|| RepositoryError::Model("failed to compute outbox lease deadline".into()))?;
    let deadline = timestamp_micros(deadline)?;
    let now = timestamp_micros(now)?;
    let mut claimed: Vec<OutboxMessage> = Vec::new();
    let mut requested = request.message_ids.clone();
    loop {
        let remaining = request.batch_size - claimed.len();
        let ids = if let Some(ids) = &requested {
            ids.clone()
        } else {
            let held: Vec<&str> = claimed.iter().map(OutboxMessage::id).collect();
            let mut query = Statement::new("SELECT message_id FROM outbox_messages WHERE ");
            claimable(&mut query, now);
            destination(&mut query, &request);
            in_stream_order(&mut query, &held)?;
            query.push(" ORDER BY created_at ASC, message_id ASC LIMIT ");
            query.push_bind(signed(remaining as u64, "outbox claim limit")?);
            executor
                .query(query)
                .await?
                .into_iter()
                .map(|row| row.text("message_id"))
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut round = Vec::new();
        for id in ids {
            if round.len() >= remaining {
                break;
            }
            let mut update =
                Statement::new("UPDATE outbox_messages SET status = 'in_flight', claimed_by = ")
                    .bind(request.worker_id.as_str().into())
                    .sql(", claimed_until = ")
                    .bind(deadline.into())
                    .sql(", attempts = attempts + 1, updated_at = ")
                    .sql(E::NOW)
                    .sql(" WHERE message_id = ")
                    .bind(id.as_str().into())
                    .sql(" AND ");
            let held: Vec<&str> = claimed
                .iter()
                .chain(&round)
                .map(OutboxMessage::id)
                .collect();
            claimable(&mut update, now);
            destination(&mut update, &request);
            in_stream_order(&mut update, &held)?;
            if executor.execute(update).await? == 0 {
                continue;
            }
            let rows = executor
                .query(
                    Statement::new("SELECT ")
                        .sql(E::OUTBOX_SELECT)
                        .sql(" FROM outbox_messages WHERE message_id = ")
                        .bind(id.as_str().into()),
                )
                .await?;
            let row = rows
                .into_iter()
                .next()
                .ok_or_else(|| RepositoryError::NotFound { id })?;
            round.push(from_row(row)?);
        }
        let more = round
            .iter()
            .any(|message| message.source_aggregate_type.is_some());
        if let Some(ids) = &mut requested {
            ids.retain(|id| !round.iter().any(|message| message.id() == id));
        }
        claimed.extend(round);
        if !more || claimed.len() >= request.batch_size {
            return Ok(claimed);
        }
    }
}

/// Rows of one status, oldest first.
pub(crate) async fn by_status<E: SqlExecutor>(
    executor: &mut E,
    status: OutboxMessageStatus,
    limit: i64,
) -> Result<Vec<OutboxMessage>, RepositoryError> {
    executor
        .query(
            Statement::new("SELECT ")
                .sql(E::OUTBOX_SELECT)
                .sql(" FROM outbox_messages WHERE status = ")
                .bind(status.as_str().into())
                .sql(" ORDER BY created_at ASC, message_id ASC LIMIT ")
                .bind(limit.into()),
        )
        .await?
        .into_iter()
        .map(from_row)
        .collect()
}

/// How many rows are pending, and since when.
pub(crate) async fn backlog<E: SqlExecutor>(
    executor: &mut E,
) -> Result<OutboxBacklogStats, RepositoryError> {
    let rows = executor
        .query(Statement::new(
            "SELECT COUNT(*) AS pending, MIN(created_at) AS oldest FROM outbox_messages \
             WHERE status = 'pending'",
        ))
        .await?;
    let row = rows
        .first()
        .ok_or_else(|| RepositoryError::Model("outbox count returned no row".into()))?;
    Ok(OutboxBacklogStats {
        pending: usize::try_from(row.integer("pending")?)
            .map_err(|_| RepositoryError::Model("outbox count is not representable".into()))?,
        oldest_created_at: row.optional_timestamp("oldest")?,
    })
}

pub(crate) enum Transition<'a> {
    Complete,
    /// Back to pending, claimable again after the delay.
    Release(&'a str, Duration),
    /// Back to pending, claimable at once, unattempted: the claim's attempt
    /// is taken back and the last error is kept.
    HandBack,
    Fail(&'a str),
}

/// Acknowledgement removes delivery work. Event history and command-replay
/// evidence are separate records and are never reconstructed from this table.
pub(crate) async fn transition<E: SqlExecutor>(
    executor: &mut E,
    claim: &OutboxClaimRef,
    transition: Transition<'_>,
    now: SystemTime,
) -> Result<(), RepositoryError> {
    let mut statement = match transition {
        Transition::Complete => Statement::new("DELETE FROM outbox_messages"),
        Transition::HandBack => {
            let mut statement = Statement::new(
                "UPDATE outbox_messages SET status = 'pending', claimed_by = NULL, \
                 claimed_until = NULL, attempts = attempts - 1, next_available_at = ",
            );
            statement.push_bind(SqlBind::timestamp(now)?);
            statement.push(", updated_at = ");
            statement.push(E::NOW);
            statement
        }
        Transition::Release(error, _) | Transition::Fail(error) => {
            let released = matches!(transition, Transition::Release(..));
            let mut statement = Statement::new("UPDATE outbox_messages SET status = ")
                .bind(if released { "pending" } else { "failed" }.into())
                .sql(", claimed_by = NULL, claimed_until = NULL, last_error = ");
            statement.part(optional((!error.is_empty()).then(|| error.into())));
            statement.push(if released {
                ", next_available_at = "
            } else {
                ", failed_at = "
            });
            statement.push_bind(SqlBind::timestamp(match transition {
                Transition::Release(_, retry_after) => now + retry_after,
                _ => now,
            })?);
            statement.push(", updated_at = ");
            statement.push(E::NOW);
            statement
        }
    };
    statement.push(" WHERE message_id = ");
    statement.push_bind(claim.message_id.as_str());
    statement.push(" AND status = 'in_flight' AND claimed_by = ");
    statement.push_bind(claim.worker_id.as_str());
    statement.push(" AND attempts = ");
    statement.push_bind(i64::from(claim.attempt));
    statement.push(" AND claimed_until > ");
    statement.push_bind(SqlBind::timestamp(now)?);
    if executor.execute(statement).await? > 0 {
        return Ok(());
    }
    let row = executor
        .query(
            Statement::new("SELECT ")
                .sql(E::OUTBOX_SELECT)
                .sql(" FROM outbox_messages WHERE message_id = ")
                .bind(claim.message_id.as_str().into()),
        )
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| RepositoryError::NotFound {
            id: claim.message_id.clone(),
        })?;
    let message = from_row(row)?;
    ensure_active_claim(&message, Some(claim), now)?;
    Err(RepositoryError::InvalidState {
        id: claim.message_id.clone(),
        expected: "settled outbox claim",
        actual: "conditional settlement changed no row".into(),
    })
}

/// The update that puts `message_id` back in the queue, claimable at
/// `now`, if it is failed.
fn requeue_statement<E: SqlExecutor>(
    message_id: &str,
    now: SystemTime,
) -> Result<Statement<'_>, RepositoryError> {
    let mut statement = Statement::new(
        "UPDATE outbox_messages SET status = 'pending', attempts = 0, failed_at = NULL, \
         next_available_at = ",
    );
    statement.push_bind(SqlBind::timestamp(now)?);
    statement.push(", updated_at = ");
    statement.push(E::NOW);
    statement.push(" WHERE status = 'failed' AND message_id = ");
    statement.push_bind(message_id);
    Ok(statement)
}

/// Put a failed row back in the queue with a fresh attempt count, claimable
/// at once.
pub(crate) async fn requeue_failed<E: SqlExecutor>(
    executor: &mut E,
    message_id: &str,
    now: SystemTime,
) -> Result<(), RepositoryError> {
    if executor
        .execute(requeue_statement::<E>(message_id, now)?)
        .await?
        > 0
    {
        return Ok(());
    }
    let row = executor
        .query(
            Statement::new("SELECT ")
                .sql(E::OUTBOX_SELECT)
                .sql(" FROM outbox_messages WHERE message_id = ")
                .bind(message_id.into()),
        )
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| RepositoryError::NotFound {
            id: message_id.to_string(),
        })?;
    let message = from_row(row)?;
    Err(RepositoryError::InvalidState {
        id: message_id.to_string(),
        expected: "failed",
        actual: format!("{:?}", message.status),
    })
}

/// Delete a failed row and record it as a discarded dead letter, in the
/// caller's transaction. See [`OutboxStore::discard_failed`].
///
/// The delete comes first and is conditional on the row being failed, so a
/// requeue that wins the race leaves nothing deleted and nothing recorded:
/// the row is either discarded or requeued, never both.
///
/// [`OutboxStore::discard_failed`]: crate::outbox_worker::OutboxStore::discard_failed
#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub(crate) async fn discard_failed<E: SqlExecutor>(
    executor: &mut E,
    message_id: &str,
    now: SystemTime,
) -> Result<String, RepositoryError> {
    let deleted = executor
        .query(
            Statement::new("DELETE FROM outbox_messages WHERE status = 'failed' AND message_id = ")
                .bind(message_id.into())
                .sql(" RETURNING ")
                .sql(E::OUTBOX_SELECT),
        )
        .await?;
    let Some(row) = deleted.into_iter().next() else {
        let row = executor
            .query(
                Statement::new("SELECT ")
                    .sql(E::OUTBOX_SELECT)
                    .sql(" FROM outbox_messages WHERE message_id = ")
                    .bind(message_id.into()),
            )
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| RepositoryError::NotFound {
                id: message_id.to_string(),
            })?;
        return Err(RepositoryError::InvalidState {
            id: message_id.to_string(),
            expected: "failed",
            actual: format!("{:?}", from_row(row)?.status),
        });
    };
    let (id, dead) = crate::outbox_worker::discarded_dead_letter(&from_row(row)?, now);
    super::dead_letters::record(executor, &id, &dead, now).await?;
    super::dead_letters::discard(executor, &id, now).await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_plans_bound_rows_and_borrow_payloads() {
        let messages = (0..3)
            .map(|n| {
                OutboxMessage::create(format!("message-{n}"), "Changed", vec![7; 4096]).unwrap()
            })
            .collect::<Vec<_>>();
        let plans = insert_plans(&messages, 40).unwrap();
        assert_eq!(plans.len(), 2);
        let payloads = plans
            .iter()
            .flat_map(|plan| &plan.0 .0)
            .filter_map(|part| match part {
                SqlPart::Bind(SqlBind::Bytes(Cow::Borrowed(bytes))) => Some(*bytes),
                SqlPart::Bind(SqlBind::Bytes(Cow::Owned(_))) => panic!("payload was copied"),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(payloads.len(), messages.len());
        for (payload, message) in payloads.iter().zip(&messages) {
            assert_eq!(payload.as_ptr(), message.payload.as_ptr());
        }
        for plan in &plans {
            assert!(
                plan.0
                     .0
                    .iter()
                    .filter(|part| matches!(part, SqlPart::Bind(_)))
                    .count()
                    <= 40
            );
        }
        assert!(insert_plans(&messages, 19).is_err());
        let mut overflow = messages;
        overflow[0].source_sequence = Some(u64::MAX);
        assert!(insert_plans(&overflow, 40).is_err());
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn stale_ack_cannot_delete_reclaimed_work_and_delivery_keeps_event_history() {
        use crate::sqlx_repo::repo::ConnectionExecutor;
        use crate::{
            CommitBatch, Entity, GetStream, SqliteRepository, StreamIdentity, StreamWrite,
            TransactionalCommit,
        };
        use std::time::{Duration, UNIX_EPOCH};

        let repo = SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        let identity = StreamIdentity::new("Item", "one").unwrap();
        let mut entity = Entity::with_id("one");
        entity.digest_empty("created").unwrap();
        let mut message = OutboxMessage::create("event-1", "Created", b"payload".to_vec()).unwrap();
        let now = UNIX_EPOCH + Duration::from_secs(100);
        message.created_at = now;
        let mut batch = CommitBatch::new(vec![StreamWrite::new(identity.clone(), &mut entity)]);
        batch.outbox_messages.push(message);
        repo.commit_batch(batch).await.unwrap();

        let mut tx = repo.pool().begin().await.unwrap();
        let first = claim_sqlite(
            &mut ConnectionExecutor::<sqlx::Sqlite>(&mut tx),
            ClaimOutboxMessages::new("same-worker", 1, Duration::from_secs(1)),
            now,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let first = OutboxClaimRef::from_message(&first[0]).unwrap();
        let expired = now + Duration::from_secs(1);
        let mut tx = repo.pool().begin().await.unwrap();
        let second = claim_sqlite(
            &mut ConnectionExecutor::<sqlx::Sqlite>(&mut tx),
            ClaimOutboxMessages::new("same-worker", 1, Duration::from_secs(60)),
            expired,
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(second[0].id(), first.message_id);
        assert_eq!(second[0].attempts, first.attempt + 1);
        assert_eq!(second[0].payload, b"payload");
        let second = OutboxClaimRef::from_message(&second[0]).unwrap();

        let mut connection = repo.pool().acquire().await.unwrap();
        let mut executor = ConnectionExecutor::<sqlx::Sqlite>(&mut connection);
        for action in [
            Transition::Complete,
            Transition::Release("late", Duration::ZERO),
            Transition::Fail("late"),
        ] {
            assert!(matches!(
                transition(&mut executor, &first, action, expired).await,
                Err(RepositoryError::InvalidState { .. })
            ));
        }
        assert_eq!(
            executor
                .query(Statement::new("SELECT message_id FROM outbox_messages"))
                .await
                .unwrap()
                .len(),
            1
        );
        transition(&mut executor, &second, Transition::Complete, expired)
            .await
            .unwrap();
        assert!(executor
            .query(Statement::new("SELECT message_id FROM outbox_messages"))
            .await
            .unwrap()
            .is_empty());
        assert!(matches!(
            transition(&mut executor, &second, Transition::Complete, expired).await,
            Err(RepositoryError::NotFound { .. })
        ));
        drop(connection);
        let restored = repo.get_stream(&identity).await.unwrap().unwrap();
        assert_eq!(restored.version(), 1);
        assert_eq!(restored.committed_version(), 1);
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn delivery_settlement_rolls_back_with_its_transaction() {
        use crate::outbox_worker::OutboxStore;
        use crate::sqlx_repo::repo::ConnectionExecutor;
        use crate::{CommitBatch, SqliteRepository, TransactionalCommit};
        use std::time::Duration;
        let repo = SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        let mut batch = CommitBatch::empty();
        batch
            .outbox_messages
            .push(OutboxMessage::create("event-1", "Changed", vec![]).unwrap());
        repo.commit_batch(batch).await.unwrap();
        let store = repo.outbox_store();
        let claimed = store
            .claim(ClaimOutboxMessages::new(
                "worker",
                1,
                Duration::from_secs(60),
            ))
            .await
            .unwrap();
        let claim = OutboxClaimRef::from_message(&claimed[0]).unwrap();
        let mut tx = repo.pool().begin().await.unwrap();
        transition(
            &mut ConnectionExecutor::<sqlx::Sqlite>(&mut tx),
            &claim,
            Transition::Complete,
            SystemTime::now(),
        )
        .await
        .unwrap();
        tx.rollback().await.unwrap();
        let remaining = store
            .messages_by_status(OutboxMessageStatus::InFlight, 1)
            .await
            .unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(OutboxClaimRef::from_message(&remaining[0]).unwrap(), claim);
        store.complete(&claim).await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM outbox_messages")
            .fetch_one(repo.pool())
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    /// A stream append reads the stream version before it inserts, and an
    /// outbox claim scans before it updates, so both must hold the write
    /// lock from the start. While another connection holds it they wait; a
    /// deferred transaction would be refused as busy the moment it wrote.
    #[cfg(feature = "sqlite")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sqlite_stream_append_and_outbox_claim_wait_for_a_concurrent_writer() {
        use crate::outbox_worker::OutboxStore;
        use crate::{
            CommitBatch, Entity, SqliteRepository, StreamIdentity, StreamWrite, TransactionalCommit,
        };
        use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

        let directory =
            std::env::temp_dir().join(format!("sqlite-write-wait-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&directory).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(directory.clone());
        let pool = SqlitePoolOptions::new()
            .max_connections(3)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(directory.join("app.sqlite"))
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        let repo = SqliteRepository::new(pool.clone());
        repo.migrate().await.unwrap();

        let append = {
            let repo = repo.clone();
            async move {
                let mut entity = Entity::with_id("one");
                entity.digest_empty("created").unwrap();
                let mut batch = CommitBatch::new(vec![StreamWrite::new(
                    StreamIdentity::new("Item", "one").unwrap(),
                    &mut entity,
                )]);
                batch.outbox_messages.push(
                    OutboxMessage::create("event-1", "Created", b"payload".to_vec()).unwrap(),
                );
                repo.commit_batch(batch)
                    .await
                    .map_err(|error| error.to_string())
            }
        };
        while_another_connection_writes(&pool, append).await;
        let claim = {
            let outbox = repo.outbox_store();
            async move {
                let claimed = outbox
                    .claim(ClaimOutboxMessages::new(
                        "worker",
                        1,
                        std::time::Duration::from_secs(60),
                    ))
                    .await
                    .map_err(|error| error.to_string())?;
                assert_eq!(claimed.len(), 1);
                Ok(())
            }
        };
        while_another_connection_writes(&pool, claim).await;
    }

    /// Two claims with the same worker id and the same lease deadline (two
    /// replicas that are both pid 1 in their containers, claiming in the same
    /// microsecond) are still two claims: a row the first holds holds its
    /// stream against the second.
    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn claims_sharing_a_worker_id_and_deadline_hold_each_others_streams() {
        use crate::sqlx_repo::repo::ConnectionExecutor;
        use crate::{CommitBatch, SqliteRepository, TransactionalCommit};
        use std::time::Duration;
        let repo = SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        let mut batch = CommitBatch::empty();
        for sequence in [1, 2] {
            let mut message =
                OutboxMessage::create(format!("event-{sequence}"), "Changed", vec![]).unwrap();
            message.source_aggregate_type = Some("order".into());
            message.source_aggregate_id = Some("o-1".into());
            message.source_sequence = Some(sequence);
            batch.outbox_messages.push(message);
        }
        repo.commit_batch(batch).await.unwrap();
        let now = SystemTime::now();
        let lease = Duration::from_secs(60);
        let mut tx = repo.pool().begin().await.unwrap();
        let mut executor = ConnectionExecutor::<sqlx::Sqlite>(&mut tx);
        let first = claim_sqlite(
            &mut executor,
            ClaimOutboxMessages::for_ids("drain:1", vec!["event-1".into()], lease),
            now,
        )
        .await
        .unwrap();
        assert_eq!(first.len(), 1);
        let second = claim_sqlite(
            &mut executor,
            ClaimOutboxMessages::new("drain:1", 10, lease),
            now,
        )
        .await
        .unwrap();
        assert!(
            second.is_empty(),
            "another claim took a row behind a held one: {:?}",
            second.iter().map(OutboxMessage::id).collect::<Vec<_>>()
        );
    }

    /// A requeue and a discard of one failed row race on Postgres: the
    /// requeue updates the row and has not committed when the discard runs.
    /// Exactly one wins: the row is pending and nothing is recorded, never
    /// both requeued and recorded as discarded.
    #[cfg(feature = "postgres")]
    #[tokio::test]
    async fn a_requeue_racing_a_discard_wins_whole_on_postgres() {
        use crate::dead_letters::DeadLetterStore;
        use crate::outbox_worker::OutboxStore;
        use crate::{CommitBatch, PostgresRepository, TransactionalCommit};
        use std::time::Duration;
        let Some((_schema, url)) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
            "DATABASE_URL",
            "Postgres outbox discard race",
            "outbox_discard_race",
        )
        .await
        else {
            return;
        };
        let four = sqlx::postgres::PgPoolOptions::new().max_connections(4);
        let pool = common::postgres::connect(four, url.parse().unwrap())
            .await
            .unwrap();
        PostgresRepository::migrate_pool(&pool).await.unwrap();
        let repo = PostgresRepository::new(pool.clone());
        let mut batch = CommitBatch::empty();
        batch
            .outbox_messages
            .push(OutboxMessage::create("race-1", "Changed", vec![]).unwrap());
        repo.commit_batch(batch).await.unwrap();
        let store = repo.outbox_store();
        let claimed = store
            .claim(ClaimOutboxMessages::new(
                "worker",
                1,
                Duration::from_secs(60),
            ))
            .await
            .unwrap();
        store
            .fail(
                &OutboxClaimRef::from_message(&claimed[0]).unwrap(),
                "rejected",
            )
            .await
            .unwrap();

        let mut requeue = pool.begin().await.unwrap();
        sqlx::query(
            "UPDATE outbox_messages SET status = 'pending', attempts = 0, failed_at = NULL \
             WHERE status = 'failed' AND message_id = 'race-1'",
        )
        .execute(&mut *requeue)
        .await
        .unwrap();
        let discard = tokio::spawn({
            let store = repo.outbox_store();
            async move { store.discard_failed("race-1").await }
        });
        // The discard reaches the row the requeue holds and waits on it.
        let mut waiting = false;
        for _ in 0..500 {
            waiting = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock' \
                 AND query LIKE '%outbox_messages%' AND query NOT LIKE '%pg_stat_activity%')",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting || discard.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        requeue.commit().await.unwrap();
        let outcome = discard.await.unwrap();

        let row = store
            .messages_by_status(OutboxMessageStatus::Pending, 10)
            .await
            .unwrap();
        let recorded = store.dead_letter("outbox-discard:race-1").await.unwrap();
        assert!(
            waiting,
            "the discard never waited for the requeue: {outcome:?}"
        );
        assert!(
            matches!(outcome, Err(RepositoryError::InvalidState { .. })),
            "the requeue won, so the discard must fail: {outcome:?}"
        );
        assert_eq!(row.len(), 1, "the requeued row is pending");
        assert!(recorded.is_none(), "no discard was recorded: {recorded:?}");
    }

    /// Run `operation` while another connection holds the write lock: it must
    /// still be waiting after a pause, and succeed once the lock is released.
    #[cfg(feature = "sqlite")]
    async fn while_another_connection_writes(
        pool: &sqlx::SqlitePool,
        operation: impl std::future::Future<Output = Result<(), String>> + Send + 'static,
    ) {
        let writer = pool.begin_with("BEGIN IMMEDIATE").await.unwrap();
        let mut operation = tokio::spawn(operation);
        let waited =
            tokio::time::timeout(std::time::Duration::from_millis(200), &mut operation).await;
        assert!(waited.is_err(), "did not wait for the writer: {waited:?}");
        writer.commit().await.unwrap();
        operation.await.unwrap().unwrap();
    }
}
