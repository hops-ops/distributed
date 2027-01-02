//! Live reads over a database: which of them a commit makes execute, and
//! that what they then show is what the query shows.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::atomic::Ordering;

use futures_util::future::LocalBoxFuture;
use futures_util::{FutureExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as Json};

use super::*;
use crate::graphql::{
    claim, col, read, GraphqlEngine, GraphqlEngineBuilder, GraphqlPool, IdentityConfig,
};
use crate::graphql::{FilterExpr, ModelPermissions, SurfaceProjector};
use crate::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use crate::projection_protocol::{ProjectionModelOwnership, ProjectionProtocolStore};
use crate::read_model::{ReadModel, RelationalReadModel, RowChange};
use crate::repository::ReadModelWritePlanStore;
use crate::sqlx_repo::read_model::apply_read_model_write_plan_in_tx;
use crate::sqlx_repo::statement_count_tests::{statements, COUNTING};
use crate::table::{
    DeleteTableRowMutation, ExpectedVersion, PatchMode, PatchTableRowMutation, RowKey, RowPatch,
    RowValue, RowValues, RowWriteMode, TableMutation, TableRowMutation, TableSchemaRegistry,
    TableWritePlan,
};

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "live_notes", primary_key = ["note_id"])]
struct LiveNotes {
    #[readmodel(id)]
    note_id: String,
    #[index]
    owner_id: Option<String>,
    org: i64,
    shared: bool,
    body: String,
}

const TABLE: &str = "live_notes";
/// For a statement or a connection: what is measured is never whether a loaded
/// machine keeps up.
const PATIENCE: Duration = Duration::from_secs(120);

#[cfg(feature = "sqlite")]
mod denied;
mod feed;
mod forms;
mod pace;
mod race;
mod review;
mod shared;
mod wide;

fn registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    registry
        .register_schema(LiveNotes::schema().clone())
        .unwrap();
    registry
}

fn key(id: &str) -> RowKey {
    RowKey::new([("note_id", RowValue::String(id.into()))])
}

fn write(id: &str, owner: Option<&str>, org: i64, shared: bool, body: &str) -> TableMutation {
    let mut values = RowValues::new();
    values.insert("note_id", RowValue::String(id.into()));
    values.insert(
        "owner_id",
        owner.map_or(RowValue::Null, |owner| RowValue::String(owner.into())),
    );
    values.insert("org", RowValue::I64(org));
    values.insert("shared", RowValue::Bool(shared));
    values.insert("body", RowValue::String(body.into()));
    TableMutation::UpsertRow(TableRowMutation {
        schema: LiveNotes::schema(),
        key: key(id),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

fn owned(id: &str, owner: &str, body: &str) -> TableMutation {
    write(id, Some(owner), 0, false, body)
}

fn patch(id: &str, column: &str, value: RowValue) -> TableMutation {
    TableMutation::PatchRow(PatchTableRowMutation {
        schema: LiveNotes::schema(),
        key: key(id),
        patch: RowPatch::new().set(column, value),
        expected_version: ExpectedVersion::Any,
        mode: PatchMode::UpdateExisting,
    })
}

fn delete(id: &str) -> TableMutation {
    TableMutation::DeleteRow(DeleteTableRowMutation {
        schema: LiveNotes::schema(),
        key: key(id),
        expected_version: ExpectedVersion::Any,
    })
}

fn engine(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngine {
    builder(pool, changes).build().unwrap()
}

fn builder(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngineBuilder {
    let owner = || col("owner_id").eq(claim("x-user-id"));
    let policies: [(&'static str, FilterExpr); 3] = [
        ("owner", owner()),
        (
            "member",
            owner().or(col("shared").eq(true).and(col("org").eq(claim("x-org")))),
        ),
        ("junior", col("org").lt(claim("x-org"))),
    ];
    let permissions = policies.into_iter().fold(
        ModelPermissions::new().grant("admin", read().all_columns()),
        |permissions, (role, policy)| permissions.grant(role, read().all_columns().rows(policy)),
    );
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&["owner", "member", "junior", "admin"])
        .model::<LiveNotes>(permissions)
        .statement_timeout(PATIENCE)
        .change_stream(changes)
}

fn session(role: &str, user: &str, org: i64) -> Session {
    let mut session = Session::new();
    session.set(ROLE_KEY, role);
    session.set(USER_ID_KEY, user);
    session.set("x-org", org.to_string());
    session
}

/// One live subscription and the last result it was sent.
struct Reader {
    session: Session,
    selection: &'static str,
    stream: BoxStream<'static, async_graphql::Response>,
    shows: Json,
}

fn data(response: async_graphql::Response) -> Json {
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    response.data.into_json().unwrap()
}

impl Reader {
    async fn open(engine: &GraphqlEngine, session: Session, selection: &'static str) -> Self {
        let mut stream = engine
            .execute_stream(&session, format!("subscription {selection}").into())
            .boxed();
        let shows = data(stream.next().await.unwrap());
        Self {
            session,
            selection,
            stream,
            shows,
        }
    }

    /// Take the frame that is ready, if there is one.
    fn frame(&mut self) -> bool {
        // Thousands of readers are polled in turn by one task.
        let next = tokio::task::unconstrained(self.stream.next()).now_or_never();
        let Some(response) = next else {
            return false;
        };
        let shows = data(response.expect("the subscription goes on"));
        assert_ne!(shows, self.shows, "a frame shows something new");
        self.shows = shows;
        true
    }

    async fn query(&self, engine: &GraphqlEngine) -> Json {
        let query = format!("query {}", self.selection);
        data(engine.execute(&self.session, query.into()).await)
    }
}

/// The `changes` of a database that nobody has followed yet, from when it is:
/// the first one stands for whatever was committed before, and a test that
/// counts leaves it out.
async fn from_here(
    mut changes: broadcast::Receiver<ReadModelChange>,
) -> broadcast::Receiver<ReadModelChange> {
    assert_eq!(changes.recv().await.unwrap(), ReadModelChange::default());
    changes
}

/// A SQLite database file of its own, removed when dropped.
#[cfg(feature = "sqlite")]
struct File(std::path::PathBuf);

#[cfg(feature = "sqlite")]
impl File {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("live-{}.db", uuid::Uuid::now_v7())))
    }

    fn url(&self) -> String {
        format!("sqlite://{}?mode=rwc", self.0.display())
    }
}

#[cfg(feature = "sqlite")]
impl Drop for File {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

/// How many changes were published, once every live read has dealt with them.
fn settled(engine: &GraphqlEngine) -> Option<u64> {
    let queue = &engine.inner.live.plans.queue;
    queue.when_empty(|| lock(&engine.change_hub().engine).settled())
}

/// Publish `change`, and let no time pass until it is known whom it concerns.
async fn publish(hub: &ChangeHub, change: ReadModelChange) {
    hub.publish(change);
    let engine = Arc::clone(&hub.engine);
    // A clock that is paused stands still meanwhile.
    let known = tokio::task::spawn_blocking(move || {
        while lock(&engine).is_asking() {
            std::thread::sleep(Duration::from_micros(20));
        }
    });
    known.await.unwrap();
}

/// What `hub` offers when it publishes `change`: that, and what the database says
/// of whom it concerns.
async fn offers(hub: &ChangeHub, change: ReadModelChange) -> Vec<Arc<Offer>> {
    let changes = hub.changes();
    publish(hub, change).await;
    unseen(hub, &changes)
}

fn unseen(hub: &ChangeHub, changes: &Changes) -> Vec<Arc<Offer>> {
    std::iter::from_fn(|| lock(&hub.engine).next(changes.read)).collect()
}

/// `read`, whose last result was made from `held`, waits for a change.
fn waits(read: &PlanRead, held: &Option<HeldRows>) -> Changes {
    let changes = read.inner.change_hub.changes();
    let next = changes.next(&read.interest(held)).now_or_never();
    assert!(next.is_none(), "there is none yet");
    changes
}

/// Whether what came meanwhile wakes `read` and can alter it.
fn wakes(read: &PlanRead, held: &Option<HeldRows>, changes: &Changes) -> bool {
    let offers = unseen(&read.inner.change_hub, changes);
    offers.iter().any(|offer| read.touched_by(held, offer))
}

/// Whether `change` can alter `read`, whose last result was made from `held`.
async fn touches(read: &PlanRead, held: &Option<HeldRows>, change: &ReadModelChange) -> bool {
    let changes = waits(read, held);
    publish(&read.inner.change_hub, change.clone()).await;
    wakes(read, held, &changes)
}

/// Run `publish`, then wait until every live read has dealt with the
/// `changes` changes it published.
async fn settle<T>(engine: &GraphqlEngine, changes: u64, publish: impl Future<Output = T>) -> T {
    let before = settled(engine).expect("every read waits");
    let output = publish.await;
    let deadline = Instant::now() + Duration::from_secs(120);
    while settled(engine) != Some(before + changes) {
        assert!(Instant::now() < deadline, "the live reads do not settle");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    output
}

/// The readers `mutations` sends a frame, and the times it reads the table.
async fn commit<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    engine: &GraphqlEngine,
    readers: &mut [Reader],
    mutations: Vec<TableMutation>,
) -> (Vec<usize>, usize)
where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let plan = TableWritePlan::new(mutations);
    let (committed, ran) = statements(pool, settle(engine, 1, store.commit_write_plan(plan))).await;
    committed.unwrap();
    (frames(readers), reads(&ran))
}

fn frames(readers: &mut [Reader]) -> Vec<usize> {
    let ready = readers.iter_mut().enumerate();
    ready
        .filter_map(|(index, reader)| reader.frame().then_some(index))
        .collect()
}

fn reads(statements: &[String]) -> usize {
    selects(statements).iter().sum()
}

/// How many reads each of the `statements` that reads the table executes.
fn selects(statements: &[String]) -> Vec<usize> {
    let from = format!("FROM \"{TABLE}\"");
    let selects = statements.iter().filter(|sql| sql.starts_with("SELECT"));
    let reads = selects.map(|sql| sql.matches(&from).count());
    reads.filter(|reads| *reads > 0).collect()
}

/// The live reads that are open.
fn open_reads(engine: &GraphqlEngine) -> Vec<Arc<Shared<PlanRead>>> {
    let entries = lock(&engine.inner.live.plans.entries);
    let shared = entries.values().map(|entry| entry.shared.upgrade());
    shared.flatten().collect()
}

/// Every kind of write publishes the whole row it stored, also when it named
/// only some of the columns.
async fn a_commit_publishes_the_rows_it_stored(
    store: &impl ReadModelWritePlanStore,
    mut changes: broadcast::Receiver<ReadModelChange>,
) {
    let mut published = async |mutation| {
        let plan = TableWritePlan::new(vec![mutation]);
        store.commit_write_plan(plan).await.unwrap();
        let mut change = changes.recv().await.unwrap();
        assert_eq!(change.tables, BTreeSet::from([TABLE.to_string()]));
        let rows = change.rows.remove(TABLE).unwrap();
        let [row] = <[RowChange; 1]>::try_from(rows).unwrap();
        assert_eq!(row.key, key("n"));
        row.row
    };
    let stored = |owner, org, body| {
        let TableMutation::UpsertRow(row) = write("n", owner, org, true, body) else {
            unreachable!("`write` upserts");
        };
        Some(row.values)
    };

    let inserted = published(write("n", Some("ann"), 1, true, "first")).await;
    assert_eq!(inserted, stored(Some("ann"), 1, "first"));
    let replaced = published(write("n", None, 2, true, "second")).await;
    assert_eq!(replaced, stored(None, 2, "second"));
    let patched = published(patch("n", "body", RowValue::String("third".into()))).await;
    assert_eq!(patched, stored(None, 2, "third"));
    let TableMutation::UpsertRow(mut versioned) = write("n", Some("ben"), 2, true, "third") else {
        unreachable!("`write` upserts");
    };
    versioned.expected_version = ExpectedVersion::Exact(3);
    let updated = published(TableMutation::UpsertRow(versioned)).await;
    assert_eq!(updated, stored(Some("ben"), 2, "third"));
    assert_eq!(published(delete("n")).await, None);
    let missing = TableMutation::PatchRow(PatchTableRowMutation {
        schema: LiveNotes::schema(),
        key: key("n"),
        patch: RowPatch::new()
            .set("org", RowValue::I64(4))
            .set("shared", RowValue::Bool(true))
            .set("body", RowValue::String("fourth".into())),
        expected_version: ExpectedVersion::Any,
        mode: PatchMode::InsertMissing,
    });
    assert_eq!(published(missing).await, stored(None, 4, "fourth"));
}

const NOTES: &str = "{ live_notes { note_id body } }";

/// `count` users each watch their own note.
async fn a_commit_costs_what_it_affects<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    engine: GraphqlEngine,
    count: usize,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let user = |index: usize| format!("user-{index}");
    let note = |index: usize| format!("note-{index}");
    for start in (0..count).step_by(500) {
        let rows = start..count.min(start + 500);
        let plan = rows.map(|index| owned(&note(index), &user(index), "first"));
        let plan = TableWritePlan::new(plan.collect());
        store.commit_write_plan(plan).await.unwrap();
    }
    let mut readers = Vec::with_capacity(count);
    for index in 0..count {
        let session = session("owner", &user(index), 0);
        readers.push(Reader::open(&engine, session, NOTES).await);
    }
    assert_eq!(engine.live_producer_count(), count);
    let mut commit = async |mutations| commit(pool, store, &engine, &mut readers, mutations).await;

    let (seven, nine) = (note(7), note(9));
    let edited = commit(vec![owned(&seven, &user(7), "second")]).await;
    assert_eq!(edited, (vec![7], 1), "its owner's read alone");
    let patched = commit(vec![patch(
        &seven,
        "body",
        RowValue::String("third".into()),
    )])
    .await;
    assert_eq!(patched, (vec![7], 1), "a patch names one column");
    let added = commit(vec![owned("new", &user(9), "first")]).await;
    assert_eq!(added, (vec![9], 1));
    let stranger = commit(vec![owned("strange", "stranger", "first")]).await;
    assert_eq!(stranger, (vec![], 0), "nobody may see it");
    let given = commit(vec![owned(&seven, &user(9), "third")]).await;
    assert_eq!(given, (vec![7, 9], 2), "one loses the row, one gains it");
    let deleted = commit(vec![delete(&seven), delete(&nine)]).await;
    assert_eq!(deleted, (vec![9], 1), "seven no longer held any row");
    let unseen = commit(vec![delete("strange")]).await;
    assert_eq!(unseen, (vec![], 0));

    // A burst on one row executes its read once per interval, not per commit.
    let started = Instant::now();
    let ((), ran) = statements(
        pool,
        settle(&engine, 50, async {
            for edit in 1..=50 {
                let plan = vec![owned("new", &user(9), &format!("edit {edit}"))];
                let plan = TableWritePlan::new(plan);
                store.commit_write_plan(plan).await.unwrap();
            }
        }),
    )
    .await;
    let intervals = started.elapsed().as_millis() / ROUTED_INTERVAL.as_millis();
    assert!((1..=intervals + 2).contains(&(reads(&ran) as u128)));
    assert_eq!(frames(&mut readers), [9]);
    assert_eq!(
        readers[9].shows,
        json!({ TABLE: [{ "note_id": "new", "body": "edit 50" }] })
    );

    // What every commit cost before it was routed: all reads execute. None
    // of them finds anything that was not already sent.
    let selects = everything_executes(pool, &engine).await;
    assert!(selects < count / 8, "{selects} statements");
    assert_eq!(frames(&mut readers), [0; 0]);
    assert_eq!(readers[7].shows, json!({ TABLE: [] }));

    drop(readers);
    while engine.live_producer_count() > 0 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

/// How many statements execute every read that is open, once each.
async fn everything_executes<DB>(pool: &sqlx::Pool<DB>, engine: &GraphqlEngine) -> usize
where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let change = async {
        engine.change_hub().publish(ReadModelChange::new([TABLE]));
    };
    let ((), ran) = statements(pool, settle(engine, 1, change)).await;
    assert_eq!(reads(&ran), engine.live_producer_count());
    selects(&ran).len()
}

/// Longer than an execution may take and not be slow.
const HOLD: Duration = Duration::from_millis(600);

/// 500 reads execute while `held` holds every statement up, and once more.
async fn reads_share_statements_after_all_were_slow<DB>(
    pool: &sqlx::Pool<DB>,
    engine: GraphqlEngine,
    held: impl AsyncFnOnce(LocalBoxFuture<'_, usize>) -> usize,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let readers = (0..500).map(|user| {
        let session = session("owner", &format!("user-{user}"), 0);
        Reader::open(&engine, session, NOTES)
    });
    let _readers = futures_util::future::join_all(readers).await;
    let while_held = held(everything_executes(pool, &engine).boxed_local()).await;
    let next = everything_executes(pool, &engine).await;
    println!("{while_held} statements while they are held, then {next}");
    assert!(next < 500 / 10, "{next} statements");
}

/// Somebody else has the one connection of `pool` for [`HOLD`], again and
/// again, while `reads` execute.
async fn while_the_connection_is_taken<DB: sqlx::Database>(
    pool: &sqlx::Pool<DB>,
    reads: LocalBoxFuture<'_, usize>,
) -> usize {
    let taken = async {
        loop {
            let _taken = pool.acquire().await.unwrap();
            tokio::time::sleep(HOLD).await;
        }
    };
    tokio::select! {
        reads = reads => reads,
        () = taken => unreachable!("it goes on"),
    }
}

/// What the first reads of 32 users give, which execute as one statement.
async fn first_reads(engine: &GraphqlEngine) -> Vec<async_graphql::Response> {
    let reads = (0..32).map(|user| {
        let session = session("owner", &format!("user-{user}"), 0);
        let mut stream = engine.execute_stream(&session, format!("subscription {NOTES}").into());
        async move { stream.next().await.unwrap() }
    });
    futures_util::future::join_all(reads).await
}

/// Many readers hold one and the same causal row, by whatever name they ask
/// for it. Each executes once: did the statement they share fail, each would
/// again, and still show the row.
async fn readers_of_one_row_execute_once<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ProjectionProtocolStore,
    builder: GraphqlEngineBuilder,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let projector = SurfaceProjector::new("notes")
        .facts(["note.written"])
        .models(["LiveNotes"]);
    let engine = builder
        .service_id("live-notes")
        .protocol_token_key([7; 32])
        .client_projectors([projector])
        .live_concurrency(1)
        .build()
        .unwrap();
    let topology = engine.inner.query_protocol.topology_for_model("LiveNotes");
    let ownership = ProjectionModelOwnership::new("LiveNotes", TABLE).unwrap();
    store
        .register_projection_models(topology.unwrap(), &[ownership])
        .await
        .unwrap();
    // The store lets nobody but the projector write the table.
    const INSERT: &str = "INSERT INTO live_notes (note_id, org, shared, body) \
         VALUES ('n', 1, TRUE, 'for all')";
    sqlx::Executor::execute(pool, INSERT).await.unwrap();

    const READERS: usize = 32;
    let names = ["mine", "theirs"];
    let first_frames = async {
        let reads = (0..READERS).map(|user| {
            let session = session("member", &format!("user-{}", user / 2), 1);
            let field = format!("{}: {TABLE}", names[user % 2]);
            let document = format!("subscription {}", NOTES.replace(TABLE, &field));
            let mut stream = engine.execute_stream(&session, document.into());
            async move { data(stream.next().await.unwrap()) }
        });
        futures_util::future::join_all(reads).await
    };
    let (frames, ran) = statements(pool, first_frames).await;
    let note = json!([{ "note_id": "n", "body": "for all" }]);
    for (reader, frame) in frames.into_iter().enumerate() {
        assert_eq!(frame, json!({ names[reader % 2]: note }));
    }
    assert_eq!(reads(&ran), READERS);
    assert!(selects(&ran).len() < READERS / 2, "they execute together");
}

/// Deterministic pseudo-random commits, and the rows they leave.
struct Dice {
    state: u64,
    rows: BTreeSet<String>,
}

impl Dice {
    fn below(&mut self, sides: u64) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state % sides
    }

    fn mutation(&mut self) -> TableMutation {
        let id = format!("n{}", self.below(12));
        let owner = [None, Some("ann"), Some("ben"), Some("cat")][self.below(4) as usize];
        let org = self.below(4) as i64;
        let body = format!("body {}", self.below(5));
        match self.below(6) {
            0 => {
                self.rows.remove(&id);
                delete(&id)
            }
            1 if self.rows.contains(&id) => patch(&id, "org", RowValue::I64(org)),
            2 if self.rows.contains(&id) => patch(&id, "body", RowValue::String(body)),
            3 if self.rows.contains(&id) => {
                let owner = owner.map_or(RowValue::Null, |owner| RowValue::String(owner.into()));
                patch(&id, "owner_id", owner)
            }
            _ => {
                let shared = self.below(2) == 0;
                let mutation = write(&id, owner, org, shared, &body);
                self.rows.insert(id);
                mutation
            }
        }
    }
}

/// After each burst of random commits, every reader under every policy shows
/// exactly what its query returns.
async fn live_reads_show_what_the_query_shows(
    store: &impl ReadModelWritePlanStore,
    engine: GraphqlEngine,
) {
    let selections = [
        NOTES,
        "{ live_notes(limit: 2, order_by: [{ body: desc }]) { body org } }",
        r#"{ live_notes(where: { body: { _neq: "body 1" } }) { note_id owner_id shared } }"#,
        "{ live_notes(limit: 2, offset: 1) { note_id body } }",
    ];
    let mut readers = Vec::new();
    for role in ["owner", "member", "junior", "admin"] {
        for (user, org) in [("ann", 1), ("ben", 2), ("nobody", 3)] {
            for selection in selections {
                readers.push(Reader::open(&engine, session(role, user, org), selection).await);
            }
        }
    }
    let mut dice = Dice {
        state: 0x9e37_79b9_7f4a_7c15,
        rows: BTreeSet::new(),
    };
    let mut sent = 0;
    for _ in 0..60 {
        let burst = 1 + dice.below(3);
        let plans = (0..burst)
            .map(|_| TableWritePlan::new((0..=dice.below(2)).map(|_| dice.mutation()).collect()))
            .collect::<Vec<_>>();
        let written = format!("{plans:#?}");
        settle(&engine, burst, async {
            for plan in plans {
                store.commit_write_plan(plan).await.unwrap();
            }
        })
        .await;
        for reader in &mut readers {
            while reader.frame() {
                sent += 1;
            }
            assert_eq!(
                reader.shows,
                reader.query(&engine).await,
                "{:?} {} after {written}",
                reader.session,
                reader.selection
            );
        }
    }
    assert!(sent > 500, "only {sent} frames were sent");
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;

    #[tokio::test]
    async fn a_commit_executes_only_the_reads_it_affects() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let store = crate::SqliteRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = engine(pool.clone(), store.read_model_changes());
        a_commit_costs_what_it_affects(&pool, &store, engine, 5_000).await;
    }

    #[tokio::test]
    async fn the_wait_for_a_connection_makes_no_read_slow() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let store = crate::SqliteRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = engine(pool.clone(), store.read_model_changes());
        reads_share_statements_after_all_were_slow(&pool, engine, async |reads| {
            while_the_connection_is_taken(&pool, reads).await
        })
        .await;
    }

    #[tokio::test]
    async fn live_reads_agree_with_their_queries() {
        let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        a_commit_publishes_the_rows_it_stored(&store, store.read_model_changes()).await;
        let engine = engine(store.pool().clone(), store.read_model_changes());
        live_reads_show_what_the_query_shows(&store, engine).await;
    }

    #[tokio::test]
    async fn causal_reads_of_one_row_execute_together() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let store = crate::SqliteRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let builder = builder(pool.clone(), store.read_model_changes());
        readers_of_one_row_execute_once(&pool, &store, builder).await;
    }

    #[tokio::test]
    async fn reads_that_share_a_statement_share_its_timeout() {
        const TIMEOUT: Duration = Duration::from_secs(1);
        let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = builder(store.pool().clone(), store.read_model_changes());
        let engine = engine.statement_timeout(TIMEOUT).build().unwrap();
        let mut readers = Vec::new();
        for user in 0..32 {
            let session = session("owner", &format!("user-{user}"), 0);
            readers.push(Reader::open(&engine, session, NOTES).await);
        }
        let shared = open_reads(&engine);
        let reads = shared.iter();
        let reads: Vec<_> = reads
            .map(|shared| (&shared.read, RequestedLiveResume::Absent))
            .collect();
        assert_eq!(reads.len(), 32);

        // The execution waits for the one connection.
        let _taken = store.pool().acquire().await.unwrap();
        tokio::time::pause();
        let started = Instant::now();
        assert!(PlanRead::execute(&reads).await.is_err());
        assert!(started.elapsed() < TIMEOUT * 2);
    }

    #[tokio::test]
    async fn a_timeout_may_be_no_limit() {
        let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = builder(store.pool().clone(), store.read_model_changes());
        let engine = engine.statement_timeout(Duration::MAX).build().unwrap();
        for response in first_reads(&engine).await {
            assert_eq!(data(response), json!({ TABLE: [] }));
        }
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;

    const DATABASE: &str = "DISTRIBUTED_TEST_POSTGRES_URL";

    #[tokio::test]
    async fn a_commit_executes_only_the_reads_it_affects() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_routing_cost").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = engine(pool.clone(), from_here(store.read_model_changes()).await);
        a_commit_costs_what_it_affects(&pool, &store, engine, 500).await;
    }

    #[tokio::test]
    async fn the_wait_for_a_connection_makes_no_read_slow() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_connection_wait").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = engine(pool.clone(), from_here(store.read_model_changes()).await);
        reads_share_statements_after_all_were_slow(&pool, engine, async |reads| {
            while_the_connection_is_taken(&pool, reads).await
        })
        .await;
    }

    /// The database takes long for whatever statement reads the table, once.
    #[tokio::test]
    async fn reads_share_statements_when_the_server_is_slow_for_all() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_slow_server").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let hold = async |seconds: f64| {
            let sql = format!(
                "CREATE OR REPLACE FUNCTION held() RETURNS boolean LANGUAGE plpgsql AS $$ \
                 BEGIN \
                   IF coalesce(current_setting('live.held', true), '') = '' THEN \
                     PERFORM pg_sleep({seconds}), set_config('live.held', 'once', true); \
                   END IF; \
                   RETURN true; \
                 END $$"
            );
            let sql = sqlx::AssertSqlSafe(sql);
            sqlx::raw_sql(sql).execute(&pool).await.unwrap();
        };
        hold(0.0).await;
        const SLOW_TABLE: &str = "ALTER TABLE live_notes RENAME TO stored_notes; \
             CREATE VIEW live_notes AS SELECT * FROM stored_notes WHERE (SELECT held())";
        sqlx::raw_sql(SLOW_TABLE).execute(&pool).await.unwrap();
        let engine = engine(pool.clone(), from_here(store.read_model_changes()).await);
        reads_share_statements_after_all_were_slow(&pool, engine, async |reads| {
            hold(HOLD.as_secs_f64()).await;
            let while_held = reads.await;
            hold(0.0).await;
            while_held
        })
        .await;
    }

    /// 32 reads of one statement, and the database takes long for the note
    /// that one of them shows.
    #[tokio::test]
    async fn a_read_that_the_database_takes_long_for_ends_up_alone() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_slow_read").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let plan = TableWritePlan::new(vec![owned("n", "user-7", "slow")]);
        store.commit_write_plan(plan).await.unwrap();
        let engine = engine(pool.clone(), from_here(store.read_model_changes()).await);
        let mut readers = Vec::new();
        for user in 0..32 {
            let session = session("owner", &format!("user-{user}"), 0);
            readers.push(Reader::open(&engine, session, NOTES).await);
        }
        // A function that costs more than a comparison is called after it.
        const SLOW_NOTES: &str = "CREATE FUNCTION slow() RETURNS boolean LANGUAGE plpgsql \
               COST 100000 AS $$ BEGIN PERFORM pg_sleep(0.6); RETURN true; END $$; \
             ALTER TABLE live_notes RENAME TO stored_notes; \
             CREATE VIEW live_notes AS SELECT * FROM stored_notes WHERE slow()";
        sqlx::raw_sql(SLOW_NOTES).execute(&pool).await.unwrap();
        let slow = BindValue::Text("user-7".into());
        let slow = open_reads(&engine)
            .into_iter()
            .find(|shared| shared.read.plan.binds.contains(&slow))
            .unwrap();
        // Five, when the machine is not slow for the others as well.
        let mut rounds = 0;
        while slow.company.load(Ordering::Relaxed) > 1 {
            assert!(rounds < 30, "it still has company");
            everything_executes(&pool, &engine).await;
            rounds += 1;
        }
        println!("alone after {rounds} rounds");
    }

    #[tokio::test]
    async fn live_reads_agree_with_their_queries() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_routing_frames").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let changes = from_here(store.read_model_changes()).await;
        let followed = changes.resubscribe();
        a_commit_publishes_the_rows_it_stored(&store, changes).await;
        let engine = engine(pool.clone(), followed.resubscribe());
        live_reads_show_what_the_query_shows(&store, engine).await;
    }

    #[tokio::test]
    async fn causal_reads_of_one_row_execute_together() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_causal_together").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let changes = from_here(store.read_model_changes()).await;
        let builder = builder(pool.clone(), changes);
        readers_of_one_row_execute_once(&pool, &store, builder).await;
    }

    #[tokio::test]
    async fn a_timeout_may_be_no_limit() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_no_timeout").await
        else {
            return;
        };
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let engine = builder(pool.clone(), store.read_model_changes());
        let engine = engine.statement_timeout(Duration::MAX).build().unwrap();
        for response in first_reads(&engine).await {
            assert_eq!(data(response), json!({ TABLE: [] }));
        }
    }
}
