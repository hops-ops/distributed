//! What one subscriber's read costs the reads that execute with it.

use async_graphql::{Request, Variables};

use super::*;

/// Every note of a user that matches a pattern of their own: one statement
/// for all users, each with a pattern and a claim of their own.
const SEARCH: &str = "subscription($pattern: String!) \
     { live_notes(where: { body: { _ilike: $pattern } }) { note_id body } }";

fn limited(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
    timeout: Duration,
) -> GraphqlEngine {
    let owner = col("owner_id").eq(claim("x-user-id"));
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&["owner"])
        .model::<LiveNotes>(
            ModelPermissions::new().grant("owner", read().all_columns().rows(owner)),
        )
        .change_stream(changes)
        .statement_timeout(timeout)
        .live_concurrency(1)
        .build()
        .unwrap()
}

fn search(
    engine: &GraphqlEngine,
    user: &str,
    pattern: String,
) -> BoxStream<'static, async_graphql::Response> {
    let request =
        Request::new(SEARCH).variables(Variables::from_json(json!({ "pattern": pattern })));
    engine
        .execute_stream(&session("owner", user, 0), request)
        .boxed()
}

/// Mallory writes a long note of their own and searches it for a long pattern
/// that is nowhere in it, which takes the database much longer than the
/// statement timeout. 31 others search their own notes with the same document
/// at the same time, and Ann, who is there already, edits hers.
async fn a_slow_search_costs_the_others_no_more_than_its_timeout(
    store: &impl ReadModelWritePlanStore,
    engine: GraphqlEngine,
    timeout: Duration,
) {
    let user = |index: usize| format!("user-{index}");
    let mut notes: Vec<_> = (0..31)
        .map(|index| owned(&format!("note-{index}"), &user(index), "hello"))
        .collect();
    notes.push(owned("long", "mallory", &"a".repeat(1_000_000)));
    notes.push(owned("ann", "ann", "first"));
    store
        .commit_write_plan(TableWritePlan::new(notes))
        .await
        .unwrap();
    let mut ann = Reader::open(&engine, session("owner", "ann", 0), NOTES).await;

    let slow = || format!("%{}b", "a".repeat(24_000));
    // Holds the one execution until the others wait behind it.
    let mut holds = search(&engine, "mallory", format!("{}c", slow()));
    let holds = tokio::spawn(async move { holds.next().await });
    tokio::time::sleep(timeout / 4).await;
    let started = Instant::now();
    let mut mallory = search(&engine, "mallory", slow());
    let mallory = tokio::spawn(async move { (mallory.next().await, started.elapsed()) });
    let others: Vec<_> = (0..31)
        .map(|index| {
            let mut stream = search(&engine, &user(index), "%ell%".into());
            tokio::spawn(async move {
                let shows = data(stream.next().await.unwrap());
                (shows, started.elapsed())
            })
        })
        .collect();
    // The execution that held the others is over and theirs is running.
    let _ = holds.await;
    tokio::time::sleep(timeout / 4).await;
    let edited = Instant::now();
    store
        .commit_write_plan(TableWritePlan::new(vec![owned("ann", "ann", "second")]))
        .await
        .unwrap();
    ann.stream.next().await.unwrap();
    let edited = edited.elapsed();

    let mut slowest = Duration::ZERO;
    for (index, other) in others.into_iter().enumerate() {
        let (shows, after) = other.await.unwrap();
        let note = json!({ "note_id": format!("note-{index}"), "body": "hello" });
        assert_eq!(shows, json!({ TABLE: [note] }));
        slowest = slowest.max(after);
    }
    let (mallory, after) = mallory.await.unwrap();
    assert!(!mallory.unwrap().errors.is_empty(), "the slow search ends");
    eprintln!(
        "timeout {timeout:?}: the slow search ended after {after:?}, the slowest of the others \
         was answered after {slowest:?}, and Ann saw her edit after {edited:?}"
    );
    let limit = timeout * 8;
    assert!(
        slowest < limit && edited < limit,
        "one read that alone may take {timeout:?} kept a first read waiting {slowest:?}, and a \
         refresh of another statement {edited:?}"
    );
}

/// Ten first reads at once, under a statement timeout that is no limit.
async fn a_crowd_reads_without_a_timeout(
    store: &impl ReadModelWritePlanStore,
    engine: GraphqlEngine,
) {
    let user = |index: usize| format!("user-{index}");
    let notes = (0..10).map(|index| owned(&format!("note-{index}"), &user(index), "hello"));
    store
        .commit_write_plan(TableWritePlan::new(notes.collect()))
        .await
        .unwrap();
    let reads = (0..10).map(|index| {
        let mut stream = search(&engine, &user(index), "%ell%".into());
        async move { stream.next().await.unwrap() }
    });
    let answers = futures_util::future::join_all(reads).await;
    let failed: Vec<_> = answers
        .iter()
        .flat_map(|answer| &answer.errors)
        .map(|error| error.message.as_str())
        .collect();
    assert_eq!(failed, [""; 0], "{} of 10 first reads", failed.len());
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;

    /// A database file of its own under `target`, removed when dropped.
    struct File(std::path::PathBuf);

    impl Drop for File {
        fn drop(&mut self) {
            for suffix in ["", "-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
            }
        }
    }

    /// A store in a file, so that it has several connections.
    async fn store() -> (File, crate::SqliteRepository) {
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        std::fs::create_dir_all(&directory).unwrap();
        let file = File(directory.join(format!("review-{}.db", uuid::Uuid::now_v7())));
        let url = format!("sqlite://{}?mode=rwc", file.0.display());
        let store = crate::SqliteRepository::connect_and_migrate(&url)
            .await
            .unwrap();
        // Otherwise a commit waits for every read that is under way.
        sqlx::query("PRAGMA journal_mode = WAL")
            .execute(store.pool())
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        (file, store)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "review finding 3: a slow read may take 32 timeouts, and all that execute with it"]
    async fn a_slow_search() {
        const TIMEOUT: Duration = Duration::from_millis(500);
        let (_file, store) = store().await;
        let engine = limited(store.pool().clone(), store.read_model_changes(), TIMEOUT);
        a_slow_search_costs_the_others_no_more_than_its_timeout(&store, engine, TIMEOUT).await;
    }

    #[tokio::test]
    #[ignore = "review finding 4: a timeout above a 32nd of the longest duration panics"]
    async fn no_timeout() {
        let (_file, store) = store().await;
        let engine = limited(
            store.pool().clone(),
            store.read_model_changes(),
            Duration::MAX,
        );
        a_crowd_reads_without_a_timeout(&store, engine).await;
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "review finding 3: a slow read may take 32 timeouts, and all that execute with it"]
    async fn a_slow_search() {
        const TIMEOUT: Duration = Duration::from_millis(500);
        let Some((_schema, url)) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
            "DISTRIBUTED_TEST_POSTGRES_URL",
            "a slow live read",
            "live_slow",
        )
        .await
        else {
            return;
        };
        let store = crate::PostgresRepository::connect_and_migrate(&url)
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = limited(store.pool().clone(), store.read_model_changes(), TIMEOUT);
        a_slow_search_costs_the_others_no_more_than_its_timeout(&store, engine, TIMEOUT).await;
    }
}
