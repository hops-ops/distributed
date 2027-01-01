//! The one executor for compiled plans.
//!
//! [`execute_plan`] runs a [`SqlPlan`] on either SQL backend: one read
//! snapshot, the plan's single statement, then — only when the causal protocol
//! asks for it — the evidence reads inside the same snapshot. A plain read is
//! the protocol read with no evidence consumer.
//!
//! `fetch_value` also serves caller-owned transactions without opening or
//! closing a snapshot. The caller supplies the physical connection.
//!
//! With a warm PostgreSQL statement, excluding pool health checks, a
//! plain managed root takes three round trips. BEGIN and SET LOCAL share
//! a message, the gateway primary check rides in the result statement,
//! and COMMIT finishes the snapshot. A borrowed root needs only the result.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_graphql::Value;
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use serde_json::Value as JsonValue;
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use sqlx::Connection as _;
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use tokio::time::Instant;

use super::compile::SqlPlan;
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use super::compile::{BindValue, ExtractedQueryEvidence};
#[cfg(all(feature = "gateway", any(feature = "sqlite", feature = "postgres")))]
use super::delivery::{GatewayVersionStore, VersionError, VersionVector};
use super::engine::{EngineInner, GraphqlPool};
use super::live_engine::HeldRows;
use super::protocol::{ProtocolResponseAccumulator, RequestedLiveResume};
#[cfg(any(feature = "sqlite", feature = "postgres"))]
use super::query_protocol::finish_protocol_queries;
use super::query_protocol::ProtocolEvidence;
use super::surface::Surface;
use crate::projection_protocol::ProjectionProtocolError;

/// Why an execution failed, as far as the client may know.
#[derive(Debug)]
pub(crate) enum ExecuteError {
    /// The statement ran past `statement_timeout`: the client may retry.
    Timeout,
    /// Anything else. The detail is for logs, never for the client.
    Failed(String),
}

impl ExecuteError {
    /// The GraphQL error the client sees.
    pub(crate) fn client_error(&self) -> async_graphql::Error {
        match self {
            Self::Timeout => super::schema::client_error("TIMEOUT", "statement timeout"),
            Self::Failed(_) => super::schema::client_error("INTERNAL", "internal error"),
        }
    }

    fn failed(detail: impl Into<String>) -> Self {
        Self::Failed(detail.into())
    }
}

impl std::fmt::Display for ExecuteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => f.write_str("statement timeout"),
            Self::Failed(detail) => f.write_str(detail),
        }
    }
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
impl From<sqlx::Error> for ExecuteError {
    fn from(error: sqlx::Error) -> Self {
        if is_statement_timeout(&error) {
            Self::Timeout
        } else {
            Self::Failed(error.to_string())
        }
    }
}

impl From<ProjectionProtocolError> for ExecuteError {
    fn from(error: ProjectionProtocolError) -> Self {
        #[cfg(any(feature = "sqlite", feature = "postgres"))]
        if let ProjectionProtocolError::Repository(crate::RepositoryError::Storage {
            source: Some(source),
            ..
        }) = &error
        {
            if source
                .downcast_ref::<sqlx::Error>()
                .is_some_and(is_statement_timeout)
            {
                return Self::Timeout;
            }
        }
        Self::Failed(error.to_string())
    }
}

/// PostgreSQL cancelled the statement (SQLSTATE 57014, `query_canceled`):
/// the only cancellation the engine causes is its `statement_timeout`.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
fn is_statement_timeout(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(db) if db.code().as_deref() == Some("57014"))
}

/// The causal protocol's evidence consumer for one execution.
pub(crate) struct ProtocolRead {
    pub(crate) role_surface: Arc<Surface>,
    /// Whom the read is for, when it is for one alone: the cursors a client
    /// presents must be theirs. The evidence does not depend on it.
    pub(crate) accumulator: Option<ProtocolResponseAccumulator>,
    /// `Some` for a live query: also read the resume metadata.
    pub(crate) live_resume: Option<RequestedLiveResume>,
}

pub(crate) struct Executed {
    pub(crate) value: Value,
    /// Present exactly when a [`ProtocolRead`] was given.
    pub(crate) protocol: Option<ProtocolEvidence>,
    /// The rows the result holds, when the plan routes commits by row.
    pub(crate) held: Option<HeldRows>,
}

/// Run `plan` on `pool`: [`execute_plans`] for one.
pub(crate) async fn execute_plan(
    inner: &EngineInner,
    pool: &GraphqlPool,
    primary: bool,
    plan: &SqlPlan,
    protocol: Option<ProtocolRead>,
) -> Result<Executed, ExecuteError> {
    let protocol = protocol.map(|read| vec![read]);
    let (mut executed, _) = execute_plans(inner, pool, primary, &[plan], protocol).await?;
    Ok(executed.remove(0))
}

/// Run `plans`, which have the same SQL and each its own binds, in one read
/// snapshot on `pool`, within one `statement_timeout`. One result for each, in
/// order, and how long that took once there was a connection, or one failure
/// for all.
///
/// `primary` asks PostgreSQL to prove the connection is not a standby
/// (`gateway` builds only). `protocol`, one for each plan, adds the evidence
/// reads; without it the results carry no evidence.
pub(crate) async fn execute_plans(
    inner: &EngineInner,
    pool: &GraphqlPool,
    primary: bool,
    plans: &[&SqlPlan],
    protocol: Option<Vec<ProtocolRead>>,
) -> Result<(Vec<Executed>, Duration), ExecuteError> {
    let timeout = inner.statement_timeout;
    let run = async move {
        match pool {
            #[cfg(feature = "sqlite")]
            GraphqlPool::Sqlite(pool) => {
                run_plans(inner, pool, timeout, primary, plans, protocol).await
            }
            #[cfg(feature = "postgres")]
            GraphqlPool::Postgres(pool) => {
                run_plans(inner, pool, timeout, primary, plans, protocol).await
            }
            #[allow(unreachable_patterns)]
            _ => {
                let _ = (inner, primary, plans, protocol);
                Err(ExecuteError::failed(
                    "no database pool available for GraphQL execution",
                ))
            }
        }
    };
    apply_statement_timeout(timeout, run).await
}

/// What the statement of `plan` selects, in a read snapshot on the primary that
/// begins now, within one `timeout`.
pub(crate) async fn select(
    pool: &GraphqlPool,
    timeout: Duration,
    plan: &SqlPlan,
) -> Result<JsonValue, ExecuteError> {
    let run = async move {
        match pool {
            #[cfg(feature = "sqlite")]
            GraphqlPool::Sqlite(pool) => select_on(pool, timeout, plan).await,
            #[cfg(feature = "postgres")]
            GraphqlPool::Postgres(pool) => select_on(pool, timeout, plan).await,
            #[allow(unreachable_patterns)]
            _ => {
                let _ = plan;
                Err(ExecuteError::failed("no database pool available"))
            }
        }
    };
    apply_statement_timeout(timeout, run).await
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn select_on<DB>(
    pool: &sqlx::Pool<DB>,
    timeout: Duration,
    plan: &SqlPlan,
) -> Result<JsonValue, ExecuteError>
where
    DB: GraphqlBackend,
    for<'c> &'c mut DB::Connection: sqlx::Executor<'c, Database = DB>,
{
    let mut connection = pool.acquire().await?;
    let begin = sqlx::AssertSqlSafe(DB::begin_read(timeout));
    let mut tx = connection.begin_with(begin).await?;
    let selected = DB::fetch(&mut tx, &[plan], true).await?;
    tx.commit().await?;
    Ok(selected.into_iter().next().unwrap_or(JsonValue::Null))
}

/// Wall-clock budget around one execution; the backstop for a backend with
/// no server-side statement timeout (SQLite).
pub(crate) async fn apply_statement_timeout<T, F>(
    timeout: Duration,
    run: F,
) -> Result<T, ExecuteError>
where
    F: Future<Output = Result<T, ExecuteError>>,
{
    tokio::time::timeout(timeout, run)
        .await
        .unwrap_or(Err(ExecuteError::Timeout))
}

/// What differs between the SQL backends when executing a plan.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub(crate) trait GraphqlBackend: crate::sqlx_repo::repo::SqlxRepoBackend {
    /// What opens a read snapshot, bounded by `timeout`.
    fn begin_read(timeout: Duration) -> String;

    /// Run the statement of `plans`, which have the same SQL, and decode the
    /// JSON column of each (`null` for no row). With `primary`, fail on a
    /// standby.
    fn fetch<'c>(
        connection: &'c mut Self::Connection,
        plans: &'c [&'c SqlPlan],
        primary: bool,
    ) -> impl Future<Output = Result<Vec<JsonValue>, ExecuteError>> + Send + 'c;

    /// The dependency versions a gateway validator binds, read in the same
    /// snapshot as the result.
    #[cfg(feature = "gateway")]
    fn gateway_versions<'c>(
        store: &'c GatewayVersionStore,
        connection: &'c mut Self::Connection,
        tables: &'c [String],
    ) -> impl Future<Output = Result<VersionVector, VersionError>> + Send + 'c;
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn run_plans<DB>(
    inner: &EngineInner,
    pool: &sqlx::Pool<DB>,
    timeout: Duration,
    primary: bool,
    plans: &[&SqlPlan],
    protocol: Option<Vec<ProtocolRead>>,
) -> Result<(Vec<Executed>, Duration), ExecuteError>
where
    DB: GraphqlBackend,
    for<'c> &'c mut DB::Connection: sqlx::Executor<'c, Database = DB>,
    DB::Arguments: sqlx::IntoArguments<DB>,
    for<'q> i64: sqlx::Encode<'q, DB> + sqlx::Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: sqlx::Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: sqlx::Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: sqlx::Encode<'q, DB> + sqlx::Type<DB>,
    for<'q> &'q [u8]: sqlx::Encode<'q, DB> + sqlx::Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    for (plan, read) in plans.iter().zip(protocol.iter().flatten()) {
        let Some(accumulator) = &read.accumulator else {
            continue;
        };
        // Matching compiler plans share one comparable snapshot scope, so a
        // lagging refresh is never authoritative over a newer live frame
        // merely because the transport operation differs.
        accumulator
            .bind_query_snapshot_scope(&plan.snapshot_scope())
            .map_err(|error| {
                ExecuteError::failed(format!("query snapshot scope failed: {error}"))
            })?;
    }
    let mut connection = pool.acquire().await?;
    let started = Instant::now();
    let mut tx = connection
        .begin_with(sqlx::AssertSqlSafe(DB::begin_read(timeout)))
        .await?;
    #[cfg(feature = "gateway")]
    if let Some(store) = &inner.gateway_versions {
        for _ in protocol.iter().flatten() {
            store.record_result();
        }
    }
    let mut executed = Vec::with_capacity(plans.len());
    let mut extracted = Vec::with_capacity(plans.len());
    for (plan, (value, evidence)) in plans
        .iter()
        .zip(fetch_values::<DB>(&mut tx, plans, primary).await?)
    {
        executed.push(Executed {
            value,
            protocol: None,
            held: plan
                .routed
                .as_ref()
                .map(|routed| routed.rows.hold(&evidence.scanned)),
        });
        extracted.push(evidence);
    }
    if let Some(reads) = protocol {
        let evidence = read_evidence::<DB>(inner, &mut tx, plans, reads, extracted).await?;
        for (executed, evidence) in executed.iter_mut().zip(evidence) {
            executed.protocol = Some(evidence);
        }
    }
    tx.commit().await?;
    Ok((executed, started.elapsed()))
}

/// The result-producing statement of `plans`, which have the same SQL,
/// including dialect normalization and removal of compiler-only keys, on the
/// caller's or the engine's connection. One result for each plan, in order.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub(crate) async fn fetch_values<DB: GraphqlBackend>(
    connection: &mut DB::Connection,
    plans: &[&SqlPlan],
    primary: bool,
) -> Result<Vec<(Value, ExtractedQueryEvidence)>, ExecuteError> {
    let fetched = DB::fetch(connection, plans, primary).await?;
    plans
        .iter()
        .zip(fetched)
        .map(|(plan, mut json)| {
            let evidence = plan
                .extract_evidence_and_strip(&mut json)
                .map_err(ExecuteError::Failed)?;
            let value = Value::from_json(json)
                .map_err(|error| ExecuteError::failed(format!("graphql value: {error}")))?;
            Ok((value, evidence))
        })
        .collect()
}

/// One statement for `count` plans that all have the SQL `sql` and `binds`
/// binds each: a column for each plan, whose binds follow those of the plans
/// before it.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
fn select_each(sql: &str, binds: usize, count: usize) -> String {
    let columns = (0..count).map(|plan| format!("({})", shift_binds(sql, plan * binds)));
    format!("SELECT {}", columns.collect::<Vec<_>>().join(", "))
}

/// `sql` with `by` added to the number of each `$n` placeholder. SQLite's `?`
/// counts by itself. Quoted text is left alone.
pub(crate) fn shift_binds(sql: &str, by: usize) -> String {
    let mut shifted = String::with_capacity(sql.len() + 16);
    let mut quote = None;
    let mut rest = sql;
    while let Some(found) = rest.find(['$', '\'', '"']) {
        let (before, after) = rest.split_at(found + 1);
        shifted.push_str(before);
        rest = after;
        match (before.as_bytes()[found], quote) {
            (b'$', None) => {
                let digits =
                    rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                let (number, after) = rest.split_at(digits);
                if let Ok(number) = number.parse::<usize>() {
                    shifted.push_str(&(number + by).to_string());
                    rest = after;
                }
            }
            (b'$', Some(_)) => {}
            // A doubled quote closes and opens again.
            (mark, None) => quote = Some(mark),
            (mark, Some(open)) if mark == open => quote = None,
            _ => {}
        }
    }
    shifted.push_str(rest);
    shifted
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn read_evidence<DB>(
    inner: &EngineInner,
    connection: &mut DB::Connection,
    plans: &[&SqlPlan],
    reads: Vec<ProtocolRead>,
    extracted: Vec<ExtractedQueryEvidence>,
) -> Result<Vec<ProtocolEvidence>, ExecuteError>
where
    DB: GraphqlBackend,
    for<'c> &'c mut DB::Connection: sqlx::Executor<'c, Database = DB>,
    DB::Arguments: sqlx::IntoArguments<DB>,
    for<'q> i64: sqlx::Encode<'q, DB> + sqlx::Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: sqlx::Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: sqlx::Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: sqlx::Encode<'q, DB> + sqlx::Type<DB>,
    for<'q> &'q [u8]: sqlx::Encode<'q, DB> + sqlx::Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let queries = plans.iter().zip(&reads).zip(extracted);
    let queries = queries.map(|((plan, read), extracted)| (*plan, read, extracted));
    let evidence =
        finish_protocol_queries::<DB>(connection, &inner.query_protocol, queries.collect()).await?;
    #[cfg(feature = "gateway")]
    for (plan, read) in plans.iter().zip(&reads) {
        let accumulator = read.accumulator.as_ref();
        let Some(accumulator) = accumulator.filter(|one| one.gateway_enabled()) else {
            continue;
        };
        if let Some(store) = &inner.gateway_versions {
            if store.covers(&plan.tables_touched) {
                let versions = DB::gateway_versions(store, connection, &plan.tables_touched)
                    .await
                    .map_err(|error| ExecuteError::Failed(error.to_string()))?;
                accumulator
                    .record_gateway_versions(&versions)
                    .map_err(|error| ExecuteError::Failed(error.to_string()))?;
            }
        }
    }
    Ok(evidence)
}

/// Apply [`BindValue`]s to a sqlx query builder.
///
/// Shared by SQLite and Postgres executors so bind-order and type mapping stay
/// in one place. Macro because sqlx `Query` is database-generic.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
macro_rules! apply_binds {
    ($qb:expr, $plans:expr) => {{
        let mut __qb = $qb;
        for __bind in $plans.iter().flat_map(|plan| &plan.binds) {
            __qb = match __bind {
                BindValue::Null => __qb.bind(None::<String>),
                BindValue::Bool(b) => __qb.bind(*b),
                BindValue::I64(i) => __qb.bind(*i),
                BindValue::F64(f) => __qb.bind(*f),
                BindValue::Text(s) => __qb.bind(s.as_str()),
                BindValue::Bytes(b) => __qb.bind(b.as_slice()),
                // No sqlx `json` feature — bind as text; compiler adds casts.
                BindValue::Json(j) => __qb.bind(j.to_string()),
            };
        }
        __qb
    }};
}

#[cfg(feature = "sqlite")]
impl GraphqlBackend for sqlx::Sqlite {
    fn begin_read(_timeout: Duration) -> String {
        // SQLite has no statement timeout; `apply_statement_timeout` bounds
        // the whole execution instead.
        <Self as crate::sqlx_repo::repo::SqlxRepoBackend>::BEGIN_READ_SNAPSHOT.to_owned()
    }

    async fn fetch(
        connection: &mut sqlx::SqliteConnection,
        plans: &[&SqlPlan],
        _primary: bool,
    ) -> Result<Vec<JsonValue>, ExecuteError> {
        use sqlx::Row;

        let sql = match plans {
            [plan] => Arc::clone(&plan.sql),
            _ => select_each(&plans[0].sql, plans[0].binds.len(), plans.len()).into(),
        };
        let query = apply_binds!(sqlx::query(sqlx::AssertSqlSafe(sql)), plans);
        // by_pk and filtered lookups may return zero rows → GraphQL null.
        let row = query.fetch_optional(&mut *connection).await?;
        plans
            .iter()
            .enumerate()
            .map(|(column, plan)| {
                let text = match &row {
                    Some(row) => row.try_get::<Option<&str>, _>(column)?,
                    None => None,
                };
                let mut json = match text {
                    Some(text) => serde_json::from_str(text)
                        .map_err(|error| ExecuteError::failed(format!("json decode: {error}")))?,
                    None => JsonValue::Null,
                };
                rewrite_hex_bytes(&mut json, &plan.bytes_hex_paths);
                Ok(json)
            })
            .collect()
    }

    #[cfg(feature = "gateway")]
    fn gateway_versions<'c>(
        store: &'c GatewayVersionStore,
        connection: &'c mut sqlx::SqliteConnection,
        tables: &'c [String],
    ) -> impl Future<Output = Result<VersionVector, VersionError>> + Send + 'c {
        store.sqlite(connection, tables)
    }
}

#[cfg(feature = "postgres")]
impl GraphqlBackend for sqlx::Postgres {
    fn begin_read(timeout: Duration) -> String {
        // The setting is an `integer`.
        let timeout_ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        // PostgreSQL compiles a statement above an estimated cost. Those of
        // deeply nested reads, and the sum of many cheap ones, are far above it,
        // and then it compiles for seconds what runs for milliseconds.
        // One simple-query message: the statements cost one round trip.
        format!(
            "{}; SET LOCAL statement_timeout = '{timeout_ms}ms'; SET LOCAL jit = off",
            <Self as crate::sqlx_repo::repo::SqlxRepoBackend>::BEGIN_READ_SNAPSHOT
        )
    }

    async fn fetch(
        connection: &mut sqlx::PgConnection,
        plans: &[&SqlPlan],
        primary: bool,
    ) -> Result<Vec<JsonValue>, ExecuteError> {
        use sqlx::Row;

        // Only gateway builds route reads to replicas, so only they check
        // that the "primary" connection is not a standby. The check rides
        // in the plans' statement, on the same connection and snapshot.
        let check_primary = cfg!(feature = "gateway") && primary;
        let sql: Arc<str> = match plans {
            [plan] if !check_primary => Arc::clone(&plan.sql),
            _ => {
                let mut sql = select_each(&plans[0].sql, plans[0].binds.len(), plans.len());
                if check_primary {
                    sql.push_str(", pg_is_in_recovery()");
                }
                sql.into()
            }
        };
        let query = apply_binds!(sqlx::query(sqlx::AssertSqlSafe(sql)), plans);
        let Some(row) = query.fetch_optional(&mut *connection).await? else {
            return Ok(vec![JsonValue::Null; plans.len()]);
        };
        if check_primary && row.try_get::<bool, _>(plans.len())? {
            return Err(ExecuteError::failed("authoritative primary is unavailable"));
        }
        // Plans select `json`; accept text too, as a JSON document.
        (0..plans.len())
            .map(|column| {
                if let Ok(json) = row.try_get::<Option<sqlx::types::Json<JsonValue>>, _>(column) {
                    return Ok(json.map_or(JsonValue::Null, |json| json.0));
                }
                match row.try_get::<Option<String>, _>(column)? {
                    Some(text) => serde_json::from_str(&text)
                        .map_err(|error| ExecuteError::failed(format!("json decode: {error}"))),
                    None => Ok(JsonValue::Null),
                }
            })
            .collect()
    }

    #[cfg(feature = "gateway")]
    fn gateway_versions<'c>(
        store: &'c GatewayVersionStore,
        connection: &'c mut sqlx::PgConnection,
        tables: &'c [String],
    ) -> impl Future<Output = Result<VersionVector, VersionError>> + Send + 'c {
        store.postgres(connection, tables)
    }
}

/// Rewrite hex-encoded Bytes paths to base64 (SQLite executor path).
pub fn rewrite_hex_bytes(json: &mut serde_json::Value, paths: &[String]) {
    for path in paths {
        let parts: Vec<&str> = path.split('.').collect();
        rewrite_path(json, &parts);
    }
}

fn rewrite_path(json: &mut serde_json::Value, parts: &[&str]) {
    use serde_json::Value as JsonValue;
    if parts.is_empty() {
        return;
    }
    match json {
        JsonValue::Array(items) => {
            for item in items {
                rewrite_path(item, parts);
            }
        }
        JsonValue::Object(map) => {
            if parts.len() == 1 {
                if let Some(JsonValue::String(hex)) = map.get_mut(parts[0]) {
                    if let Some(b64) = hex_to_base64(hex) {
                        *hex = b64;
                    }
                }
            } else if let Some(child) = map.get_mut(parts[0]) {
                rewrite_path(child, &parts[1..]);
            }
        }
        _ => {}
    }
}

fn hex_to_base64(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        let byte = u8::from_str_radix(&hex[i..i + 2], 16).ok()?;
        bytes.push(byte);
    }
    use base64::Engine as _;
    Some(base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// Check the actual transaction connection, not another pool checkout. This
/// detects a physical standby misbound/switched into the primary slot; it does
/// not claim a general timeline or WAL replay routing implementation.
#[cfg(all(feature = "postgres", feature = "gateway"))]
pub(crate) async fn ensure_primary_backend(
    connection: &mut sqlx::PgConnection,
    primary: bool,
) -> Result<(), String> {
    #[cfg(feature = "gateway")]
    if primary
        && sqlx::query_scalar::<_, bool>("SELECT pg_is_in_recovery()")
            .fetch_one(&mut *connection)
            .await
            .map_err(|e| format!("primary validation: {e}"))?
    {
        return Err("authoritative primary is unavailable".into());
    }
    let _ = (connection, primary);
    Ok(())
}

#[cfg(all(test, any(feature = "sqlite", feature = "postgres")))]
mod select_each_tests {
    use super::select_each;

    #[test]
    fn each_plan_binds_after_those_before_it() {
        assert_eq!(
            select_each("SELECT a FROM t WHERE b = $2 AND c = $1 AND b <> $2", 2, 3),
            "SELECT (SELECT a FROM t WHERE b = $2 AND c = $1 AND b <> $2), \
             (SELECT a FROM t WHERE b = $4 AND c = $3 AND b <> $4), \
             (SELECT a FROM t WHERE b = $6 AND c = $5 AND b <> $6)"
        );
    }

    #[test]
    fn quoted_text_is_not_a_bind() {
        assert_eq!(
            select_each(r#"SELECT '$1 ''$1' || "$1" || $1 || '"$1' || $1"#, 1, 2),
            r#"SELECT (SELECT '$1 ''$1' || "$1" || $1 || '"$1' || $1), "#.to_string()
                + r#"(SELECT '$1 ''$1' || "$1" || $2 || '"$1' || $2)"#
        );
    }
}

#[cfg(all(test, feature = "postgres"))]
#[test]
fn a_postgres_read_is_bounded_and_not_compiled() {
    let settings = |timeout| {
        let begin = <sqlx::Postgres as GraphqlBackend>::begin_read(timeout);
        let (_, settings) = begin.split_once("; ").unwrap();
        settings.to_string()
    };
    assert_eq!(
        settings(Duration::from_secs(5)),
        "SET LOCAL statement_timeout = '5000ms'; SET LOCAL jit = off"
    );
    assert_eq!(
        settings(Duration::MAX),
        "SET LOCAL statement_timeout = '2147483647ms'; SET LOCAL jit = off"
    );
}

#[cfg(test)]
mod statement_timeout_tests {
    use super::{apply_statement_timeout, ExecuteError};
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn elapses_to_statement_timeout_error() {
        let run = async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok::<String, ExecuteError>("never".into())
        };
        let handle =
            tokio::spawn(
                async move { apply_statement_timeout(Duration::from_millis(1), run).await },
            );
        tokio::time::advance(Duration::from_millis(5)).await;
        let err = handle.await.expect("join").expect_err("budget must elapse");
        assert!(matches!(err, ExecuteError::Timeout), "{err}");
    }

    #[tokio::test(start_paused = true)]
    async fn completes_when_under_budget() {
        let run = async { Ok::<String, ExecuteError>("ok".into()) };
        let handle =
            tokio::spawn(async move { apply_statement_timeout(Duration::from_secs(5), run).await });
        tokio::time::advance(Duration::from_millis(1)).await;
        let v: String = handle.await.expect("join").expect("under budget");
        assert_eq!(v, "ok");
    }

    #[tokio::test(start_paused = true)]
    async fn propagates_inner_error() {
        let run = async { Err::<String, _>(ExecuteError::Failed("sqlite execute: boom".into())) };
        let handle =
            tokio::spawn(async move { apply_statement_timeout(Duration::from_secs(5), run).await });
        tokio::time::advance(Duration::from_millis(1)).await;
        let err = handle.await.expect("join").expect_err("inner err");
        assert!(matches!(&err, ExecuteError::Failed(detail) if detail.contains("boom")));
    }
}
