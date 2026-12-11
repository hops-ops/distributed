//! A borough's domain events can reach the bus out of order, as a Crawler's
//! kills can (see `reordered_kills.rs`): celld's outbox Queue retries a
//! refused relay after the next event went through. Each event carries the
//! whole borough, so a late `borough.event_started` must not bring back an
//! event that has already ended.

use std::time::{Duration, SystemTime};

use distributed::bus::{Bus, Message, RunOptions, SqliteBus};
use distributed::clock::ManualClock;
use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity, CellStreamStore};
use distributed::microsvc::{Session, USER_ID_KEY};
use distributed::{SqliteRepository, StreamIdentity};
use game_demos::common::random_hex;
use mobpit_service::{open_shared_sqlite, projection_service, read_model_catalog};
use mobpit_tiers::{mount_borough, Borough, EVENT_FIRST_MS, EVENT_LENGTH_MS, ROOM_AWAKE};
use serde_json::json;

/// The borough `0.0`'s domain events of one world event (started, ended),
/// oldest first.
async fn one_world_event() -> Vec<Message> {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_000));
    let store = CellStreamStore::for_identity(StreamIdentity::new("Borough", "0.0").unwrap())
        .with_clock(clock.clone());
    let borough = mount_borough(AggregateCell::<Borough>::from_store(store).unwrap());
    let mut session = Session::new();
    session.set(USER_ID_KEY, "zone:pit.1.1");
    let identity = CellCommandIdentity::new(
        "test",
        "zone:pit.1.1",
        distributed_game::cell::command_id_for("t", "awake"),
    )
    .unwrap();
    borough
        .dispatch_idempotent(
            ROOM_AWAKE,
            &identity,
            json!({ "borough": "0.0", "room": "pit.1.1" }),
            session,
        )
        .await
        .unwrap();
    for wait in [EVENT_FIRST_MS, EVENT_LENGTH_MS] {
        clock.advance(Duration::from_millis(wait));
        assert_eq!(borough.fire_due_schedules().await.unwrap().fired.len(), 1);
    }
    let mut events = borough.durable_outbox().unwrap();
    events.sort_by_key(|message| message.source_sequence);
    let events: Vec<Message> = events.into_iter().map(Message::from).collect();
    let names: Vec<&str> = events.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["borough.event_started", "borough.event_ended"]);
    events
}

#[tokio::test]
async fn a_borough_event_relayed_late_does_not_restart_an_ended_world_event() {
    let dir = std::env::temp_dir().join(format!("mobpit-reordered-boroughs-{}", random_hex(10)));
    std::fs::create_dir_all(&dir).unwrap();
    let bus_url = format!("sqlite:{}", dir.join("bus.db").display());
    let db_url = format!("sqlite:{}?mode=rwc", dir.join("service.db").display());

    let repo = SqliteRepository::connect_and_migrate(&db_url)
        .await
        .unwrap();
    repo.bootstrap_table_schema_for_dev(&read_model_catalog().table_registry().unwrap())
        .await
        .unwrap();
    let pool = open_shared_sqlite(&bus_url).await.unwrap();
    let bus = SqliteBus::new(pool.clone());
    bus.ensure_tables().await.unwrap();

    // `event_ended` is relayed first; `event_started`'s retry lands after it.
    let mut events = one_world_event().await;
    events.reverse();
    for event in events {
        bus.publish_message(event).await.unwrap();
    }
    projection_service(repo.clone())
        .with_bus(SqliteBus::new(pool))
        .run(RunOptions::until_idle())
        .await
        .unwrap();

    let rows: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT borough, event, event_until_ms FROM boroughs")
            .fetch_all(repo.pool())
            .await
            .unwrap();
    assert_eq!(rows, vec![("0.0".into(), String::new(), 0)]);
    let _ = std::fs::remove_dir_all(&dir);
}
