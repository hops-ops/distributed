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
                let reader = Reader::open(&engine, user, selection).await;
                reads.push(compiled(&engine, reader));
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
