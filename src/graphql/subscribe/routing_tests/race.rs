//! Commits, subscriptions and disconnects at the same time.

use super::wide::{upsert, wide_engine, wide_key, wide_registry, SCHEMA};
use super::*;
use crate::table::TableStoreError;

const TENANTS: [&str; 2] = ["ann", "ben"];
const SELECTIONS: [&str; 3] = [
    "{ wide { tenant seq owner level } }",
    "{ wide(limit: 2, order_by: [{ level: desc }]) { tenant seq level } }",
    "{ wide(limit: 2, offset: 1) { tenant seq level } }",
];

fn policies() -> Vec<Option<FilterExpr>> {
    let owner = || col("owner").eq(claim("x-user-id"));
    vec![
        Some(owner()),
        Some(owner().or(col("level").lt(claim("x-org")))),
        Some(
            col("flag")
                .eq(true)
                .and(owner())
                .or(col("level").eq(claim("x-org"))),
        ),
        None,
    ]
}

struct Random(u64);

impl Random {
    fn below(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 9) % sides
    }
}

fn random_write(random: &mut Random) -> TableMutation {
    let tenant = TENANTS[random.below(2) as usize];
    let seq = random.below(3) as i64;
    if random.below(4) == 0 {
        return TableMutation::DeleteRow(DeleteTableRowMutation {
            schema: &SCHEMA,
            key: wide_key(tenant, seq),
            expected_version: ExpectedVersion::Any,
        });
    }
    let owner = TENANTS[random.below(2) as usize];
    let cells = vec![
        ("owner", RowValue::String(owner.into())),
        ("level", RowValue::I64(random.below(4) as i64)),
        ("flag", RowValue::Bool(random.below(2) == 0)),
    ];
    upsert(tenant, seq, cells)
}

/// Three writers commit at once while readers come and go; when it is quiet,
/// every reader still there shows what its query returns.
async fn readers_come_and_go_while_writers_commit<S>(
    store: S,
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
    seed: u64,
) where
    S: ReadModelWritePlanStore + Clone + Send + Sync + 'static,
{
    const WRITERS: u64 = 3;
    const COMMITS: u64 = 80;
    const READERS: u64 = 24;
    let published = changes.resubscribe();
    let engine = Arc::new(wide_engine(pool, changes, policies()));
    let writers: Vec<_> = (0..WRITERS)
        .map(|writer| {
            let store = store.clone();
            tokio::spawn(async move {
                let mut random = Random(seed * 1_000 + writer + 1);
                (0..8).for_each(|_| {
                    random.below(2);
                });
                for _ in 0..COMMITS {
                    let writes = (0..1 + random.below(2)).map(|_| random_write(&mut random));
                    let plan = TableWritePlan::new(writes.collect());
                    // Postgres ends a deadlock by failing one of its commits,
                    // which must publish nothing.
                    while let Err(error) = store.commit_write_plan(plan.clone()).await {
                        let retryable =
                            matches!(error, TableStoreError::BackendStorage { retryable, .. } if retryable);
                        assert!(retryable, "{error:?}");
                    }
                    if random.below(3) == 0 {
                        tokio::time::sleep(Duration::from_millis(random.below(12))).await;
                    }
                }
            })
        })
        .collect();
    let writing = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let readers: Vec<_> = (0..READERS)
        .map(|reader| {
            let (engine, writing) = (Arc::clone(&engine), Arc::clone(&writing));
            tokio::spawn(async move {
                let mut random = Random(seed * 7_919 + reader + 1);
                (0..8).for_each(|_| {
                    random.below(2);
                });
                loop {
                    let role = format!("role{}", random.below(4));
                    let user = TENANTS[random.below(2) as usize];
                    let session = session(&role, user, random.below(4) as i64);
                    let selection = SELECTIONS[random.below(3) as usize];
                    let mut open = Reader::open(&engine, session, selection).await;
                    if !writing.load(std::sync::atomic::Ordering::SeqCst) {
                        return open;
                    }
                    let stay = Duration::from_millis(random.below(60));
                    let forever = random.below(4) == 0;
                    let left = tokio::time::sleep(stay);
                    tokio::pin!(left);
                    loop {
                        tokio::select! {
                            _ = &mut left => break,
                            Some(response) = open.stream.next() => open.shows = data(response),
                        }
                    }
                    if forever {
                        return open;
                    }
                }
            })
        })
        .collect();
    for writer in writers {
        writer.await.unwrap();
    }
    writing.store(false, std::sync::atomic::Ordering::SeqCst);
    let mut open = Vec::new();
    for reader in readers {
        open.push(reader.await.unwrap());
    }
    // Every commit is published before it returns, but not each as a change of
    // its own: those that the follower finds together are one. And it may say
    // at any time that anything may have changed.
    let quiet = async {
        while settled(&engine) != Some(published.len() as u64) {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(60), quiet)
        .await
        .expect("every read deals with every change");
    // The producers wait again; their last frames may still be on the way.
    tokio::time::sleep(Duration::from_millis(100)).await;
    for reader in &mut open {
        while let Some(response) = reader.stream.next().now_or_never() {
            reader.shows = data(response.unwrap());
        }
        let query = reader.query(&engine).await;
        assert_eq!(
            reader.shows, query,
            "seed {seed}: {:?} {}",
            reader.session, reader.selection
        );
    }
}

/// A caller that goes away (a closed HTTP request, a finished socket) drops
/// its commit. If the database committed all the same, live reads must hear
/// of it: no later commit to the table wakes them for that row.
///
/// Drops a commit after `polls` polls; returns whether it was done by then.
async fn a_dropped_commit_reaches_live_reads(
    store: &impl ReadModelWritePlanStore,
    engine: &GraphqlEngine,
    polls: usize,
) -> bool {
    let mut ann = Reader::open(engine, session("role0", "ann", 0), SELECTIONS[0]).await;
    let written = |seq, owner: &str| {
        let cells = vec![("owner", RowValue::String(owner.into()))];
        TableWritePlan::new(vec![upsert("ann", seq, cells)])
    };
    let mut commit = Box::pin(store.commit_write_plan(written(polls as i64, "ann")));
    let mut done = false;
    for poll in 0..polls {
        if poll > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        done = futures_util::poll!(commit.as_mut()).is_ready();
        if done {
            break;
        }
    }
    drop(commit);
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Another commit to the table, which used to execute every read of it.
    store
        .commit_write_plan(written(1_000, "ben"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    while ann.frame() {}
    let query = ann.query(engine).await;
    assert_eq!(
        ann.shows, query,
        "the commit was dropped after poll {polls}"
    );
    done
}

fn seeds() -> u64 {
    std::env::var("LIVE_RACE_SEEDS")
        .map(|seeds| seeds.parse().unwrap())
        .unwrap_or(2)
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;

    async fn store(file: &File) -> crate::SqliteRepository {
        let store = crate::SqliteRepository::connect_and_migrate(&file.url())
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&wide_registry())
            .await
            .unwrap();
        store
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn readers_come_and_go() {
        for seed in 1..=seeds() {
            let file = File::new();
            let store = store(&file).await;
            let changes = from_here(store.read_model_changes()).await;
            let pool = store.pool().clone();
            readers_come_and_go_while_writers_commit(store.clone(), pool, changes, seed).await;
            store.pool().close().await;
        }
    }

    #[tokio::test]
    async fn a_commit_whose_caller_goes_away_still_reaches_live_reads() {
        let file = File::new();
        let store = store(&file).await;
        let changes = from_here(store.read_model_changes()).await;
        let engine = wide_engine(store.pool().clone(), changes, policies());
        for polls in 1.. {
            if a_dropped_commit_reaches_live_reads(&store, &engine, polls).await {
                return;
            }
        }
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;

    /// A store in a schema of its own, dropped with the first value.
    async fn store() -> Option<(impl Sized, crate::PostgresRepository)> {
        let (schema, url) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
            "DISTRIBUTED_TEST_POSTGRES_URL",
            "live races",
            "live_race",
        )
        .await?;
        let store = crate::PostgresRepository::connect_and_migrate(&url)
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&wide_registry())
            .await
            .unwrap();
        Some((schema, store))
    }

    #[tokio::test]
    async fn a_commit_whose_caller_goes_away_still_reaches_live_reads() {
        // A store of its own each time: the pool is slow to hand out a
        // connection again after a commit on it was dropped.
        for polls in 1.. {
            let Some((_schema, store)) = store().await else {
                return;
            };
            let changes = from_here(store.read_model_changes()).await;
            let engine = wide_engine(store.pool().clone(), changes, policies());
            if a_dropped_commit_reaches_live_reads(&store, &engine, polls).await {
                return;
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn readers_come_and_go() {
        for seed in 1..=seeds() {
            let Some((_schema, store)) = store().await else {
                return;
            };
            let changes = from_here(store.read_model_changes()).await;
            let pool = store.pool().clone();
            readers_come_and_go_while_writers_commit(store.clone(), pool, changes, seed).await;
            store.pool().close().await;
        }
    }
}
