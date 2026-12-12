//! A generated (modeled) projector consuming over Redis Streams, end to end:
//! typed commands record events on an aggregate, the outbox publishes them
//! to Redis, and the projector writes the read model in SQLite.
//!
//! The projector takes each input's identity and order from the event (its
//! message id and its aggregate stream version), not from Redis: a second
//! consumer group, which Redis serves the whole stream again from its start,
//! finds every input already received and writes nothing.

use std::time::{Duration, Instant};

use distributed::bus::{MessageKind, RedisStreamBus, RunOptions};
use distributed::domain_event::DomainState;
use distributed::graphql::{AuthorizedReadModel, ModelPermissions, ReadModels};
use distributed::microsvc::{
    AggregateDependencies, Routes, Service, ServiceStores, Session, SqlStores, SqliteStores,
    USER_ID_KEY,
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

const APPLICATION: &str = "redis-projector";

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Note {
    entity: Entity,
    owner_id: String,
    title: String,
}

/// The public state a `note.*` event carries, and the commands' payload.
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
pub struct NoteState {
    pub note_id: String,
    pub owner_id: String,
    pub title: String,
}

impl From<&Note> for NoteState {
    fn from(note: &Note) -> Self {
        Self {
            note_id: note.entity.id().to_string(),
            owner_id: note.owner_id.clone(),
            title: note.title.clone(),
        }
    }
}

impl NoteState {
    pub fn from_note(note: &Note) -> Self {
        Self::from(note)
    }
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct WriteNote {
    pub note_id: String,
    pub title: String,
}

#[sourced(entity, aggregate_type = "note", domain_state = NoteState)]
impl Note {
    #[command(
        "note.create",
        shard = note_id,
        load = create,
        input = WriteNote,
        outcome = Succeeded<NoteState>,
        payload = NoteState::from_note,
    )]
    pub fn create(
        &mut self,
        #[principal] owner_id: &str,
        note_id: &str,
        title: &str,
    ) -> Result<(), String> {
        self.created(note_id.into(), owner_id.into(), title.into())
            .map_err(|error| error.to_string())
    }

    #[command(
        "note.rename",
        shard = note_id,
        load = required,
        input = WriteNote,
        outcome = Succeeded<NoteState>,
        payload = NoteState::from_note,
    )]
    pub fn rename(
        &mut self,
        #[principal] _by: &str,
        note_id: &str,
        title: &str,
    ) -> Result<(), String> {
        let _ = note_id;
        self.renamed(title.into())
            .map_err(|error| error.to_string())
    }

    #[event("note.created", version = 1, domain)]
    fn created(&mut self, note_id: String, owner_id: String, title: String) {
        self.entity.set_id(&note_id);
        self.owner_id = owner_id;
        self.title = title;
    }

    #[event("note.renamed", version = 1, domain)]
    fn renamed(&mut self, title: String) {
        self.title = title;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["note_id"])]
pub struct Notes {
    #[readmodel(id)]
    pub note_id: String,
    pub owner_id: String,
    pub title: String,
}

impl AuthorizedReadModel for Notes {
    /// The test reads the table directly; no role reads it through GraphQL.
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
    }
}

#[allow(non_snake_case)]
pub fn SaveNote() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveNote {
            upsert_notes(object: $input.note)
        }
    }
}

distributed::projection! {
    pub const NOTES: ProjectionDescriptor<EventualOnly> = {
        name: "project_notes",
        version: 1,
        model: Notes,
        on {
            events: [NoteCreatedDomainEvent, NoteRenamedDomainEvent],
            mutation: SaveNote,
            input: { note: body },
        },
    };
}

fn projections() -> LocalProjectionMounts {
    LocalProjectionMounts::builder(APPLICATION, "domain-events")
        .eventual(NOTES)
        .build()
        .expect("projection catalog")
}

fn note_routes<St: ServiceStores>(stores: &St) -> Routes<AggregateDependencies<St, Note>> {
    Routes::for_aggregate(stores)
        .mount(Create)
        .mount(Rename)
        .consume_projection(projections().projector(NOTES))
}

fn service(stores: &SqliteStores, bus: RedisStreamBus) -> Service {
    Service::new()
        .named(APPLICATION)
        .routes(note_routes(stores))
        .with_bus(bus)
}

fn session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "alice");
    session
}

/// Wait until the outbox has published every event to Redis.
async fn published(stores: &SqliteStores) {
    let outbox = stores.events.outbox_store();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut waiting = 0;
        for status in [OutboxMessageStatus::Pending, OutboxMessageStatus::InFlight] {
            waiting += outbox
                .messages_by_status(status, usize::MAX)
                .await
                .expect("outbox status")
                .len();
        }
        let failed = outbox
            .messages_by_status(OutboxMessageStatus::Failed, usize::MAX)
            .await
            .expect("outbox status");
        assert!(failed.is_empty(), "an outbox publish failed: {failed:?}");
        if waiting == 0 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{waiting} events left unpublished"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn notes(stores: &SqliteStores) -> Vec<(String, String, String)> {
    sqlx::query_as("SELECT note_id, owner_id, title FROM notes ORDER BY note_id")
        .fetch_all(stores.events.pool())
        .await
        .expect("read notes")
}

/// Receipts, stream heads and recorded changes of every projection.
async fn evidence(stores: &SqliteStores) -> (i64, i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM projection_input_receipts), \
         (SELECT COUNT(*) FROM projection_stream_heads), \
         (SELECT COUNT(*) FROM projection_changes)",
    )
    .fetch_one(stores.events.pool())
    .await
    .expect("read projection evidence")
}

/// How many entries of `stream` Redis has delivered to `group`.
async fn entries_read(url: &str, stream: &str, group: &str) -> i64 {
    let client = redis::Client::open(url).expect("redis url");
    let mut conn = client
        .get_multiplexed_async_connection()
        .await
        .expect("redis connection");
    let groups: Vec<std::collections::HashMap<String, redis::Value>> = redis::cmd("XINFO")
        .arg("GROUPS")
        .arg(stream)
        .query_async(&mut conn)
        .await
        .expect("XINFO GROUPS");
    let group = groups
        .iter()
        .find(|info| {
            matches!(info.get("name"), Some(redis::Value::BulkString(name)) if name == group.as_bytes())
        })
        .unwrap_or_else(|| panic!("group {group} on {stream}"));
    match group.get("entries-read") {
        Some(redis::Value::Int(read)) => *read,
        other => panic!("entries-read of {stream}: {other:?}"),
    }
}

#[tokio::test]
async fn a_modeled_projector_orders_redis_deliveries_by_the_event() {
    let Some(url) = super::redis_url() else {
        return;
    };
    let path = std::env::temp_dir().join(format!(
        "redis-modeled-projector-{}.db",
        uuid::Uuid::now_v7().simple()
    ));
    let stores = SqliteStores::connect(&format!("sqlite:{}?mode=rwc", path.display()))
        .await
        .expect("sqlite stores");
    stores
        .bootstrap_read_models(ReadModels::new(APPLICATION).model::<Notes>().catalog())
        .await
        .expect("read-model tables");
    let bus = RedisStreamBus::connect(&url)
        .expect("redis url")
        .namespace(super::unique("projector"));

    let writer = service(&stores, bus.clone());
    for (command, note_id, title) in [
        ("note.create", "n1", "first"),
        ("note.create", "n2", "second"),
        ("note.rename", "n1", "first, renamed"),
    ] {
        common::commands::dispatch(
            &writer,
            command,
            json!({ "note_id": note_id, "title": title }),
            session(),
        )
        .await
        .unwrap_or_else(|error| panic!("{command} {note_id}: {error:?}"));
    }
    published(&stores).await;

    service(&stores, bus.clone())
        .run(RunOptions::until_idle())
        .await
        .expect("the projector drains the stream");
    let expected = vec![
        ("n1".into(), "alice".into(), "first, renamed".into()),
        ("n2".into(), "alice".into(), "second".into()),
    ];
    assert_eq!(notes(&stores).await, expected);
    let (receipts, heads, changes) = evidence(&stores).await;
    assert_eq!(receipts, 3, "one receipt per event");
    assert_eq!(heads, 2, "one head per aggregate stream");

    // A new consumer group: Redis delivers every entry again, from the start.
    let events = bus.stream(MessageKind::Event).expect("event stream");
    service(&stores, bus.group("replay"))
        .run(RunOptions::until_idle())
        .await
        .expect("the replaying group drains the stream");
    assert_eq!(
        entries_read(&url, &events, "replay").await,
        3,
        "the replaying group was delivered every event"
    );
    assert_eq!(notes(&stores).await, expected);
    assert_eq!(
        evidence(&stores).await,
        (receipts, heads, changes),
        "every replayed input is a duplicate: nothing is written"
    );

    drop(stores);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
    }
}
