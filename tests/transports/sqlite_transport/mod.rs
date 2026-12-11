//! SQLite bus: the bus contract, the SQL bus contract, and what only SQLite
//! does (one writer at a time).

use std::time::Duration;

use common::sqlite::TempDb;
use common::transport::bus::{BusCapabilities, BusHarness, KindCapabilities};
use distributed::bus::SqlLogEpoch;
use distributed::bus::{Bus, SqliteBus, TransportError};
use sqlx::{SqliteConnection, SqlitePool};

use crate::sql_bus_conformance::{sql_bus_conformance_tests, SqlBackend};

/// One temporary database per test; every bus shares its pool.
struct Sqlite {
    _db: TempDb,
    pool: SqlitePool,
    /// The one connection fault injection runs on. A SQLite connection
    /// checks a statement's names against its cached schema when it prepares
    /// it, and only a statement that runs re-reads a changed schema. Across
    /// pooled connections, `DROP TABLE IF EXISTS bus_queue` on one and
    /// `CREATE INDEX bus_queue_claim_idx` on another that last read the schema
    /// before the drop failed with "index bus_queue_claim_idx already exists".
    /// On one connection, the drop refreshes the cache the create then reads.
    injector: tokio::sync::Mutex<SqliteConnection>,
}

impl BusHarness for Sqlite {
    type Bus = SqliteBus;

    const CAPABILITIES: BusCapabilities = BusCapabilities {
        // The queue keeps every send; the log stores a stable id once.
        // Listeners claim commands side by side, and a command waiting out
        // its backoff is not claimable, so the next one goes first.
        commands: KindCapabilities {
            dedupes_ids: false,
            backoff_holds_position: false,
            replicas_work_side_by_side: true,
            ..KindCapabilities::LOG
        },
        // The log's attempt count is kept by the consumer reading it.
        events: KindCapabilities {
            counts_attempts_across_consumers: false,
            ..KindCapabilities::LOG
        },
        rebalance_may_redeliver: false,
        orders_a_group_across_replicas: true,
        added_metadata: &[],
    };

    async fn start() -> Option<Self> {
        let sqlite = Self::start_empty().await?;
        SqliteBus::new(sqlite.pool.clone())
            .ensure_tables()
            .await
            .expect("ensure tables");
        Some(sqlite)
    }

    async fn bus(&self) -> SqliteBus {
        SqliteBus::new(self.pool.clone())
    }
}

impl SqlBackend for Sqlite {
    const PERMISSIVE_QUEUE: &'static [&'static str] = &[
        "DROP TABLE IF EXISTS bus_queue",
        "CREATE TABLE bus_queue (
            seq          INTEGER PRIMARY KEY AUTOINCREMENT,
            claim_token  TEXT,
            name         TEXT,
            message_id   TEXT,
            kind         TEXT NOT NULL,
            payload      BLOB NOT NULL,
            content_type TEXT NOT NULL DEFAULT 'application/json',
            metadata     TEXT NOT NULL DEFAULT '[]',
            available_at REAL NOT NULL DEFAULT (unixepoch('now','subsec')),
            locked_until REAL,
            attempts     INTEGER NOT NULL DEFAULT 0
        )",
        "CREATE INDEX bus_queue_claim_idx ON bus_queue (name, available_at, locked_until, seq)",
    ];
    const PERMISSIVE_LOG: &'static [&'static str] = &[
        "DROP TABLE IF EXISTS bus_log",
        "CREATE TABLE bus_log (
            seq          INTEGER PRIMARY KEY AUTOINCREMENT,
            name         TEXT,
            message_id   TEXT,
            kind         TEXT NOT NULL,
            payload      BLOB NOT NULL,
            content_type TEXT DEFAULT 'application/json',
            metadata     TEXT NOT NULL DEFAULT '[]',
            appended_at  REAL NOT NULL DEFAULT (unixepoch('now','subsec'))
        )",
        "CREATE INDEX bus_log_name_seq_idx ON bus_log (name, seq)",
        "CREATE UNIQUE INDEX bus_log_message_id_unique_idx \
         ON bus_log (message_id) WHERE message_id IS NOT NULL",
    ];
    const PAYLOAD: &'static str = "X'7b7d'";
    const REFUSE_LEASE_RELEASE: &'static [&'static str] = &[
        "CREATE TRIGGER refuse_lease_release BEFORE DELETE ON bus_consumer_lease \
         BEGIN SELECT RAISE(ABORT, 'lease release refused'); END",
    ];
    const ALLOW_LEASE_RELEASE: &'static [&'static str] = &["DROP TRIGGER refuse_lease_release"];

    async fn start_empty() -> Option<Self> {
        let db = TempDb::new("distributed_sqlite_bus_test");
        let pool = db.pool().await;
        let injector = pool.acquire().await.expect("sqlite connection").detach();
        Some(Self {
            _db: db,
            pool,
            injector: tokio::sync::Mutex::new(injector),
        })
    }

    async fn execute(&self, sql: &str) -> Result<(), String> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&mut *self.injector.lock().await)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn ensure_tables(bus: &SqliteBus) -> Result<(), TransportError> {
        bus.ensure_tables().await
    }

    fn with_log_epoch(bus: SqliteBus, epoch: SqlLogEpoch) -> SqliteBus {
        bus.with_log_epoch(epoch)
    }

    fn with_lease(bus: SqliteBus, lease: Duration) -> SqliteBus {
        bus.with_lease(lease)
    }

    async fn reset_log(
        bus: &SqliteBus,
        expected: &SqlLogEpoch,
        next: &SqlLogEpoch,
    ) -> Result<(), TransportError> {
        bus.reset_log(expected, next).await
    }
}

common::bus_conformance_tests!(Sqlite);
#[cfg(all(feature = "sqlite", feature = "graphql"))]
common::projector_conformance_tests!(Sqlite);
sql_bus_conformance_tests!(Sqlite);

/// A write that finds the database locked fails at once as retryable, so
/// the caller retries instead of hanging behind the lock.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn busy_or_locked_writer_contention_is_retryable() {
    let db = TempDb::new("distributed_sqlite_bus_test");
    SqliteBus::new(db.pool().await)
        .ensure_tables()
        .await
        .expect("ensure tables");

    let lock_pool = db.pool_with_timeout(Duration::from_millis(0)).await;
    let send_pool = db.pool_with_timeout(Duration::from_millis(0)).await;
    let mut conn = lock_pool.acquire().await.expect("lock connection");
    sqlx::query("BEGIN EXCLUSIVE")
        .execute(&mut *conn)
        .await
        .expect("begin exclusive");

    let result = tokio::time::timeout(
        Duration::from_secs(2),
        SqliteBus::new(send_pool).send("sql.ship", b"{}".to_vec()),
    )
    .await
    .expect("send should not hang behind busy lock");
    let err = result.expect_err("send should fail while database is locked");
    assert!(
        err.is_retryable(),
        "busy/locked contention must be retryable, got {err}"
    );

    sqlx::query("ROLLBACK")
        .execute(&mut *conn)
        .await
        .expect("rollback exclusive lock");
}

/// A run that ends while the database is locked still gives its group up:
/// the release is retried, so another consumer takes the group over at once
/// instead of waiting out the lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn giving_a_group_up_is_retried_while_the_database_is_locked() {
    use std::sync::Arc;

    use distributed::bus::{
        BusConsumer, FailurePolicy, Handlers, Message, MessageKind, RunOptions,
    };
    use tokio::sync::Notify;

    let db = TempDb::new("distributed_sqlite_bus_test");
    let open = SqliteBus::new(db.pool().await);
    open.ensure_tables().await.expect("ensure tables");
    for id in ["e0", "e1"] {
        open.publish_message(
            Message::new("sql.shipped", MessageKind::Event, b"{}".to_vec()).with_id(id),
        )
        .await
        .unwrap();
    }
    // Fails at once on a locked database, as a busy timeout running out does.
    let bus = SqliteBus::new(db.pool_with_timeout(Duration::ZERO).await)
        .with_lease(Duration::from_secs(600));
    let (started, locked) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let failing = {
        let (started, locked) = (started.clone(), locked.clone());
        Handlers::new()
            .named("sql")
            .on_event("sql.shipped", move |_: &Message| {
                let (started, locked) = (started.clone(), locked.clone());
                async move {
                    started.notify_one();
                    locked.notified().await;
                    Err(TransportError::permanent("the run fails"))
                }
            })
    };
    let run = tokio::spawn(async move {
        bus.subscribe(
            Arc::new(failing),
            RunOptions::until_idle().with_failure_policy(FailurePolicy::Stop),
        )
        .await
    });
    started.notified().await;
    let lock_pool = db.pool_with_timeout(Duration::ZERO).await;
    let mut lock = lock_pool.acquire().await.expect("lock connection");
    sqlx::query("BEGIN EXCLUSIVE")
        .execute(&mut *lock)
        .await
        .expect("begin exclusive");
    locked.notify_one();
    // Shorter than the release retries (50 + 100 + 200 ms).
    tokio::time::sleep(Duration::from_millis(100)).await;
    sqlx::query("ROLLBACK")
        .execute(&mut *lock)
        .await
        .expect("rollback exclusive lock");
    run.await.unwrap().expect_err("the run failed");

    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let reader = {
        let seen = seen.clone();
        Handlers::new()
            .named("sql")
            .on_event("sql.shipped", move |message: &Message| {
                seen.lock()
                    .unwrap()
                    .push(message.id().unwrap_or_default().to_string());
                async { Ok(()) }
            })
    };
    open.subscribe(Arc::new(reader), RunOptions::until_idle())
        .await
        .expect("drains");
    assert_eq!(
        *seen.lock().unwrap(),
        vec!["e0", "e1"],
        "the failed run gave the group up"
    );
}

/// The service consumer loop runs one logical consumer across restarts: a
/// run that failed without giving its group up (the release is refused
/// here) is followed by a run that takes the group back at once, instead of
/// waiting out the lease.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restarted_service_consumer_takes_its_group_back() {
    use std::sync::atomic::{AtomicU32, Ordering};

    use distributed::bus::{FailurePolicy, Message, MessageKind, RunOptions, Shutdown};
    use distributed::microsvc::{
        spawn_service_consumer_loop_with, Context, HandlerError, Routes, Service,
    };
    use serde_json::Value;

    let db = TempDb::new("distributed_sqlite_bus_test");
    let pool = db.pool().await;
    let bus = SqliteBus::new(pool.clone());
    bus.ensure_tables().await.expect("ensure tables");
    bus.publish_message(
        Message::new("sql.restarted", MessageKind::Event, b"{}".to_vec()).with_id("e0"),
    )
    .await
    .unwrap();
    sqlx::raw_sql(
        "CREATE TRIGGER refuse_lease_release BEFORE DELETE ON bus_consumer_lease \
         BEGIN SELECT RAISE(ABORT, 'lease release refused'); END",
    )
    .execute(&pool)
    .await
    .expect("refuse lease release");

    let calls = std::sync::Arc::new(AtomicU32::new(0));
    let build = {
        let calls = calls.clone();
        move || {
            let calls = calls.clone();
            Service::new()
                .named("restarted")
                .routes(
                    Routes::new()
                        .with_dependencies(())
                        .event("sql.restarted")
                        .handle(move |_ctx: &Context<()>| {
                            let first = calls.fetch_add(1, Ordering::SeqCst) == 0;
                            async move {
                                if first {
                                    Err(HandlerError::Rejected("the first run fails".into()))
                                } else {
                                    Ok(Value::Null)
                                }
                            }
                        }),
                )
                .with_bus(SqliteBus::new(pool.clone()).with_lease(Duration::from_secs(600)))
        }
    };
    let shutdown = Shutdown::new();
    let consumer = spawn_service_consumer_loop_with(
        build,
        RunOptions::until_shutdown(shutdown.clone()).with_failure_policy(FailurePolicy::Stop),
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        while calls.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the restarted run handled the event without waiting out the lease");
    shutdown.trigger();
    consumer.await.unwrap();
}
