//! Postgres backend for the shared SQLx repository.
//!
//! The event-store/snapshot/outbox/inbox logic lives once in
//! [`crate::sqlx_repo::repo`]; this module carries only what is genuinely
//! Postgres-specific: the schema SQL, the database clock, JSON casts, the
//! unique-violation predicate, and the CTE + `FOR UPDATE SKIP LOCKED` outbox
//! claim. It is feature-gated behind `postgres` and async-only.

use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use sqlx::migrate::Migrator;
use sqlx::query_builder::Separated;
use sqlx::{ConnectOptions, PgPool, Postgres, QueryBuilder, Row};

use crate::outbox::{OutboxMessage, OutboxMessageStatus};
use crate::outbox_worker::ClaimOutboxMessages;
use crate::repository::sql::timestamp_micros;
use crate::repository::RepositoryError;
use crate::sqlx_repo::read_model::quote_identifier;
use crate::sqlx_repo::repo::{
    embedded_migrator, outbox_message_from_row, Entries, SqlxOutboxStore, SqlxRepository,
    POSTGRES_MIGRATIONS,
};
use crate::sqlx_repo::{
    self, is_postgres_unique_violation, read_model_i64_from_u64 as sqlx_read_model_i64_from_u64,
    read_model_u64_from_i64 as sqlx_read_model_u64_from_i64,
    repository_i64_from_u64 as sqlx_repository_i64_from_u64,
};
use crate::table::TableSqlDialect;
use crate::table::{ColumnType, RowValue, TableColumn, TableStoreError};

static POSTGRES_MIGRATOR: LazyLock<Migrator> =
    LazyLock::new(|| embedded_migrator(POSTGRES_MIGRATIONS));
const POSTGRES_BACKEND: &str = "postgres";
const BIGINT_STORAGE: &str = "bigint storage";

/// Postgres-backed async repository.
pub type PostgresRepository = SqlxRepository<Postgres>;

/// Postgres-backed outbox table store.
pub type PostgresOutboxStore = SqlxOutboxStore<Postgres>;

/// Runs one statement on the feed of read-model changes, which is made of index
/// lookups, each of a few entries. The statistics of a table that fills and
/// empties are out of date, and by them it can look cheaper to read all of it.
/// So that is ruled out, for this statement only: the two are one message, which
/// Postgres runs as one transaction. A setting of the session would stay with a
/// connection that a pooler lends to others.
fn by_index(statement: std::fmt::Arguments<'_>) -> sqlx::RawSql {
    let message = format!("SET LOCAL enable_seqscan = off; {statement}");
    sqlx::raw_sql(sqlx::AssertSqlSafe(message))
}

impl crate::sqlx_repo::repo::SqlxRepoBackend for Postgres {
    fn migrator() -> &'static Migrator {
        &POSTGRES_MIGRATOR
    }
    // The Postgres extended-query protocol caps bind parameters at 65535 per
    // statement. The previous unchunked insert would fail outright on a
    // commit batch above ~6500 events; the shared chunking makes such batches
    // just work.
    const MAX_BIND_PARAMS: usize = 65000;
    // A failed statement aborts the Postgres transaction, so conflict recovery
    // must re-read stream versions over the pool (a separate connection).
    const CONFLICT_REREAD_IN_TX: bool = false;
    const NOW: &'static str = crate::repository::sql::postgres_now!();
    const BEGIN_READ_THEN_WRITE: &'static str = "BEGIN";
    const BEGIN_READ_SNAPSHOT: &'static str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";
    const OWNERSHIP_FENCE_WRITER_LOCK: &'static str = " FOR SHARE";
    const OWNERSHIP_FENCE_REGISTRATION_LOCK: &'static str = " FOR UPDATE";
    const COMMAND_LEDGER_SELECT: &'static str = "command_name, command_contract_hash, \
         input_hash, state, causation_id, attempt_token, attempt_number, external_binding, \
         lease_expires_at, outcome::text AS outcome, created_at, updated_at, completed_at, \
         retention_expires_at, compacted_at";
    const COMMAND_LEDGER_LOCK_SUFFIX: &'static str = " FOR UPDATE";
    const SCHEDULE_CLAIM_LOCK_SUFFIX: &'static str = " FOR UPDATE SKIP LOCKED";
    const COMMAND_LEDGER_COMPACTION_LOCK_SUFFIX: &'static str = " FOR UPDATE SKIP LOCKED";
    const EVENT_SELECT: &'static str = "event_name, \
         event_version, \
         payload, \
         payload_codec, \
         payload_codec_version, \
         metadata::text AS metadata, \
         sequence, \
         recorded_at";
    const SNAPSHOT_SELECT: &'static str = "aggregate_type, \
         aggregate_id, \
         version, \
         snapshot_version, \
         payload, \
         payload_codec, \
         payload_codec_version, \
         metadata::text AS metadata, \
         recorded_at";
    const OUTBOX_SELECT: &'static str = "message_id, \
         event_type, \
         payload, \
         payload_codec, \
         payload_codec_version, \
         metadata::text AS metadata, \
         status, \
         created_at, \
         claimed_by, \
         claimed_until, \
         attempts, \
         last_error, \
         destination, \
         source_aggregate_type, \
         source_aggregate_id, \
         source_sequence, \
         source_ordinal, \
         correlation_id, \
         causation_id, \
         next_available_at";
    const TABLE_DIALECT: TableSqlDialect = TableSqlDialect::Postgres;

    /// sqlx 0.9.0 does not undo a `BEGIN` whose future is dropped before the
    /// server answers: `transaction_depth` is still zero, so its drop guard
    /// queues no `ROLLBACK`, and the connection returns to the pool inside an
    /// open transaction. Statements that follow run in that transaction, and
    /// the next `SET TRANSACTION ISOLATION LEVEL` on it is refused ("must be
    /// called before any query"). A connection released in that state is
    /// closed instead of reused.
    fn pool_options(_: &str) -> sqlx::pool::PoolOptions<Self> {
        let options = sqlx::postgres::PgPoolOptions::new().max_connections(5);
        options.after_release(|connection, _| {
            Box::pin(async move {
                // Outside a transaction block a simple query starts its own
                // transaction, so the two timestamps are equal.
                let open: bool = sqlx::raw_sql("SELECT now() <> statement_timestamp()")
                    .fetch_one(&mut *connection)
                    .await?
                    .get(0);
                #[cfg(feature = "otel")]
                if open {
                    tracing::warn!("closed a Postgres connection released inside a transaction");
                }
                Ok(!open)
            })
        })
    }

    fn is_unique_violation(err: &sqlx::Error) -> bool {
        is_postgres_unique_violation(err)
    }

    /// A connection beside the application's pool. It dies with the server it
    /// leads to, and the cursor with it: a server that crashed, or a standby
    /// that took over, may have lost its newest transactions and gives their
    /// ids out again.
    type Follower = sqlx::PgConnection;

    fn has_other_writers(_: &PgPool) -> bool {
        true
    }

    /// Its settings are those of the application's connections, so that it
    /// finds the same tables.
    async fn follower(pool: &PgPool) -> Result<sqlx::PgConnection, sqlx::Error> {
        let options = pool.connect_options().as_ref().clone();
        let own = pool.options().clone().min_connections(0).max_connections(1);
        let own = own.acquire_timeout(Duration::from_secs(5));
        let own = own.connect_lazy_with(options.disable_statement_logging());
        let mut connection = own.acquire().await?.detach();
        let standby = sqlx::query_scalar("SELECT pg_is_in_recovery()");
        if standby.fetch_one(&mut connection).await? {
            // Its snapshots do not name the transactions that still run.
            let refused = "the read-model changes of a standby server cannot be followed";
            return Err(sqlx::Error::Configuration(refused.into()));
        }
        Ok(connection)
    }

    /// The cursor is the snapshot of the last look. An entry is news if this
    /// look sees its transaction and the last one did not, wherever its
    /// position is: a transaction that commits late is neither waited for nor
    /// passed over. All of it is one statement, so it is one snapshot.
    ///
    /// A snapshot `c` sees the transactions below `xmax(c)` except the running
    /// ones, `xip(c)`. So what it did not see and this one does is what is new
    /// in the range from `xmax(c)` to `xmax` now, and in each id of `xip(c)`
    /// that has ended since. Subtransactions do not come up: an entry has the
    /// id of its top-level transaction, and so has `xip`.
    ///
    /// `ended` lists these ranges, and `OFFSET 0` keeps the planner from
    /// turning the lookup of each into one search for all of them. That could
    /// begin at the oldest: a transaction that stays open for an hour would
    /// have every look read an hour of entries. See also [`by_index`].
    ///
    /// Every entry that `c` did not see is there if one below `xmin(c)` is,
    /// because [`prune`](Self::prune) deletes in the order of the ids: what it
    /// deleted is not newer than that one, and `c` saw it. The other proof is
    /// for a feed restored from the dump of another server. If its oldest
    /// entry has an id that this server has yet to reach, this server has
    /// never pruned it.
    ///
    /// A cursor that is ahead of the server belongs to a history that was
    /// lost. A pooler in between can show one to a connection that lives on.
    async fn look(
        connection: &mut sqlx::PgConnection,
        cursor: Option<&str>,
    ) -> Result<Entries, sqlx::Error> {
        const TIMEOUT: Duration = Duration::from_secs(10);
        // A message of two statements takes no parameters, so the cursor becomes
        // part of its text. Whoever it is from, it can be nothing but a snapshot.
        let last = match cursor {
            Some(cursor) if cursor.contains(|c| !matches!(c, '0'..='9' | ':' | ',')) => {
                let refused = format!("the cursor {cursor:?} is no snapshot");
                return Err(sqlx::Error::Protocol(refused));
            }
            Some(cursor) => format!("'{cursor}'"),
            None => "NULL".into(),
        };
        let look = by_index(format_args!(
            "WITH look AS MATERIALIZED ( \
               SELECT {last}::pg_snapshot AS last, pg_current_snapshot() AS this), \
             feed AS MATERIALIZED ( \
               SELECT last, this, COALESCE( \
                 pg_snapshot_xmax(last) <= pg_snapshot_xmax(this) \
                 AND COALESCE( \
                   (SELECT true FROM distributed_read_model_changes \
                    WHERE xid < pg_snapshot_xmin(last) ORDER BY xid DESC LIMIT 1), \
                   (SELECT xid >= pg_snapshot_xmax(this) \
                    FROM distributed_read_model_changes ORDER BY xid LIMIT 1)), \
                 false) AS complete \
               FROM look), \
             ended AS ( \
               SELECT pg_snapshot_xmax(last) AS low, pg_snapshot_xmax(this) AS high \
               FROM feed WHERE complete \
               UNION ALL \
               SELECT id, id FROM feed, pg_snapshot_xip(last) AS id \
               WHERE complete AND pg_visible_in_snapshot(id, this)) \
             SELECT feed.complete, feed.this::text AS cursor, entry.position, entry.change \
             FROM feed LEFT JOIN (ended CROSS JOIN LATERAL ( \
                 SELECT position, change FROM distributed_read_model_changes \
                 WHERE xid >= low AND xid <= high \
                   AND pg_visible_in_snapshot(xid, pg_current_snapshot()) \
                 OFFSET 0) AS entry) ON true \
             ORDER BY entry.position",
        ));
        let rows = tokio::time::timeout(TIMEOUT, look.fetch_all(connection)).await;
        Entries::read::<String, _>(rows.map_err(|late| sqlx::Error::Io(late.into()))??)
    }

    /// In the order of the ids, and only below two: that of the newest entry
    /// that is too many, and the newest below `xmin`, whose entry stays. Every
    /// transaction up to the second has ended: none can still commit an entry
    /// older than one deleted here, and every later look finds the proof it
    /// needs. One process prunes at a time.
    ///
    /// Both numbers become part of the text, and an `i64` can be nothing else.
    async fn prune(pool: &PgPool, retained: i64, at_once: i64) -> Result<u64, sqlx::Error> {
        let prune = by_index(format_args!(
            "DELETE FROM distributed_read_model_changes WHERE position = ANY (ARRAY( \
               SELECT position FROM distributed_read_model_changes \
               WHERE xid < ( \
                 SELECT xid FROM distributed_read_model_changes \
                 WHERE position <= ( \
                   SELECT MAX(position) - {retained} FROM distributed_read_model_changes) \
                 ORDER BY position DESC LIMIT 1) \
               AND xid < ( \
                 SELECT CASE WHEN pg_try_advisory_xact_lock( \
                   'distributed_read_model_changes'::regclass::bigint) THEN xid END \
                 FROM distributed_read_model_changes \
                 WHERE xid < pg_snapshot_xmin(pg_current_snapshot()) \
                 ORDER BY xid DESC LIMIT 1) \
               ORDER BY xid LIMIT {at_once}))"
        ));
        Ok(prune.execute(pool).await?.rows_affected())
    }

    fn push_command_ledger_json(builder: &mut QueryBuilder<Postgres>, json: &str) {
        builder.push_bind(json);
        builder.push("::jsonb");
    }

    fn push_metadata(sep: &mut Separated<'_, Postgres, &'static str>, json: &str) {
        sep.push_bind(json).push_unseparated("::jsonb");
    }

    fn push_id_filter(builder: &mut QueryBuilder<Postgres>, ids: &[&str]) {
        builder.push("aggregate_id = ANY(");
        builder.push_bind(ids.to_vec());
        builder.push(")");
    }

    async fn claim_outbox(
        pool: &PgPool,
        request: ClaimOutboxMessages,
    ) -> Result<Vec<OutboxMessage>, RepositoryError> {
        {
            if request.batch_size == 0 {
                return Ok(Vec::new());
            }

            let now = SystemTime::now();
            let now_epoch = timestamp_micros(now)?;
            let claimed_until = now.checked_add(request.lease).ok_or_else(|| {
                RepositoryError::Model("failed to compute outbox lease deadline".into())
            })?;
            let claimed_until_epoch = timestamp_micros(claimed_until)?;
            let limit = sqlx_repository_i64_from_u64(
                POSTGRES_BACKEND,
                request.batch_size as u64,
                "outbox claim limit",
                BIGINT_STORAGE,
            )?;

            let mut tx = pool
                .begin()
                .await
                .map_err(|err| repository_storage_error("begin outbox claim transaction", err))?;

            // In rounds, as `claim_sqlite`: each takes the first unclaimed
            // row of each stream, so the next may take the rows behind it.
            static CLAIM: std::sync::LazyLock<String> = std::sync::LazyLock::new(claim_statement);
            let mut rows = Vec::new();
            let mut requested = request.message_ids.clone();
            loop {
                let remaining = limit - rows.len() as i64;
                let round = sqlx::query(sqlx::AssertSqlSafe(CLAIM.as_str()))
                    .bind(OutboxMessageStatus::Pending.as_str())
                    .bind(now_epoch)
                    .bind(OutboxMessageStatus::InFlight.as_str())
                    .bind(request.destination.as_deref())
                    .bind(remaining)
                    .bind(OutboxMessageStatus::InFlight.as_str())
                    .bind(&request.worker_id)
                    .bind(claimed_until_epoch)
                    .bind(requested.as_deref())
                    .bind(rows.iter().map(OutboxMessage::id).collect::<Vec<_>>())
                    .fetch_all(&mut *tx)
                    .await
                    .map_err(|err| repository_storage_error("claim outbox messages", err))?;
                let round = round
                    .into_iter()
                    .map(outbox_message_from_row::<Postgres>)
                    .collect::<Result<Vec<_>, _>>()?;
                let more = round
                    .iter()
                    .any(|message| message.source_aggregate_type.is_some());
                if let Some(ids) = &mut requested {
                    ids.retain(|id| !round.iter().any(|message| message.id() == id));
                }
                rows.extend(round);
                if !more || rows.len() as i64 >= limit {
                    break;
                }
            }

            tx.commit()
                .await
                .map_err(|err| repository_storage_error("commit outbox claim transaction", err))?;

            // A round's rows come back in no order; a stream's are claimed
            // in its order, round by round.
            Ok(rows)
        }
    }
}

impl crate::sqlx_repo::read_model::SqlxReadModelBackend for Postgres {
    const BACKEND: &'static str = POSTGRES_BACKEND;
    const INTEGER_STORAGE: &'static str = BIGINT_STORAGE;

    fn push_stored_value_bind(
        builder: &mut QueryBuilder<Postgres>,
        value: RowValue,
        column: &TableColumn,
    ) -> Result<(), TableStoreError> {
        match value {
            RowValue::Null => Self::push_null_bind(builder, column)?,
            RowValue::Bool(value) => {
                builder.push_bind(value);
            }
            RowValue::I64(value) => {
                builder.push_bind(value);
            }
            RowValue::U64(value) => {
                builder.push_bind(sqlx_read_model_i64_from_u64(
                    POSTGRES_BACKEND,
                    value,
                    &column.column_name,
                    BIGINT_STORAGE,
                )?);
            }
            RowValue::F64(value) => {
                builder.push_bind(value);
            }
            RowValue::String(value) => {
                builder.push_bind(value);
            }
            RowValue::Bytes(value) => {
                builder.push_bind(value);
            }
            RowValue::Json(value) => {
                let payload = serde_json::to_string(&value)
                    .map_err(|err| TableStoreError::Serde(err.to_string()))?;
                builder.push_bind(payload);
            }
        }
        push_postgres_type_cast(builder, column);
        Ok(())
    }

    fn push_null_bind(
        builder: &mut QueryBuilder<Postgres>,
        column: &TableColumn,
    ) -> Result<(), TableStoreError> {
        match &column.column_type {
            ColumnType::Text | ColumnType::Json | ColumnType::Timestamp => {
                builder.push_bind(Option::<String>::None);
            }
            ColumnType::Boolean => {
                builder.push_bind(Option::<bool>::None);
            }
            ColumnType::Integer | ColumnType::UnsignedInteger => {
                builder.push_bind(Option::<i64>::None);
            }
            ColumnType::Float => {
                builder.push_bind(Option::<f64>::None);
            }
            ColumnType::Bytes => {
                builder.push_bind(Option::<Vec<u8>>::None);
            }
            ColumnType::Unsupported(type_name) => {
                return Err(TableStoreError::Metadata(format!(
                    "read model `{}` column `{}` has unsupported type `{}`",
                    column.field_name, column.column_name, type_name
                )));
            }
        }
        Ok(())
    }

    fn rows_affected(result: &sqlx::postgres::PgQueryResult) -> u64 {
        result.rows_affected()
    }

    fn push_select_column(builder: &mut QueryBuilder<Postgres>, column: &TableColumn) {
        builder.push(quote_identifier(&column.column_name));
        if matches!(column.column_type, ColumnType::Json | ColumnType::Timestamp) {
            builder.push("::text");
        }
        builder.push(" AS ");
        builder.push(quote_identifier(&column.column_name));
    }

    fn row_value(
        row: &sqlx::postgres::PgRow,
        column: &TableColumn,
    ) -> Result<RowValue, TableStoreError> {
        Ok(match column.column_type {
            ColumnType::Text | ColumnType::Timestamp => row
                .try_get::<Option<String>, _>(column.column_name.as_str())
                .map_err(|err| read_model_storage_error("decode relational text column", err))?
                .map(RowValue::String)
                .unwrap_or(RowValue::Null),
            ColumnType::Boolean => row
                .try_get::<Option<bool>, _>(column.column_name.as_str())
                .map_err(|err| read_model_storage_error("decode relational boolean column", err))?
                .map(RowValue::Bool)
                .unwrap_or(RowValue::Null),
            ColumnType::Integer => row
                .try_get::<Option<i64>, _>(column.column_name.as_str())
                .map_err(|err| read_model_storage_error("decode relational integer column", err))?
                .map(RowValue::I64)
                .unwrap_or(RowValue::Null),
            ColumnType::UnsignedInteger => row
                .try_get::<Option<i64>, _>(column.column_name.as_str())
                .map_err(|err| {
                    read_model_storage_error("decode relational unsigned integer column", err)
                })?
                .map(|value| {
                    sqlx_read_model_u64_from_i64(
                        POSTGRES_BACKEND,
                        value,
                        column.column_name.as_str(),
                    )
                    .map(RowValue::U64)
                })
                .transpose()?
                .unwrap_or(RowValue::Null),
            ColumnType::Float => row
                .try_get::<Option<f64>, _>(column.column_name.as_str())
                .map_err(|err| read_model_storage_error("decode relational float column", err))?
                .map(RowValue::F64)
                .unwrap_or(RowValue::Null),
            ColumnType::Bytes => row
                .try_get::<Option<Vec<u8>>, _>(column.column_name.as_str())
                .map_err(|err| read_model_storage_error("decode relational bytes column", err))?
                .map(RowValue::Bytes)
                .unwrap_or(RowValue::Null),
            ColumnType::Json => row
                .try_get::<Option<String>, _>(column.column_name.as_str())
                .map_err(|err| read_model_storage_error("decode relational json column", err))?
                .map(|payload| {
                    serde_json::from_str(&payload)
                        .map(RowValue::Json)
                        .map_err(|err| TableStoreError::Serde(err.to_string()))
                })
                .transpose()?
                .unwrap_or(RowValue::Null),
            ColumnType::Unsupported(ref type_name) => {
                return Err(TableStoreError::Metadata(format!(
                    "read model `{}` column `{}` has unsupported type `{}`",
                    column.field_name, column.column_name, type_name
                )));
            }
        })
    }
}

fn push_postgres_type_cast(builder: &mut QueryBuilder<Postgres>, column: &TableColumn) {
    match column.column_type {
        ColumnType::Json => {
            builder.push("::jsonb");
        }
        ColumnType::Timestamp => {
            builder.push("::timestamptz");
        }
        _ => {}
    }
}

fn repository_storage_error(operation: &str, err: sqlx::Error) -> RepositoryError {
    sqlx_repo::repository_storage_error(POSTGRES_BACKEND, operation, err)
}

fn read_model_storage_error(operation: &str, err: sqlx::Error) -> TableStoreError {
    sqlx_repo::read_model_storage_error(POSTGRES_BACKEND, operation, err)
}

/// The Postgres claim: one round of [`claim_outbox`](SqlxRepoBackend::claim_outbox),
/// with the shared stream-order term. `$10` is the ids of the rows the
/// earlier rounds took, which hold their streams for this claim only.
fn claim_statement() -> String {
    let order = crate::repository::sql::outbox::STREAM_ORDER
        .replace("{row}", "candidate")
        .replace("{except}", " AND earlier.message_id <> ALL($10::text[])");
    format!(
        concat!(
            r#"
                WITH candidates AS (
                  SELECT candidate.message_id
                  FROM outbox_messages AS candidate
                  WHERE candidate.status IN ('pending', 'in_flight')
                    AND (
                      (candidate.status = $1 AND candidate.next_available_at <= $2)
                      OR (candidate.status = $3 AND (candidate.claimed_until IS NULL
                          OR candidate.claimed_until <= $2))
                    )
                    AND ($4::text IS NULL OR candidate.destination = $4)
                    AND ($9::text[] IS NULL OR candidate.message_id = ANY($9::text[]))
                    AND {order}
                  ORDER BY candidate.created_at ASC, candidate.message_id ASC
                  LIMIT $5
                  FOR UPDATE SKIP LOCKED
                )
                UPDATE outbox_messages AS message
                SET status = $6,
                    claimed_by = $7,
                    claimed_until = $8,
                    attempts = attempts + 1,
                    updated_at = "#,
            crate::repository::sql::postgres_now!(),
            r#"
                FROM candidates
                WHERE message.message_id = candidates.message_id
                RETURNING message.message_id,
                          message.event_type,
                          message.payload,
                          message.payload_codec,
                          message.payload_codec_version,
                          message.metadata::text AS metadata,
                          message.status,
                          message.created_at,
                          message.claimed_by,
                          message.claimed_until,
                          message.attempts,
                          message.last_error,
                          message.destination,
                          message.source_aggregate_type,
                          message.source_aggregate_id,
                          message.source_sequence,
                          message.source_ordinal,
                          message.correlation_id,
                          message.causation_id,
                          message.next_available_at
                "#
        ),
        order = order
    )
}
