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
//! A third, [`LABELS`] (`source: aggregate_snapshot`), is fed facts derived
//! from those events, two rows per event, each at its event's version.
//!
//! The read models and the projection protocol live in one SQLite file per
//! scenario, so what differs between runs is the bus alone.

use std::path::PathBuf;
use std::time::Duration;

use std::sync::Arc;

use distributed::bus::{
    Bus, BusConsumer, LaneSet, Message, MessageKind, MessageRouter, RunOptions, Shutdown,
    SubscriptionPlan, TransportError,
};
use distributed::dead_letters::{DeadLetterStatus, DeadLetterStore};
use distributed::domain_event::{DomainEventOccurrence, DomainState};
use distributed::graphql::{AuthorizedReadModel, ModelPermissions, ReadModels};
use distributed::microsvc::{
    AggregateDependencies, Routes, Service, ServiceStores, Session, SqlStores, SqliteStores,
    StoppedProjection, USER_ID_KEY,
};
use distributed::mutation::Mutation;
use distributed::outbox::{OutboxMessage, OutboxMessageStatus};
use distributed::outbox_worker::OutboxStore;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::ReadModel;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::watch;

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

/// A fact derived from a `sheet.*` event: one label's whole state as of the
/// event.
#[derive(Clone, Debug, Serialize, Deserialize, distributed::domain_event::DomainEvent)]
#[domain_event(name = "sheet.labeled", version = 1)]
pub struct SheetLabeled {
    pub label_id: String,
    pub text: String,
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

/// [`LABELS`]' read model.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "conformance_sheet_labels", primary_key = ["label_id"])]
pub struct SheetLabels {
    #[readmodel(id)]
    pub label_id: String,
    pub text: String,
}

impl AuthorizedReadModel for SheetLabels {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
    }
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

#[allow(non_snake_case)]
pub fn SaveLabel() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveLabel {
            upsert_sheet_labels(object: $input.label)
        }
    }
}

distributed::projection! {
    pub const LABELS: ProjectionDescriptor<EventualOnly> = {
        name: "conformance_sheet_labels",
        version: 1,
        model: SheetLabels,
        source: aggregate_snapshot,
        on {
            events: [SheetLabeled],
            mutation: SaveLabel,
            input: { label: body },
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
    Labels,
}

fn projections() -> LocalProjectionMounts {
    LocalProjectionMounts::builder(APPLICATION, "domain-events")
        .eventual(SNAPSHOTS)
        .eventual(TITLES)
        .eventual(LABELS)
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
                    .model::<SheetLabels>()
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
            Consumes::Labels => routes.consume_projection(projections().projector(LABELS)),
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
            Consumes::Labels => {
                "SELECT label_id, text FROM conformance_sheet_labels ORDER BY label_id"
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

/// The facts a host derives from `events`: for each event, its sheet's title
/// label and shouted label, whole, at the event's version.
fn labels(events: &[Message]) -> Vec<Message> {
    events
        .iter()
        .flat_map(|event| {
            let parent = DomainEventOccurrence::from_canonical_bytes(event.payload())
                .expect("a canonical occurrence");
            let sheet: SheetState = parent.decode_body().expect("a sheet's state");
            [
                ("title", sheet.title.clone()),
                ("shout", sheet.title.to_uppercase()),
            ]
            .map(|(label, text)| {
                let fact = parent
                    .derive(
                        "sheet-labeler",
                        label,
                        &SheetLabeled {
                            label_id: format!("{}/{label}", sheet.sheet_id),
                            text,
                        },
                    )
                    .expect("derive a label");
                Message::from(
                    OutboxMessage::from_domain_event_occurrence(&fact).expect("a label message"),
                )
            })
        })
        .collect()
}

/// A snapshot projection fed by derived facts converges whatever the order
/// and however often a fact arrives. Every fact is received once: a late one
/// is superseded by its row, not dropped, and a fact older than its stream's
/// head still writes a row nothing newer holds.
pub async fn a_derived_fact_snapshot_projection_converges_under_shuffle_and_republish<
    H: BusHarness,
>(
    harness: &H,
) {
    let fixture = Fixture::start(harness).await;
    fixture
        .drain(Consumes::Labels)
        .await
        .expect("an empty group drains");
    let facts = labels(&fixture.record(HISTORY).await);
    // Newest first, then every fact again in another order.
    let shuffled = facts
        .iter()
        .rev()
        .chain([3, 8, 0, 6, 1, 9, 4, 2, 7, 5].map(|n| &facts[n]));
    fixture.publish(shuffled).await;

    fixture
        .drain(Consumes::Labels)
        .await
        .expect("a late derived fact never stops its projection");
    assert_eq!(
        fixture.rows(Consumes::Labels).await,
        [
            ("s1/shout", "ONE, LAST"),
            ("s1/title", "one, last"),
            ("s2/shout", "TWO, AGAIN"),
            ("s2/title", "two, again"),
        ]
        .map(|(label, text)| (label.to_string(), text.to_string()))
    );
    assert_eq!(fixture.receipts().await, facts.len() as i64);
    assert_eq!(fixture.stopped(Consumes::Labels).await, []);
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

/// A bus whose consumers take their first delivery and never finish it: a
/// replica on it holds that input as a replica that died holding it would,
/// and `held` names the input.
struct Hanging<B> {
    inner: B,
    held: watch::Sender<Option<String>>,
}

impl<B: Bus> Bus for Hanging<B> {
    async fn send_message(&self, message: Message) -> Result<(), TransportError> {
        self.inner.send_message(message).await
    }

    async fn publish_message(&self, message: Message) -> Result<(), TransportError> {
        self.inner.publish_message(message).await
    }
}

impl<B: BusConsumer> BusConsumer for Hanging<B> {
    async fn listen<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
    ) -> Result<(), TransportError> {
        let router = Arc::new(Hang {
            inner: router,
            held: self.held.clone(),
        });
        self.inner.listen(router, options).await
    }

    async fn subscribe<R: MessageRouter>(
        &self,
        router: Arc<R>,
        options: RunOptions,
    ) -> Result<(), TransportError> {
        let router = Arc::new(Hang {
            inner: router,
            held: self.held.clone(),
        });
        self.inner.subscribe(router, options).await
    }
}

/// [`Hanging`]'s router: `inner` in all but dispatch, which holds.
struct Hang<R> {
    inner: Arc<R>,
    held: watch::Sender<Option<String>>,
}

impl<R> Hang<R> {
    async fn hold(&self, message: &Message) -> Result<(), TransportError> {
        self.held
            .send_replace(Some(message.id().unwrap_or_default().to_string()));
        std::future::pending().await
    }
}

impl<R: MessageRouter> MessageRouter for Hang<R> {
    fn consumer_group(&self) -> Option<&str> {
        self.inner.consumer_group()
    }

    fn consumer_scope(&self) -> Option<&str> {
        self.inner.consumer_scope()
    }

    fn handles(&self, kind: MessageKind, name: &str) -> bool {
        self.inner.handles(kind, name)
    }

    fn subscription_plan(&self) -> SubscriptionPlan {
        self.inner.subscription_plan()
    }

    async fn dispatch(&self, message: &Message) -> Result<(), TransportError> {
        self.hold(message).await
    }

    async fn dispatch_final(&self, message: &Message) -> Result<(), TransportError> {
        self.hold(message).await
    }

    fn ordered(&self) -> bool {
        self.inner.ordered()
    }

    fn undecodable(&self, message: &Message, error: TransportError) -> TransportError {
        self.inner.undecodable(message, error)
    }

    fn delivery_lanes(&self) -> usize {
        self.inner.delivery_lanes()
    }

    fn lanes_for(&self, kind: MessageKind, name: &str) -> LaneSet {
        self.inner.lanes_for(kind, name)
    }

    async fn dispatch_lane(&self, message: &Message, _lane: usize) -> Result<(), TransportError> {
        self.hold(message).await
    }
}

/// How long the surviving replica runs beside the one holding an input
/// before that one dies. Not a synchronisation: the scenario has already
/// seen the input held. It is the window in which a bus that does not order
/// a group across replicas would hand the survivor a later event of the held
/// stream, which the projection applies first and then stops on the held one.
const OVERLAP: Duration = Duration::from_millis(500);

/// Two replicas consume a stream-ordered projection in one group. The first
/// takes an input and holds it, and dies holding it while the second runs;
/// the input goes to the second replica before any later event of its
/// stream, so nothing stops.
///
/// The scenario waits for the bus to give the dead replica's input back (a
/// lease, an ack wait, a session timeout), which can take tens of seconds.
/// Only a bus that orders a group across replicas runs it; on the others it
/// is not applicable, and the suite marks it ignored.
pub async fn replicas_and_a_crash_keep_a_stream_projection_in_order<H: BusHarness>(harness: &H) {
    assert!(
        H::CAPABILITIES.orders_a_group_across_replicas,
        "not applicable: this bus does not order a group across replicas"
    );
    let fixture = Fixture::start(harness).await;
    let events = fixture.record(HISTORY).await;
    fixture.publish(&events).await;

    let (held, mut holding) = watch::channel(None);
    let doomed = tokio::spawn(
        fixture
            .service(Consumes::Titles)
            .with_bus(Hanging {
                inner: harness.bus().await,
                held,
            })
            .run(RunOptions::until_shutdown(Shutdown::new())),
    );
    let held = tokio::time::timeout(GUARD, holding.wait_for(Option::is_some))
        .await
        .expect("the first replica takes an input")
        .expect("the first replica runs")
        .clone()
        .expect("an input is held");
    // The first input of a stream: the group's first delivery.
    let firsts = [events[0].id(), events[2].id()];
    assert!(
        firsts.contains(&Some(held.as_str())),
        "the held input {held} is the first of its stream"
    );

    let shutdown = Shutdown::new();
    let survivor = fixture.run(
        Consumes::Titles,
        RunOptions::until_shutdown(shutdown.clone()),
    );
    let crash = async {
        tokio::time::sleep(OVERLAP).await;
        doomed.abort();
        assert!(
            doomed
                .await
                .expect_err("the first replica dies")
                .is_cancelled(),
            "the first replica was still holding its input"
        );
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
    assert_eq!(
        fixture.receipts().await,
        events.len() as i64,
        "the survivor projected every input, the held one included"
    );
}

#[macro_export]
macro_rules! projector_conformance_tests {
    ($harness:ty) => {
        $crate::projector_conformance_tests!($harness, not_applicable: []);
    };
    ($harness:ty, not_applicable: [$($skip:ident),* $(,)?]) => {
        mod projector_conformance {
            use super::*;
            use $crate::transport::bus::BusHarness;
            use $crate::transport::projector as suite;

            /// The scenarios this bus cannot run, reported as ignored.
            const NOT_APPLICABLE: &[&str] = &[$(stringify!($skip)),*];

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
                ($name:ident, not_applicable) => {
                    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
                    #[ignore = "not applicable to this bus (see its BusCapabilities)"]
                    async fn $name() {
                        let Some(harness) = <$harness as BusHarness>::start().await else {
                            return;
                        };
                        suite::$name(&harness).await;
                    }
                };
            }

            /// What the harness declares it cannot do is what it skips.
            #[test]
            fn not_applicable_scenarios_match_the_capabilities() {
                assert_eq!(
                    NOT_APPLICABLE.contains(&"replicas_and_a_crash_keep_a_stream_projection_in_order"),
                    !<$harness as BusHarness>::CAPABILITIES.orders_a_group_across_replicas,
                );
            }

            scenario!(a_snapshot_projection_converges_under_shuffle_and_republish);
            scenario!(a_derived_fact_snapshot_projection_converges_under_shuffle_and_republish);
            scenario!(each_occurrence_takes_effect_once_under_redelivery);
            scenario!(a_restarted_projector_resumes_without_loss);
            scenario!(a_late_input_stops_a_stream_projection_until_it_is_discarded);
            $crate::projector_conformance_tests!(@crash $($skip)*);
        }
    };
    (@crash) => {
        scenario!(replicas_and_a_crash_keep_a_stream_projection_in_order);
    };
    (@crash replicas_and_a_crash_keep_a_stream_projection_in_order) => {
        scenario!(replicas_and_a_crash_keep_a_stream_projection_in_order, not_applicable);
    };
}
