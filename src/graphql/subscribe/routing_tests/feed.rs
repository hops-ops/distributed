//! Commits that this process did not publish: another process made them, or
//! this one never got to it. Live reads hear of them through the change feed.
//!
//! Two repositories on one database stand for two processes; the engine
//! listens to `here`.
//!
//! The follower of the feed may say at any time that anything may have changed:
//! it does when it lost its connection, or the server was slow to answer it. So
//! a test here waits for what its readers show, and not for a number of changes.

use super::wide::{shows_its_query, Told};
use super::*;

/// Ann and Ben each watch their own notes, and an admin all of them.
struct Watchers {
    engine: GraphqlEngine,
    told: Told,
    /// What the engine was told so far.
    heard: Vec<ReadModelChange>,
    readers: [Reader; 3],
}

const ANN: usize = 0;
const BEN: usize = 1;
const EVE: usize = 2;

impl Watchers {
    async fn open((told, engine): (Told, GraphqlEngine)) -> Self {
        let open = |role, user| Reader::open(&engine, session(role, user, 0), NOTES);
        let readers = [
            open("owner", "ann").await,
            open("owner", "ben").await,
            open("admin", "eve").await,
        ];
        Self {
            engine,
            told,
            heard: Vec::new(),
            readers,
        }
    }

    /// Who gets a frame of what `commit` changes, until each reader shows it.
    async fn told_of(&mut self, commit: impl Future<Output = ()>) -> Vec<usize> {
        commit.await;
        // The follower has yet to hear of it, if nobody here says so.
        let may_be_late = [ReadModelChange::default()];
        let mut told = Vec::new();
        for (index, reader) in self.readers.iter_mut().enumerate() {
            let shown = shows_its_query(reader, &self.engine, &may_be_late).await;
            let frames = shown.expect("the change reaches the live reads");
            told.extend(std::iter::repeat_n(index, frames));
        }
        // What is still to come is not theirs.
        self.heard.extend(self.told.dealt_with(&self.engine).await);
        told.extend(frames(&mut self.readers));
        told
    }

    /// The bodies of the notes that `reader` shows.
    fn shows(&self, reader: usize) -> Vec<&str> {
        let notes = self.readers[reader].shows[TABLE].as_array().unwrap();
        let bodies = notes.iter().map(|note| note["body"].as_str().unwrap());
        bodies.collect()
    }
}

macro_rules! on_both_backends {
    ($Repository:ty, $database:ident, $begin:literal) => {
        async fn stores() -> Option<(impl Sized, $Repository, $Repository, Watchers)> {
            let (database, here, there) = $database().await?;
            here.bootstrap_table_schema_for_dev(&registry())
                .await
                .unwrap();
            let changes = from_here(here.read_model_changes()).await;
            let told = Told::with(changes, |changes| engine(here.pool().clone(), changes));
            Some((database, here, there, Watchers::open(told).await))
        }

        async fn commit(store: &$Repository, mutation: TableMutation) {
            let plan = TableWritePlan::new(vec![mutation]);
            store.commit_write_plan(plan).await.unwrap();
        }

        /// Commit `mutation` as a process does that ends before it publishes.
        async fn commit_and_stop(store: &$Repository, mutation: TableMutation) {
            let plan = TableWritePlan::new(vec![mutation]);
            let mut tx = store.pool().begin().await.unwrap();
            let rows = apply_read_model_write_plan_in_tx(&mut tx, plan);
            let rows = rows.await.unwrap();
            let recorded = <$Repository>::record_change(&mut tx, rows.into()).await;
            assert!(recorded.unwrap().is_some());
            tx.commit().await.unwrap();
        }

        #[tokio::test]
        async fn a_commit_elsewhere_reaches_the_reads_it_affects() {
            let Some((_database, here, there, mut watch)) = stores().await else {
                return;
            };
            let added = commit(&there, owned("n", "ann", "first"));
            assert_eq!(watch.told_of(added).await, [ANN, EVE]);
            assert_eq!(watch.shows(ANN), ["first"]);

            let given = commit(&there, owned("n", "ben", "second"));
            assert_eq!(watch.told_of(given).await, [ANN, BEN, EVE]);
            assert_eq!(watch.shows(ANN), [""; 0], "it left her policy");
            assert_eq!(watch.shows(BEN), ["second"]);

            let edited = commit(&here, owned("n", "ben", "third"));
            assert_eq!(watch.told_of(edited).await, [BEN, EVE]);
            let deleted = commit(&there, delete("n"));
            assert_eq!(watch.told_of(deleted).await, [BEN, EVE]);
            assert_eq!(watch.shows(BEN), [""; 0]);

            // The follower has read past the commit that was made here, which
            // was told once, not twice. One that starts over may tell it again.
            let rows = watch.heard.iter().flat_map(|change| change.rows.get(TABLE));
            let rows: usize = rows.map(Vec::len).sum();
            assert!(rows == 4 || watch.told.started_over, "{:?}", watch.heard);
        }

        #[tokio::test]
        async fn a_commit_that_was_never_published_reaches_live_reads() {
            let Some((_database, here, _there, mut watch)) = stores().await else {
                return;
            };
            let added = commit(&here, owned("n", "ann", "first"));
            assert_eq!(watch.told_of(added).await, [ANN, EVE]);
            let given = commit_and_stop(&here, owned("n", "ben", "second"));
            assert_eq!(watch.told_of(given).await, [ANN, BEN, EVE]);
            assert_eq!(watch.shows(ANN), [""; 0], "it left her policy");
            assert_eq!(watch.shows(BEN), ["second"]);
        }

        /// The entry of a commit is deleted before the follower reads it.
        #[tokio::test]
        async fn a_gap_in_the_feed_is_repaired() {
            let Some((_database, _here, there, mut watch)) = stores().await else {
                return;
            };
            // While this one runs, the follower has not read past it, and
            // the only entry left is newer.
            let mut older = there.pool().begin().await.unwrap();
            sqlx::query($begin).execute(&mut *older).await.unwrap();
            let mut tx = there.pool().begin().await.unwrap();
            let plan = TableWritePlan::new(vec![owned("n", "ben", "first")]);
            let rows = apply_read_model_write_plan_in_tx(&mut tx, plan).await;
            rows.unwrap();
            sqlx::query("DELETE FROM distributed_read_model_changes")
                .execute(&mut *tx)
                .await
                .unwrap();
            let next = ReadModelChange::new(["another_table"]);
            <$Repository>::record_change(&mut tx, next).await.unwrap();
            tx.commit().await.unwrap();
            older.rollback().await.unwrap();

            // That anything may have changed is said again at each look, until
            // no transaction on the server is older than the entry left. Only
            // the first time is news to a reader.
            let told = async {
                let mut told = Vec::new();
                while told.len() < 2 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                    told.extend(frames(&mut watch.readers));
                }
                told.sort();
                told
            };
            let told = tokio::time::timeout(PATIENCE, told).await;
            assert_eq!(told.expect("the gap is repaired"), [BEN, EVE]);
            assert_eq!(watch.shows(BEN), ["first"]);
        }

        #[tokio::test]
        async fn a_dropped_engine_stops_following() {
            let Some((_database, here, _there, watch)) = stores().await else {
                return;
            };
            drop(watch);
            while here.is_followed() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    };
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;
    use crate::SqliteRepository;

    async fn file() -> Option<(impl Sized, SqliteRepository, SqliteRepository)> {
        let file = File::new();
        let here = SqliteRepository::connect_and_migrate(&file.url()).await;
        let there = SqliteRepository::connect(&file.url()).await;
        Some((file, here.unwrap(), there.unwrap()))
    }

    on_both_backends!(SqliteRepository, file, "SELECT 1");
}

#[cfg(feature = "postgres")]
mod postgres {
    use sqlx::ConnectOptions;

    use super::*;
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;
    use crate::PostgresRepository;

    const DATABASE: &str = "DISTRIBUTED_TEST_POSTGRES_URL";

    async fn schema() -> Option<(impl Sized, PostgresRepository, PostgresRepository)> {
        let (schema, url) = postgres_test_schema(DATABASE, "live feed", "live_feed").await?;
        // Its connections can be told from those of other tests.
        let here = format!("{url}&application_name={}", schema.schema_name());
        let here = patient_store(&here, 5).await;
        let there = patient_store(&url, 5).await;
        Some((schema, here, there))
    }

    on_both_backends!(PostgresRepository, schema, "SELECT pg_current_xact_id()");

    /// The server crashes after a commit that it had not written to disk, or a
    /// standby takes over that never got it. Live reads show it already.
    #[tokio::test]
    async fn what_the_server_lost_leaves_the_live_reads() {
        let Some((_database, here, there, mut watch)) = stores().await else {
            return;
        };
        for id in ["kept", "lost"] {
            let added = commit(&here, owned(id, "ann", id));
            assert_eq!(watch.told_of(added).await, [ANN, EVE]);
        }
        assert_eq!(watch.shows(ANN), ["kept", "lost"]);

        // Neither the row nor its entry exists on the server that is back, from
        // before anyone connects to it.
        let gone = sqlx::AssertSqlSafe(format!(
            "DELETE FROM {TABLE} WHERE note_id = 'lost'; \
             DELETE FROM distributed_read_model_changes WHERE change LIKE '%lost%'"
        ));
        sqlx::raw_sql(gone).execute(there.pool()).await.unwrap();
        let lost = async {
            let end = "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                 WHERE application_name = current_schema() \
                 AND query LIKE '%pg_visible_in_snapshot%'";
            sqlx::query(end).execute(there.pool()).await.unwrap();
        };
        assert_eq!(watch.told_of(lost).await, [ANN, EVE]);
        assert_eq!(watch.shows(ANN), ["kept"]);
    }

    /// The rows come with the change, so it wakes the reads it affects and no
    /// other, as a commit of this process does.
    #[tokio::test]
    async fn a_commit_elsewhere_executes_only_the_reads_it_affects() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_feed_cost").await
        else {
            return;
        };
        PostgresRepository::new(pool.clone())
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        // Another process, whose statements are not counted.
        let database = pool.connect_options().as_ref().clone();
        let database = database.disable_statement_logging();
        let there = common::postgres::connect(pool.options().clone(), database).await;
        let there = PostgresRepository::new(there.unwrap());
        let commits = [
            (owned("n", "ann", "first"), 2),
            (owned("n", "ben", "second"), 3),
            (owned("n", "stranger", "third"), 2),
            (owned("n", "stranger", "fourth"), 1),
            (delete("n"), 1),
        ];
        // Every read executes when the follower starts over, which says nothing of
        // what a commit costs. Then a new one is told of all of them from the start.
        'follower: for _ in 0..20 {
            commit(&there, delete("n")).await;
            let here = PostgresRepository::new(pool.clone());
            let changes = from_here(here.read_model_changes()).await;
            let told = Told::with(changes, |changes| engine(pool.clone(), changes));
            let mut watch = Watchers::open(told).await;
            for (mutation, affected) in &commits {
                let change = async {
                    commit(&there, mutation.clone()).await;
                    while watch.told.dealt_with(&watch.engine).await.is_empty() {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                };
                let change = statements(&pool, tokio::time::timeout(PATIENCE, change));
                let (told, ran) = change.await;
                told.expect("the change reaches the live reads");
                if watch.told.started_over {
                    continue 'follower;
                }
                assert_eq!(reads(&ran), *affected);
            }
            return;
        }
        panic!("the follower starts over each time");
    }
}
