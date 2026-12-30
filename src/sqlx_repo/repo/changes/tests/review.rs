//! What a review of the feed found, and what it tried that held.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use super::*;

/// Record `change` and commit it with its transaction, as a repository method
/// does.
macro_rules! commit {
    ($store:expr, $change:expr) => {
        async {
            let store = $store;
            let mut tx = store.pool().begin().await?;
            let recorded = SqlxRepository::record_change(&mut tx, $change).await?;
            store.commit_and_publish(tx, recorded).await
        }
    };
}

/// What `changes` told, with when it did.
fn listen_in_background(
    mut changes: broadcast::Receiver<ReadModelChange>,
) -> Arc<Mutex<Vec<(Instant, ReadModelChange)>>> {
    let heard = Arc::<Mutex<Vec<_>>>::default();
    let log = Arc::clone(&heard);
    tokio::spawn(async move {
        loop {
            let change = match changes.recv().await {
                Ok(change) => change,
                Err(broadcast::error::RecvError::Lagged(_)) => ReadModelChange::default(),
                Err(broadcast::error::RecvError::Closed) => return,
            };
            log.lock().unwrap().push((Instant::now(), change));
        }
    });
    heard
}

/// Whether `change` says that the row `id` may have changed: by name, or
/// because it does not say which rows did.
fn tells_of(change: &ReadModelChange, id: &str) -> bool {
    let named = |rows: &Vec<RowChange>| rows.iter().any(|row| row.key == key(id));
    change.is_empty()
        || change.tables.contains("notes") && change.rows.get("notes").is_none_or(named)
}

/// A commit of the row `id`, and when, just before it, `COMMIT` was called.
struct Commit {
    id: String,
    called: Instant,
}

/// The commits that nothing `heard` after them tells of. The feed gets 15
/// seconds. A change that came while a commit was returning may have seen it,
/// and counts.
async fn unheard_of(
    commits: &[Commit],
    heard: &Mutex<Vec<(Instant, ReadModelChange)>>,
) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let missing: Vec<_> = {
            let heard = heard.lock().unwrap();
            let is_heard = |commit: &&Commit| {
                heard
                    .iter()
                    .any(|(at, change)| *at >= commit.called && tells_of(change, &commit.id))
            };
            let missing = commits.iter().filter(|commit| !is_heard(commit));
            missing.map(|commit| commit.id.clone()).collect()
        };
        if missing.is_empty() || Instant::now() > deadline {
            return missing;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// This process as another one: run `child` of this file with `job`.
fn another_process(child: &str, job: &str) -> std::process::Command {
    let mut process = std::process::Command::new(std::env::current_exe().unwrap());
    process
        .args(["--exact", "--ignored", "--nocapture"])
        .arg(format!("sqlx_repo::repo::changes::tests::review::{child}"))
        .env("REVIEW_FEED_JOB", job);
    process
}

/// Many writers in both processes, late commits, rollbacks, savepoints,
/// several entries per transaction, and whatever `$trouble` adds. Every commit
/// has to be heard of: by name and once, unless the feed is `$pruned` down to
/// a few entries all the while, or the follower loses its connection; then at
/// least by an empty change. Each of the `$losses` makes one at most.
macro_rules! every_commit_is_heard_of {
    ($DB:ty, $here:expr, $there:expr, pruned: $pruned:expr) => {
        every_commit_is_heard_of!($DB, $here, $there, pruned: $pruned, async {}, || 0)
    };
    ($DB:ty, $here:expr, $there:expr, pruned: $pruned:expr, $trouble:expr, $losses:expr) => {{
        let (here, there): (SqlxRepository<$DB>, SqlxRepository<$DB>) = ($here, $there);
        let mut changes = here.read_model_changes();
        assert!(next(&mut changes).await.is_empty());
        let heard = listen_in_background(changes);
        let trouble = tokio::spawn($trouble);
        let prune = {
            let there = there.clone();
            tokio::spawn(async move {
                loop {
                    if !$pruned {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(random(40))).await;
                    let newest = "SELECT MAX(position) FROM distributed_read_model_changes";
                    let newest = sqlx::query_scalar::<_, Option<i64>>(newest);
                    if let Ok(Some(newest)) = newest.fetch_one(there.pool()).await {
                        // Often less than a transaction, never all.
                        let at_once = 1 + random(64) as i64;
                        let _ = <$DB>::prune(there.pool(), newest - 4, at_once).await;
                    }
                }
            })
        };
        let mut writers = Vec::new();
        for writer in 0..10 {
            let (here, there) = (here.clone(), there.clone());
            writers.push(tokio::spawn(async move {
                let mut commits = Vec::new();
                for n in 0..60 {
                    let id = format!("{writer}-{n}");
                    let store = if random(2) == 0 { &here } else { &there };
                    let written = async {
                        let mut tx = store.pool().begin().await?;
                        if random(4) == 0 {
                            let undone = plain(&format!("{id} undone"));
                            sqlx::query("SAVEPOINT s").execute(&mut *tx).await?;
                            SqlxRepository::record_change(&mut tx, undone).await?;
                            sqlx::query("ROLLBACK TO SAVEPOINT s")
                                .execute(&mut *tx)
                                .await?;
                        }
                        let in_savepoint = random(4) == 0;
                        if in_savepoint {
                            sqlx::query("SAVEPOINT t").execute(&mut *tx).await?;
                        }
                        let recorded = SqlxRepository::record_change(&mut tx, plain(&id)).await?;
                        if in_savepoint {
                            sqlx::query("RELEASE SAVEPOINT t").execute(&mut *tx).await?;
                        }
                        if random(5) == 0 {
                            let second = plain(&format!("{id} second"));
                            SqlxRepository::record_change(&mut tx, second).await?;
                        }
                        tokio::time::sleep(Duration::from_millis(random(8))).await;
                        let called = Instant::now();
                        match random(8) {
                            0 => return tx.rollback().await.map(|()| None),
                            // The process ends before it publishes.
                            1 => tx.commit().await?,
                            _ => store.commit_and_publish(tx, recorded).await?,
                        }
                        Ok::<_, sqlx::Error>(Some(called))
                    };
                    if let Ok(Some(called)) = written.await {
                        commits.push(Commit { id, called });
                    }
                }
                commits
            }));
        }
        let mut commits = Vec::new();
        for writer in writers {
            commits.extend(writer.await.unwrap());
        }
        prune.abort();
        trouble.abort();
        let missing = unheard_of(&commits, &heard).await;
        let heard = heard.lock().unwrap();
        let empty = heard.iter().filter(|(_, change)| change.is_empty()).count();
        println!(
            "{} commits, {} changes heard, {empty} of them empty",
            commits.len(),
            heard.len()
        );
        assert!(commits.len() > 300, "only {} commits", commits.len());
        assert_eq!(missing, [""; 0], "of {} commits", commits.len());
        let rows = heard.iter().flat_map(|(_, change)| change.rows.values());
        let mut told = HashMap::new();
        for row in rows.flatten() {
            assert!(!format!("{:?}", row.key).contains("undone"), "{row:?}");
            *told.entry(format!("{:?}", row.key)).or_insert(0) += 1;
        }
        if !$pruned {
            let losses = $losses();
            assert!(empty <= losses, "{empty} empty changes, {losses} losses");
        }
        if empty == 0 {
            told.retain(|_, times| *times > 1);
            assert_eq!(told, HashMap::new(), "each is told once");
        }
    }};
}

fn random(below: u64) -> u64 {
    (uuid::Uuid::now_v7().as_u128() % u128::from(below)) as u64
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use std::str::FromStr;

    use sqlx::sqlite::{
        SqliteConnectOptions, SqliteJournalMode, SqliteLockingMode, SqlitePoolOptions,
    };

    use super::*;

    type Repository = SqlxRepository<sqlx::Sqlite>;

    struct File(std::path::PathBuf);

    impl File {
        fn new() -> Self {
            let name = format!("change-feed-review-{}.db", uuid::Uuid::now_v7());
            Self(std::env::temp_dir().join(name))
        }

        fn url(&self) -> String {
            format!("sqlite://{}?mode=rwc", self.0.display())
        }

        async fn open(
            &self,
            options: impl Fn(SqliteConnectOptions) -> SqliteConnectOptions,
        ) -> Repository {
            let database = options(SqliteConnectOptions::from_str(&self.url()).unwrap());
            let pool = SqlitePoolOptions::new().max_connections(4);
            let store = Repository::new(pool.connect_with(database).await.unwrap());
            store.migrate().await.unwrap();
            store
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
            }
        }
    }

    /// `PRAGMA locking_mode = EXCLUSIVE` is for a database with one user, which
    /// here is a pool of one connection. A follower with a connection of its
    /// own would be a second, that never gives up the lock it took to read.
    #[tokio::test]
    async fn following_leaves_an_exclusively_locked_database_writable() {
        let file = File::new();
        let store = Repository::connect_and_migrate(&file.url()).await.unwrap();
        store.pool().close().await;

        for followed in [false, true] {
            // The application starts again, on the database as it left it.
            let database = SqliteConnectOptions::from_str(&file.url())
                .unwrap()
                .locking_mode(SqliteLockingMode::Exclusive);
            let pool = SqlitePoolOptions::new().max_connections(1);
            let store = Repository::new(pool.connect_with(database).await.unwrap());
            store.migrate().await.unwrap();
            let changes = followed.then(|| store.read_model_changes());
            tokio::time::sleep(Duration::from_millis(500)).await;
            let committed = commit!(&store, plain("a")).await;
            assert!(committed.is_ok(), "followed: {followed}, {committed:?}");
            drop(changes);
            store.pool().close().await;
        }
    }

    /// The task that follows ends with the runtime it was started on.
    #[test]
    fn a_follower_that_ended_with_its_runtime_is_replaced() {
        let runtime = || tokio::runtime::Runtime::new().unwrap();
        let file = File::new();
        let lasting = runtime();
        let (here, there) = lasting.block_on(async {
            let here = Repository::connect_and_migrate(&file.url()).await.unwrap();
            (here, Repository::connect(&file.url()).await.unwrap())
        });
        // Setup code with a runtime of its own.
        let first = runtime();
        let changes = first.block_on(async {
            let mut changes = here.read_model_changes();
            assert!(next(&mut changes).await.is_empty());
            changes
        });
        drop(first);
        drop(changes);

        lasting.block_on(async {
            let mut changes = here.read_model_changes();
            commit!(&there, plain("there")).await.unwrap();
            let heard = tokio::time::timeout(Duration::from_secs(5), changes.recv()).await;
            assert!(heard.is_ok(), "nobody follows the feed");
        });
    }

    /// A client that sends its JSON as bytes stores a BLOB, whatever the type
    /// of the column. The migration says of an entry that does not parse that
    /// anything may have changed.
    #[tokio::test]
    async fn an_entry_that_is_not_text_means_that_anything_may_have_changed() {
        let file = File::new();
        let here = file.open(|options| options).await;
        let there = file.open(|options| options).await;
        let heard = listen_in_background(here.read_model_changes());
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut commits = Vec::new();
        let announce = "INSERT INTO distributed_read_model_changes (change) VALUES ($1)";
        let entry = br#"{"tables":["notes"]}"#.as_slice();
        let announced = sqlx::query(announce).bind(entry).execute(there.pool());
        announced.await.unwrap();
        for id in ["a", "b"] {
            let called = Instant::now();
            commit!(&there, plain(id)).await.unwrap();
            commits.push(Commit {
                id: id.into(),
                called,
            });
        }
        assert_eq!(unheard_of(&commits, &heard).await, [""; 0]);
    }

    /// No commit of a repository prunes it, so whoever follows it does.
    #[tokio::test]
    async fn a_feed_that_plain_sql_writes_is_bounded() {
        let file = File::new();
        let store = Repository::connect_and_migrate(&file.url()).await.unwrap();
        let mut changes = store.read_model_changes();
        assert!(next(&mut changes).await.is_empty());
        let mut tx = store.pool().begin().await.unwrap();
        for _ in 0..RETAINED + 10 * PRUNE_EVERY {
            // The statement the migration documents.
            sqlx::query(
                "INSERT INTO distributed_read_model_changes (change) \
                 VALUES ('{\"tables\":[\"todos\"]}')",
            )
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let entries: i64 =
                sqlx::query_scalar("SELECT COUNT(*) FROM distributed_read_model_changes")
                    .fetch_one(store.pool())
                    .await
                    .unwrap();
            if entries <= RETAINED + PRUNE_EVERY {
                return;
            }
            assert!(Instant::now() < deadline, "{entries} entries");
            tokio::time::sleep(PAUSE).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_commit_is_heard_of_with_a_write_ahead_log() {
        let file = File::new();
        let wal = |options: SqliteConnectOptions| options.journal_mode(SqliteJournalMode::Wal);
        let (here, there) = (file.open(wal).await, file.open(wal).await);
        every_commit_is_heard_of!(sqlx::Sqlite, here, there, pruned: false);
        let (here, there) = (file.open(wal).await, file.open(wal).await);
        every_commit_is_heard_of!(sqlx::Sqlite, here, there, pruned: true);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_commit_is_heard_of_with_a_rollback_journal() {
        let file = File::new();
        let journal =
            |options: SqliteConnectOptions| options.journal_mode(SqliteJournalMode::Delete);
        let (here, there) = (file.open(journal).await, file.open(journal).await);
        every_commit_is_heard_of!(sqlx::Sqlite, here, there, pruned: false);
        let (here, there) = (file.open(journal).await, file.open(journal).await);
        every_commit_is_heard_of!(sqlx::Sqlite, here, there, pruned: true);
    }

    #[test]
    #[ignore = "run by a_process_that_dies_after_its_commit_is_heard_of"]
    fn commit_and_die() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let url = std::env::var("REVIEW_FEED_JOB").unwrap();
            let store = Repository::connect(&url).await.unwrap();
            let mut tx = store.pool().begin().await.unwrap();
            let recorded = Repository::record_change(&mut tx, plain("dead")).await;
            store
                .changes
                .committing(recorded.unwrap().unwrap().position);
            tx.commit().await.unwrap();
            std::process::abort();
        });
    }

    #[tokio::test]
    async fn a_process_that_dies_after_its_commit_is_heard_of() {
        for journal in [SqliteJournalMode::Wal, SqliteJournalMode::Delete] {
            let file = File::new();
            let here = file.open(|options| options.journal_mode(journal)).await;
            let mut changes = here.read_model_changes();
            assert!(next(&mut changes).await.is_empty());
            let died = another_process("sqlite::commit_and_die", &file.url());
            let died = tokio::process::Command::from(died).output().await.unwrap();
            assert!(!died.status.success());
            assert_eq!(next(&mut changes).await, plain("dead"), "{died:?}");
        }
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;

    type Repository = SqlxRepository<sqlx::Postgres>;

    async fn schema() -> Option<(impl Sized, Repository, Repository, String)> {
        let database = "DISTRIBUTED_TEST_POSTGRES_URL";
        let (schema, url) = postgres_test_schema(database, "the feed's review", "feed_rev").await?;
        let here = format!("{url}&application_name={}", schema.schema_name());
        let here = Repository::connect_and_migrate(&here).await.unwrap();
        let there = Repository::connect(&url).await.unwrap();
        Some((schema, here, there, url))
    }

    /// End the connection of whoever follows `there`'s feed.
    async fn end_the_follower(there: &Repository) -> usize {
        let ended = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(pg_terminate_backend(pid)) FROM pg_stat_activity \
             WHERE application_name = current_schema() AND query LIKE '%pg_visible_in_snapshot%'",
        );
        ended.fetch_one(there.pool()).await.unwrap() as usize
    }

    /// The follower's connection is lost, again and again, and transactions
    /// stay open while others overtake them.
    async fn trouble(there: Repository, losses: Arc<AtomicUsize>) {
        loop {
            tokio::time::sleep(Duration::from_millis(random(700))).await;
            losses.fetch_add(end_the_follower(&there).await, Ordering::Relaxed);
            let there = there.clone();
            tokio::spawn(async move {
                let mut open = there.pool().begin().await.unwrap();
                let xid = sqlx::query("SELECT pg_current_xact_id()");
                xid.execute(&mut *open).await.unwrap();
                tokio::time::sleep(Duration::from_millis(random(300))).await;
                open.rollback().await.unwrap();
            });
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_commit_is_heard_of() {
        for pruned in [false, true] {
            let Some((_schema, here, there, _)) = schema().await else {
                return;
            };
            let losses = Arc::new(AtomicUsize::new(0));
            let trouble = trouble(there.clone(), Arc::clone(&losses));
            let losses = || losses.load(Ordering::Relaxed);
            every_commit_is_heard_of!(sqlx::Postgres, here, there, pruned: pruned, trouble, losses);
        }
    }

    #[test]
    #[ignore = "run by a_process_that_dies_after_its_commit_is_heard_of"]
    fn commit_and_die() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let url = std::env::var("REVIEW_FEED_JOB").unwrap();
            let store = Repository::connect(&url).await.unwrap();
            let mut tx = store.pool().begin().await.unwrap();
            let recorded = Repository::record_change(&mut tx, plain("dead")).await;
            store
                .changes
                .committing(recorded.unwrap().unwrap().position);
            tx.commit().await.unwrap();
            std::process::abort();
        });
    }

    #[tokio::test]
    async fn a_process_that_dies_after_its_commit_is_heard_of() {
        let Some((_schema, here, _there, url)) = schema().await else {
            return;
        };
        let mut changes = here.read_model_changes();
        assert!(next(&mut changes).await.is_empty());
        let died = another_process("postgres::commit_and_die", &url);
        let died = tokio::process::Command::from(died).output().await.unwrap();
        assert!(!died.status.success());
        assert_eq!(next(&mut changes).await, plain("dead"), "{died:?}");
    }

    /// A server that lost its newest transactions gives their ids out again: a
    /// promoted standby that lagged, a restored backup, a crash with
    /// `synchronous_commit = off`. The cursor of a follower that outlived the
    /// server, behind a pooler, would call the new transactions old.
    #[tokio::test]
    async fn a_commit_that_reuses_the_id_of_a_lost_transaction_is_heard_of() {
        let Some((_schema, here, there, _)) = schema().await else {
            return;
        };
        let mut follower = sqlx::Postgres::follower(here.pool()).await.unwrap();
        // The last look at the server that was lost, 1,000 transactions ahead
        // of the one that took over.
        let next_id: String =
            sqlx::query_scalar("SELECT pg_snapshot_xmax(pg_current_snapshot())::text")
                .fetch_one(there.pool())
                .await
                .unwrap();
        let lost = next_id.parse::<u64>().unwrap() + 1_000;
        let cursor = format!("{lost}:{lost}:");

        commit!(&there, plain("a")).await.unwrap();
        let entries = sqlx::Postgres::look(&mut follower, Some(&cursor)).await;
        let entries = entries.unwrap();
        assert!(
            !entries.complete || !entries.changes.is_empty(),
            "the feed says that nothing was committed"
        );
    }

    /// The same end to end. It crashes the server: the transactions of the
    /// last moments, committed with `synchronous_commit = off`, are lost.
    #[tokio::test]
    #[ignore = "crashes the Postgres server; set REVIEW_FEED_CRASH=1"]
    async fn a_commit_after_a_crash_is_heard_of() {
        if std::env::var_os("REVIEW_FEED_CRASH").is_none() {
            return;
        }
        let Some((_schema, here, there, url)) = schema().await else {
            return;
        };
        for setting in ["wal_writer_delay = '10s'", "wal_writer_flush_after = '1GB'"] {
            let setting = sqlx::AssertSqlSafe(format!("ALTER SYSTEM SET {setting}"));
            sqlx::query(setting).execute(there.pool()).await.unwrap();
        }
        let reload = sqlx::query("SELECT pg_reload_conf()");
        reload.execute(there.pool()).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;

        let mut changes = here.read_model_changes();
        assert!(next(&mut changes).await.is_empty());
        let unsafe_url = url.replace("options=", "options=-c%20synchronous_commit%3Doff%20");
        let careless = Repository::connect(&unsafe_url).await.unwrap();
        for n in 0..200 {
            commit!(&careless, plain(&format!("lost {n}")))
                .await
                .unwrap();
        }
        keys_until(&mut changes, "lost 199").await;
        let heard = listen_in_background(changes);
        // The server's own words for a crash: a backend is killed.
        let crash = "DO $$ BEGIN EXECUTE format( \
            'COPY (SELECT 1) TO PROGRAM ''kill -9 %s''', pg_backend_pid()); END $$";
        let _ = sqlx::query(crash).execute(careless.pool()).await;

        // Other processes go on as soon as the server is back, some of them
        // before the follower has looked again.
        let writers = (0..8).map(|writer| {
            let there = there.clone();
            tokio::spawn(async move {
                let deadline = Instant::now() + Duration::from_secs(30);
                loop {
                    let id = format!("after {writer}");
                    let called = Instant::now();
                    if commit!(&there, plain(&id)).await.is_ok() {
                        return Commit { id, called };
                    }
                    assert!(called < deadline, "the server is back");
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            })
        });
        let mut commits = Vec::new();
        for writer in writers.collect::<Vec<_>>() {
            commits.push(writer.await.unwrap());
        }
        let lost: i64 = sqlx::query_scalar(
            "SELECT 200 - COUNT(*) FROM distributed_read_model_changes WHERE change LIKE '%lost%'",
        )
        .fetch_one(there.pool())
        .await
        .unwrap();
        let missing = unheard_of(&commits, &heard).await;
        for setting in ["wal_writer_delay", "wal_writer_flush_after"] {
            let setting = sqlx::AssertSqlSafe(format!("ALTER SYSTEM RESET {setting}"));
            sqlx::query(setting).execute(there.pool()).await.unwrap();
        }
        assert_eq!(missing, [""; 0], "{lost} commits were lost in the crash");
    }

    /// A process whose database role may read the read models and not the feed.
    /// It says so again and again, but each time only after twice as long.
    #[tokio::test]
    async fn a_follower_that_cannot_read_says_that_anything_may_have_changed() {
        let Some((_schema, _here, there, url)) = schema().await else {
            return;
        };
        let role = format!("feed_review_{}", uuid::Uuid::now_v7().simple());
        let setup = sqlx::AssertSqlSafe(format!(
            "DO $$ BEGIN \
               CREATE ROLE {role} LOGIN PASSWORD 'reader'; \
               EXECUTE format('GRANT USAGE ON SCHEMA %I TO {role}', current_schema()); \
             END $$"
        ));
        sqlx::query(setup).execute(there.pool()).await.unwrap();
        let (_, server) = url.split_once('@').unwrap();
        let url = format!("postgres://{role}:reader@{server}");
        let here = Repository::connect(&url).await.unwrap();
        let began = Instant::now();
        let heard = listen_in_background(here.read_model_changes());
        let called = Instant::now();
        commit!(&there, plain("a")).await.unwrap();
        let commits = [Commit {
            id: "a".into(),
            called,
        }];
        let missing = unheard_of(&commits, &heard).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        let times = heard.lock().unwrap().len() as u32;
        let elapsed = began.elapsed();
        here.pool().close().await;
        let teardown = sqlx::AssertSqlSafe(format!("DROP OWNED BY {role}; DROP ROLE {role}"));
        let _ = sqlx::raw_sql(teardown).execute(there.pool()).await;
        assert_eq!(missing, [""; 0]);
        let least = PAUSE * (2_u32.pow(times) - 2);
        assert!(least <= elapsed, "{times} times in {elapsed:?}");
    }

    /// A dump of a feed that was pruned, restored into a younger cluster: its
    /// entries come from transactions that this cluster has yet to run.
    #[tokio::test]
    async fn a_restored_feed_is_quiet_while_nobody_writes() {
        let Some((_schema, here, there, _)) = schema().await else {
            return;
        };
        sqlx::query("UPDATE distributed_read_model_changes SET xid = '1000000000000'")
            .execute(there.pool())
            .await
            .unwrap();
        let mut changes = here.read_model_changes();
        assert!(next(&mut changes).await.is_empty());
        tokio::time::sleep(Duration::from_secs(16)).await;
        let mut again = 0;
        loop {
            match changes.try_recv() {
                Ok(_) => again += 1,
                Err(broadcast::error::TryRecvError::Lagged(missed)) => again += missed,
                Err(_) => break,
            }
        }
        assert_eq!(again, 0, "times that anything may have changed");
    }

    /// Two commits that it is time to prune after, where the server's default is
    /// `REPEATABLE READ`: the second one's snapshot still holds what the first
    /// made one too many.
    #[tokio::test]
    async fn pruning_never_fails_a_commit() {
        let Some((_schema, _here, there, url)) = schema().await else {
            return;
        };
        let strict = "options=-c%20default_transaction_isolation%3Drepeatable%5C%20read%20";
        let strict = Repository::connect(&url.replace("options=", strict))
            .await
            .unwrap();
        for _ in 0..3 {
            commit!(&there, plain("old")).await.unwrap();
        }
        let mut second = strict.pool().begin().await.unwrap();
        // A query, which takes the transaction's snapshot.
        let isolation: String =
            sqlx::query_scalar("SELECT current_setting('transaction_isolation')")
                .fetch_one(&mut *second)
                .await
                .unwrap();
        assert_eq!(isolation, "repeatable read");
        let position = async |position: i64| {
            let set = "SELECT setval(pg_get_serial_sequence( \
                'distributed_read_model_changes', 'position'), $1, false)";
            sqlx::query(set)
                .bind(position)
                .execute(there.pool())
                .await
                .unwrap();
        };
        let mut due = RETAINED;
        // One stays, the proof for a follower that has read it. A transaction
        // of another test may keep more, until it is time again.
        let mut left = 3;
        while left > 1 {
            due += PRUNE_EVERY;
            position(due).await;
            commit!(&strict, plain("first")).await.unwrap();
            tokio::time::sleep(PAUSE).await;
            let old = "SELECT COUNT(*) FROM distributed_read_model_changes \
                       WHERE change LIKE '%old%'";
            left = sqlx::query_scalar::<_, i64>(old)
                .fetch_one(there.pool())
                .await
                .unwrap();
        }
        position(due + PRUNE_EVERY).await;
        let recorded = Repository::record_change(&mut second, plain("second")).await;
        let recorded = recorded.expect("the commit has nothing to do with the feed's upkeep");
        strict.commit_and_publish(second, recorded).await.unwrap();
    }
}

/// While the follower takes in what another process committed, this process
/// commits.
#[test]
fn taking_in_a_large_change_holds_up_no_commit() {
    let feed = ChangeFeed::default();
    let running = Arc::new(());
    feed.own().follower = Arc::downgrade(&running);
    // 20,000 rows of five short columns, as one commit or as many.
    let rows = (0..20_000).map(|n| {
        let text = |text: String| RowValue::String(text);
        let row = note(
            &n.to_string(),
            vec![
                ("owner", text(format!("owner {n}"))),
                ("title", text("t".repeat(100))),
                ("state", text("open".into())),
                ("rank", RowValue::I64(n)),
            ],
        );
        (n, serde_json::to_vec(&row).unwrap())
    });
    let entries = Entries {
        complete: true,
        cursor: None,
        changes: rows.collect(),
    };
    let bytes: usize = entries.changes.iter().map(|(_, change)| change.len()).sum();
    let (longest, whole) = std::thread::scope(|scope| {
        let follower = scope.spawn(|| {
            let began = Instant::now();
            feed.followed(entries);
            began.elapsed()
        });
        let mut longest = Duration::ZERO;
        while !follower.is_finished() {
            let began = Instant::now();
            feed.committing(-1);
            longest = longest.max(began.elapsed());
            std::thread::sleep(Duration::from_micros(100));
        }
        (longest, follower.join().unwrap())
    });
    println!("{bytes} bytes took {whole:?}, a commit waited {longest:?}");
    // As a share: on a busy machine any thread may have to wait.
    assert!(
        longest < whole / 4,
        "a commit waited {longest:?} of {whole:?}"
    );
}
