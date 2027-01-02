//! Second review of pull request 647: what a client costs whose document is
//! accepted and always fails in the database.

use super::*;
use std::sync::atomic::AtomicBool;

/// [`super::engine`] for one role, with a projector that writes both models.
fn engine(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
    timeout: Duration,
) -> GraphqlEngine {
    let projector = SurfaceProjector::new("posts")
        .facts(["post.written"])
        .models(["Post", "Comment"]);
    let builder = GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&["admin"])
        .model::<Post>(open(&["admin"]))
        .model::<Comment>(open(&["admin"]))
        .model::<Member>(open(&["admin"]))
        .model::<Tag>(open(&["admin"]))
        .model::<PostTag>(open(&["admin"]))
        .model::<Vote>(open(&["admin"]));
    builder
        .statement_timeout(timeout)
        .change_stream(changes)
        .service_id("live-posts")
        .protocol_token_key([7; 32])
        .client_projectors([projector])
        .build()
        .unwrap()
}

/// How many statements that read the posts one subscription to `document`,
/// which fails, executes, and when it was told.
async fn statements_of<DB>(
    pool: &sqlx::Pool<DB>,
    engine: &GraphqlEngine,
    document: &str,
    resume: Option<&Json>,
) -> (usize, Duration)
where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let mut request = json!({ "query": document });
    if let Some(cursors) = resume {
        request["extensions"] = json!({"distributed": {"resume": {"cursors": cursors}}});
    }
    let request: async_graphql::Request = serde_json::from_value(request).unwrap();
    let subscribe = async {
        let asked = Instant::now();
        let mut stream = engine.execute_stream(&session("admin", "ann", 5), request);
        let response = tokio::time::timeout(PATIENCE, stream.next()).await;
        let response = response.expect("the client is told").unwrap();
        let told = asked.elapsed();
        assert!(!response.errors.is_empty(), "{response:?}");
        assert!(stream.next().await.is_none());
        // As the transport does with a stream that has ended.
        drop(stream);
        while engine.live_producer_count() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        told
    };
    let (told, ran) = statements(pool, subscribe).await;
    // SQLite's for the rows that route a read begins with `WITH`.
    let posts = |sql: &&String| sql.contains("FROM \"posts\"");
    (ran.iter().filter(posts).count(), told)
}

/// Two documents with a `filter` that the database refuses. The second has a
/// statement of its own for what routes it by row. Each is asked for without
/// cursors, with what is no cursor, and with one of somebody else.
async fn a_document_that_fails<DB>(pool: &sqlx::Pool<DB>, engine: GraphqlEngine, filter: &str)
where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let cursor = |token: String| {
        let token = format!("v1.live-resume.{token}");
        json!([{ "projection": "posts", "position": "1", "token": token }])
    };
    let resumes = [
        None,
        Some(cursor("nothing".into())),
        Some(cursor("A".repeat(43))),
    ];
    let mut all = Vec::new();
    for read in [
        format!("posts {{ comments(where: {filter}) {{ body }} }}"),
        format!("posts {{ comments_aggregate(where: {filter}) {{ aggregate {{ count }} }} }}"),
    ] {
        let admin = session("admin", "ann", 5);
        let query = format!("query {{ {read} }}");
        let answer = engine.execute(&admin, query.into()).await;
        assert_eq!(answer.errors.len(), 1, "accepted, and fails: {answer:?}");
        let document = format!("subscription {{ {read} }}");
        let mut of_read = Vec::new();
        for resume in &resumes {
            // Whether the producer was at its last statement when the client
            // was told is a matter of luck.
            let mut most = 0;
            for _ in 0..20 {
                let (ran, _) = statements_of(pool, &engine, &document, resume.as_ref()).await;
                most = most.max(ran);
            }
            of_read.push(most);
        }
        all.push(of_read);
    }
    println!("the most statements of one subscription that fails: {all:?}");
    for (most, bounds) in all.iter().zip([MOST_PLAIN, MOST_ROUTED]) {
        // Without cursors all of them are the producer's, and none is left out.
        assert_eq!(most[0], bounds[0], "{all:?}");
        let within = most.iter().zip(bounds).all(|(most, bound)| *most <= bound);
        assert!(within, "{all:?}");
    }
}

/// The most statements of one subscription to a read that always fails: without
/// cursors, with what is no cursor, and with one of somebody else. The producer
/// executes twice, and so does whoever presents anything, for itself. A read
/// whose rows are asked for with a statement of its own then tries the query
/// without them, but for an execution that goes on from cursors. That is the
/// query alone. It is less when the two first executions are one statement, and
/// when the client has left before the producer is done.
const MOST_PLAIN: [usize; 3] = [2, 4, 4];
const MOST_ROUTED: [usize; 3] = [4, 8, 6];

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn a_document_that_fails_on_sqlite() {
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    let made = store.bootstrap_table_schema_for_dev(&registry()).await;
    made.unwrap();
    let rows = vec![post("p", "ann", "x"), comment("c", "p", "ann", false, "x")];
    let plan = TableWritePlan::new(rows);
    store.commit_write_plan(plan).await.unwrap();
    // `SQLITE_MAX_LIKE_PATTERN_LENGTH` is 50,000.
    let filter = format!("{{ body: {{ _like: \"{}\" }} }}", "x".repeat(50_001));
    let engine = engine(pool.clone(), store.read_model_changes(), PATIENCE);
    a_document_that_fails(&pool, engine, &filter).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn a_document_that_fails_on_postgres() {
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;
    const DATABASE: &str = "DISTRIBUTED_TEST_POSTGRES_URL";
    let counting = COUNTING.lock().await;
    let Some((_schema, pool)) = counted_postgres_pool(&counting, DATABASE, "live_doomed").await
    else {
        return;
    };
    let store = crate::PostgresRepository::new(pool.clone());
    let made = store.bootstrap_table_schema_for_dev(&registry()).await;
    made.unwrap();
    let rows = vec![post("p", "ann", "x"), comment("c", "p", "ann", false, "x")];
    let plan = TableWritePlan::new(rows);
    store.commit_write_plan(plan).await.unwrap();
    let changes = from_here(store.read_model_changes()).await;
    // No text of PostgreSQL has a NUL.
    let filter = r#"{ body: { _eq: "\u0000" } }"#;
    let engine = engine(pool.clone(), changes, PATIENCE);
    a_document_that_fails(&pool, engine, filter).await;
}

/// The posts are locked, so that every execution ends with the timeout: how many
/// statements one subscription has the database execute, and for how long. An
/// execution whose time is up before its snapshot has begun sends none, so there
/// may be fewer. But each takes all of its time, which says how many there were.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_document_that_takes_too_long_on_postgres() {
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;
    const DATABASE: &str = "DISTRIBUTED_TEST_POSTGRES_URL";
    const TIMEOUT: Duration = Duration::from_millis(500);
    let counting = COUNTING.lock().await;
    let Some((_schema, pool)) = counted_postgres_pool(&counting, DATABASE, "live_late").await
    else {
        return;
    };
    let store = crate::PostgresRepository::new(pool.clone());
    let made = store.bootstrap_table_schema_for_dev(&registry()).await;
    made.unwrap();
    let changes = from_here(store.read_model_changes()).await;
    // As many connections as a server has, one for each execution here: none is
    // opened in the time of one, or lost then, which fails it at once. The
    // statements of each are counted.
    let database = pool.connect_options().as_ref().clone();
    let many = pool.options().clone().max_connections(16);
    let many = many.connect_lazy_with(database);
    let many = common::postgres::opened(&many).await.unwrap();
    let engine = engine(many.clone(), changes, TIMEOUT);
    let mut lock = many.begin().await.unwrap();
    let locked = sqlx::raw_sql("LOCK TABLE posts IN ACCESS EXCLUSIVE MODE").execute(&mut *lock);
    locked.await.unwrap();
    let nothing = json!([{ "projection": "posts", "position": "1", "token": "nothing" }]);
    let mut all = Vec::new();
    for resume in [None, Some(&nothing)] {
        let document = "subscription { posts { comments_aggregate { aggregate { count } } } }";
        let (statements, told) = statements_of(&pool, &engine, document, resume).await;
        println!("{statements} statements, told after {told:?}");
        all.push((statements, told));
    }
    lock.rollback().await.unwrap();
    // Whoever presents something may share their first execution with the
    // producer, and then neither tries the query alone.
    for ((statements, told), (most, executions)) in
        all.iter().zip([(MOST_ROUTED[0], 4), (MOST_ROUTED[1], 3)])
    {
        assert!(*statements <= most, "{all:?}");
        assert!(*told >= TIMEOUT * executions, "{all:?}");
    }
}

/// SQLite goes on with a statement that nobody waits for: it has no timeout of
/// its own. How many connections one subscription whose statement takes too
/// long still has when it has been told so.
#[cfg(feature = "sqlite")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement: what a timeout leaves behind on SQLite"]
async fn connections_that_a_timeout_leaves_busy() {
    const TIMEOUT: Duration = Duration::from_millis(300);
    static SLOW: AtomicBool = AtomicBool::new(false);
    let file = File::new();
    let options = sqlx::sqlite::SqlitePoolOptions::new().max_connections(8);
    let options = options.after_connect(|connection, _| {
        Box::pin(async move {
            let mut handle = connection.lock_handle().await?;
            handle.set_progress_handler(20, || {
                if SLOW.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
                true
            });
            Ok(())
        })
    });
    let pool = options.connect(&file.url()).await.unwrap();
    crate::SqliteRepository::migrate_pool(&pool).await.unwrap();
    let store = crate::SqliteRepository::new(pool.clone());
    let made = store.bootstrap_table_schema_for_dev(&registry()).await;
    made.unwrap();
    let plan = TableWritePlan::new(super::review::busy_posts(20, 20));
    store.commit_write_plan(plan).await.unwrap();
    let engine = engine(pool.clone(), store.read_model_changes(), TIMEOUT);
    let token = format!("v1.live-resume.{}", "A".repeat(43));
    let cursors = json!([{ "projection": "posts", "position": "1", "token": token }]);
    for read in [
        "comments { body }",
        "comments_aggregate { aggregate { count } }",
    ] {
        for resume in [None, Some(&cursors)] {
            let mut request = json!({ "query": format!("subscription {{ posts {{ {read} }} }}") });
            if let Some(cursors) = resume {
                request["extensions"] = json!({"distributed": {"resume": {"cursors": cursors}}});
            }
            let request: async_graphql::Request = serde_json::from_value(request).unwrap();
            SLOW.store(true, Ordering::Relaxed);
            let started = Instant::now();
            let mut stream = engine.execute_stream(&session("admin", "ann", 5), request);
            let response = stream.next().await.unwrap();
            let code = response.errors[0].extensions.as_ref().unwrap().get("code");
            assert_eq!(code, Some(&"TIMEOUT".into()), "{response:?}");
            drop(stream);
            let told = started.elapsed();
            let busy = || pool.size() as usize - pool.num_idle();
            println!(
                "{read}, cursors: {}: told after {told:?}, {} connections are busy",
                resume.is_some(),
                busy()
            );
            SLOW.store(false, Ordering::Relaxed);
            while busy() > 0 || engine.live_producer_count() > 0 {
                assert!(started.elapsed() < PATIENCE);
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
}
