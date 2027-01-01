//! Two repositories on one database stand for two processes: `here` listens,
//! and `there` is only known to `here` by what it commits.

use super::*;
use crate::read_model::RowChange;
use crate::table::{RowKey, RowValue, RowValues};

mod review;

fn key(id: &str) -> RowKey {
    RowKey::new([("id", RowValue::String(id.into()))])
}

/// A commit that wrote the row `id` of `notes`.
fn note(id: &str, cells: Vec<(&str, RowValue)>) -> ReadModelChange {
    let mut row = RowValues::new();
    row.insert("id", RowValue::String(id.into()));
    for (column, value) in cells {
        row.insert(column, value);
    }
    let change = RowChange {
        key: key(id),
        row: Some(row),
    };
    BTreeMap::from([("notes".to_string(), vec![change])]).into()
}

fn plain(id: &str) -> ReadModelChange {
    note(id, Vec::new())
}

/// One value of each kind, and those that JSON or a JSON column would lose.
fn every_value() -> ReadModelChange {
    let text = |text: &str| RowValue::String(text.into());
    note(
        "every value",
        vec![
            ("null", RowValue::Null),
            ("flag", RowValue::Bool(true)),
            ("least", RowValue::I64(i64::MIN)),
            ("most", RowValue::U64(u64::MAX)),
            ("third", RowValue::F64(1.0 / 3.0)),
            ("tiny", RowValue::F64(-5e-324)),
            ("infinite", RowValue::F64(f64::NEG_INFINITY)),
            ("empty", text("")),
            ("text", text("\0 'quoted' \"✓\" \\")),
            ("blob", RowValue::Bytes(vec![0, 255, 39])),
            (
                "doc",
                RowValue::Json(serde_json::json!({"a": [1, null, "\0"]})),
            ),
            ("json_null", RowValue::Json(serde_json::Value::Null)),
        ],
    )
}

#[test]
fn changes_add_up() {
    let rows = |change: &ReadModelChange, table: &str| {
        let rows = change.rows.get(table)?;
        Some(rows.iter().map(|row| row.key.clone()).collect::<Vec<_>>())
    };
    let both = plain("a").and(plain("b"));
    assert_eq!(rows(&both, "notes"), Some(vec![key("a"), key("b")]));

    let elsewhere = both.and(ReadModelChange::new(["todos"]));
    assert_eq!(rows(&elsewhere, "notes"), Some(vec![key("a"), key("b")]));
    assert_eq!(rows(&elsewhere, "todos"), None);
    assert!(elsewhere.tables.contains("todos"));

    // One that does not say which rows it wrote may have written any.
    for vague in [
        plain("a").and(ReadModelChange::new(["notes"])),
        ReadModelChange::new(["notes"]).and(plain("a")),
    ] {
        assert_eq!(vague, ReadModelChange::new(["notes"]));
        assert_eq!(vague.and(plain("b")), ReadModelChange::new(["notes"]));
    }
    assert!(plain("a").and(ReadModelChange::default()).is_empty());
    assert!(ReadModelChange::default().and(plain("a")).is_empty());
}

#[test]
fn a_value_that_is_not_a_number_is_kept() {
    let entry = serde_json::to_string(&note("n", vec![("x", RowValue::F64(f64::NAN))])).unwrap();
    let change: ReadModelChange = serde_json::from_str(&entry).unwrap();
    let row = change.rows["notes"][0].row.as_ref().unwrap();
    assert!(matches!(row.get("x"), Some(RowValue::F64(x)) if x.is_nan()));
}

/// The next change. A change that never comes fails the test, late.
async fn next(changes: &mut broadcast::Receiver<ReadModelChange>) -> ReadModelChange {
    tokio::time::timeout(Duration::from_secs(60), changes.recv())
        .await
        .expect("a change is published")
        .unwrap()
}

/// The next changes, until those of `last` came: each row's key, in order.
/// One read of the feed is one change, however many commits it finds.
async fn keys_until(changes: &mut broadcast::Receiver<ReadModelChange>, last: &str) -> Vec<RowKey> {
    let mut keys = Vec::new();
    while keys.last() != Some(&key(last)) {
        let change = next(changes).await;
        assert!(!change.is_empty(), "every commit is accounted for");
        keys.extend(change.rows.into_values().flatten().map(|row| row.key));
    }
    keys
}

macro_rules! on_both_backends {
    ($DB:ty, $database:ident, $begin:literal) => {
        type Repository = SqlxRepository<$DB>;

        /// Follow the feed. From when this returns no change is missed, and
        /// none has been announced.
        async fn listen(here: &Repository) -> broadcast::Receiver<ReadModelChange> {
            let mut changes = here.read_model_changes();
            assert_eq!(next(&mut changes).await, ReadModelChange::default());
            changes
        }

        /// As a repository method commits: record, commit, publish.
        async fn commit(store: &Repository, change: ReadModelChange) {
            let mut tx = store.pool().begin().await.unwrap();
            let recorded = Repository::record_change(&mut tx, change).await.unwrap();
            store.commit_and_publish(tx, recorded).await.unwrap();
        }

        async fn entries(store: &Repository) -> i64 {
            sqlx::query_scalar("SELECT COUNT(*) FROM distributed_read_model_changes")
                .fetch_one(store.pool())
                .await
                .unwrap()
        }

        const BATCH: i64 = 1 << 10;

        /// Entries as plain SQL writes them. A transaction for each would take
        /// minutes.
        async fn fill(store: &Repository, batches: i64) {
            for _ in 0..batches {
                sqlx::query(
                    "INSERT INTO distributed_read_model_changes (change) \
                     WITH RECURSIVE n(n) AS \
                       (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < $1) \
                     SELECT '{\"tables\":[\"notes\"]}' FROM n",
                )
                .bind(BATCH)
                .execute(store.pool())
                .await
                .unwrap();
            }
        }

        #[tokio::test]
        async fn a_commit_there_is_published_here_with_its_rows() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;
            commit(&there, every_value()).await;
            assert_eq!(next(&mut changes).await, every_value());
            let gone = RowChange {
                key: key("n"),
                row: None,
            };
            let gone = ReadModelChange::from(BTreeMap::from([("notes".into(), vec![gone])]));
            commit(&there, gone.clone()).await;
            assert_eq!(next(&mut changes).await, gone);
        }

        #[tokio::test]
        async fn a_commit_here_is_published_once_and_before_it_returns() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;
            for n in 0..50 {
                commit(&here, plain(&n.to_string())).await;
                // The follower passes what was published before `there`.
                commit(&there, plain("there")).await;
                let keys = keys_until(&mut changes, "there").await;
                assert_eq!(keys, [key(&n.to_string()), key("there")]);
            }
            for n in 0..50 {
                commit(&here, plain(&n.to_string())).await;
                assert_eq!(changes.try_recv().unwrap(), plain(&n.to_string()));
            }
            commit(&there, plain("last")).await;
            assert_eq!(keys_until(&mut changes, "last").await, [key("last")]);
            let own = here.changes.own().published.clone();
            assert_eq!(own, HashMap::new(), "nothing is remembered for good");
        }

        /// The database committed, and this process did not get to publish.
        #[tokio::test]
        async fn a_commit_that_was_never_published_is_found_in_the_feed() {
            let Some((_database, here, _there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;

            // The task that would have published it is gone.
            let mut tx = here.pool().begin().await.unwrap();
            let _ = Repository::record_change(&mut tx, plain("stopped")).await;
            tx.commit().await.unwrap();
            assert_eq!(next(&mut changes).await, plain("stopped"));

            // The reply to `COMMIT` is lost, before and after the follower
            // finds the entry.
            for found_first in [false, true] {
                let mut tx = here.pool().begin().await.unwrap();
                let recorded = Repository::record_change(&mut tx, plain("lost"));
                let position = recorded.await.unwrap().unwrap().position;
                here.changes.committing(position);
                tx.commit().await.unwrap();
                if found_first {
                    assert_eq!(next(&mut changes).await, plain("lost"));
                    here.changes.not_committed(position);
                } else {
                    here.changes.not_committed(position);
                    assert_eq!(next(&mut changes).await, plain("lost"));
                }
            }

            commit(&here, plain("last")).await;
            assert_eq!(keys_until(&mut changes, "last").await, [key("last")]);
        }

        #[tokio::test]
        async fn what_rolls_back_is_never_published() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;
            for store in [&here, &there] {
                let mut tx = store.pool().begin().await.unwrap();
                let recorded = Repository::record_change(&mut tx, plain("undone")).await;
                assert!(recorded.unwrap().is_some());
                tx.rollback().await.unwrap();
            }
            commit(&there, plain("last")).await;
            assert_eq!(keys_until(&mut changes, "last").await, [key("last")]);
        }

        #[tokio::test]
        async fn a_change_to_no_read_model_writes_nothing() {
            let Some((_database, here, _there)) = $database().await else {
                return;
            };
            let before = entries(&here).await;
            commit(&here, ReadModelChange::default()).await;
            assert_eq!(entries(&here).await, before);
        }

        /// The statement the migration documents.
        #[tokio::test]
        async fn anyone_can_announce_a_change_in_sql() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;
            for (entry, change) in [
                (r#"{"tables":["todos"]}"#, ReadModelChange::new(["todos"])),
                ("{}", ReadModelChange::default()),
                ("todos", ReadModelChange::default()),
            ] {
                sqlx::query("INSERT INTO distributed_read_model_changes (change) VALUES ($1)")
                    .bind(entry)
                    .execute(there.pool())
                    .await
                    .unwrap();
                assert_eq!(next(&mut changes).await, change, "{entry}");
            }
        }

        #[tokio::test]
        async fn a_long_value_stays_out_of_the_feed() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;
            let change = note(
                "n",
                vec![
                    ("owner", RowValue::String("ann".into())),
                    ("body", RowValue::String("b".repeat(1_025))),
                    ("blob", RowValue::Bytes(vec![1; 1_025])),
                    ("doc", RowValue::Json(serde_json::json!("d".repeat(1_025)))),
                ],
            );
            commit(&there, change).await;
            let owner = vec![("owner", RowValue::String("ann".into()))];
            assert_eq!(next(&mut changes).await, note("n", owner));
        }

        /// A follower whose next entries are gone says so, and goes on.
        #[tokio::test]
        async fn a_gap_means_that_anything_may_have_changed() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let mut changes = listen(&here).await;
            for _ in 0..3 {
                // While this one runs, the follower has not read past it, and
                // the only entry left is newer.
                let mut older = there.pool().begin().await.unwrap();
                sqlx::query($begin).execute(&mut *older).await.unwrap();
                let mut tx = there.pool().begin().await.unwrap();
                sqlx::query("DELETE FROM distributed_read_model_changes")
                    .execute(&mut *tx)
                    .await
                    .unwrap();
                let recorded = Repository::record_change(&mut tx, plain("after the gap"));
                recorded.await.unwrap();
                tx.commit().await.unwrap();
                assert_eq!(next(&mut changes).await, ReadModelChange::default());
                older.rollback().await.unwrap();
                // When it can tell again depends on what else runs in the
                // Postgres server; until then every look says the same. From
                // then on it misses none.
                loop {
                    changes = changes.resubscribe();
                    commit(&there, plain("next")).await;
                    if !next(&mut changes).await.is_empty() {
                        break;
                    }
                }
                commit(&there, plain("last")).await;
                keys_until(&mut changes, "last").await;
            }
        }

        /// The oldest entries are deleted as new ones come. A follower that
        /// read some of the deleted ones, and all of them, has missed none.
        #[tokio::test]
        async fn the_feed_keeps_a_bounded_suffix() {
            let Some((_database, here, _there)) = $database().await else {
                return;
            };
            let read = async |cursor: Option<&str>| {
                let mut follower = <$DB>::follower(here.pool()).await.unwrap();
                let entries = <$DB>::look(&mut follower, cursor).await.unwrap();
                let cursor = entries.cursor.expect("the feed is not empty");
                (entries.complete, cursor, entries.changes.len())
            };
            let (complete, start, news) = read(None).await;
            assert_eq!((complete, news), (false, 0), "only the cursor is placed");

            fill(&here, 1).await;
            let (complete, early, news) = read(Some(&start)).await;
            assert_eq!((complete, news), (true, BATCH as usize));
            fill(&here, RETAINED / BATCH).await;
            let (complete, mut late, news) = read(Some(&early)).await;
            assert_eq!((complete, news), (true, RETAINED as usize));
            // A transaction of another test, on the same Postgres server, may
            // hold this cursor back.
            while late.contains(':') && !late.ends_with(':') {
                tokio::time::sleep(Duration::from_millis(1)).await;
                (_, late, _) = read(Some(&late)).await;
            }

            fill(&here, 3).await;
            let mut since = 3 * BATCH;
            // And it may delay the deletion.
            while since < 4 * BATCH || entries(&here).await > RETAINED + PRUNE_EVERY + BATCH {
                commit(&here, plain("n")).await;
                since += 1;
            }
            let (complete, _, news) = read(Some(&early)).await;
            assert_eq!((complete, news), (false, 0), "it missed the first entries");
            let (complete, _, news) = read(Some(&late)).await;
            assert_eq!((complete, news), (true, since as usize));
        }

        /// No commit of a repository prunes this one, so whoever follows it
        /// does: what was there before, which no look has read, and what comes.
        #[tokio::test]
        async fn a_feed_that_plain_sql_writes_is_bounded() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            let bounded = async || {
                while entries(&here).await > RETAINED + BATCH {
                    tokio::time::sleep(PAUSE).await;
                }
            };
            fill(&there, RETAINED / BATCH + 3).await;
            let _changes = listen(&here).await;
            bounded().await;
            fill(&there, 3).await;
            bounded().await;
        }

        #[tokio::test]
        async fn following_ends_when_nobody_listens_and_starts_again() {
            let Some((_database, here, there)) = $database().await else {
                return;
            };
            for _ in 0..3 {
                let mut changes = listen(&here).await;
                let mut second = here.read_model_changes();
                commit(&there, plain("a")).await;
                assert_eq!(next(&mut changes).await, plain("a"));
                assert_eq!(next(&mut second).await, plain("a"));
                drop(changes);
                commit(&there, plain("b")).await;
                assert_eq!(next(&mut second).await, plain("b"));
                drop(second);
                while here.is_followed() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                commit(&there, plain("unheard")).await;
            }
        }

        #[tokio::test]
        async fn following_ends_with_the_pool() {
            let Some((_database, here, _there)) = $database().await else {
                return;
            };
            let _changes = listen(&here).await;
            here.pool().close().await;
            while here.is_followed() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    };
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;

    struct File(std::path::PathBuf);

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    async fn file() -> Option<(File, Repository, Repository)> {
        let name = format!("change-feed-{}.db", uuid::Uuid::now_v7());
        let file = File(std::env::temp_dir().join(name));
        let url = format!("sqlite://{}?mode=rwc", file.0.display());
        let here = Repository::connect_and_migrate(&url).await.unwrap();
        let there = Repository::connect(&url).await.unwrap();
        Some((file, here, there))
    }

    on_both_backends!(sqlx::Sqlite, file, "SELECT 1");

    /// Nobody else can write it, so a commit here is all there is to hear of,
    /// and the only connection stays free.
    #[tokio::test]
    async fn an_in_memory_database_is_not_followed() {
        let memory = "sqlite::memory:";
        let store = Repository::connect_and_migrate(memory).await.unwrap();
        let mut changes = store.read_model_changes();
        commit(&store, plain("a")).await;
        assert_eq!(changes.try_recv().unwrap(), plain("a"));
        assert!(!store.is_followed());
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;

    async fn schema() -> Option<(impl Sized, Repository, Repository)> {
        let database = "DISTRIBUTED_TEST_POSTGRES_URL";
        let (schema, url) = postgres_test_schema(database, "the change feed", "feed").await?;
        // Its connections can be told from those of other tests.
        let here = format!("{url}&application_name={}", schema.schema_name());
        let here = Repository::connect_and_migrate(&here).await.unwrap();
        let there = Repository::connect(&url).await.unwrap();
        Some((schema, here, there))
    }

    on_both_backends!(sqlx::Postgres, schema, "SELECT pg_current_xact_id()");

    /// Positions are handed out before the commit, so a lower one may come
    /// into sight after a higher one was read.
    #[tokio::test]
    async fn a_transaction_that_commits_late_is_not_passed_over() {
        let Some((_schema, here, there)) = schema().await else {
            return;
        };
        let mut changes = listen(&here).await;
        let mut late = there.pool().begin().await.unwrap();
        let recorded = Repository::record_change(&mut late, plain("late"));
        let position = recorded.await.unwrap().unwrap().position;
        for n in 0..20 {
            // From the follower's side, and through the feed.
            let store = [&here, &there][n % 2];
            commit(store, plain(&n.to_string())).await;
            assert_eq!(next(&mut changes).await, plain(&n.to_string()));
        }
        let newest: i64 =
            sqlx::query_scalar("SELECT MAX(position) FROM distributed_read_model_changes")
                .fetch_one(here.pool())
                .await
                .unwrap();
        assert!(position < newest - 10);
        late.commit().await.unwrap();
        assert_eq!(next(&mut changes).await, plain("late"));
        commit(&there, plain("last")).await;
        assert_eq!(keys_until(&mut changes, "last").await, [key("last")]);
    }

    /// While a transaction runs, no entry newer than it is deleted: whether a
    /// follower missed its entry could not be told any more.
    #[tokio::test]
    async fn an_open_transaction_holds_the_entries_since_it_began() {
        let Some((_schema, here, there)) = schema().await else {
            return;
        };
        let mut changes = listen(&here).await;
        let mut open = there.pool().begin().await.unwrap();
        let recorded = Repository::record_change(&mut open, plain("open"));
        recorded.await.unwrap();
        let found = tokio::spawn(async move { keys_until(&mut changes, "open").await });
        sqlx::raw_sql(
            "DO $$ BEGIN FOR n IN 1..80 LOOP \
               INSERT INTO distributed_read_model_changes (change) \
               SELECT '{\"tables\":[\"todos\"]}' FROM generate_series(1, 1000); \
               COMMIT; END LOOP; END $$",
        )
        .execute(there.pool())
        .await
        .unwrap();
        for _ in 0..PRUNE_EVERY {
            commit(&there, ReadModelChange::new(["todos"])).await;
        }
        assert!(entries(&here).await > 80_000);
        open.commit().await.unwrap();
        assert_eq!(found.await.unwrap(), [key("open")]);
        while entries(&here).await > RETAINED + PRUNE_EVERY + 1_000 {
            commit(&there, ReadModelChange::new(["todos"])).await;
        }
    }

    /// How a feed comes to be full: one bulk insert, after which the statistics
    /// say that a transaction's entries are all there are, or many commits.
    const FILLED: [&str; 2] = [
        "INSERT INTO distributed_read_model_changes (change) \
         SELECT '{\"tables\":[\"todos\"]}' FROM generate_series(1, 65536)",
        "DO $$ BEGIN FOR n IN 1..16384 LOOP \
           INSERT INTO distributed_read_model_changes (change) \
           VALUES ('{\"tables\":[\"todos\"]}'); \
           COMMIT; END LOOP; END $$",
    ];
    const ONE: &str = "INSERT INTO distributed_read_model_changes (change) VALUES ('{}')";

    /// A full feed, a pool of one connection to it, and a transaction that has
    /// been open since before the first entry.
    async fn full_feed(
        filled: &'static str,
    ) -> Option<(impl Sized, sqlx::PgPool, sqlx::PgConnection)> {
        let (schema, here, there) = schema().await?;
        let mut older = there.pool().acquire().await.unwrap().detach();
        let begin = "BEGIN; SELECT pg_current_xact_id()";
        sqlx::raw_sql(begin).execute(&mut older).await.unwrap();
        let options = here.pool().connect_options().as_ref().clone();
        let one = sqlx::postgres::PgPoolOptions::new().max_connections(1);
        let pool = common::postgres::connect(one, options).await.unwrap();
        let alone = "SET synchronous_commit = off; \
             ALTER TABLE distributed_read_model_changes SET (autovacuum_enabled = off)";
        for sql in [alone, filled, "ANALYZE distributed_read_model_changes"] {
            sqlx::raw_sql(sql).execute(&pool).await.unwrap();
        }
        Some((schema, pool, older))
    }

    /// How often this connection has read the feed from end to end, and how many
    /// blocks of it and its indexes it has asked for. That is exact between two
    /// calls in one transaction. The counts that all can see come in late: each
    /// connection adds its own when it is idle, and not more than once a second.
    async fn reads(connection: &mut sqlx::PgConnection) -> (i64, i64) {
        let reads = "SELECT pg_stat_get_xact_numscans(feed), \
               (pg_stat_get_xact_blocks_fetched(feed) + ( \
                 SELECT SUM(pg_stat_get_xact_blocks_fetched(indexrelid)) \
                 FROM pg_index WHERE indrelid = feed))::bigint \
             FROM (SELECT 'distributed_read_model_changes'::regclass::oid AS feed) AS feed";
        sqlx::query_as(reads).fetch_one(connection).await.unwrap()
    }

    /// Enough for a handful of index lookups, one for each of `ids`, and a few
    /// blocks for each of `entries`. All of a full feed takes hundreds.
    fn assert_brief(what: &str, before: (i64, i64), after: (i64, i64), ids: usize, entries: usize) {
        assert_eq!(after.0, before.0, "{what} read the whole feed");
        let (blocks, enough) = (after.1 - before.1, 24 + 4 * ids + 8 * entries);
        assert!(
            blocks <= enough as i64,
            "{what} read {blocks} blocks, not {enough}"
        );
    }

    /// It becomes part of the statement's text, and a look cannot know what is
    /// between it and the server.
    #[tokio::test]
    async fn a_cursor_that_is_no_snapshot_is_refused() {
        let Some((_schema, _here, there)) = schema().await else {
            return;
        };
        let mut follower = sqlx::Postgres::follower(there.pool()).await.unwrap();
        // Well formed to its end: a server that got it would run all of it.
        let cursor = "1:1:'::pg_snapshot AS last, pg_current_snapshot() AS this) \
             SELECT true AS complete, '1:1:' AS cursor, \
               NULL::bigint AS position, NULL::text AS change; \
             DROP TABLE distributed_read_model_changes; --";
        let look = sqlx::Postgres::look(&mut follower, Some(cursor)).await;
        let feed = sqlx::Postgres::look(&mut follower, None).await;
        assert!(feed.is_ok(), "the feed is still there");
        assert!(matches!(look, Err(sqlx::Error::Protocol(_))));
    }

    /// Whatever the planner believes, and also while a transaction is open that
    /// is older than all there is: that is no news.
    #[tokio::test]
    async fn a_look_reads_no_more_than_is_new() {
        for filled in FILLED {
            let Some((_schema, pool, mut older)) = full_feed(filled).await else {
                return;
            };
            let mut follower = sqlx::Postgres::follower(&pool).await.unwrap();
            let mut last = sqlx::Postgres::look(&mut follower, None).await.unwrap();
            let mut look = async |what| {
                let cursor = last.cursor.take().unwrap();
                let running = cursor.split([':', ',']).skip(2).count();
                sqlx::raw_sql("BEGIN").execute(&mut follower).await.unwrap();
                let before = reads(&mut follower).await;
                let look = sqlx::Postgres::look(&mut follower, Some(&cursor));
                last = look.await.unwrap();
                assert!(last.complete);
                let after = reads(&mut follower).await;
                sqlx::raw_sql("COMMIT")
                    .execute(&mut follower)
                    .await
                    .unwrap();
                assert_brief(what, before, after, running, last.changes.len());
                last.changes.len()
            };
            // Of a prepared statement, the sixth has the plan that stays.
            for _ in 0..10 {
                assert_eq!(look("a look at nothing new").await, 0);
            }
            for _ in 0..30 {
                sqlx::raw_sql(ONE).execute(&pool).await.unwrap();
                assert_eq!(look("a look at one commit").await, 1);
            }
            let end = sqlx::raw_sql(sqlx::AssertSqlSafe(format!("{ONE}; COMMIT")));
            end.execute(&mut older).await.unwrap();
            assert_eq!(look("a look at the older transaction").await, 1);
        }
    }

    /// Nor does a deletion read what stays.
    #[tokio::test]
    async fn a_deletion_reads_no_more_than_it_deletes() {
        for filled in FILLED {
            let Some((_schema, pool, mut older)) = full_feed(filled).await else {
                return;
            };
            // All on the pool's one connection.
            let mut gone = 0;
            let mut prune = async |what| {
                sqlx::raw_sql("BEGIN").execute(&pool).await.unwrap();
                let before = reads(&mut pool.acquire().await.unwrap()).await;
                let pruned = sqlx::Postgres::prune(&pool, 1_000, PRUNED_AT_ONCE);
                let pruned = pruned.await.unwrap() as usize;
                let after = reads(&mut pool.acquire().await.unwrap()).await;
                sqlx::raw_sql("COMMIT").execute(&pool).await.unwrap();
                // It passes what is gone, until a `VACUUM` has removed that.
                gone += pruned;
                assert_brief(what, before, after, 0, gone);
                pruned
            };
            for _ in 0..10 {
                // It could yet commit an entry older than all of these.
                assert_eq!(prune("a deletion that has to wait").await, 0);
            }
            sqlx::raw_sql("COMMIT").execute(&mut older).await.unwrap();
            // Of the entries of one transaction all stay or none.
            sqlx::raw_sql(ONE).execute(&pool).await.unwrap();
            // A transaction of another test may hold it up as well.
            while prune("a deletion").await == 0 {}
            for _ in 0..10 {
                prune("a deletion").await;
            }
        }
    }

    /// The server at the other end of the next connection may have lost what
    /// the last one showed, so the follower starts over.
    #[tokio::test]
    async fn a_lost_connection_means_that_anything_may_have_changed() {
        let Some((_schema, here, there)) = schema().await else {
            return;
        };
        let mut changes = listen(&here).await;
        for _ in 0..3 {
            let ended: i64 = sqlx::query_scalar(
                "SELECT COUNT(pg_terminate_backend(pid)) FROM pg_stat_activity \
                 WHERE application_name = current_schema() AND query LIKE '%pg_visible_in_snapshot%'",
            )
            .fetch_one(there.pool())
            .await
            .unwrap();
            assert_eq!(ended, 1, "the follower has one connection");
            assert_eq!(next(&mut changes).await, ReadModelChange::default());
            commit(&there, plain("after")).await;
            assert_eq!(next(&mut changes).await, plain("after"));
        }
    }
}
