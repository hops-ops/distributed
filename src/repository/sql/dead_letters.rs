//! The `dead_letters` table (migration 19).

use std::time::SystemTime;

use super::{json_error, signed, unsigned, SqlBind, SqlExecutor, SqlRow, Statement};
use crate::bus::{DeadLetter, Message, MessageKind, TransportErrorKind};
use crate::dead_letters::{DeadLetterRecord, DeadLetterStatus};
use crate::repository::RepositoryError;

const SELECT: &str = "SELECT dead_letter_id, consumer, subscriber, message_id, message_name, \
     message_kind, content_type, metadata, payload, reason, error_kind, attempts, failed_at, \
     recorded_at, status, redrives, redriven_at, discarded_at FROM dead_letters";

/// Insert `dead` unless its id is recorded. Returns whether a row was written.
pub(crate) async fn record<E: SqlExecutor>(
    executor: &mut E,
    dead: &DeadLetter,
    now: SystemTime,
) -> Result<bool, RepositoryError> {
    let message = &dead.message;
    let failed_at = i64::try_from(dead.failed_at_ms)
        .ok()
        .and_then(|millis| millis.checked_mul(1000))
        .ok_or_else(|| RepositoryError::Model("dead letter failure time is out of range".into()))?;
    let mut statement = Statement::new(
        "INSERT INTO dead_letters (dead_letter_id, consumer, subscriber, message_id, \
         message_name, message_kind, content_type, metadata, payload, reason, error_kind, \
         attempts, failed_at, recorded_at, status, redrives) VALUES (",
    );
    let optional = |value: Option<&str>| value.map(SqlBind::from);
    let values = [
        Some(SqlBind::Text(dead.id())),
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
        Some(SqlBind::from(DeadLetterStatus::Dead.as_str())),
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
    status: Option<DeadLetterStatus>,
    limit: usize,
) -> Result<Vec<DeadLetterRecord>, RepositoryError> {
    let mut statement = Statement::new(SELECT);
    if let Some(status) = status {
        statement.push(" WHERE status = ");
        statement.push_bind(status.as_str());
    }
    statement.push(" ORDER BY failed_at ASC, dead_letter_id ASC LIMIT ");
    statement.push_bind(signed(limit as u64, "dead letter limit").unwrap_or(i64::MAX));
    executor
        .query(statement)
        .await?
        .into_iter()
        .map(|row| from_row(&row))
        .collect()
}

/// The record `id`, if any.
pub(crate) async fn get<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
) -> Result<Option<DeadLetterRecord>, RepositoryError> {
    let statement = Statement::new(SELECT)
        .sql(" WHERE dead_letter_id = ")
        .bind(SqlBind::from(id));
    executor
        .query(statement)
        .await?
        .first()
        .map(from_row)
        .transpose()
}

/// Mark the record discarded; a discarded one is left as it is.
pub(crate) async fn discard<E: SqlExecutor>(
    executor: &mut E,
    id: &str,
    now: SystemTime,
) -> Result<(), RepositoryError> {
    let statement = Statement::new("UPDATE dead_letters SET status = ")
        .bind(SqlBind::from(DeadLetterStatus::Discarded.as_str()))
        .sql(", discarded_at = ")
        .bind(SqlBind::timestamp(now)?)
        .sql(" WHERE dead_letter_id = ")
        .bind(SqlBind::from(id))
        .sql(" AND status <> ")
        .bind(SqlBind::from(DeadLetterStatus::Discarded.as_str()));
    if executor.execute(statement).await? == 0 && get(executor, id).await?.is_none() {
        return Err(RepositoryError::NotFound { id: id.into() });
    }
    Ok(())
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
    let failed_at = unsigned(row.integer("failed_at")?, "dead letter failure time")? / 1000;
    let message = Message {
        id: row.optional_text("message_id")?,
        name: row.text("message_name")?,
        kind,
        payload: row.bytes("payload")?,
        content_type: row.text("content_type")?,
        metadata: serde_json::from_str(&row.text("metadata")?).map_err(json_error)?,
    };
    Ok(DeadLetterRecord {
        id: row.text("dead_letter_id")?,
        dead_letter: DeadLetter {
            message,
            reason: row.text("reason")?,
            consumer: row.text("consumer")?,
            subscriber: row.optional_text("subscriber")?,
            error_kind,
            attempts: u32::try_from(row.integer("attempts")?)
                .map_err(|_| RepositoryError::Model("invalid dead letter attempts".into()))?,
            failed_at_ms: failed_at,
        },
        status: row.text("status")?.parse()?,
        recorded_at: row.timestamp("recorded_at")?,
        redrives: u32::try_from(row.integer("redrives")?)
            .map_err(|_| RepositoryError::Model("invalid dead letter redrives".into()))?,
        redriven_at: row.optional_timestamp("redriven_at")?,
        discarded_at: row.optional_timestamp("discarded_at")?,
    })
}
