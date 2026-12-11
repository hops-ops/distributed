//! The projector contract as one suite that every bus runs.
//!
//! What a projector may assume of a bus is written down in
//! `docs/bus-contract.md` and `docs/guides/projections-and-read-models.md`.
//! A transport joins the suite by calling
//! `projector_conformance_tests!(TheHarness);` next to
//! `bus_conformance_tests!`, with the same [`BusHarness`].
//!
//! Every scenario commits commands of one aggregate on a writer service
//! without a bus, takes the events from its outbox, and publishes them
//! itself: in order, shuffled, twice, or late. Two projections of those
//! events run on the bus under test, each in its own consumer group:
//!
//! - [`SNAPSHOTS`] (`source: aggregate_snapshot`) keeps each note's newest
//!   state; a late event is superseded and changes nothing.
//! - [`TITLES`] (stream-ordered) needs each note's events in order and stops
//!   with `out_of_order_input` on one that arrives after a later one.
//!
//! The read models and the projection protocol live in one SQLite file per
//! scenario, so what differs between runs is the bus alone.

use std::path::PathBuf;
use std::time::Duration;

use distributed::bus::{Bus, Message, RunOptions, Shutdown};
use distributed::dead_letters::{DeadLetterStatus, DeadLetterStore};
use distributed::domain_event::DomainState;
use distributed::graphql::{AuthorizedReadModel, ModelPermissions, ReadModels};
use distributed::microsvc::{
    AggregateDependencies, Routes, Service, ServiceStores, Session, SqlStores, SqliteStores,
    StoppedProjection, USER_ID_KEY,
};
use distributed::mutation::Mutation;
use distributed::outbox::OutboxMessageStatus;
use distributed::outbox_worker::OutboxStore;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::ReadModel;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Connection as _;

use super::bus::BusHarness;

/// Turns a hung run into a failed test. Never what a test waits for.
const GUARD: Duration = Duration::from_secs(150);

const APPLICATION: &str = "projector-conformance";

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Sheet {
    entity: Entity,
    title: String,
}

/// The state every `sheet.*` event carries.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct SheetState {
    pub sheet_id: String,
    pub title: String,
}

impl From<&Sheet> for SheetState {
    fn from(sheet: &Sheet) -> Self {
        Self {
            sheet_id: sheet.entity.id().to_string(),
            title: sheet.title.clone(),
        }
    }
}

impl SheetState {
    pub fn of(sheet: &Sheet) -> Self {
        Self::from(sheet)
    }
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct WriteSheet {
    pub sheet_id: String,
    pub title: String,
}

#[sourced(entity, aggregate_type = "sheet", domain_state = SheetState)]
impl Sheet {
    #[command(
        "sheet.create",
        shard = sheet_id,
        load = create,
        input = WriteSheet,
        outcome = Succeeded<SheetState>,
        payload = SheetState::of,
    )]
    pub fn create(
        &mut self,
        #[principal] _by: &str,
        sheet_id: &str,
        title: &str,
    ) -> Result<(), String> {
        self.created(sheet_id.into(), title.into())
            .map_err(|error| error.to_string())
    }

    #[command(
        "sheet.rename",
        shard = sheet_id,
        load = required,
        input = WriteSheet,
        outcome = Succeeded<SheetState>,
        payload = SheetState::of,
    )]
    pub fn rename(
        &mut self,
        #[principal] _by: &str,
        sheet_id: &str,
        title: &str,
    ) -> Result<(), String> {
        let _ = sheet_id;
        self.renamed(title.into())
            .map_err(|error| error.to_string())
    }

    #[event("sheet.created", version = 1, domain)]
    fn created(&mut self, sheet_id: String, title: String) {
        self.entity.set_id(&sheet_id);
        self.title = title;
    }

    #[event("sheet.renamed", version = 1, domain)]
    fn renamed(&mut self, title: String) {
        self.title = title;
    }
}

/// [`SNAPSHOTS`]' read model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "conformance_sheet_snapshots", primary_key = ["sheet_id"])]
pub struct SheetSnapshots {
    #[readmodel(id)]
    pub sheet_id: String,
    pub title: String,
}

/// [`TITLES`]' read model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "conformance_sheet_titles", primary_key = ["sheet_id"])]
pub struct SheetTitles {
    #[readmodel(id)]
    pub sheet_id: String,
    pub title: String,
}

impl AuthorizedReadModel for SheetSnapshots {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
    }
}

impl AuthorizedReadModel for SheetTitles {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
    }
}

#[allow(non_snake_case)]
pub fn SaveSnapshot() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveSnapshot {
            upsert_sheet_snapshots(object: $input.sheet)
        }
    }
}

#[allow(non_snake_case)]
pub fn SaveTitle() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveTitle {
            upsert_sheet_titles(object: $input.sheet)
        }
    }
}

distributed::projection! {
    pub const SNAPSHOTS: ProjectionDescriptor<EventualOnly> = {
        name: "conformance_sheet_snapshots",
        version: 1,
        model: SheetSnapshots,
        source: aggregate_snapshot,
        on {
            events: [SheetCreatedDomainEvent, SheetRenamedDomainEvent],
            mutation: SaveSnapshot,
            input: { sheet: body },
        },
    };
}

distributed::projection! {
    pub const TITLES: ProjectionDescriptor<EventualOnly> = {
        name: "conformance_sheet_titles",
        version: 1,
        model: SheetTitles,
        on {
            events: [SheetCreatedDomainEvent, SheetRenamedDomainEvent],
            mutation: SaveTitle,
            input: { sheet: body },
        },
    };
}

/// Which projections a service consumes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Consumes {
    Snapshots,
    Titles,
}

fn projections() -> LocalProjectionMounts {
    LocalProjectionMounts::builder(APPLICATION, "domain-events")
        .eventual(SNAPSHOTS)
        .eventual(TITLES)
        .build()
        .expect("projection catalog")
}

fn session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "conformance");
    session
}

/// A SQLite file removed with its journal when dropped.
struct Database {
    path: PathBuf,
    stores: SqliteStores,
}

impl Database {
    async fn open(role: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "projector-conformance-{role}-{}.db",
            uuid::Uuid::now_v7().simple()
        ));
        let stores = SqliteStores::connect(&format!("sqlite:{}?mode=rwc", path.display()))
            .await
            .expect("sqlite stores");
        stores
            .bootstrap_read_models(
                ReadModels::new(APPLICATION)
                    .model::<SheetSnapshots>()
                    .model::<SheetTitles>()
                    .catalog(),
            )
            .await
            .expect("read-model tables");
        Self { path, stores }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.path.display()));
        }
    }
}

/// One scenario: a writer that records events without publishing them, the
/// projectors' own database, and the bus under test.
struct Fixture<'h, H: BusHarness> {
    harness: &'h H,
    writer: Database,
    read: Database,
}

impl<'h, H: BusHarness> Fixture<'h, H> {
    /// Every projector group exists before anything is published (RabbitMQ
    /// drops an event no queue is bound for).
    async fn start(harness: &'h H) -> Self {
        let fixture = Self {
            harness,
            writer: Database::open("writer").await,
            read: Database::open("read").await,
        };
        for consumes in [Consumes::Snapshots, Consumes::Titles] {
            fixture
                .drain(consumes)
                .await
                .expect("an empty group drains");
        }
        fixture
    }

    fn routes<St: ServiceStores>(
        stores: &St,
        consumes: Consumes,
    ) -> Routes<AggregateDependencies<St, Sheet>> {
        let routes = Routes::for_aggregate(stores);
        match consumes {
            Consumes::Snapshots => routes.consume_projection(projections().projector(SNAPSHOTS)),
            Consumes::Titles => routes.consume_projection(projections().projector(TITLES)),
        }
    }

    /// A service consuming `consumes` over the projectors' database, without
    /// a bus. Its dead letters go to that database's outbox store.
    fn service(&self, consumes: Consumes) -> Service {
        let stores = &self.read.stores;
        Service::new().named(APPLICATION).routes(
            Self::routes(stores, consumes).with_dead_letter_store(stores.events.outbox_store()),
        )
    }

    async fn run(&self, consumes: Consumes, options: RunOptions) -> Result<(), String> {
        let service = self.service(consumes).with_bus(self.harness.bus().await);
        tokio::time::timeout(GUARD, service.run(options))
            .await
            .expect("the projector returned")
            .map_err(|error| error.to_string())
    }

    async fn drain(&self, consumes: Consumes) -> Result<(), String> {
        self.run(consumes, RunOptions::until_idle()).await
    }

    /// Commit `commands` on the writer and return the events they recorded,
    /// in commit order, as the outbox would publish them.
    async fn record(&self, commands: &[(&str, &str, &str)]) -> Vec<Message> {
        let writer = Service::new().named(APPLICATION).routes(
            Routes::for_aggregate(&self.writer.stores)
                .mount(Create)
                .mount(Rename),
        );
        for (command, sheet_id, title) in commands {
            crate::commands::dispatch(
                &writer,
                command,
                json!({ "sheet_id": sheet_id, "title": title }),
                session(),
            )
            .await
            .unwrap_or_else(|error| panic!("{command} {sheet_id}: {error:?}"));
        }
        let mut pending = self
            .writer
            .stores
            .events
            .outbox_store()
            .messages_by_status(OutboxMessageStatus::Pending, usize::MAX)
            .await
            .expect("pending outbox rows");
        pending.sort_by_key(|message| message.created_at);
        assert_eq!(pending.len(), commands.len(), "one event per command");
        pending.into_iter().map(Message::from).collect()
    }

    async fn publish(&self, messages: impl IntoIterator<Item = &Message>) {
        let bus = self.harness.bus().await;
        for message in messages {
            bus.publish_message(message.clone())
                .await
                .expect("publish an event");
        }
    }

    async fn rows(&self, consumes: Consumes) -> Vec<(String, String)> {
        let query = match consumes {
            Consumes::Snapshots => {
                "SELECT sheet_id, title FROM conformance_sheet_snapshots ORDER BY sheet_id"
            }
            Consumes::Titles => {
                "SELECT sheet_id, title FROM conformance_sheet_titles ORDER BY sheet_id"
            }
        };
        sqlx::query_as(query)
            .fetch_all(self.read.stores.events.pool())
            .await
            .expect("read the read model")
    }

    /// Receipts, stream heads and recorded changes of both projections.
    async fn evidence(&self) -> (i64, i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM projection_input_receipts), \
             (SELECT COUNT(*) FROM projection_stream_heads), \
             (SELECT COUNT(*) FROM projection_changes)",
        )
        .fetch_one(self.read.stores.events.pool())
        .await
        .expect("read projection evidence")
    }

    async fn receipts(&self) -> i64 {
        self.evidence().await.0
    }

    async fn stopped(&self, consumes: Consumes) -> Vec<StoppedProjection> {
        self.service(consumes)
            .stopped_projections()
            .await
            .expect("stopped projections")
    }
}

/// Two sheets, renamed: five events, two streams. The first two are one
/// stream's, so a replica taking the second while another holds the first
/// passes it.
const HISTORY: &[(&str, &str, &str)] = &[
    ("sheet.create", "s1", "one"),
    ("sheet.rename", "s1", "one, again"),
    ("sheet.create", "s2", "two"),
    ("sheet.rename", "s2", "two, again"),
    ("sheet.rename", "s1", "one, last"),
];

fn final_rows() -> Vec<(String, String)> {
    vec![
        ("s1".into(), "one, last".into()),
        ("s2".into(), "two, again".into()),
    ]
}

/// A snapshot projection converges whatever the order and however often an
/// event arrives: newest first, oldest last, every event twice.
pub async fn a_snapshot_projection_converges_under_shuffle_and_republish<H: BusHarness>(
    harness: &H,
) {
    let fixture = Fixture::start(harness).await;
    let events = fixture.record(HISTORY).await;
    let shuffled = [4, 1, 3, 0, 2, 2, 0, 4, 3, 1].map(|n| &events[n]);
    fixture.publish(shuffled).await;

    fixture
        .drain(Consumes::Snapshots)
        .await
        .expect("a late snapshot never stops its projection");
    assert_eq!(fixture.rows(Consumes::Snapshots).await, final_rows());
    assert_eq!(fixture.stopped(Consumes::Snapshots).await, []);
}

/// Each occurrence takes effect once, however often it is delivered: a
/// second delivery of every event finds it received and writes nothing.
pub async fn each_occurrence_takes_effect_once_under_redelivery<H: BusHarness>(harness: &H) {
    let fixture = Fixture::start(harness).await;
    let events = fixture.record(HISTORY).await;
    fixture.publish(&events).await;
    for consumes in [Consumes::Snapshots, Consumes::Titles] {
        fixture
            .drain(consumes)
            .await
            .expect("in order, nothing stops");
    }
    let once = fixture.evidence().await;
    assert_eq!(
        once.0,
        2 * events.len() as i64,
        "one receipt per projection and event"
    );

    fixture.publish(&events).await;
    for consumes in [Consumes::Snapshots, Consumes::Titles] {
        fixture
            .drain(consumes)
            .await
            .expect("a redelivery is a duplicate");
    }
    assert_eq!(fixture.evidence().await, once, "nothing written again");
    assert_eq!(fixture.rows(Consumes::Titles).await, final_rows());
    assert_eq!(fixture.rows(Consumes::Snapshots).await, final_rows());
}

/// A projector shut down part way resumes where it stopped: the restarted
/// one projects the rest, nothing is lost and nothing stops.
pub async fn a_restarted_projector_resumes_without_loss<H: BusHarness>(harness: &H) {
    let fixture = Fixture::start(harness).await;
    let events = fixture.record(HISTORY).await;
    fixture.publish(&events).await;

    let shutdown = Shutdown::new();
    let stop = async {
        while fixture.receipts().await < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        shutdown.trigger();
    };
    let (first, ()) = tokio::join!(
        fixture.run(
            Consumes::Titles,
            RunOptions::until_shutdown(shutdown.clone())
        ),
        stop
    );
    first.expect("the first run stops on shutdown");
    fixture
        .drain(Consumes::Titles)
        .await
        .expect("the restarted run resumes");
    assert_eq!(fixture.rows(Consumes::Titles).await, final_rows());
    assert_eq!(fixture.receipts().await, events.len() as i64);
    assert_eq!(fixture.stopped(Consumes::Titles).await, []);
}

/// A stream-ordered projection given an event after a later one of its
/// stream records `out_of_order_input` and stops on it. Discarding the input
/// resumes the projection; the input and its dead letter, redriven, are
/// superseded: received already, they change nothing.
pub async fn a_late_input_stops_a_stream_projection_until_it_is_discarded<H: BusHarness>(
    harness: &H,
) {
    let fixture = Fixture::start(harness).await;
    let events = fixture.record(&HISTORY[..3]).await;
    // `s1` renamed (version 2) before it is created (version 1).
    fixture.publish([&events[1], &events[0], &events[2]]).await;

    let stopped = fixture
        .drain(Consumes::Titles)
        .await
        .expect_err("the late input stops the projection");
    assert!(stopped.contains("conformance_sheet_titles"), "{stopped}");
    let [StoppedProjection {
        projection,
        failure,
        repair,
    }] = &fixture.stopped(Consumes::Titles).await[..]
    else {
        panic!("one stopped projection");
    };
    assert_eq!(projection, "conformance_sheet_titles");
    assert_eq!(failure, "out_of_order_input");

    let service = fixture.service(Consumes::Titles);
    let id = service
        .discard_projection_input(repair)
        .await
        .expect("the late input is discarded");
    let record = fixture
        .read
        .stores
        .events
        .outbox_store()
        .dead_letter(&id)
        .await
        .expect("read the dead letter")
        .expect("the discarded input is a dead letter");
    assert_eq!(record.status, DeadLetterStatus::Discarded);
    assert_eq!(record.dead_letter.message.id(), events[0].id());

    fixture
        .drain(Consumes::Titles)
        .await
        .expect("the projection resumes past the discarded input");
    // Redriven: the dead letter's message is delivered again (as it was
    // produced: a bus may add metadata on delivery).
    fixture.publish([&events[0]]).await;
    fixture
        .drain(Consumes::Titles)
        .await
        .expect("a redriven discarded input is a duplicate");
    assert_eq!(
        fixture.rows(Consumes::Titles).await,
        [
            ("s1".to_string(), "one, again".to_string()),
            ("s2".to_string(), "two".to_string()),
        ]
    );
    assert_eq!(fixture.stopped(Consumes::Titles).await, []);
}

/// Two replicas consume a stream-ordered projection in one group. The one
/// holding an input dies before it commits; the input goes to the other
/// replica before any later event of its stream, so nothing stops.
///
/// The projectors' database is write-locked while the first replica takes
/// its first input, so it dies holding it. The scenario waits for the bus to
/// give the dead replica's input back (a lease, an ack wait, a session
/// timeout), which can take tens of seconds.
pub async fn replicas_and_a_crash_keep_a_stream_projection_in_order<H: BusHarness>(harness: &H) {
    if !H::CAPABILITIES.orders_a_group_across_replicas {
        return;
    }
    let fixture = Fixture::start(harness).await;
    let events = fixture.record(HISTORY).await;

    // Both replicas start on an idle bus, the first one first, so it is the
    // group's active consumer, and both have their setup committed. Then the
    // database is locked and the events published: a replica that takes one
    // cannot commit it.
    let doomed = tokio::spawn({
        let service = fixture
            .service(Consumes::Titles)
            .with_bus(harness.bus().await);
        service.run(RunOptions::until_shutdown(Shutdown::new()))
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    let shutdown = Shutdown::new();
    let survivor = fixture.run(
        Consumes::Titles,
        RunOptions::until_shutdown(shutdown.clone()),
    );
    let crash = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let mut lock = sqlx::SqliteConnection::connect_with(
            &sqlx::sqlite::SqliteConnectOptions::new().filename(&fixture.read.path),
        )
        .await
        .expect("a second connection");
        sqlx::query("BEGIN IMMEDIATE")
            .execute(&mut lock)
            .await
            .expect("write-lock the projectors' database");
        fixture.publish(&events).await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        doomed.abort();
        let _ = doomed.await;
        sqlx::query("ROLLBACK")
            .execute(&mut lock)
            .await
            .expect("release the lock");
        drop(lock);
        while fixture.receipts().await < events.len() as i64
            && fixture.stopped(Consumes::Titles).await.is_empty()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        shutdown.trigger();
    };
    let (survived, ()) = tokio::join!(survivor, crash);
    assert_eq!(fixture.stopped(Consumes::Titles).await, []);
    survived.expect("the surviving replica stops on shutdown");
    assert_eq!(fixture.rows(Consumes::Titles).await, final_rows());
}

#[macro_export]
macro_rules! projector_conformance_tests {
    ($harness:ty) => {
        mod projector_conformance {
            use super::*;
            use $crate::transport::bus::BusHarness;
            use $crate::transport::projector as suite;

            macro_rules! scenario {
                ($name:ident) => {
                    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                    async fn $name() {
                        let Some(harness) = <$harness as BusHarness>::start().await else {
                            return;
                        };
                        suite::$name(&harness).await;
                    }
                };
            }

            scenario!(a_snapshot_projection_converges_under_shuffle_and_republish);
            scenario!(each_occurrence_takes_effect_once_under_redelivery);
            scenario!(a_restarted_projector_resumes_without_loss);
            scenario!(a_late_input_stops_a_stream_projection_until_it_is_discarded);
            scenario!(replicas_and_a_crash_keep_a_stream_projection_in_order);
        }
    };
}
