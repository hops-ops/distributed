//! The review of #685: what it costs to ask the database whom a row concerns, by how
//! many that are and how many of them read.
//!
//! It uses nothing that came with #685, so that the same measurements run on what
//! was before.

use super::*;

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("teams")]
struct Team {
    #[id("team_id")]
    team_id: String,
    name: String,
    #[readmodel(has_many = "Member", foreign_key = "team_id")]
    members: Vec<Member>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("members")]
#[readmodel(primary_key = ["team_id", "user_id"])]
struct Member {
    team_id: String,
    #[index]
    user_id: String,
}

/// Who may read one note, by a row each.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("grants")]
#[readmodel(primary_key = ["note_id", "user_id"])]
struct Grant {
    note_id: String,
    #[index]
    user_id: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("notes")]
struct Note {
    #[id("note_id")]
    note_id: String,
    #[index]
    team_id: String,
    #[index]
    author_id: String,
    text: String,
    #[readmodel(belongs_to = "Team", foreign_key = "team_id")]
    team: Option<Box<Team>>,
    #[readmodel(has_many = "Grant", foreign_key = "note_id")]
    grants: Vec<Grant>,
}

fn note(id: &str, team: &str, author: &str, text: &str) -> TableMutation {
    let cells = [
        ("note_id", id),
        ("team_id", team),
        ("author_id", author),
        ("text", text),
    ];
    put::<Note>(1, &cells)
}

fn grant(note: &str, user: &str) -> TableMutation {
    put::<Grant>(2, &[("note_id", note), ("user_id", user)])
}

fn teams_registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    for schema in [
        Team::schema(),
        Member::schema(),
        Grant::schema(),
        Note::schema(),
    ] {
        registry.register_schema(schema.clone()).unwrap();
    }
    registry
}

/// `own` reads the notes that name them, `team` those of their teams, and `granted`
/// those that a row of an indexed table gives them.
fn teams_engine(pool: impl Into<GraphqlPool>) -> GraphqlEngine {
    let user = || claim("x-user-id");
    let roles = ["own", "team", "granted", "author_like"];
    fn open<M>(roles: &[&'static str]) -> ModelPermissions<M> {
        let roles = roles.iter();
        roles.fold(ModelPermissions::new(), |granted, role| {
            granted.grant(*role, read().all_columns().aggregations())
        })
    }
    let all = || read().all_columns().aggregations();
    let team = rel("team", rel("members", col("user_id").eq(user())));
    let like = col("author_id").eq(user()).and(col("text").like("open%"));
    let notes = ModelPermissions::new()
        .grant("own", all().rows(col("author_id").eq(user())))
        .grant("team", all().rows(team))
        .grant(
            "granted",
            all().rows(rel("grants", col("user_id").eq(user()))),
        )
        .grant("author_like", all().rows(like));
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .model::<Note>(notes)
        .model::<Team>(open(&roles))
        .model::<Member>(open(&roles))
        .model::<Grant>(open(&roles))
        .statement_timeout(PATIENCE)
        // What is committed, each test publishes itself.
        .change_stream(broadcast::channel(1).1)
        .build()
        .unwrap()
}

/// So many teams of so many members each: team `m<size>` has `user 1` to
/// `user <size>`.
fn big_team(size: usize) -> Vec<String> {
    vec![
        format!("INSERT INTO teams (team_id, name) VALUES ('m{size}', 'x')"),
        format!(
            "WITH RECURSIVE n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < {size}) \
             INSERT INTO members (team_id, user_id) SELECT 'm{size}', 'user ' || n FROM n"
        ),
    ]
}

async fn plain_sql<DB>(pool: &sqlx::Pool<DB>, sql: String)
where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let sql = sqlx::raw_sql(sqlx::AssertSqlSafe(sql));
    sqlx::Executor::execute(pool, sql).await.unwrap();
}

async fn teams_on_sqlite() -> (File, crate::SqliteRepository, GraphqlEngine) {
    let file = File::new();
    let store = crate::SqliteRepository::connect_and_migrate(&file.url())
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&teams_registry())
        .await
        .unwrap();
    let engine = teams_engine(store.pool().clone());
    (file, store, engine)
}

#[cfg(feature = "postgres")]
async fn teams_on_postgres(
    name: &str,
) -> Option<(impl Drop, crate::PostgresRepository, GraphqlEngine)> {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let schema = postgres_test_schema("DISTRIBUTED_TEST_POSTGRES_URL", "a review", name);
    let (schema, url) = schema.await?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(20)
        .connect(&url)
        .await
        .unwrap();
    crate::PostgresRepository::migrate_pool(&pool)
        .await
        .unwrap();
    let store = crate::PostgresRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&teams_registry())
        .await
        .unwrap();
    Some((schema, store, teams_engine(pool)))
}

/// Commit, and return what the store publishes of it.
async fn commit(
    store: &impl ReadModelWritePlanStore,
    heard: &mut broadcast::Receiver<ReadModelChange>,
    mutations: Vec<TableMutation>,
) -> ReadModelChange {
    write_to(store, mutations).await;
    loop {
        let change = heard.recv().await.unwrap();
        if !change.rows.is_empty() {
            return change;
        }
    }
}

fn millis(since: std::time::Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1_000.0
}

fn summary(mut took: Vec<f64>) -> String {
    took.sort_by(f64::total_cmp);
    let at = |part: usize| took[(took.len() - 1) * part / 100];
    format!("{:.1} [{:.1}-{:.1}]", at(50), at(10), at(90))
}

fn sizes(usual: &[usize]) -> Vec<usize> {
    match std::env::var("REVIEW_SIZES") {
        Ok(sizes) => sizes.split(',').map(|size| size.parse().unwrap()).collect(),
        Err(_) => usual.to_vec(),
    }
}

const NOTES: &str = "{ notes { note_id } }";

// ---- The first note of a team ---------------------------------------------------

/// How long a reader waits for the first note that they see of a team, by its size,
/// and for the next.
async fn how_long_the_first_note_takes<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: GraphqlEngine,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    for size in sizes(&[10, 1_000, 10_000, 60_000]) {
        for sql in big_team(size) {
            plain_sql(pool, sql).await;
        }
        plain_sql(pool, "ANALYZE".into()).await;
        let team = format!("m{size}");
        let ann = session("team", "user 7", 0);
        let mut ann = Reader::open(&engine, ann, NOTES).await;
        let (mut first, mut next) = (Vec::new(), Vec::new());
        for round in 0..rounds(20) {
            // A tick comes at any time.
            tokio::time::sleep(Duration::from_millis(150 + (round as u64 * 37) % 100)).await;
            for (id, took) in [("n1", &mut first), ("n2", &mut next)] {
                let change = commit(store, &mut heard, vec![note(id, &team, "-", "x")]).await;
                let begun = std::time::Instant::now();
                engine.change_hub().publish(change);
                ann.stream.next().await.unwrap();
                took.push(millis(begun));
                tokio::time::sleep(Duration::from_millis(130)).await;
            }
            let gone = ["n1", "n2"].map(|id| delete_row::<Note>(&[("note_id", id)]));
            let change = commit(store, &mut heard, gone.to_vec()).await;
            engine.change_hub().publish(change);
            ann.stream.next().await.unwrap();
        }
        println!(
            "a team of {size:6}: the first note after {} ms, the next after {} ms",
            summary(first),
            summary(next)
        );
        drop(ann);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_the_first_note_of_a_team_takes_on_sqlite() {
    let (_file, store, engine) = teams_on_sqlite().await;
    let heard = from_here(store.read_model_changes()).await;
    how_long_the_first_note_takes(store.pool(), &store, heard, engine).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_the_first_note_of_a_team_takes_on_postgres() {
    if let Some((_schema, store, engine)) = teams_on_postgres("live_first_note").await {
        let heard = from_here(store.read_model_changes()).await;
        how_long_the_first_note_takes(store.pool(), &store, heard, engine).await;
    }
}

// ---- A team that reads ----------------------------------------------------------

/// What this process has spent on all of its threads.
fn processor_time() -> f64 {
    extern "C" {
        fn clock() -> std::ffi::c_ulong;
    }
    // SAFETY: the C library's, which takes nothing. Both systems count microseconds.
    (unsafe { clock() }) as f64 / 1_000.0
}

/// Every member of a team watches it. How long until each has its first note, and the
/// next, and what the process spends on that.
async fn how_long_a_team_waits<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: GraphqlEngine,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    for size in sizes(&[250, 1_000, 4_000]) {
        for sql in big_team(size) {
            plain_sql(pool, sql).await;
        }
        plain_sql(pool, "ANALYZE".into()).await;
        let team = format!("m{size}");
        let mut readers = Vec::new();
        for user in 1..=size {
            let user = session("team", &format!("user {user}"), 0);
            readers.push(Reader::open(&engine, user, NOTES).await);
        }
        let mut told = Vec::new();
        for id in ["n1", "n2", "n3"] {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let change = commit(store, &mut heard, vec![note(id, &team, "-", "x")]).await;
            let (begun, spent) = (std::time::Instant::now(), processor_time());
            engine.change_hub().publish(change);
            let mut came = Vec::new();
            for reader in &mut readers {
                reader.stream.next().await.unwrap();
                came.push(millis(begun));
            }
            let spent = processor_time() - spent;
            let last = came.last().unwrap();
            told.push(format!(
                "{id}: the last after {last:.0} ms, {spent:.0} ms spent"
            ));
        }
        println!("{size:6} members read: {}", told.join("; "));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_a_team_that_reads_waits_on_sqlite() {
    let (_file, store, engine) = teams_on_sqlite().await;
    let heard = from_here(store.read_model_changes()).await;
    how_long_a_team_waits(store.pool(), &store, heard, engine).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_a_team_that_reads_waits_on_postgres() {
    if let Some((_schema, store, engine)) = teams_on_postgres("live_team_reads").await {
        let heard = from_here(store.read_model_changes()).await;
        how_long_a_team_waits(store.pool(), &store, heard, engine).await;
    }
}

// ---- Others meanwhile -----------------------------------------------------------

/// Ann writes notes of her own. Meanwhile others write to a team of 60,000 that she
/// is not in, and that nobody of the team reads but one.
async fn how_long_others_wait<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: GraphqlEngine,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let [size] = sizes(&[60_000])[..] else {
        panic!("one size");
    };
    for sql in [big_team(size), big_team(1)].concat() {
        plain_sql(pool, sql).await;
    }
    let big = format!("m{size}");
    for user in ["ann"] {
        let sql = format!("INSERT INTO members (team_id, user_id) VALUES ('m1', '{user}')");
        plain_sql(pool, sql).await;
    }
    plain_sql(pool, "ANALYZE".into()).await;
    let _one = Reader::open(&engine, session("team", "user 9", 0), NOTES).await;
    for role in ["own", "author_like", "team"] {
        let mut ann = Reader::open(&engine, session(role, "ann", 0), NOTES).await;
        for (what, others) in [("alone", 0), ("beside one", 1), ("beside six", 6)] {
            let mut took = Vec::new();
            for round in 0..rounds(40) {
                tokio::time::sleep(Duration::from_millis(130 + (round as u64 * 37) % 100)).await;
                let mut changes = Vec::new();
                for other in 0..others {
                    let hidden = vec![note(&format!("h{other}"), &big, "-", "x")];
                    changes.push(commit(store, &mut heard, hidden).await);
                }
                let own = vec![note("a1", "m1", "ann", "open")];
                let own = commit(store, &mut heard, own).await;
                for change in changes {
                    engine.change_hub().publish(change);
                }
                let begun = std::time::Instant::now();
                engine.change_hub().publish(own);
                ann.stream.next().await.unwrap();
                took.push(millis(begun));
                tokio::time::sleep(Duration::from_millis(130)).await;
                let gone = vec![delete_row::<Note>(&[("note_id", "a1")])];
                let gone = commit(store, &mut heard, gone).await;
                engine.change_hub().publish(gone);
                ann.stream.next().await.unwrap();
            }
            println!("{role:12} {what:11} {} ms", summary(took));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_others_wait_for_a_big_team_on_sqlite() {
    let (_file, store, engine) = teams_on_sqlite().await;
    let heard = from_here(store.read_model_changes()).await;
    how_long_others_wait(store.pool(), &store, heard, engine).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_others_wait_for_a_big_team_on_postgres() {
    if let Some((_schema, store, engine)) = teams_on_postgres("live_others_wait").await {
        let heard = from_here(store.read_model_changes()).await;
        how_long_others_wait(store.pool(), &store, heard, engine).await;
    }
}

// ---- Many rows in a commit ------------------------------------------------------

/// So many readers watch the notes that are granted to them. Somebody commits many
/// grants, none of them theirs: how many statements that takes. An index finds the
/// grants of a user, so before #685 it took none.
#[tokio::test]
#[ignore = "review finding: a commit of more than 1,024 rows wakes every read under the policy"]
async fn a_commit_of_many_rows_wakes_no_more_than_it_concerns() {
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
    const READERS: usize = 200;
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&teams_registry())
        .await
        .unwrap();
    let mut heard = store.read_model_changes();
    let engine = teams_engine(pool.clone());
    let seeded = (0..READERS).flat_map(|user| {
        let (id, user) = (format!("n{user}"), format!("user {user}"));
        [note(&id, "-", "-", "x"), grant(&id, &user)]
    });
    commit(&store, &mut heard, seeded.collect()).await;
    let mut readers = Vec::new();
    for user in 0..READERS {
        let user = session("granted", &format!("user {user}"), 0);
        readers.push(Reader::open(&engine, user, NOTES).await);
    }
    let mut woken = Vec::new();
    for rows in [1, 1_000, 1_024, 1_025, 3_000] {
        let many = (0..rows).map(|row| grant("n0", &format!("guest {rows} {row}")));
        let change = commit(&store, &mut heard, many.collect()).await;
        let published = async { engine.change_hub().publish(change) };
        let ((), mut ran) = statements(&pool, settle(&engine, 1, published)).await;
        ran.retain(|sql| sql.contains("\"notes\"") && !sql.contains(") asked, "));
        println!("{rows:5} rows of others: {} executions", ran.len());
        woken.push(ran.len());
        assert_eq!(frames(&mut readers).len(), 0);
    }
    // All who have the note that the rows are of may look again: one.
    assert!(woken.iter().all(|woken| *woken <= 1), "{woken:?}");
}

// ---- An execution ---------------------------------------------------------------

/// The read of `user`, once those before it are gone.
async fn compiled_alone(
    engine: &GraphqlEngine,
    user: Session,
    selection: &'static str,
) -> Arc<Shared<PlanRead>> {
    while engine.live_producer_count() > 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let reader = Reader::open(engine, user, selection).await;
    compiled(engine, reader)
}

/// What the first read of a member takes and each after it, alone and with 31 others.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_an_execution_takes_on_sqlite() {
    let (_file, store, engine) = teams_on_sqlite().await;
    let size = sizes(&[4_000])[0];
    for sql in big_team(size) {
        plain_sql(store.pool(), sql).await;
    }
    let notes = format!(
        "INSERT INTO notes (note_id, team_id, author_id, text) \
         VALUES ('n1', 'm{size}', '-', 'x'), ('n2', 'm{size}', '-', 'x')"
    );
    plain_sql(store.pool(), notes).await;
    plain_sql(store.pool(), "ANALYZE".into()).await;
    let mut reads = Vec::new();
    for user in 1..=32 {
        let user = session("team", &format!("user {user}"), 0);
        reads.push(compiled_alone(&engine, user, NOTES).await);
    }
    for together in [1, 32] {
        let mut took = Vec::new();
        for _ in 0..rounds(50) {
            let some = reads[..together].iter();
            let some = some.map(|read| (&read.read, RequestedLiveResume::Absent));
            let begun = std::time::Instant::now();
            PlanRead::execute(&some.collect::<Vec<_>>()).await.unwrap();
            took.push(millis(begun));
        }
        let (bytes, took) = (reads[0].read.plan.sql.len(), summary(took));
        println!("{size} members, {together:3} reads of {bytes} bytes in a statement: {took} ms");
    }
}

/// What one execution of a live read takes, alone and with 99 others in one
/// statement, for a user of 20 teams among 10,000. There are 1,000,000 members and as
/// many notes.
#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_an_execution_takes_on_postgres() {
    let Some((_schema, store, engine)) = teams_on_postgres("live_execution").await else {
        return;
    };
    for sql in [
        "INSERT INTO teams (team_id, name) SELECT 'm' || n, 'x' FROM generate_series(0, 9999) n",
        "INSERT INTO members (team_id, user_id) SELECT 'm' || ((n * 7 + n / 50000) % 10000), 'user ' || n % 50000 FROM generate_series(0, 999999) n",
        "INSERT INTO notes (note_id, team_id, author_id, text) SELECT 'n' || n, 'm' || n % 10000, 'user ' || n % 50000, 'open ' || n FROM generate_series(0, 999999) n",
        "INSERT INTO grants (note_id, user_id) SELECT 'n' || n, 'user ' || n % 50000 FROM generate_series(0, 999999) n",
        "ANALYZE",
    ] {
        plain_sql(store.pool(), sql.into()).await;
    }
    for role in ["own", "granted", "team"] {
        for selection in [
            "{ notes(limit: 20) { note_id text } }",
            "{ notes { note_id text } }",
            "{ notes(limit: 20, order_by: [{ text: desc }]) { note_id team { name members(limit: 5) { user_id } } } }",
        ] {
            let mut reads = Vec::new();
            for user in 0..100 {
                let user = session(role, &format!("user {user}"), 0);
                reads.push(compiled_alone(&engine, user, selection).await);
            }
            let mut told = Vec::new();
            for together in [1, 100] {
                let (mut took, mut plain) = (Vec::new(), Vec::new());
                for _ in 0..rounds(15) {
                    let of = |read: &Arc<Shared<PlanRead>>| (Arc::clone(read), RequestedLiveResume::Absent);
                    let some: Vec<_> = reads[..together].iter().map(of).collect();
                    let some: Vec<_> = some.iter().map(|(read, resume)| (&read.read, resume.clone())).collect();
                    let begun = std::time::Instant::now();
                    PlanRead::execute(&some).await.unwrap();
                    took.push(millis(begun));
                    if together == 1 {
                        let begun = std::time::Instant::now();
                        plainly(&reads[0].read).await;
                        plain.push(millis(begun));
                    }
                }
                told.push(format!("{together}: {} ms", summary(took)));
                if together == 1 {
                    told.push(format!("as a query {} ms", summary(plain)));
                }
            }
            let plan = &reads[0].read.plan;
            println!("{role:8} {}, {} bytes: {selection}", told.join(", "), plan.sql.len());
        }
    }
}

// ---- Who commits ----------------------------------------------------------------

/// How long it takes to open a read, and to publish a commit of so many notes: whoever
/// commits waits for that, and everybody who would publish or look meanwhile.
async fn how_long_it_takes_to_publish<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
    engine: GraphqlEngine,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    for sql in big_team(1_000) {
        plain_sql(pool, sql).await;
    }
    let mut readers = Vec::new();
    for role in ["own", "author_like", "granted", "team"] {
        let begun = std::time::Instant::now();
        for user in 0..200 {
            let user = session(role, &format!("user {user}"), 0);
            readers.push(Reader::open(&engine, user, NOTES).await);
        }
        println!("{role:12} {:.2} ms to open a read", millis(begun) / 200.0);
        for rows in [1, 100, 1_000, 10_000] {
            let mut took = Vec::new();
            for _ in 0..rounds(5) {
                let notes = (0..rows).map(|at| note(&format!("n{at}"), "none", "-", "closed"));
                let change = commit(store, &mut heard, notes.collect()).await;
                let begun = std::time::Instant::now();
                engine.change_hub().publish(change);
                took.push(millis(begun));
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            println!("{role:12} {rows:6} notes: {} ms to publish", summary(took));
        }
        readers.clear();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn how_long_it_takes_to_publish_on_sqlite() {
    let (_file, store, engine) = teams_on_sqlite().await;
    let heard = from_here(store.read_model_changes()).await;
    how_long_it_takes_to_publish(store.pool(), &store, heard, engine).await;
}

/// How many statements bring a note to so many members who all read, and how long these
/// are. There is one connection, so they wait for company.
#[tokio::test]
#[ignore = "a measurement"]
async fn how_many_statements_bring_a_note_to_a_team_that_reads() {
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&teams_registry())
        .await
        .unwrap();
    let mut heard = store.read_model_changes();
    let engine = teams_engine(pool.clone());
    let size = sizes(&[1_000])[0];
    for sql in big_team(size) {
        plain_sql(&pool, sql).await;
    }
    let mut readers = Vec::new();
    for user in 1..=size {
        let user = session("team", &format!("user {user}"), 0);
        readers.push(Reader::open(&engine, user, NOTES).await);
    }
    for id in ["n1", "n2", "n3"] {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let new = vec![note(id, &format!("m{size}"), "-", "x")];
        let change = commit(&store, &mut heard, new).await;
        let all_came = async {
            engine.change_hub().publish(change);
            for reader in &mut readers {
                reader.stream.next().await.unwrap();
            }
        };
        let ((), ran) = statements(&pool, all_came).await;
        let (asked, ran): (Vec<_>, Vec<_>) = ran.iter().partition(|sql| sql.contains(") asked, "));
        let bytes: usize = ran.iter().map(|sql| sql.len()).sum();
        println!(
            "{id}: {size} members, {} questions, {} statements of {bytes} bytes in all",
            asked.len(),
            ran.len()
        );
    }
}

// ---- Values that JSON does not hold ---------------------------------------------

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("sheets")]
struct Sheet {
    #[id("sheet_id")]
    sheet_id: String,
    owner_id: String,
    #[readmodel(jsonb)]
    doc: Option<Json>,
    share: f64,
}

/// A JSON `null` is not NULL, and infinity is more than 5: the one comparison of each
/// policy denies the row, to its owner as well. So nobody executes for it, whether
/// this process wrote it or the feed brought it.
#[tokio::test]
async fn a_row_denied_by_a_value_that_json_cannot_hold_wakes_nobody() {
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    let mut registry = TableSchemaRegistry::new();
    registry.register_schema(Sheet::schema().clone()).unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    let all = || read().all_columns();
    let own = || col("owner_id").eq(claim("x-user-id"));
    let sheets = ModelPermissions::new()
        .grant("blank", all().rows(col("doc").is_null(true)))
        .grant("own_blank", all().rows(own().and(col("doc").is_null(true))))
        .grant("low", all().rows(col("share").lte(5.0)))
        .grant("own_low", all().rows(own().and(col("share").lte(5.0))));
    let roles = ["blank", "own_blank", "low", "own_low"];
    let engine = GraphqlEngine::builder(pool.clone())
        .identity(IdentityConfig::dev_headers())
        .roles(&roles)
        .model::<Sheet>(sheets)
        .statement_timeout(PATIENCE)
        .change_stream(broadcast::channel(1).1)
        .build()
        .unwrap();
    let mut heard = store.read_model_changes();
    let sheet = |id: &str, doc: RowValue, share: f64| {
        let TableMutation::UpsertRow(mut row) =
            put::<Sheet>(1, &[("sheet_id", id), ("owner_id", "ann")])
        else {
            unreachable!()
        };
        row.values.insert("doc", doc);
        row.values.insert("share", RowValue::F64(share));
        TableMutation::UpsertRow(row)
    };
    let mut woken = Vec::new();
    for role in roles {
        let (doc, share) = match role {
            "blank" | "own_blank" => (RowValue::Json(Json::Null), 1.0),
            _ => (RowValue::Null, f64::INFINITY),
        };
        let reader = Reader::open(&engine, session(role, "ann", 0), "{ sheets { sheet_id } }");
        let mut readers = vec![reader.await];
        for fed in [false, true] {
            for round in 0..3 {
                let denied = sheet(&format!("{role} {fed} {round}"), doc.clone(), share);
                let mut change = commit(&store, &mut heard, vec![denied]).await;
                if fed {
                    let entry = serde_json::to_string(&change).unwrap();
                    change = serde_json::from_str(&entry).unwrap();
                }
                let published = async { engine.change_hub().publish(change) };
                let ((), ran) = statements(&pool, settle(&engine, 1, published)).await;
                let asked = ran.iter().filter(|sql| sql.contains(") asked, ")).count();
                woken.push((role, fed, asked, ran.len() - asked));
                assert_eq!(frames(&mut readers).len(), 0);
            }
        }
        drop(readers);
        while engine.live_producer_count() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    println!("(role, from the feed, questions, executions): {woken:?}");
    assert!(
        woken.iter().all(|(.., executed)| *executed == 0),
        "{woken:?}"
    );
}

// ---- An origin that users reach -------------------------------------------------

/// What an origin tells its gateway says when a table of the query was written, whoever
/// may see the row. Who reaches the origin without one may ask for it as well.
#[tokio::test]
#[ignore = "review finding, older than #685: an origin with `gateway_versions` tells anyone of each commit to a table"]
async fn a_client_is_not_told_the_version_of_a_table() {
    use crate::command_dispatch::VerifiedPrincipal;
    use crate::graphql::delivery::GatewayVersionStore;
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&teams_registry())
        .await
        .unwrap();
    let pool: GraphqlPool = store.pool().clone().into();
    let tables = ["notes".to_owned()];
    let versions = GatewayVersionStore::install(&pool, "teams", tables).await;
    let own = read()
        .all_columns()
        .rows(col("author_id").eq(claim("x-user-id")));
    let engine = GraphqlEngine::builder(pool)
        .identity(IdentityConfig::dev_headers())
        .roles(&["own"])
        .model::<Note>(ModelPermissions::new().grant("own", own))
        .service_id("teams")
        .protocol_token_key([7; 32])
        .gateway_versions(versions.unwrap())
        .build()
        .unwrap();
    let told = async |action: &str| {
        let request = json!({"query": "{ notes { note_id } }",
            "extensions": {"gatewayDelivery": {"action": action}}});
        let request: async_graphql::Request = serde_json::from_value(request).unwrap();
        let who = |text: &str| text.to_owned();
        let until = Some(u64::MAX);
        let ann = VerifiedPrincipal::oidc(who("issuer"), who("ann"), vec![], vec![], until);
        let answer = engine
            .execute(&session("own", "ann", 0), request.data(ann))
            .await;
        let answer = serde_json::to_value(answer).unwrap();
        let delivery = &answer["extensions"]["gatewayDelivery"];
        let validator = delivery["admission"].get("validator");
        validator.unwrap_or(&delivery["validator"]).clone()
    };
    let actions = ["validate", "snapshot"];
    let mut before = Vec::new();
    for action in actions {
        before.push(told(action).await);
        let again = told(action).await;
        assert_eq!(Some(&again), before.last(), "nothing was written");
    }
    write_to(&store, vec![note("b1", "-", "ben", "not for Ann")]).await;
    let mut changed = Vec::new();
    for (action, before) in actions.into_iter().zip(before) {
        if told(action).await != before {
            changed.push(action);
        }
    }
    assert!(
        changed.is_empty(),
        "Ben wrote a note, and Ann is told by {changed:?}"
    );
}

// ---- Work for others ------------------------------------------------------------

/// As notes, in a table of their own.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("memos")]
struct Memo {
    #[id("memo_id")]
    memo_id: String,
    #[index]
    author_id: String,
    text: String,
}

/// Ben has so many reads of his notes open and as many of his memos. He writes a note
/// or a memo, and up to 6 ms later Ann writes a note of hers, both by `writer`: the
/// process of the engine, which tells it at once, or another, which it hears of later.
/// How well the time of her frame tells which he wrote: 0.50 is not at all. Her read
/// has the SQL of his reads of notes, or SQL of its own.
async fn what_work_for_ben_tells(
    engine: GraphqlEngine,
    writer: &impl ReadModelWritePlanStore,
    (role, of_ben, same_sql): (&'static str, usize, bool),
) {
    let notes = |text: &str, columns: &str| {
        let filter = format!("where: {{ text: {{ _neq: \"{text}\" }} }}");
        &*format!("{{ notes({filter}) {{ {columns} }} }}").leak()
    };
    let mut tasks = tokio::task::JoinSet::new();
    for number in 0..of_ben {
        let memos =
            format!("{{ memos(where: {{ text: {{ _neq: \"{number}\" }} }}) {{ memo_id text }} }}");
        for selection in [notes(&number.to_string(), "note_id text"), &*memos.leak()] {
            let mut ben = Reader::open(&engine, session(role, "ben", 0), selection).await;
            tasks.spawn(async move { while ben.stream.next().await.is_some() {} });
        }
    }
    let hers = notes(
        "none",
        if same_sql {
            "note_id text"
        } else {
            "text note_id"
        },
    );
    let mut ann = Reader::open(&engine, session(role, "ann", 0), hers).await;
    let mut dice = dice(seed());
    let mut took = [Vec::new(), Vec::new()];
    for round in 0..2 * rounds(150) {
        tokio::time::sleep(Duration::from_micros(200_000 + dice.below(60_000))).await;
        let text = format!("open {round}");
        let of_notes = dice.below(2);
        let of_ben = match of_notes {
            1 => note("b1", "-", "ben", &text),
            _ => put::<Memo>(
                1,
                &[("memo_id", "b1"), ("author_id", "ben"), ("text", &text)],
            ),
        };
        write_to(writer, vec![of_ben]).await;
        tokio::time::sleep(Duration::from_micros(dice.below(6_000))).await;
        write_to(writer, vec![note("a1", "-", "ann", &text)]).await;
        let begun = std::time::Instant::now();
        let frame = tokio::time::timeout(Duration::from_secs(10), ann.stream.next()).await;
        data(frame.expect("she sees it").unwrap());
        took[of_notes as usize].push(millis(begun));
    }
    let [memos, notes] = &took;
    println!(
        "{role:11} {of_ben:2} reads of Ben's, {}: {:.2} ({} ms after a note of his, {} after a memo; {}/{})",
        if same_sql { "her SQL is his" } else { "her SQL is hers" },
        above(notes, memos),
        middle(notes.clone()),
        middle(memos.clone()),
        notes.len(),
        memos.len(),
    );
}

fn notes_and_memos(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngine {
    fn of_their_own<M>() -> ModelPermissions<M> {
        let own = || col("author_id").eq(claim("x-user-id"));
        let all = || read().all_columns();
        ModelPermissions::new()
            .grant("own", all().rows(own()))
            .grant(
                "author_like",
                all().rows(own().and(col("text").like("open%"))),
            )
    }
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&["own", "author_like"])
        .model::<Note>(of_their_own())
        .model::<Memo>(of_their_own())
        .statement_timeout(PATIENCE)
        .change_stream(changes)
        .build()
        .unwrap()
}

fn with_memos() -> TableSchemaRegistry {
    let mut registry = teams_registry();
    registry.register_schema(Memo::schema().clone()).unwrap();
    registry
}

/// Which of the measurements to make: `own 33 same`, or all.
fn works() -> Vec<(&'static str, usize, bool)> {
    let all = [
        ("own", 33, true),
        ("own", 33, false),
        ("own", 5, true),
        ("author_like", 33, true),
        ("author_like", 33, false),
    ];
    let only = std::env::var("REVIEW_WORK").unwrap_or_default();
    let name = |(role, of_ben, same): &(&str, usize, bool)| {
        format!("{role} {of_ben} {}", if *same { "same" } else { "other" })
    };
    all.into_iter()
        .filter(|work| name(work).contains(&only))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_work_for_another_reader_tells_on_sqlite() {
    for work in works() {
        let file = File::new();
        let here = crate::SqliteRepository::connect_and_migrate(&file.url())
            .await
            .unwrap();
        let there = crate::SqliteRepository::connect(&file.url()).await.unwrap();
        here.bootstrap_table_schema_for_dev(&with_memos())
            .await
            .unwrap();
        let changes = from_here(here.read_model_changes()).await;
        let engine = notes_and_memos(here.pool().clone(), changes);
        if std::env::var_os("REVIEW_THERE").is_some() {
            print!("written by another process: ");
            what_work_for_ben_tells(engine, &there, work).await;
        } else {
            print!("written by this process: ");
            what_work_for_ben_tells(engine, &here, work).await;
        }
    }
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_work_for_another_reader_tells_on_postgres() {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    for work in works() {
        let variable = "DISTRIBUTED_TEST_POSTGRES_URL";
        let schema = postgres_test_schema(variable, "work for others", "live_work");
        let Some((_schema, url)) = schema.await else {
            return;
        };
        let connect = || {
            sqlx::postgres::PgPoolOptions::new()
                .max_connections(20)
                .connect(&url)
        };
        let pool = connect().await.unwrap();
        crate::PostgresRepository::migrate_pool(&pool)
            .await
            .unwrap();
        let here = crate::PostgresRepository::new(pool.clone());
        let there = crate::PostgresRepository::new(connect().await.unwrap());
        here.bootstrap_table_schema_for_dev(&with_memos())
            .await
            .unwrap();
        let changes = from_here(here.read_model_changes()).await;
        let engine = notes_and_memos(pool, changes);
        if std::env::var_os("REVIEW_THERE").is_some() {
            print!("written by another process: ");
            what_work_for_ben_tells(engine, &there, work).await;
        } else {
            print!("written by this process: ");
            what_work_for_ben_tells(engine, &here, work).await;
        }
    }
}

/// As [`what_work_for_ben_tells`], with so many ms from his commit to hers, as the
/// engine hears of them. His work is the same either way; what differs is what it
/// shares with hers.
async fn what_is_shared_with_ben<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    mut heard: broadcast::Receiver<ReadModelChange>,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
    GraphqlPool: From<sqlx::Pool<DB>>,
{
    let of_ben: usize = std::env::var("REVIEW_OF_BEN").map_or(33, |of| of.parse().unwrap());
    let notes = |text: &str, columns: &str| {
        let filter = format!("where: {{ text: {{ _neq: \"{text}\" }} }}");
        &*format!("{{ notes({filter}) {{ {columns} }} }}").leak()
    };
    for role in ["own", "author_like"] {
        for same_sql in [true, false] {
            // What is committed, this test publishes itself.
            let engine = notes_and_memos(pool.clone(), broadcast::channel(1).1);
            let mut tasks = tokio::task::JoinSet::new();
            for number in 0..of_ben {
                let filter = format!("where: {{ text: {{ _neq: \"{number}\" }} }}");
                let memos = format!("{{ memos({filter}) {{ memo_id text }} }}");
                let notes = notes(&number.to_string(), "note_id text");
                for selection in [notes, &*memos.leak()] {
                    let ben = session(role, "ben", 0);
                    let mut ben = Reader::open(&engine, ben, selection).await;
                    tasks.spawn(async move { while ben.stream.next().await.is_some() {} });
                }
            }
            let hers = if same_sql {
                "note_id text"
            } else {
                "text note_id"
            };
            let ann = session(role, "ann", 0);
            let mut ann = Reader::open(&engine, ann, notes("none", hers)).await;
            let mut dice = dice(seed());
            for gap in [0, 500, 1_000, 2_000, 4_000] {
                let mut took = [Vec::new(), Vec::new()];
                for round in 0..2 * rounds(100) {
                    tokio::time::sleep(Duration::from_micros(130_000 + dice.below(50_000))).await;
                    let text = format!("open {gap} {round}");
                    let of_notes = dice.below(2);
                    let of_ben = match of_notes {
                        1 => note("b1", "-", "ben", &text),
                        _ => {
                            let memo = [("memo_id", "b1"), ("author_id", "ben"), ("text", &text)];
                            put::<Memo>(1, &memo)
                        }
                    };
                    let of_ben = commit(store, &mut heard, vec![of_ben]).await;
                    let hers = vec![note("a1", "-", "ann", &text)];
                    let hers = commit(store, &mut heard, hers).await;
                    let begun = std::time::Instant::now();
                    engine.change_hub().publish(of_ben);
                    while begun.elapsed() < Duration::from_micros(gap) {
                        tokio::task::yield_now().await;
                    }
                    let begun = std::time::Instant::now();
                    engine.change_hub().publish(hers);
                    let frame = tokio::time::timeout(Duration::from_secs(10), ann.stream.next());
                    data(frame.await.expect("she sees it").unwrap());
                    took[of_notes as usize].push(millis(begun));
                }
                let [memos, notes] = &took;
                println!(
                    "{role:11} {of_ben} reads, {}, {:.1} ms apart: {:.2} ({} ms after a note of his, {} after a memo)",
                    if same_sql { "the same SQL " } else { "SQL of hers  " },
                    gap as f64 / 1e3,
                    above(notes, memos),
                    middle(notes.clone()),
                    middle(memos.clone()),
                );
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_is_shared_with_the_reads_of_another_on_sqlite() {
    let file = File::new();
    let store = crate::SqliteRepository::connect_and_migrate(&file.url())
        .await
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&with_memos())
        .await
        .unwrap();
    let heard = from_here(store.read_model_changes()).await;
    what_is_shared_with_ben(store.pool(), &store, heard).await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement"]
async fn what_is_shared_with_the_reads_of_another_on_postgres() {
    use crate::sqlx_repo::postgres_test_schema::postgres_test_schema;
    let variable = "DISTRIBUTED_TEST_POSTGRES_URL";
    let schema = postgres_test_schema(variable, "what is shared", "live_shared");
    let Some((_schema, url)) = schema.await else {
        return;
    };
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(20)
        .connect(&url)
        .await
        .unwrap();
    crate::PostgresRepository::migrate_pool(&pool)
        .await
        .unwrap();
    let store = crate::PostgresRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&with_memos())
        .await
        .unwrap();
    let heard = from_here(store.read_model_changes()).await;
    what_is_shared_with_ben(&pool, &store, heard).await;
}
