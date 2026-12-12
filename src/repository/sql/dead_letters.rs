//! The `dead_letters` table (migration 19). Every status change is one
//! conditional `UPDATE`, so concurrent operators and replicas never apply a
//! transition twice; see [`crate::dead_letters`] for the state machine.

use std::time::{Duration, SystemTime};

use super::{
    duration_micros, json_error, micros_as_millis, millis_as_micros, signed, timestamp_micros,
    unsigned, SqlBind, SqlExecutor, SqlRow, Statement,
};
use crate::bus::{DeadLetter, Message, MessageKind, TransportErrorKind};
use crate::dead_letters::{
    discard_refusal, ledger_command, ledger_refusal, redrive_refusal, DeadLetterRecord,
    DeadLetterStatus, RedriveOutcome, RedriveRequest,
};
use crate::repository::RepositoryError;

const SELECT: &str = "SELECT dead_letter_id, consumer, subscriber, message_id, message_name, \
     message_kind, content_type, metadata, payload, reason, error_kind, attempts, failed_at, \
     recorded_at, status, redrive_requested_at, redrives, redriven_at, discarded_at \
     FROM dead_letters";

fn status(status: DeadLetterStatus) -> SqlBind<'static> {
    SqlBind::from(status.as_str())
}

/// Insert `dead` as `id` unless `id` is recorded. Returns whether a row was
/// written.
pub(crate) async fn record<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
    dead: &DeadLetter,
    now: SystemTime,
) -> Result<bool, RepositoryError> {
    let message = &dead.message;
    let failed_at = i64::try_from(dead.failed_at_ms)
        .map_err(|_| RepositoryError::Model("dead letter failure time is out of range".into()))
        .and_then(millis_as_micros)?;
    let mut statement = Statement::new(
        "INSERT INTO dead_letters (dead_letter_id, consumer, subscriber, message_id, \
         message_name, message_kind, content_type, metadata, payload, reason, error_kind, \
         attempts, failed_at, recorded_at, status, redrives) VALUES (",
    );
    let optional = |value: Option<&str>| value.map(SqlBind::from);
    let values = [
        Some(SqlBind::from(id)),
        Some(SqlBind::from(dead.consumer.as_str())),
        optional(dead.subscriber.as_deref()),
        optional(message.id()),
        Some(SqlBind::from(message.name())),
        Some(SqlBind::from(message.kind.as_str())),
        Some(SqlBind::from(message.content_type.as_str())),
        Some(SqlBind::Text(
            serde_json::to_string(&message.metadata).map_err(json_error)?,
        )),
        Some(SqlBind::from(message.payload.as_slice())),
        Some(SqlBind::from(dead.reason.as_str())),
        Some(SqlBind::from(dead.error_kind.as_str())),
        Some(SqlBind::Integer(i64::from(dead.attempts))),
        Some(SqlBind::Integer(failed_at)),
        Some(SqlBind::timestamp(now)?),
        Some(status(DeadLetterStatus::Dead)),
        Some(SqlBind::Integer(0)),
    ];
    for (index, value) in values.into_iter().enumerate() {
        if index != 0 {
            statement.push(", ");
        }
        match value {
            Some(value) => statement.push_bind(value),
            None => statement.push("NULL"),
        }
    }
    statement.push(") ON CONFLICT (dead_letter_id) DO NOTHING");
    Ok(executor.execute(statement).await? == 1)
}

/// Up to `limit` records, oldest failure first, in `status` when given.
pub(crate) async fn list<E: SqlExecutor>(
    executor: &mut E,
    filter: Option<DeadLetterStatus>,
    limit: usize,
) -> Result<Vec<DeadLetterRecord>, RepositoryError> {
    let mut statement = Statement::new(SELECT);
    if let Some(filter) = filter {
        statement.push(" WHERE status = ");
        statement.push_bind(status(filter));
    }
    statement.push(" ORDER BY failed_at ASC, dead_letter_id ASC LIMIT ");
    statement.push_bind(signed(limit as u64, "dead letter limit").unwrap_or(i64::MAX));
    rows(executor, statement).await
}

/// The record `id`, if any.
pub(crate) async fn get<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
) -> Result<Option<DeadLetterRecord>, RepositoryError> {
    let statement = Statement::new(SELECT)
        .sql(" WHERE dead_letter_id = ")
        .bind(SqlBind::from(id));
    Ok(rows(executor, statement).await?.into_iter().next())
}

async fn found<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
) -> Result<DeadLetterRecord, RepositoryError> {
    get(executor, id)
        .await?
        .ok_or_else(|| RepositoryError::NotFound { id: id.into() })
}

/// The state of a replayable command ledger answer for `ledger`, if any.
async fn ledger_answer<E: SqlExecutor>(
    executor: &mut E,
    (service, command): (&str, &str),
) -> Result<Option<String>, RepositoryError> {
    let statement = replayed(
        Statement::new("SELECT state FROM command_ledger WHERE service_id = ")
            .bind(SqlBind::from(service))
            .sql(" AND command_id = ")
            .bind(SqlBind::from(command)),
    )
    .sql(" LIMIT 1");
    executor
        .query(statement)
        .await?
        .first()
        .map(|row| row.text("state"))
        .transpose()
}

/// ` AND state IN (<every replayable ledger state>)`.
fn replayed(mut statement: Statement<'_>) -> Statement<'_> {
    statement.push(" AND state IN (");
    for (index, state) in crate::dead_letters::replayed_ledger_states().enumerate() {
        if index != 0 {
            statement.push(", ");
        }
        statement.push_bind(SqlBind::from(state));
    }
    statement.push(")");
    statement
}

/// `dead` -> `redrive_requested`, for a handler consumer's row whose command
/// (if it is one) the command ledger has not answered. The ledger check is
/// part of the conditional update, so a delivery that records an answer
/// meanwhile is not raced past.
pub(crate) async fn request_redrive<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
    now: SystemTime,
) -> Result<RedriveRequest, RepositoryError> {
    let record = found(executor, id).await?;
    if let Some(refusal) = redrive_refusal(&record) {
        return Err(refusal);
    }
    let ledger = ledger_command(&record);
    let mut statement = Statement::new("UPDATE dead_letters SET status = ")
        .bind(status(DeadLetterStatus::RedriveRequested))
        .sql(", redrive_requested_at = ")
        .bind(SqlBind::timestamp(now)?)
        .sql(" WHERE dead_letter_id = ")
        .bind(SqlBind::from(id))
        .sql(" AND subscriber IS NULL AND status = ")
        .bind(status(DeadLetterStatus::Dead));
    if let Some((service, command)) = &ledger {
        statement = replayed(
            statement
                .sql(" AND NOT EXISTS (SELECT 1 FROM command_ledger WHERE service_id = ")
                .bind(SqlBind::from(*service))
                .sql(" AND command_id = ")
                .bind(SqlBind::from(command.as_str())),
        )
        .sql(")");
    }
    if executor.execute(statement).await? == 1 {
        return Ok(RedriveRequest::Requested);
    }
    // Nothing changed: the row moved on, or the ledger holds an answer.
    let record = found(executor, id).await?;
    if let Some(refusal) = redrive_refusal(&record) {
        return Err(refusal);
    }
    if record.status == DeadLetterStatus::Dead {
        if let Some((service, command)) = &ledger {
            if let Some(state) = ledger_answer(executor, (service, command)).await? {
                return Err(ledger_refusal(&record, &state));
            }
        }
        return Err(RepositoryError::InvalidState {
            id: id.into(),
            expected: "a dead letter that stays dead while its redrive is requested",
            actual: "it changed meanwhile; request the redrive again".into(),
        });
    }
    Ok(RedriveRequest::AlreadyRequested)
}

/// `dead` | `redrive_requested` | `redriving` with an expired claim ->
/// `discarded`.
pub(crate) async fn discard<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
    now: SystemTime,
) -> Result<(), RepositoryError> {
    let statement = Statement::new("UPDATE dead_letters SET status = ")
        .bind(status(DeadLetterStatus::Discarded))
        .sql(", discarded_at = ")
        .bind(SqlBind::timestamp(now)?)
        .sql(", claimed_by = NULL, claim_expires_at = NULL WHERE dead_letter_id = ")
        .bind(SqlBind::from(id))
        .sql(" AND (status IN (")
        .bind(status(DeadLetterStatus::Dead))
        .sql(", ")
        .bind(status(DeadLetterStatus::RedriveRequested))
        .sql(") OR (status = ")
        .bind(status(DeadLetterStatus::Redriving))
        .sql(" AND claim_expires_at < ")
        .bind(SqlBind::Integer(timestamp_micros(now)?))
        .sql("))");
    if executor.execute(statement).await? == 1 {
        return Ok(());
    }
    // Nothing changed: already discarded, or a live claim, or redriven.
    discard_refusal(&found(executor, id).await?, false).map_or(Ok(()), Err)
}

/// Delete `redriven` and `discarded` rows settled before `settled_before`.
pub(crate) async fn prune<E: SqlExecutor>(
    executor: &mut E,
    settled_before: SystemTime,
) -> Result<u64, RepositoryError> {
    let before = SqlBind::Integer(timestamp_micros(settled_before)?);
    let statement = Statement::new("DELETE FROM dead_letters WHERE (status = ")
        .bind(status(DeadLetterStatus::Redriven))
        .sql(" AND redriven_at < ")
        .bind(before.clone())
        .sql(") OR (status = ")
        .bind(status(DeadLetterStatus::Discarded))
        .sql(" AND discarded_at < ")
        .bind(before)
        .sql(")");
    executor.execute(statement).await
}

/// The condition under which a row of `consumer` may be claimed at `now`.
fn claimable<'a>(statement: Statement<'a>, now: i64) -> Statement<'a> {
    statement
        .sql(" AND (status = ")
        .bind(status(DeadLetterStatus::RedriveRequested))
        .sql(" OR (status = ")
        .bind(status(DeadLetterStatus::Redriving))
        .sql(" AND claim_expires_at < ")
        .bind(SqlBind::Integer(now))
        .sql("))")
}

/// Claim the oldest claimable row of `consumer` with one conditional update.
/// A row another worker claimed between the read and the update is no
/// longer claimable, so the next read finds another one.
pub(crate) async fn claim<E: SqlExecutor>(
    executor: &mut E,
    consumer: &str,
    worker: &str,
    lease: Duration,
    now: SystemTime,
) -> Result<Option<DeadLetterRecord>, RepositoryError> {
    let now = timestamp_micros(now)?;
    let expires = now
        .checked_add(duration_micros(lease)?)
        .ok_or_else(|| RepositoryError::Model("redrive lease is out of range".into()))?;
    loop {
        let candidate = claimable(
            Statement::new("SELECT dead_letter_id FROM dead_letters WHERE consumer = ")
                .bind(SqlBind::from(consumer)),
            now,
        )
        .sql(" ORDER BY redrive_requested_at ASC, dead_letter_id ASC LIMIT 1");
        let Some(id) = executor
            .query(candidate)
            .await?
            .first()
            .map(|row| row.text("dead_letter_id"))
            .transpose()?
        else {
            return Ok(None);
        };
        let update = claimable(
            Statement::new("UPDATE dead_letters SET status = ")
                .bind(status(DeadLetterStatus::Redriving))
                .sql(", claimed_by = ")
                .bind(SqlBind::from(worker))
                .sql(", claim_expires_at = ")
                .bind(SqlBind::Integer(expires))
                .sql(" WHERE dead_letter_id = ")
                .bind(SqlBind::from(id.as_str())),
            now,
        );
        if executor.execute(update).await? == 1 {
            return get(executor, &id).await;
        }
    }
}

/// `redriving` -> `redriven` | `dead`, if `worker` still holds the claim.
pub(crate) async fn settle<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
    worker: &str,
    outcome: &RedriveOutcome,
    now: SystemTime,
) -> Result<bool, RepositoryError> {
    let mut statement = Statement::new("UPDATE dead_letters SET claimed_by = NULL, ")
        .sql("claim_expires_at = NULL, redrives = redrives + 1, status = ");
    statement = match outcome {
        RedriveOutcome::Handled => statement
            .bind(status(DeadLetterStatus::Redriven))
            .sql(", redriven_at = ")
            .bind(SqlBind::timestamp(now)?),
        RedriveOutcome::Failed { reason, error_kind } => statement
            .bind(status(DeadLetterStatus::Dead))
            .sql(", reason = ")
            .bind(SqlBind::from(reason.as_str()))
            .sql(", error_kind = ")
            .bind(SqlBind::from(error_kind.as_str()))
            .sql(", failed_at = ")
            .bind(SqlBind::timestamp(now)?)
            .sql(", attempts = attempts + 1"),
    };
    let statement = statement
        .sql(" WHERE dead_letter_id = ")
        .bind(SqlBind::from(id))
        .sql(" AND status = ")
        .bind(status(DeadLetterStatus::Redriving))
        .sql(" AND claimed_by = ")
        .bind(SqlBind::from(worker));
    Ok(executor.execute(statement).await? == 1)
}

async fn rows<E: SqlExecutor>(
    executor: &mut E,
    statement: Statement<'_>,
) -> Result<Vec<DeadLetterRecord>, RepositoryError> {
    executor
        .query(statement)
        .await?
        .iter()
        .map(from_row)
        .collect()
}

fn from_row(row: &impl SqlRow) -> Result<DeadLetterRecord, RepositoryError> {
    let kind = match row.text("message_kind")?.as_str() {
        "command" => MessageKind::Command,
        "event" => MessageKind::Event,
        other => {
            return Err(RepositoryError::Model(format!(
                "dead letter message kind `{other}` is invalid"
            )))
        }
    };
    let error_kind = match row.text("error_kind")?.as_str() {
        "retryable" => TransportErrorKind::Retryable,
        "permanent" => TransportErrorKind::Permanent,
        other => {
            return Err(RepositoryError::Model(format!(
                "dead letter error kind `{other}` is invalid"
            )))
        }
    };
    let failed_at = unsigned(
        micros_as_millis(row.integer("failed_at")?),
        "dead letter failure time",
    )?;
    let message = Message {
        id: row.optional_text("message_id")?,
        name: row.text("message_name")?,
        kind,
        payload: row.bytes("payload")?,
        content_type: row.text("content_type")?,
        metadata: serde_json::from_str(&row.text("metadata")?).map_err(json_error)?,
    };
    let count = |column: &'static str| {
        u32::try_from(row.integer(column)?)
            .map_err(|_| RepositoryError::Model(format!("invalid dead letter {column}")))
    };
    Ok(DeadLetterRecord {
        id: row.text("dead_letter_id")?,
        dead_letter: DeadLetter {
            message,
            reason: row.text("reason")?,
            consumer: row.text("consumer")?,
            subscriber: row.optional_text("subscriber")?,
            error_kind,
            attempts: count("attempts")?,
            failed_at_ms: failed_at,
        },
        status: row.text("status")?.parse()?,
        recorded_at: row.timestamp("recorded_at")?,
        redrive_requested_at: row.optional_timestamp("redrive_requested_at")?,
        redrives: count("redrives")?,
        redriven_at: row.optional_timestamp("redriven_at")?,
        discarded_at: row.optional_timestamp("discarded_at")?,
    })
}
