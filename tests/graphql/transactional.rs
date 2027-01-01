//! Caller-owned execution over an application table, without a repository.

use async_graphql::{Request, Response};
use common::{read_models::OrderView, session::session};
use distributed::graphql::{
    claim, col, read, GraphqlEngine, GraphqlEngineBuilder, GraphqlPoolSource, IdentityConfig,
    ModelPermissions,
};
use serde_json::json;
use sqlx::Executor;

const TABLE: &str = "CREATE TEMP TABLE orders (order_id TEXT PRIMARY KEY, customer_id TEXT)";

fn builder(pool: impl Into<GraphqlPoolSource>) -> GraphqlEngineBuilder {
    GraphqlEngine::builder(pool)
        .identity(IdentityConfig::dev_headers())
        .roles(&["reader"])
        .model::<OrderView>(
            ModelPermissions::new().grant(
                "reader",
                read()
                    .columns(["order_id"])
                    .rows(col("customer_id").eq(claim("x-user-id"))),
            ),
        )
}

fn assert_code(response: Response, code: &str) {
    assert!(response.is_err(), "{response:?}");
    assert_eq!(
        response.errors[0]
            .extensions
            .as_ref()
            .and_then(|ext| ext.get("code")),
        Some(&async_graphql::Value::from(code)),
        "{response:?}"
    );
}

// TEMP is connection-local on both backends. Even reconnecting to the same
// database would lose the table. Hold the pool's only connection throughout.
macro_rules! ownership {
    ($pool:expr, $postgres:expr) => {{
        let pool = $pool;
        let engine = builder(pool.clone()).build().unwrap();
        let mut connection = pool.acquire().await.unwrap();
        connection.execute(TABLE).await.unwrap();
        let mut tx = sqlx::Connection::begin(&mut *connection).await.unwrap();
        tx.execute("INSERT INTO orders VALUES ('one','a'), ('two','b')").await.unwrap();
        for (user, expected) in [("a", "one"), ("b", "two"), ("a", "one")] {
            let request = Request::new(
                "query Q($n: Int!) { ...Root } fragment Root on Query { mine: orders(limit: $n) { id: order_id } }"
            ).variables(async_graphql::Variables::from_json(json!({"n": 1})));
            let (response, logs) = common::logs::capture(engine.execute_in_transaction(
                &session("reader",user), request, &mut tx)).await;
            assert!(response.is_ok(), "{:?}", response.errors);
            assert_eq!(response.data.into_json().unwrap(),json!({"mine":[{"id": expected}]}));
            if $postgres {
                let lines = logs.lines();
                let sql: Vec<_> = lines.iter().filter_map(|line| line.field("summary")).collect();
                assert_eq!(sql.len(), 1, "{lines:?}");
                assert!(sql[0].starts_with("SELECT"), "{sql:?}");
            }
        }
        tx.execute("INSERT INTO orders VALUES ('three','a')").await.unwrap();
        tx.rollback().await.unwrap();
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM orders").fetch_one(&mut *connection).await.unwrap();
        assert_eq!(count, 0);
        assert_eq!(pool.size(), 1);
    }};
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_ownership() {
    ownership!(
        sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap(),
        false
    );
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn postgres_ownership() {
    let Some(url) = common::env::require_service("DATABASE_URL", "postgres_ownership") else {
        return;
    };
    let one = sqlx::postgres::PgPoolOptions::new().max_connections(1);
    ownership!(
        common::postgres::connect(one, url.parse().unwrap())
            .await
            .unwrap(),
        true
    );
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn rejects_other_modes_and_preserves_limits() {
    use distributed::graphql::{MapCellByKey, ReadStore};
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    let engine = builder(pool.clone())
        .max_rows(2)
        .max_depth(2)
        .build()
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    tx.execute(TABLE).await.unwrap();
    let user = session("reader", "a");
    let query = "{ orders(limit: 1) { order_id } }";
    for invalid in [
        "mutation { orders { order_id } }",
        "subscription { orders { order_id } }",
        "{ orders { order_id } ... on Query { other: orders { order_id } } }",
        "{ __schema { queryType { name } } }",
        "{ orders(limit: 3) { order_id } }",
    ] {
        assert_code(
            engine
                .execute_in_transaction(&user, Request::new(invalid), &mut tx)
                .await,
            "BAD_REQUEST",
        );
    }
    for extensions in [
        json!({"gatewayDelivery":{"action":"validate"}}),
        json!({"gatewayFreshness":{}}),
        json!({"distributed":{"live":{}}}),
    ] {
        let request =
            serde_json::from_value(json!({"query":query, "extensions":extensions})).unwrap();
        assert_code(
            engine.execute_in_transaction(&user, request, &mut tx).await,
            "BAD_REQUEST",
        );
    }
    let shallow = builder(pool.clone()).max_depth(1).build().unwrap();
    assert!(shallow
        .execute_in_transaction(&user, Request::new(query), &mut tx)
        .await
        .is_err());
    #[cfg(feature = "postgres")]
    {
        let pg = sqlx::PgPool::connect_lazy("postgres://localhost/unused").unwrap();
        let incompatible = builder(pg).build().unwrap();
        assert_code(
            incompatible
                .execute_in_transaction(&user, Request::new(query), &mut tx)
                .await,
            "BAD_REQUEST",
        );
    }
    let skipped = Request::new("{ orders(limit: 1) @skip(if: true) { order_id } }");
    assert!(engine
        .execute_in_transaction(&user, skipped, &mut tx)
        .await
        .is_ok());
    let named =
        Request::new("mutation Write { __typename } query Read { orders(limit: 1) { order_id } }")
            .operation_name("Write");
    assert_code(
        engine.execute_in_transaction(&user, named, &mut tx).await,
        "BAD_REQUEST",
    );
    let invalid = Request::new("{ orders(limit: 1) { unknown } }");
    assert!(engine
        .execute_in_transaction(&user, invalid, &mut tx)
        .await
        .is_err());
    let cell = builder(pool.clone())
        .read_store::<OrderView>(ReadStore::CellByKey(std::sync::Arc::new(
            MapCellByKey::new(),
        )))
        .build()
        .unwrap();
    assert_code(
        cell.execute_in_transaction(
            &user,
            Request::new(r#"{ orders_by_pk(order_id:"one") { order_id } }"#),
            &mut tx,
        )
        .await,
        "BAD_REQUEST",
    );
    tx.rollback().await.unwrap();
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn roles_and_claims_are_checked_and_application_evidence_cannot_be_bypassed() {
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    tx.execute(TABLE).await.unwrap();
    let engine = builder(pool.clone()).build().unwrap();
    let user = session("reader", "a");
    let query = "{ orders { order_id } }";
    let mut no_claim = distributed::microsvc::Session::new();
    no_claim.set(distributed::microsvc::ROLE_KEY, "reader");
    assert_code(
        engine
            .execute_in_transaction(&no_claim, Request::new(query), &mut tx)
            .await,
        "BAD_REQUEST",
    );
    let role_request = |name: &str| {
        serde_json::from_value(json!({"query":query,
        "extensions":{"distributed":{"client":{"surface":{"kind":"role","name":name},"schemaHash":"unused"}}}})).unwrap()
    };
    let multiple = session("reader,other", "a");
    assert!(engine
        .execute_in_transaction(&multiple, Request::new(query), &mut tx)
        .await
        .is_err());
    assert!(engine
        .execute_in_transaction(&multiple, role_request("reader"), &mut tx)
        .await
        .is_ok());
    assert!(engine
        .execute_in_transaction(&session("other", "a"), role_request("reader"), &mut tx)
        .await
        .is_err());
    let protocol = builder(pool.clone())
        .service_id("orders")
        .client_application_surface("catalog", ["reader"], ["reader"])
        .protocol_token_key([7; 32])
        .build()
        .unwrap();
    assert_code(
        protocol
            .execute_in_transaction(&user, Request::new(query), &mut tx)
            .await,
        "BAD_REQUEST",
    );
    let manifest = protocol
        .client_manifest_for_application("catalog", &["reader"], &["reader"])
        .unwrap();
    let application = serde_json::from_value(json!({
        "query":query,
        "extensions":{"distributed":{"client":{
            "surface":manifest.surface,
            "schemaHash":manifest.schema_fingerprint
        }}}
    }))
    .unwrap();
    assert_code(
        protocol
            .execute_in_transaction(&user, application, &mut tx)
            .await,
        "BAD_REQUEST",
    );
    tx.rollback().await.unwrap();
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn missing_table_is_sanitized() {
    let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
    let engine = builder(pool.clone()).build().unwrap();
    let user = session("reader", "a");
    let query = "{ orders { order_id } }";
    let mut tx = pool.begin().await.unwrap();
    let failure = engine
        .execute_in_transaction(&user, Request::new(query), &mut tx)
        .await;
    assert_eq!(failure.errors[0].message, "internal error");
    assert_code(failure, "INTERNAL");
    tx.rollback().await.unwrap();
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use std::time::Duration;
    const READ: &str = "{ orders { order_id } }";
    use common::postgres::PostgresTestSchema;
    use tokio::time::timeout;

    async fn fixture(name: &str) -> Option<(PostgresTestSchema, sqlx::PgPool)> {
        let schema = PostgresTestSchema::create_from_env("tx_read", name).await?;
        let pool = schema.repository_unmigrated().await.pool().clone();
        pool.execute("CREATE TABLE orders (order_id TEXT PRIMARY KEY, customer_id TEXT)")
            .await
            .unwrap();
        pool.execute("INSERT INTO orders VALUES ('one','a')")
            .await
            .unwrap();
        Some((schema, pool))
    }

    #[tokio::test]
    async fn authorization_after_lock_wait_uses_caller_isolation() {
        let Some((_schema, pool)) = fixture("isolation").await else {
            return;
        };
        let engine = builder(pool.clone()).build().unwrap();
        for (begin, expected) in [
            ("BEGIN ISOLATION LEVEL READ COMMITTED", json!([])),
            (
                "BEGIN ISOLATION LEVEL REPEATABLE READ",
                json!([{"order_id":"one"}]),
            ),
            (
                "BEGIN ISOLATION LEVEL SERIALIZABLE",
                json!([{"order_id":"one"}]),
            ),
        ] {
            pool.execute("UPDATE orders SET customer_id = 'a'")
                .await
                .unwrap();
            let mut writer = pool.begin().await.unwrap();
            let mut reader = pool.begin_with(begin).await.unwrap();
            let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                .fetch_one(&mut *reader)
                .await
                .unwrap();
            let lock = "SELECT pg_advisory_xact_lock($1::bigint)";
            sqlx::query(lock)
                .bind(i64::from(pid))
                .execute(&mut *writer)
                .await
                .unwrap();
            writer
                .execute("UPDATE orders SET customer_id = 'b'")
                .await
                .unwrap();
            // Release only after PostgreSQL confirms the reader is waiting.
            let release = async {
                while !sqlx::query_scalar::<_, bool>(
                    "SELECT pg_backend_pid() = ANY(pg_blocking_pids($1))",
                )
                .bind(pid)
                .fetch_one(&mut *writer)
                .await
                .unwrap()
                {
                    tokio::task::yield_now().await;
                }
                writer.commit().await.unwrap();
            };
            let wait = sqlx::query(lock).bind(i64::from(pid)).execute(&mut *reader);
            timeout(Duration::from_secs(5), async {
                let (locked, ()) = tokio::join!(wait, release);
                locked.unwrap();
            })
            .await
            .unwrap();
            let response = engine
                .execute_in_transaction(&session("reader", "a"), Request::new(READ), &mut reader)
                .await;
            assert!(response.is_ok(), "{:?}", response.errors);
            assert_eq!(
                response.data.into_json().unwrap()["orders"],
                expected,
                "{begin}"
            );
            reader.commit().await.unwrap();
        }
    }

    #[tokio::test]
    async fn timeout_and_cancellation_leave_recovery_to_caller() {
        let Some((_schema, pool)) = fixture("cancellation").await else {
            return;
        };
        for mode in ["server", "engine", "drop"] {
            let mut blocker = pool.begin().await.unwrap();
            blocker
                .execute("LOCK TABLE orders IN ACCESS EXCLUSIVE MODE")
                .await
                .unwrap();
            let engine = builder(pool.clone())
                .statement_timeout(if mode == "engine" {
                    Duration::from_millis(50)
                } else {
                    Duration::from_secs(5)
                })
                .build()
                .unwrap();
            let mut tx = pool.begin().await.unwrap();
            if mode == "server" {
                tx.execute("SET LOCAL statement_timeout = '50ms'")
                    .await
                    .unwrap();
            }
            let user = session("reader", "a");
            let read = engine.execute_in_transaction(&user, Request::new(READ), &mut tx);
            if mode == "drop" {
                assert!(timeout(Duration::from_millis(50), read).await.is_err());
            } else {
                assert_code(read.await, "TIMEOUT");
            }
            blocker.rollback().await.unwrap();
            if mode == "server" {
                let error = tx.execute("SELECT 1").await.unwrap_err();
                assert_eq!(
                    error.as_database_error().unwrap().code().as_deref(),
                    Some("25P02")
                );
            }
            timeout(Duration::from_secs(5), tx.rollback())
                .await
                .unwrap()
                .unwrap();
        }
    }
}
