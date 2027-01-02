//! Live queries against an oracle: a fresh one-shot query.
//!
//! Each seed makes a small schema, roles with row and column policies,
//! subscribers with different claims, and a stream of commits through the
//! read-model commit path. A second repository makes about half of them, as
//! another process would: the engine hears of those only from the change feed
//! in the database. It uses only the engine's public surface
//! (`execute`, `execute_stream`, the change stream), so it holds for any way
//! of computing frames. Three promises are checked:
//!
//! - **Equivalence:** once a commit settles, each subscriber's latest frame
//!   is what the same document returns as a one-shot query. Every frame before
//!   that is the answer at one of the commits since the previous frame, in
//!   commit order; a frame no commit explains is torn or stale.
//! - **Permission:** every frame holds only rows and columns that
//!   [`model`], which shares no code with the engine, lets that role see.
//!   This is the trust boundary the file exists for. Every subscriber is a
//!   person of its own, also where several share one read, and no frame has a
//!   token that another person was sent.
//! - **Silence:** a commit that leaves a subscriber's answer as it was sends
//!   that subscriber nothing.
//!
//! With the causal protocol the answer is more than its data: [`Answer`] says
//! what else a frame may bring. A role that a row policy restricts hears of
//! nothing outside its rows. A role that reads every table whole may also get
//! a frame that only moves its position, for a commit to the tables it reads.
//!
//! Most subscribers ask for differences. What a difference makes of the last
//! frame is held to all of the above, and the difference itself to saying only
//! what is new in it.
//!
//! Run one seed again, or many new ones:
//!
//! ```text
//! LIVE_ORACLE_SEED=7 cargo test --features graphql,sqlite --test graphql graphql_live_oracle::
//! LIVE_ORACLE_SEEDS=500 cargo test --features graphql,sqlite --test graphql graphql_live_oracle::
//! ```
//!
//! With `--features graphql,sqlite,postgres` and `DATABASE_URL` the same seeds
//! also run on Postgres.
//!
//! With `--features gateway-graphql-native` the same seeds also run behind the
//! native gateway ([`gateway`]), with three clients of each subscriber: two that
//! ask for differences, one of them slow, and one that does not.
//!
//! `LIVE_ORACLE_CROWD=1` has 24 subscribers of few documents and one execution
//! at a time, so that most reads execute as one statement with others.

mod causal;
mod differences;
#[cfg(feature = "gateway-graphql-native")]
mod gateway;
mod generate;
mod live;
mod model;

use std::collections::HashMap;
use std::future::Future;
use std::ops::AddAssign;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_graphql::Request;
use common::graphql::{session, Db};
use distributed::command_dispatch::VerifiedPrincipal;
use distributed::graphql::{read, GraphqlEngine, GraphqlEngineBuilder, IdentityConfig};
use distributed::microsvc::USER_ID_KEY;
use distributed::read_model::ReadModelChange;
use distributed::table::{ColumnType, ReadModelCatalog, TableColumn};
use futures_util::stream::{self, StreamExt};
use serde_json::{json, Value as Json};
use tokio::sync::broadcast;
use tokio_stream::StreamMap;

use causal::{Projector, Row};
pub use generate::Rng;
use generate::Subscriber;
use live::{Answer, Live, Operate, View};
use model::{Grant, State, Viewer, RENAMED};

const SERVICE: &str = "live-oracle";

/// The header by which the origin knows the proxy that says who a subscriber is.
const PROXY: (&str, &str) = ("x-proxy-secret", "secret");

/// The seeds every run checks.
const SEEDS: std::ops::RangeInclusive<u64> = 1..=24;

/// Seeds in flight. A seed mostly waits for the engine's debounce; on
/// Postgres each one holds `common::POOL_CONNECTIONS` and two more.
const PARALLEL: usize = 6;

/// The same for a crowd behind a gateway. Its seed opens about 230 connections
/// in 5 s or more, and a few for each subscriber that comes back to a place of
/// a frame. The system keeps the port of each for 30 s after its end. Six at
/// once on both databases could need more ports than macOS gives out (16,384);
/// two need about a third of them, however many seeds follow.
const PARALLEL_CROWDS: usize = 2;

/// Steps per seed: each is a burst of commits, then a settled comparison.
const STEPS: usize = 8;

/// How long a subscriber may take to catch up before the seed fails. Only a
/// failing seed waits this long. It is for one that never catches up: a database
/// whose disk stalls may answer nobody for minutes. It is under the 300 s at
/// which nextest kills a test.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(200);

/// How long a seed waits for one answer of its database or of a server: one
/// commit, one query, or a database to open. That last one can take minutes on a
/// loaded machine, because the migrations of all schemas wait for each other.
///
/// It is there for a database that is gone. Nothing else may ever end that wait:
/// a connection on which the server has yet to answer shows no sign of it.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(600);

/// The answer, unless it does not come: then the seed fails and says what it
/// was waiting for. Whatever a seed asks a database or a server goes through
/// here, except for frames, whose deadline is [`SETTLE_TIMEOUT`].
async fn within<T>(what: &str, answer: impl Future<Output = T>) -> T {
    let answer = tokio::time::timeout(ANSWER_TIMEOUT, answer).await;
    answer.unwrap_or_else(|_| panic!("no answer in {ANSWER_TIMEOUT:?}: waited for {what}"))
}

/// How long to listen, after every subscriber has caught up, for a frame that
/// should not come. The engine executes a change within 200 ms (the ticks in
/// `src/graphql/subscribe.rs`), these reads take milliseconds, and a commit of
/// the second repository to SQLite is noticed within 100 ms more.
///
/// Correctness does not rest on this number. Nothing here fails because time
/// passed: a frame is judged whenever it arrives, against the commits since
/// the subscriber's last one. On a machine so slow that a superfluous frame
/// comes after the window, the next step's listening judges it.
const QUIET: Duration = Duration::from_millis(300);

/// What the seeds exercised, so that a generator that stopped producing
/// anything interesting fails instead of passing.
#[derive(Debug, Default)]
struct Coverage {
    frames: usize,
    /// Those that were sent as a difference.
    differences: usize,
    /// A commit wrote the root table of a read and its answer stayed as it was.
    silences: usize,
    /// Frames whose data was as before and whose causal evidence was not.
    evidence_only: usize,
    /// An update moved a row out of, or into, what a subscriber may see.
    hidden: usize,
    revealed: usize,
    rejoins: usize,
    /// Rejoins from a place that some commits had passed.
    replays: usize,
    /// Rejoins from what is no place of the subscriber's own.
    refused: usize,
    /// Subscribers whose frames another one's read makes, though each person
    /// has tokens apart.
    sharing: usize,
    /// Subscribers who take the tokens of another one: the same person, or
    /// neither of them anybody in particular.
    alike: usize,
    /// Every document and row policy, to look for the forms they use.
    forms: String,
}

impl AddAssign for Coverage {
    fn add_assign(&mut self, other: Self) {
        self.frames += other.frames;
        self.differences += other.differences;
        self.silences += other.silences;
        self.evidence_only += other.evidence_only;
        self.hidden += other.hidden;
        self.revealed += other.revealed;
        self.rejoins += other.rejoins;
        self.replays += other.replays;
        self.refused += other.refused;
        self.sharing += other.sharing;
        self.alike += other.alike;
        self.forms += &other.forms;
    }
}

/// How a seed's rows are written, and what its frames carry beside the data.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Writes {
    Plan,
    /// The causal protocol is on, but nothing writes revisions.
    PlanWithProtocol,
    Projector,
}

/// What the subscribers of a seed are connected to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Front {
    Engine,
    #[cfg(feature = "gateway-graphql-native")]
    Gateway,
}

fn engine(
    db: &Db,
    changes: broadcast::Receiver<ReadModelChange>,
    writes: Writes,
    state: &State,
    roles: &[Vec<Option<Grant>>],
) -> GraphqlEngineBuilder {
    let mut catalog = ReadModelCatalog::new(SERVICE);
    for table in &state.tables {
        catalog = catalog.table_schema(table.schema.clone());
    }
    let names: Vec<String> = (0..roles.len()).map(role_name).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .expect("the generated catalog is valid")
        .identity(IdentityConfig::gateway(PROXY.0, PROXY.1).expect("a proxy"))
        .roles(&names)
        // The budget counts page limits, not rows, and three nested lists
        // with the default page exceed the default one.
        .max_rows(1_000_000_000)
        // This test is about what a frame holds, not how soon a loaded
        // machine sends it.
        .statement_timeout(ANSWER_TIMEOUT)
        .change_stream(changes);
    if crowd() {
        engine = engine.live_concurrency(1);
    }
    if writes != Writes::Plan {
        engine = engine.protocol_token_key([7; 32]);
    }
    if writes == Writes::Projector {
        engine = engine.client_projectors([causal::declaration()]);
    }
    for (role, grants) in names.iter().zip(roles) {
        for (table, grant) in grants.iter().enumerate() {
            if let Some(grant) = grant {
                engine = permit(engine, role, table, grant);
            }
        }
    }
    engine
}

/// Whether most reads wait for others of the same statement to execute.
fn crowd() -> bool {
    std::env::var_os("LIVE_ORACLE_CROWD").is_some()
}

fn role_name(role: usize) -> String {
    format!("role{role}")
}

fn permit(
    engine: GraphqlEngineBuilder,
    role: &str,
    table: usize,
    grant: &Grant,
) -> GraphqlEngineBuilder {
    let mut permission = read().columns(grant.columns.clone());
    if let Some(rows) = &grant.rows {
        permission = permission.rows(rows.clone());
    }
    if let Some(limit) = grant.limit {
        permission = permission.limit(limit);
    }
    if grant.aggregations {
        permission = permission.aggregations();
    }
    match table {
        0 => engine.permission::<Row<0>>(role, permission),
        1 => engine.permission::<Row<1>>(role, permission),
        _ => engine.permission::<Row<2>>(role, permission),
    }
}

async fn check_seed(seed: u64, db: Db, front: Front) -> Coverage {
    let mut rng = Rng::new(seed);
    let writes = *rng.pick(&[Writes::Plan, Writes::PlanWithProtocol, Writes::Projector]);
    let state = State::empty(&match writes {
        Writes::Projector => causal::SCHEMAS.clone(),
        _ => generate::schemas(&mut rng),
    });
    let mut roles = generate::roles(&mut rng, &state);
    let subscribers = generate::subscribers(&mut rng, &state, &roles);
    // What is not of the documents has numbers of its own, so that a seed makes
    // the documents it always made.
    let mut again = Rng::new(!seed);
    for role in &mut roles {
        // Whom no row policy restricts has a position to resume from.
        if writes == Writes::Projector && again.chance(50) {
            role.iter_mut()
                .flatten()
                .for_each(|grant| grant.rows = None);
        }
    }
    // A read that loses a connection fails, or is not shared, and may. What
    // these check is how a read is answered that does not.
    let db = within("all connections to open", db.opened()).await;
    let elsewhere = within("a second pool to open", db.elsewhere()).await;
    let mut changes = db.read_model_changes();
    let start = within("the change feed to be followed", changes.recv()).await;
    let start = start.expect("the feed is followed");
    assert_eq!(start, ReadModelChange::default());
    let heard = changes.resubscribe();
    let engine = engine(&db, changes, writes, &state, &roles);

    let schemas = state.tables.iter().map(|table| table.schema);
    within("the tables to be created", db.create_tables(schemas)).await;
    let connection = connect(front, engine, &db, &state);
    let connection = within("the engine and its gateway to start", connection).await;
    // Behind a gateway, whose clients share what they read.
    let clients = if front == Front::Engine { 1 } else { 3 };
    let first = generate::first_commit(&mut rng, &state);
    let mut projector = (writes == Writes::Projector).then(Projector::default);
    let state = live::write(&db, &mut projector, &state, &first).await;
    // Postgres costs a table it has no statistics for as if it held thousands
    // of rows, and then compiles (JIT) a nested read for seconds.
    if db.is_postgres() {
        for table in &state.tables {
            let analyze = format!("ANALYZE {}", table.schema.table_name);
            within(&analyze, db.execute(&analyze)).await;
        }
    }

    // One of these in four has not signed in, and one is an earlier one again, in
    // another tab. Of those who read what an earlier one does half are.
    let mut people: Vec<Option<usize>> = Vec::new();
    for (index, subscriber) in subscribers.iter().enumerate() {
        let read = |earlier: &Subscriber| earlier.read.render() == subscriber.read.render();
        let same = subscribers[..index].iter().rposition(read);
        people.push(match (again.below(4), same) {
            (0, _) => None,
            (1 | 2, Some(same)) => people[same],
            (1, None) if index > 0 => *again.pick(&people),
            _ => Some(index),
        });
    }
    if front != Front::Engine {
        let who =
            |subscriber: &Subscriber| (subscriber.role, subscriber.claims[USER_ID_KEY].clone());
        let same = |one| subscribers.iter().position(|other| who(other) == who(one));
        people = subscribers.iter().map(same).collect();
    }

    let views: Vec<View> = subscribers
        .iter()
        .flat_map(|subscriber| std::iter::repeat_n(subscriber, clients))
        .enumerate()
        .map(|(index, subscriber)| {
            let mut session = session(&role_name(subscriber.role), &subscriber.claims[USER_ID_KEY]);
            for (claim, value) in &subscriber.claims {
                session.set(*claim, value.clone());
            }
            // Behind a gateway, each read has a client of every kind.
            let (differences, pace) = match (clients, index % clients) {
                (1, _) => (index % 4 != 3, subscriber.pace),
                (_, 0) => (true, subscriber.pace),
                (_, 1) => (false, subscriber.pace),
                _ => (true, Duration::from_millis(120)),
            };
            View {
                viewer: Viewer {
                    grants: &roles[subscriber.role],
                    claims: &subscriber.claims,
                },
                read: &subscriber.read,
                session,
                person: people[index / clients],
                document: match subscriber.renamed {
                    true => format!(
                        "{{ {RENAMED}{}: {} }}",
                        subscriber.read.key(),
                        subscriber.read.render()
                    ),
                    false => format!("{{ {} }}", subscriber.read.render()),
                },
                differences,
                shown: None,
                pace,
                answers: Vec::new(),
                last: None,
                next: 0,
                frames: 0,
                places: Vec::new(),
                resumed: None,
            }
        })
        .collect();
    let mut live = Live {
        projector,
        operate: connection.operate,
        states: vec![state],
        commits: Vec::new(),
        changes: heard,
        starts: 0,
        coverage: Coverage {
            // Without table numbers: `children_1` and `children_2` are one form.
            forms: views
                .iter()
                .map(|view| format!("{} {:?}\n", view.document, view.viewer.grants))
                .collect::<String>()
                .replace(['0', '1', '2'], ""),
            ..Coverage::default()
        },
        views,
        frames: StreamMap::new(),
        tokens: HashMap::new(),
    };

    live.ask().await;
    for index in 0..live.views.len() {
        live.subscribe(index, None);
    }
    live.settle().await;
    if writes != Writes::Plan {
        live.coverage.sharing += live.views.len() - connection.engine.live_producer_count();
        let earlier = |(index, view): &(usize, &View)| {
            let mut earlier = live.views[..*index].iter();
            earlier.any(|earlier| view.alike(earlier))
        };
        live.coverage.alike += live.views.iter().enumerate().filter(earlier).count();
    }
    #[cfg(feature = "gateway-graphql-native")]
    if let Some(gateway) = &connection.gateway {
        gateway.assert_same_on_a_socket(&live.views[0]).await;
        if writes != Writes::Plan {
            gateway::assert_shared(gateway, &live.views);
        }
    }

    for _ in 0..STEPS {
        // Leave and come back: a late subscriber opens beside a producer that
        // may be running, or starts one.
        if rng.chance(25) {
            let index = rng.below(live.views.len());
            live.subscribe(index, None);
            live.coverage.rejoins += 1;
        }
        // Come back from any place one was at, or say to have been where
        // somebody else was.
        while writes != Writes::Plan && again.chance(60) {
            live.come_back(&mut again);
        }
        let commits = live.commits.len();
        let frames: Vec<usize> = live.views.iter().map(|view| view.frames).collect();
        // One commit alone, or a burst whose commits fall into one debounce
        // or straddle several.
        for _ in 0..*rng.pick(&[1, 1, 2, 3]) {
            let state = live.states.last().expect("a state");
            let mutations = generate::commit(&mut rng, state);
            let writer = *rng.pick(&[&db, &elsewhere]);
            live.commit(writer, mutations).await;
            if writes != Writes::Plan && again.chance(30) {
                live.come_back(&mut again);
            }
            let pause = *rng.pick(&[0, 0, 50, 150]);
            live.listen(Duration::from_millis(pause)).await;
        }
        live.settle().await;
        live.listen(QUIET).await;
        // A burst can be answered in several frames, and the last may not
        // have come yet; after a single commit this returns at once.
        live.settle().await;
        live.count_silences(commits, &frames);
    }
    live.coverage
}

/// How subscribers reach the origin.
struct Connection {
    operate: Operate,
    engine: Arc<GraphqlEngine>,
    #[cfg(feature = "gateway-graphql-native")]
    gateway: Option<gateway::Gateway>,
}

/// Build `engine`, whose tables exist, and what is in front of it.
async fn connect(front: Front, engine: GraphqlEngineBuilder, db: &Db, state: &State) -> Connection {
    #[cfg(feature = "gateway-graphql-native")]
    if front == Front::Gateway {
        let engine = engine.gateway_versions(gateway::versions(db, state).await);
        let gateway = gateway::Gateway::before(engine.build().expect("engine")).await;
        return Connection {
            operate: gateway.operate(),
            engine: gateway.engine.clone(),
            gateway: Some(gateway),
        };
    }
    let _ = (front, db, state);
    let engine = Arc::new(engine.build().expect("the generated engine is valid"));
    Connection {
        operate: operate(engine.clone()),
        engine,
        #[cfg(feature = "gateway-graphql-native")]
        gateway: None,
    }
}

/// Run operations at `engine` itself.
fn operate(engine: Arc<GraphqlEngine>) -> Operate {
    Box::new(move |session, person, request| {
        let mut request: Request = serde_json::from_value(request).expect("a request");
        if let Some(person) = person {
            let person = VerifiedPrincipal::internal(&format!("person-{person}"));
            request = request.data(person.expect("a name"));
        }
        if request.query.starts_with("subscription") {
            let frames = engine.execute_stream(session, request);
            return frames.map(|frame| json!(frame)).boxed();
        }
        let (engine, session) = (engine.clone(), session.clone());
        stream::once(async move { json!(engine.execute(&session, request).await) }).boxed()
    })
}

/// Which seeds to run, and whether they are the default list.
fn seeds() -> (Vec<u64>, bool) {
    let number = |name: &str| {
        std::env::var(name)
            .ok()
            .map(|value| value.parse::<u64>().expect(name))
    };
    if let Some(seed) = number("LIVE_ORACLE_SEED") {
        return (vec![seed], false);
    }
    if let Some(count) = number("LIVE_ORACLE_SEEDS") {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("a clock after 1970");
        let first = now.as_micros() as u64;
        return ((first..first + count).collect(), false);
    }
    (SEEDS.collect(), true)
}

/// Run every seed on its own database from `open`; `None` skips the service.
async fn check<F>(front: Front, dialect: &str, setup: &str, features: &str, open: impl Fn() -> F)
where
    F: Future<Output = Option<Db>>,
{
    let (seeds, default) = seeds();
    let parallel = if crowd() && front != Front::Engine {
        PARALLEL_CROWDS
    } else {
        PARALLEL
    };
    let mut results = stream::iter(seeds)
        .map(|seed| {
            let open = open();
            async move {
                // Without a database the other seeds cannot run either, so this
                // may end the test.
                let db = within("a database to open", open).await?;
                // Its own task, so one seed's panic does not stop the others.
                Some((seed, tokio::spawn(check_seed(seed, db, front)).await))
            }
        })
        .buffer_unordered(parallel);

    let mut coverage = Coverage::default();
    let (mut passed, mut failed) = (0, Vec::new());
    while let Some(result) = results.next().await {
        let Some((seed, result)) = result else {
            return;
        };
        match result {
            Ok(seen) => {
                passed += 1;
                coverage += seen;
            }
            Err(panic) => {
                eprintln!("seed {seed} failed: {panic}");
                failed.push(format!(
                    "{setup}LIVE_ORACLE_SEED={seed} cargo test --features {features} \
                     --test graphql graphql_live_oracle::{dialect} -- --nocapture"
                ));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} seeds failed; reproduce with:\n{}",
        failed.len(),
        failed.len() + passed,
        failed.join("\n")
    );
    println!(
        "{passed} seeds passed on {dialect}: {} frames, {} of them differences, {} silences, \
         {} evidence-only frames, {} rows hidden, {} revealed, {} rejoins, \
         {} replays, {} refused, {} sharing the read of somebody else, {} their tokens",
        coverage.frames,
        coverage.differences,
        coverage.silences,
        coverage.evidence_only,
        coverage.hidden,
        coverage.revealed,
        coverage.rejoins,
        coverage.replays,
        coverage.refused,
        coverage.sharing,
        coverage.alike
    );
    if default {
        coverage.assert_broad();
    }
}

impl Coverage {
    fn assert_broad(&self) {
        let Self {
            frames,
            differences,
            silences,
            evidence_only,
            hidden,
            revealed,
            rejoins,
            replays,
            refused,
            sharing,
            alike,
            forms,
        } = self;
        for (count, what) in [
            (frames, "frames"),
            (differences, "differences"),
            (silences, "silences"),
            (evidence_only, "evidence-only frames"),
            (hidden, "rows hidden by an update"),
            (revealed, "rows revealed by an update"),
            (rejoins, "rejoins"),
            (replays, "replays"),
            (refused, "refused places"),
            (sharing, "subscribers to the read of somebody else"),
            (alike, "subscribers with the tokens of another"),
        ] {
            assert!(*count > 10, "the default seeds made only {count} {what}");
        }
        let missing: Vec<&str> = [
            "id: { _eq",
            "order_by:",
            "limit:",
            "offset:",
            "_and:",
            "_or:",
            "_not:",
            "{ children_:",
            "{ parent_:",
            "{ joined_:",
            " children_ {",
            " parent_ {",
            " joined_ {",
            "children__aggregate",
            "joined__aggregate",
            "Claim(ClaimRef { header: \"x-user-id\" })",
            "Claim(ClaimRef { header: \"x-tenant-id\" })",
            "And([",
            "Or([",
            "Not(",
            "Rel { field: \"children",
            "Rel { field: \"parent",
            "Rel { field: \"joined",
            "limit: Some(",
            "{ x_t: t",
        ]
        .into_iter()
        .filter(|form| !forms.contains(form))
        .collect();
        assert!(missing.is_empty(), "no default seed uses {missing:?}");
    }
}

async fn check_sqlite(front: Front, name: &str) {
    // A file, which a second repository can open.
    let files = format!("graphql_live_oracle_{front:?}");
    let files = Path::new(env!("CARGO_TARGET_TMPDIR")).join(files);
    let _ = std::fs::remove_dir_all(&files);
    std::fs::create_dir_all(&files).unwrap();
    let count = AtomicUsize::new(0);
    let open = || {
        let file = files.join(format!("{}.db", count.fetch_add(1, Ordering::Relaxed)));
        async move { Some(Db::sqlite_at(&format!("sqlite:{}?mode=rwc", file.display())).await) }
    };
    check(front, name, "", "gateway-graphql-native,sqlite", open).await;
    let _ = std::fs::remove_dir_all(&files);
}

#[cfg(feature = "postgres")]
async fn check_postgres(front: Front, name: &str) {
    let setup = "DATABASE_URL=$DATABASE_URL ";
    let features = "gateway-graphql-native,sqlite,postgres";
    let open = || Db::postgres("live queries against the one-shot oracle");
    check(front, name, setup, features, open).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sqlite() {
    check_sqlite(Front::Engine, "sqlite").await;
}

#[cfg(feature = "postgres")]
#[tokio::test(flavor = "multi_thread")]
async fn postgres() {
    check_postgres(Front::Engine, "postgres").await;
}

// Defects of one-shot and live reads alike that the seeds found, each as its
// smallest case.

/// The answer to `document` over a `t0` with `rows` of an id and a `shown`.
async fn answer(db: Db, shown: ColumnType, rows: Json, document: &str) -> Result<Json, String> {
    let id = TableColumn {
        primary_key: true,
        ..TableColumn::new("id", "id", ColumnType::Text)
    };
    let shown = TableColumn {
        nullable: true,
        ..TableColumn::new("shown", "shown", shown)
    };
    let schema = generate::table("t0", vec![id, shown]);
    db.table(&schema, rows).await;
    let catalog = ReadModelCatalog::new(SERVICE).table_schema(schema);
    let engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .expect("catalog")
        .identity(IdentityConfig::dev_headers())
        .roles(&["user"])
        .grant_all("user")
        .build()
        .expect("engine");
    let request = Request::new(document);
    let response = engine.execute(&session("user", "u0"), request).await;
    Answer::of(json!(response)).map(|(answer, _)| answer.data)
}

#[tokio::test]
async fn booleans_are_booleans() {
    let rows = json!([["r0", true]]);
    let shown = answer(
        Db::sqlite().await,
        ColumnType::Boolean,
        rows,
        "{ t0 { shown } }",
    )
    .await;
    assert_eq!(shown, Ok(json!({ "t0": [{ "shown": true }] })));
}

#[tokio::test]
async fn null_bytes_are_null() {
    let rows = json!([["r0", null]]);
    let shown = answer(
        Db::sqlite().await,
        ColumnType::Bytes,
        rows,
        "{ t0 { shown } }",
    )
    .await;
    assert_eq!(shown, Ok(json!({ "t0": [{ "shown": null }] })));
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn timestamps_compare_with_a_list() {
    let Some(db) = Db::postgres("a list of timestamps").await else {
        return;
    };
    let document = r#"{ t0(where: { shown: { _in: ["2026-01-01T00:00:00Z"] } }) { shown } }"#;
    let shown = answer(db, ColumnType::Timestamp, json!([]), document).await;
    assert_eq!(shown, Ok(json!({ "t0": [] })));
}

#[tokio::test]
async fn a_repeated_signal_is_silent() {
    let db = Db::sqlite().await;
    let state = State::empty(&causal::SCHEMAS);
    let open = Grant {
        columns: vec!["id".into()],
        rows: None,
        limit: None,
        aggregations: false,
    };
    let role = vec![Some(open); state.tables.len()];
    let changes = db.read_model_changes();
    let engine = engine(&db, changes, Writes::Projector, &state, &[role]);
    let engine = engine.build().expect("engine");
    db.create_tables(state.tables.iter().map(|table| table.schema))
        .await;
    let mut projector = Some(Projector::default());
    let mut rng = Rng::new(1);
    let first = generate::first_commit(&mut rng, &state);
    let state = live::write(&db, &mut projector, &state, &first).await;

    let request = Request::new("subscription { t0 { id } }");
    let mut frames = engine.execute_stream(&session("role0", "u0"), request);
    frames.next().await.expect("the first frame");
    // Any commit to `t0`: here, its first row again.
    let again: Vec<_> = first
        .into_iter()
        .filter(|mutation| mutation.table_name() == "t0")
        .take(1)
        .collect();
    live::write(&db, &mut projector, &state, &again).await;
    frames.next().await.expect("the commit's frame");

    db.publish_read_model_change(ReadModelChange::new(["t0"]));
    let extra = tokio::time::timeout(QUIET, frames.next()).await;
    assert!(extra.is_err(), "nothing was committed, and got {extra:?}");
}
