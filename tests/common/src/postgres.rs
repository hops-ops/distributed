//! A throwaway Postgres schema per test.

use distributed::PostgresRepository;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Executor, PgPool};
use std::future::Future;
use std::io;
use std::time::{Duration, Instant};

use crate::env as env_support;

/// How long a test waits for a connection. A starved machine makes the wait
/// longer, never wrong. It is under the 300 s at which nextest kills a test.
const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(200);

/// How long a test that is over waits for its schema to go.
const DROP_TIMEOUT: Duration = Duration::from_secs(200);

/// How often [`persist`] tries.
const ATTEMPTS: u32 = 5;

/// Open a pool of the test's own on `database`.
///
/// It is for connections that no product code opens. What the product connects,
/// also through the pool returned here, gets no second attempt from a test: that
/// would hide a defect.
pub async fn connect(
    options: PgPoolOptions,
    database: PgConnectOptions,
) -> Result<PgPool, sqlx::Error> {
    persist(|| options.clone().connect_with(database.clone())).await
}

/// A pool to use instead of `pool`, with all of its connections open, so that
/// none is left for the product to open. It is for a test that checks only what
/// the product answers, which may rightly be something else when it loses one.
pub async fn opened(pool: &PgPool) -> Result<PgPool, sqlx::Error> {
    // A read that is cancelled while sqlx tests its connection closes that one,
    // and somebody has to open another.
    let options = pool.options().clone().test_before_acquire(false);
    let database = pool.connect_options().as_ref().clone();
    pool.close().await;
    let pool = options.connect_lazy_with(database);
    let mut opened = Vec::new();
    for _ in 0..pool.options().get_max_connections() {
        opened.push(persist(|| pool.acquire()).await?);
    }
    Ok(pool)
}

/// What `open` opens, also when the network loses it a few times.
///
/// While many connections are opened at once, the network between macOS and a
/// database in a container resets one now and then, or lets it time out. sqlx
/// opens a connection again only when it was refused, so this does when it was
/// lost. A database that stays away still fails the test.
async fn persist<T, F>(open: impl Fn() -> F) -> Result<T, sqlx::Error>
where
    F: Future<Output = Result<T, sqlx::Error>>,
{
    let started = Instant::now();
    let mut attempt = 1;
    loop {
        let error = match open().await {
            Err(error) if is_lost(&error) => error,
            opened => return opened,
        };
        // A reset comes at once, but a timeout takes macOS 75 s.
        if attempt == ATTEMPTS || started.elapsed() >= ACQUIRE_TIMEOUT {
            let error = format!("{error} (attempts: {attempt})");
            return Err(sqlx::Error::Io(io::Error::other(error)));
        }
        tokio::time::sleep(Duration::from_millis(100) * attempt).await;
        attempt += 1;
    }
}

/// Whether the network lost the connection that was to be opened.
fn is_lost(error: &sqlx::Error) -> bool {
    use io::ErrorKind::{BrokenPipe, ConnectionReset, TimedOut};
    match error {
        // To a write, macOS reports an earlier reset as a broken pipe.
        sqlx::Error::Io(error) => {
            matches!(error.kind(), ConnectionReset | BrokenPipe | TimedOut)
        }
        // The pool gave up before the system did.
        sqlx::Error::PoolTimedOut => true,
        _ => false,
    }
}

/// A fresh schema of `DATABASE_URL`, dropped (with everything in it) when this
/// value is dropped — including when the test panics.
///
/// Keep it alive as long as any repository or pool made from it: those
/// connections resolve tables through `search_path`, so they stop working once
/// the schema is gone. Fixtures return it next to what they build
/// (`(schema, repo)`); bind it to a named variable, not `_`, which drops at once.
pub struct PostgresTestSchema {
    database_url: String,
    schema_name: String,
}

impl PostgresTestSchema {
    pub async fn create_from_env(prefix: &str, what: &str) -> Option<Self> {
        let database_url = env_support::require_service("DATABASE_URL", what)?;

        Some(
            Self::create(&database_url, prefix)
                .await
                .expect("Postgres test schema should create"),
        )
    }

    pub async fn create(database_url: &str, prefix: &str) -> Result<Self, sqlx::Error> {
        let schema_name = unique_schema_name(prefix);
        let admin = PgPoolOptions::new()
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .max_connections(1);
        let admin_pool = connect(admin, database_url.parse()?).await?;
        sqlx::query(audited_schema_sql(format!(
            "CREATE SCHEMA {}",
            quote_identifier(&schema_name)
        )))
        .execute(&admin_pool)
        .await?;
        admin_pool.close().await;

        Ok(Self {
            database_url: database_url.to_string(),
            schema_name,
        })
    }

    pub fn schema_name(&self) -> &str {
        &self.schema_name
    }

    pub async fn repository(&self) -> PostgresRepository {
        let repo = self.repository_unmigrated().await;
        repo.migrate()
            .await
            .expect("Postgres test repository should migrate");
        repo
    }

    pub async fn repository_unmigrated(&self) -> PostgresRepository {
        let options = PgPoolOptions::new()
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .max_connections(crate::POOL_CONNECTIONS)
            .after_connect({
                let schema_name = self.schema_name.clone();
                move |connection, _metadata| {
                    // No test needs what it wrote to outlive a crash of the server,
                    // so its commits do not wait for a disk that others keep busy.
                    let search_path = format!(
                        "SET search_path TO {}; SET synchronous_commit TO off",
                        quote_identifier(&schema_name)
                    );
                    Box::pin(async move {
                        connection.execute(audited_schema_sql(search_path)).await?;
                        Ok(())
                    })
                }
            });
        let database = self.database_url.parse().expect("a Postgres URL");
        PostgresRepository::new(
            connect(options, database)
                .await
                .expect("Postgres test repository should connect"),
        )
    }
}

/// Ends every session that has a lock on a relation of the schema `$1`.
const END_LOCKS: &str = "SELECT pg_terminate_backend(pid) \
     FROM pg_locks JOIN pg_class ON pg_class.oid = relation \
     WHERE relnamespace = (SELECT oid FROM pg_namespace WHERE nspname = $1) \
       AND database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
       AND pid <> pg_backend_pid() \
     GROUP BY pid";

impl Drop for PostgresTestSchema {
    /// `Drop` cannot await, and the test's runtime may be the current thread,
    /// so the drop runs on a short-lived thread with its own runtime. What the
    /// test still has in flight, as when it panics, then stays as it is, since
    /// its own thread waits here: a transaction that is open holds its locks in
    /// the schema and does not end by itself. It is ended after `lock_timeout`.
    /// A database that is gone makes the drop give up after [`DROP_TIMEOUT`],
    /// instead of hanging the test; the schema is then left behind.
    fn drop(&mut self) {
        let database_url = self.database_url.clone();
        let schema_name = self.schema_name.clone();
        let drop_schema = format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            quote_identifier(&self.schema_name)
        );
        let dropped = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            let dropped = async move {
                let options = PgPoolOptions::new().max_connections(1);
                let pool = connect(options, database_url.parse()?).await?;
                let mut connection = pool.acquire().await?;
                connection.execute("SET lock_timeout = '5s'").await?;
                let drop_schema = || audited_schema_sql(drop_schema.clone());
                if connection.execute(drop_schema()).await.is_err() {
                    let ended = sqlx::query(END_LOCKS).bind(&schema_name);
                    let ended = ended.execute(&mut *connection).await?.rows_affected();
                    eprintln!("ended {ended} sessions with locks in test schema {schema_name}");
                    connection.execute(drop_schema()).await?;
                }
                drop(connection);
                pool.close().await;
                Ok(())
            };
            runtime
                .block_on(async { tokio::time::timeout(DROP_TIMEOUT, dropped).await })
                .map_err(|_| format!("the database did not answer in {DROP_TIMEOUT:?}"))?
                .map_err(|error: sqlx::Error| error.to_string())
        })
        .join();
        let error = match dropped {
            Ok(Ok(())) => return,
            Ok(Err(error)) => error,
            Err(_) => "the drop thread panicked".to_owned(),
        };
        eprintln!("left test schema {} behind: {error}", self.schema_name);
    }
}

/// Postgres truncates a longer identifier without an error, so two names that
/// differ only past it would name one schema.
const MAX_IDENTIFIER_BYTES: usize = 63;

/// `sr_{prefix}_{token}`: at most 3 + 18 + 1 + 24 bytes plus the token's
/// per-process sequence.
fn unique_schema_name(prefix: &str) -> String {
    let name = format!("sr_{}_{}", sanitize_prefix(prefix), crate::ids::token());
    assert!(
        name.len() <= MAX_IDENTIFIER_BYTES,
        "schema name `{name}` exceeds Postgres's {MAX_IDENTIFIER_BYTES}-byte identifier limit"
    );
    name
}

fn sanitize_prefix(prefix: &str) -> String {
    let mut sanitized = prefix
        .chars()
        .filter_map(|character| {
            if character.is_ascii_alphanumeric() {
                Some(character.to_ascii_lowercase())
            } else if character == '_' {
                Some(character)
            } else {
                None
            }
        })
        .take(18)
        .collect::<String>();

    if sanitized.is_empty() {
        sanitized.push_str("test");
    }

    sanitized
}

fn quote_identifier(identifier: &str) -> String {
    let escaped = identifier.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

fn audited_schema_sql(statement: String) -> sqlx::AssertSqlSafe<String> {
    // Test schema names are generated locally, sanitized, and quoted as identifiers
    // before they are interpolated into schema-management statements.
    sqlx::AssertSqlSafe(statement)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
    use std::sync::Arc;

    use sqlx::ConnectOptions;
    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    /// The test database behind an address that resets as many of the next
    /// connections as the number says.
    async fn resetting() -> Option<(String, Arc<AtomicU32>)> {
        let url = env_support::require_service("DATABASE_URL", "connections that are reset")?;
        let database: PgConnectOptions = url.parse().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let resets = Arc::new(AtomicU32::new(0));
        let (left, there) = (resets.clone(), database.clone());
        tokio::spawn(async move {
            loop {
                let (mut client, _) = listener.accept().await.unwrap();
                // So a connection that is dropped here is reset, also one that
                // was itself reset on its way to the database.
                client.set_zero_linger().unwrap();
                let _ = client.peek(&mut [0]).await;
                if left.load(SeqCst) > 0 {
                    left.fetch_sub(1, SeqCst);
                    continue;
                }
                let there = (there.get_host().to_owned(), there.get_port());
                tokio::spawn(async move {
                    if let Ok(mut server) = TcpStream::connect(there).await {
                        let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                    }
                });
            }
        });
        let here = database.host("127.0.0.1").port(port).to_url_lossy();
        Some((here.into(), resets))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connection_that_is_reset_is_opened_again() {
        let Some((url, resets)) = resetting().await else {
            return;
        };
        let twice = || resets.store(2, SeqCst);
        twice();
        let schema = PostgresTestSchema::create(&url, "resets").await.unwrap();
        assert_eq!(resets.load(SeqCst), 0);
        twice();
        let repository = schema.repository_unmigrated().await;
        assert_eq!(resets.load(SeqCst), 0);

        let name = schema.schema_name().to_owned();
        assert!(exists(&name, repository.pool()).await);
        twice();
        let pool = opened(repository.pool()).await.unwrap();
        assert_eq!(resets.load(SeqCst), 0);
        assert_eq!(pool.size(), crate::POOL_CONNECTIONS);
        twice();
        drop(schema);
        let left = exists(&name, &pool).await;
        assert!(!left, "its last connection was reset twice");
    }

    async fn exists(schema: &str, pool: &PgPool) -> bool {
        let exists = "SELECT EXISTS (SELECT FROM pg_namespace WHERE nspname = $1)";
        let exists = sqlx::query_scalar(exists).bind(schema);
        exists.fetch_one(pool).await.unwrap()
    }

    /// As a test that panics leaves one: nothing ends it while the schema is
    /// dropped.
    #[tokio::test]
    async fn a_transaction_left_open_does_not_keep_the_schema() {
        let what = "a schema that is locked";
        let Some(schema) = PostgresTestSchema::create_from_env("locked", what).await else {
            return;
        };
        let name = schema.schema_name().to_owned();
        let repository = schema.repository_unmigrated().await;
        let mut open = repository.pool().begin().await.unwrap();
        open.execute("CREATE TABLE held (id INT)").await.unwrap();
        open.commit().await.unwrap();
        let mut open = repository.pool().begin().await.unwrap();
        open.execute("SELECT * FROM held").await.unwrap();
        drop(schema);
        assert!(!exists(&name, repository.pool()).await);
        drop(open);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_database_that_resets_every_connection_fails_the_test() {
        let Some((url, resets)) = resetting().await else {
            return;
        };
        resets.store(u32::MAX, SeqCst);
        let refused = PostgresTestSchema::create(&url, "resets").await;
        let error = refused.err().expect("no connection was let through");
        assert_eq!(u32::MAX - resets.load(SeqCst), ATTEMPTS);
        assert!(error.to_string().contains("(attempts: 5)"), "{error}");
    }
}
