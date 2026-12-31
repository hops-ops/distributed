//! Live reads that differ only in who asks: one execution for all of them, and
//! for each the evidence in tokens of their own.

use super::*;
use crate::command_dispatch::VerifiedPrincipal;
use crate::graphql::query_protocol::QueryProjectorRuntime;
use crate::projection_protocol::{
    InputOrder, ProjectionCommitBatch, ProjectionGeneration, ProjectionInputFingerprint,
    ProjectionProtocolInspect, ProjectionRecordExpectation, ProjectionRecordMutation,
    RecordTransition, TrustedProjectionInput,
};

/// An engine whose notes are written by a projector.
async fn causal_engine(
    store: &impl ProjectionProtocolStore,
    builder: GraphqlEngineBuilder,
) -> GraphqlEngine {
    let projector = SurfaceProjector::new("notes")
        .facts(["note.written"])
        .models(["LiveNotes"]);
    let engine = builder
        .service_id("live-notes")
        .protocol_token_key([7; 32])
        .client_projectors([projector])
        .build()
        .unwrap();
    let ownership = ProjectionModelOwnership::new("LiveNotes", TABLE).unwrap();
    store
        .register_projection_models(notes(&engine).codec.topology(), &[ownership])
        .await
        .unwrap();
    engine
}

fn notes(engine: &GraphqlEngine) -> Arc<QueryProjectorRuntime> {
    let surface = &engine.inner.role_surfaces["admin"];
    let owner = engine
        .inner
        .query_protocol
        .visible_model_owner(surface, "LiveNotes");
    owner.unwrap()
}

/// Write `mutation`, an upsert, as the projector of the notes does.
async fn project(
    store: &(impl ProjectionProtocolInspect),
    engine: &GraphqlEngine,
    mutation: TableMutation,
) {
    let TableMutation::UpsertRow(row) = &mutation else {
        unreachable!("a note is written");
    };
    let owner = notes(engine);
    let partition = owner.static_partition.clone().unwrap();
    let scope = owner
        .codec
        .encode_row_scope_in_partition("LiveNotes", partition.clone(), &row.key)
        .unwrap();
    let last = store.projection_record(&scope).await.unwrap();
    let last = last.map_or(ProjectionRecordExpectation::Missing, |last| {
        ProjectionRecordExpectation::Exact(last.revision)
    });
    let fact = uuid::Uuid::now_v7().to_string();
    let input = TrustedProjectionInput::mint(
        owner.codec.topology().clone(),
        partition,
        None,
        ProjectionInputFingerprint::of_input(fact.as_bytes(), &fact),
        &fact,
        &fact,
        ProjectionGeneration::initial(),
    );
    let mutation =
        ProjectionRecordMutation::new(scope, mutation, last, RecordTransition::Upsert).unwrap();
    let batch = ProjectionCommitBatch {
        input: input.unwrap(),
        order: InputOrder::Stream,
        ownership: vec![ProjectionModelOwnership::new("LiveNotes", TABLE).unwrap()],
        mutations: vec![mutation],
        observations: Vec::new(),
    };
    store.commit_projection(batch).await.unwrap();
}

/// How many live reads each of the `statements` executes that a commit cost.
/// With the first that reads the table the projector asks for its row's version.
fn results(statements: &[String]) -> Vec<usize> {
    selects(statements).split_off(1)
}

/// Somebody signed in who follows the notes, and the last frame they got.
struct SignedIn {
    session: Session,
    principal: VerifiedPrincipal,
    stream: BoxStream<'static, async_graphql::Response>,
    frame: Json,
}

fn wire(response: async_graphql::Response) -> Json {
    assert!(response.errors.is_empty(), "{:?}", response.errors);
    serde_json::to_value(response).unwrap()
}

impl SignedIn {
    async fn open(engine: &GraphqlEngine, session: Session) -> Self {
        let principal = VerifiedPrincipal::internal(session.user_id().unwrap()).unwrap();
        let request = async_graphql::Request::new(format!("subscription {NOTES}"));
        let mut stream = engine
            .execute_stream(&session, request.data(principal.clone()))
            .boxed();
        let frame = wire(stream.next().await.unwrap());
        Self {
            session,
            principal,
            stream,
            frame,
        }
    }

    /// `count` users in `role`, told apart by nothing that its policy reads
    /// unless it reads who they are.
    async fn open_all(engine: &GraphqlEngine, role: &str, count: usize) -> Vec<Self> {
        let open = (0..count).map(|user| session(role, &user_id(user), 5));
        let open = open.map(|session| Self::open(engine, session));
        futures_util::future::join_all(open).await
    }

    /// Take the frame that is ready, if there is one.
    fn next(&mut self) -> bool {
        let next = tokio::task::unconstrained(self.stream.next()).now_or_never();
        let Some(response) = next else {
            return false;
        };
        self.frame = wire(response.expect("the subscription goes on"));
        true
    }

    /// The last frame is what a query of the same person says now, in the same
    /// tokens.
    async fn agrees_with_their_query(&self, engine: &GraphqlEngine) {
        let query = async_graphql::Request::new(format!("query {NOTES}"));
        let query = query.data(self.principal.clone());
        let query = wire(engine.execute(&self.session, query).await);
        let says = |answer: &Json| {
            let mut answer = answer.clone();
            let snapshot = answer["extensions"]["distributed"]["snapshot"].take();
            let mut evidence = snapshot.clone();
            // What a frame replays is news to nobody who asks only now.
            evidence["observations"].take();
            (answer["data"].take(), evidence)
        };
        assert_eq!(says(&self.frame), says(&query), "{:?}", self.session);
    }

    fn tokens(&self) -> [&str; 2] {
        let snapshot = &self.frame["extensions"]["distributed"]["snapshot"];
        [
            &snapshot["scopeToken"],
            &snapshot["records"][0]["scopeToken"],
        ]
        .map(|token| token.as_str().unwrap())
    }
}

fn user_id(user: usize) -> String {
    format!("user-{user}")
}

/// One changed row costs one execution however many people watch it through one
/// read, and each of them gets the frame that is theirs. People whose own rows
/// they watch cost what they did.
async fn a_change_costs_one_execution_whoever_watches<DB>(
    pool: &sqlx::Pool<DB>,
    store: &(impl ProjectionProtocolInspect),
    builder: GraphqlEngineBuilder,
    counts: &[usize],
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    let engine = causal_engine(store, builder).await;
    let note = |body: &str| write("n", Some("user-1"), 1, true, body);
    project(store, &engine, note("first")).await;
    for (turn, &count) in counts.iter().enumerate() {
        // No policy, so that its frames can be resumed; a claim they all have
        // in common; who they are.
        for (role, producers, watching) in [
            ("admin", 1, count),
            ("junior", 1, count),
            ("owner", count, 1),
        ] {
            let mut readers = SignedIn::open_all(&engine, role, count).await;
            assert_eq!(engine.live_producer_count(), producers, "{role}");
            let write = project(store, &engine, note(&format!("{role} {turn}")));
            let ((), ran) = statements(pool, settle(&engine, 1, write)).await;
            assert_eq!(results(&ran), [1], "{count} readers as {role}: {ran:#?}");

            let got: Vec<_> = readers.iter_mut().map(SignedIn::next).collect();
            assert_eq!(got.iter().filter(|got| **got).count(), watching, "{role}");
            assert!(got[1], "the owner of the note is among them");
            let (mut snapshots, mut records) = (BTreeSet::new(), BTreeSet::new());
            for (reader, _) in readers.iter().zip(got).filter(|(_, got)| *got) {
                let shows = json!([{ "note_id": "n", "body": format!("{role} {turn}") }]);
                assert_eq!(reader.frame["data"][TABLE], shows);
                let [snapshot, record] = reader.tokens();
                snapshots.insert(snapshot);
                records.insert(record);
            }
            let tokens = [snapshots.len(), records.len()];
            assert_eq!(tokens, [watching; 2], "nobody has the tokens of another");
            for reader in readers.iter().step_by(count.div_ceil(50)) {
                reader.agrees_with_their_query(&engine).await;
            }
            drop(readers);
            while engine.live_producer_count() > 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        }
    }
}

/// One person in two tabs, nobody in particular twice, and somebody alone. What
/// a frame says is issued once to the two who have one scope and is gone when
/// both have it; what is issued to the last is not kept for anybody.
async fn a_frame_is_issued_once_to_those_of_one_scope(
    store: &(impl ProjectionProtocolInspect),
    builder: GraphqlEngineBuilder,
) {
    let engine = causal_engine(store, builder).await;
    let note = |body: &str| write("n", Some("user-1"), 1, true, body);
    project(store, &engine, note("first")).await;
    let mut streams = Vec::new();
    for who in [
        Some("two tabs"),
        Some("two tabs"),
        None,
        None,
        Some("alone"),
    ] {
        let request = async_graphql::Request::new(format!("subscription {NOTES}"));
        let request = match who {
            Some(who) => request.data(VerifiedPrincipal::internal(who).unwrap()),
            None => request,
        };
        let stream = engine.execute_stream(&session("admin", "user-1", 5), request);
        let mut stream = stream.boxed();
        wire(stream.next().await.unwrap());
        streams.push(stream);
    }
    let mut frames = {
        let entries = lock(&engine.inner.live.plans.entries);
        assert_eq!(entries.len(), 1, "one read");
        let frames = entries.values().next().unwrap().frames.upgrade();
        frames.unwrap().subscribe()
    };
    project(store, &engine, note("second")).await;
    let published = tokio::time::timeout(PATIENCE, frames.recv()).await;
    let published = published.unwrap().unwrap();
    let evidence = published.result.as_ref().ok().unwrap().meta.as_ref();
    let mut got = Vec::new();
    for (stream, kept) in streams.iter_mut().zip([1, 0, 1, 0, 0]) {
        got.push(wire(stream.next().await.unwrap()));
        assert_eq!(evidence.unwrap().scopes_kept(), kept);
    }
    assert_eq!((&got[0], &got[2]), (&got[1], &got[3]));
    let scope = |frame: &Json| {
        let scope = &frame["extensions"]["distributed"]["snapshot"]["scopeToken"];
        scope.as_str().unwrap().to_owned()
    };
    let scopes: BTreeSet<_> = got.iter().map(scope).collect();
    assert_eq!(scopes.len(), 3);
}

/// How long after a commit each of `LIVE_WATCHERS` people who watch the row it
/// changes has its frame, and what it costs the database.
async fn measure<DB>(
    pool: &sqlx::Pool<DB>,
    store: &(impl ProjectionProtocolInspect),
    builder: GraphqlEngineBuilder,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    const COMMITS: usize = 3;
    let watchers = std::env::var("LIVE_WATCHERS").map_or(5_000, |count| count.parse().unwrap());
    let engine = causal_engine(store, builder).await;
    let note = |body: usize| write("n", Some("user-1"), 1, true, &body.to_string());
    project(store, &engine, note(0)).await;
    let (got, mut frames) = tokio::sync::mpsc::unbounded_channel();
    for reader in SignedIn::open_all(&engine, "admin", watchers).await {
        let (mut stream, got) = (reader.stream, got.clone());
        tokio::spawn(async move {
            while let Some(response) = stream.next().await {
                assert!(response.errors.is_empty(), "{:?}", response.errors);
                got.send(Instant::now()).unwrap();
            }
        });
    }
    let producers = engine.live_producer_count();
    let (mut took, mut ran) = (Vec::new(), Vec::new());
    for commit in 1..=COMMITS {
        let ((), statements) = statements(
            pool,
            settle(&engine, 1, async {
                project(store, &engine, note(commit)).await;
                let committed = Instant::now();
                for _ in 0..watchers {
                    let got = tokio::time::timeout(PATIENCE * 10, frames.recv()).await;
                    took.push(got.unwrap().unwrap() - committed);
                }
            }),
        )
        .await;
        let results = results(&statements);
        ran.push((results.len(), results.iter().sum::<usize>()));
    }
    took.sort_unstable();
    let at = |share: usize| took[(took.len() - 1) * share / 100];
    println!(
        "{watchers} watchers, {producers} producers, (statements, reads) per commit {ran:?}, \
         commit to frame p50 {:?} p99 {:?}",
        at(50),
        at(99)
    );
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::*;
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;

    pub(super) async fn store(
        pool: &sqlx::SqlitePool,
    ) -> (crate::SqliteRepository, GraphqlEngineBuilder) {
        let store = crate::SqliteRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let builder = builder(pool.clone(), store.read_model_changes());
        (store, builder)
    }

    #[tokio::test]
    async fn people_who_ask_the_same_share_an_execution() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let (store, builder) = store(&pool).await;
        a_change_costs_one_execution_whoever_watches(&pool, &store, builder, &[2, 5_000]).await;
    }

    #[tokio::test]
    async fn those_of_one_scope_are_issued_a_frame_once() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let (store, builder) = store(&pool).await;
        a_frame_is_issued_once_to_those_of_one_scope(&store, builder).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "measurement: LIVE_WATCHERS people watch one row"]
    async fn watchers_of_one_row() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let (store, builder) = store(&pool).await;
        measure(&pool, &store, builder).await;
    }
}

#[cfg(feature = "postgres")]
mod postgres {
    use super::*;
    use crate::sqlx_repo::statement_count_tests::counted_postgres_pool;

    const DATABASE: &str = "DISTRIBUTED_TEST_POSTGRES_URL";

    async fn store(pool: &sqlx::PgPool) -> (crate::PostgresRepository, GraphqlEngineBuilder) {
        let store = crate::PostgresRepository::new(pool.clone());
        store
            .bootstrap_table_schema_for_dev(&registry())
            .await
            .unwrap();
        let changes = from_here(store.read_model_changes()).await;
        (store, builder(pool.clone(), changes))
    }

    #[tokio::test]
    async fn people_who_ask_the_same_share_an_execution() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) = counted_postgres_pool(&counting, DATABASE, "live_shared").await
        else {
            return;
        };
        let (store, builder) = store(&pool).await;
        a_change_costs_one_execution_whoever_watches(&pool, &store, builder, &[2, 5_000]).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "measurement: LIVE_WATCHERS people watch one row"]
    async fn watchers_of_one_row() {
        let counting = COUNTING.lock().await;
        let Some((_schema, pool)) =
            counted_postgres_pool(&counting, DATABASE, "live_watchers").await
        else {
            return;
        };
        let (store, builder) = store(&pool).await;
        measure(&pool, &store, builder).await;
    }
}

mod review;
