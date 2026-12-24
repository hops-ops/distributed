//! Mob Pit `crawler.record_kill` with a local analytics sink.
//!
//! The native cell host mounts the same `RecordKill` command the Crawler
//! cell runs. A failed sink and a full queue must not fail the command, the
//! `player_stats` projection, or a read after the read-model connection is
//! opened again.

use std::time::Duration;

use distributed::bus::{Bus, Message, RunOptions, SqliteBus};
use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity};
use distributed::microsvc::{Session, USER_ID_KEY};
use distributed::SqliteRepository;
use game_demos::analytics::{spawn_forwarder, start, SinkMode};
use game_demos::common::random_hex;
use mobpit_crawler::{Crawler, RecordKill, RECORD_KILL};
use mobpit_service::{open_shared_sqlite, projection_service, read_model_catalog};
use serde_json::json;

fn session(principal: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, principal);
    session
}

async fn settle_kill(mode: SinkMode) -> (game_demos::analytics::LocalAnalytics, String, String) {
    let analytics = start(mode);
    let cell = AggregateCell::<Crawler>::new("dev-ana")
        .unwrap()
        .mount(RecordKill)
        .with_analytics(analytics.client.clone());
    let command_id = distributed_game::cell::command_id_for("mobpit-analytics", "kill-1");
    let identity = CellCommandIdentity::new("mobpit-analytics", "dev-ana", &command_id).unwrap();
    let result = cell
        .dispatch_idempotent(
            RECORD_KILL,
            &identity,
            json!({ "mob": "pit-1/kill-1", "tier": 2, "name": "hidden-name" }),
            session("dev-ana"),
        )
        .await
        .expect("record_kill succeeds while analytics is degraded");
    assert_eq!(result.payload()["xp"], 25);

    let dir = std::env::temp_dir().join(format!("mobpit-analytics-{}", random_hex(8)));
    std::fs::create_dir_all(&dir).unwrap();
    let bus_url = format!("sqlite:{}", dir.join("bus.db").display());
    let db_url = format!("sqlite:{}?mode=rwc", dir.join("service.db").display());
    let pool = open_shared_sqlite(&bus_url).await.unwrap();
    let bus = SqliteBus::new(pool.clone());
    bus.ensure_tables().await.unwrap();
    spawn_forwarder(pool.clone(), analytics.client.clone());
    for message in cell.durable_outbox().unwrap() {
        bus.publish_message(Message::from(message)).await.unwrap();
    }

    let repo = SqliteRepository::connect_and_migrate(&db_url)
        .await
        .unwrap();
    repo.bootstrap_table_schema_for_dev(&read_model_catalog().table_registry().unwrap())
        .await
        .unwrap();
    projection_service(repo.clone())
        .with_bus(SqliteBus::new(pool))
        .run(RunOptions::until_idle())
        .await
        .unwrap();

    let row = read_stats(&db_url).await;
    assert_eq!(row, ("dev-ana".into(), "hidden-name".into(), 25, 1, 1));

    // Reconnect: a new connection to the same read model still sees the row.
    let again = read_stats(&db_url).await;
    assert_eq!(again, row);
    (analytics, db_url, command_id)
}

async fn read_stats(db_url: &str) -> (String, String, i64, i64, i64) {
    let repo = SqliteRepository::connect_and_migrate(db_url).await.unwrap();
    sqlx::query_as("SELECT player_id, name, xp, kills, level FROM player_stats")
        .fetch_one(repo.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn record_kill_projects_and_reads_when_the_analytics_sink_fails() {
    let (analytics, _, _) = settle_kill(SinkMode::Fail).await;
    analytics.client.flush().await;
    assert!(
        analytics.client.failed() > 0,
        "failed sink must be counted, failed={}",
        analytics.client.failed()
    );
    analytics.client.shutdown().await;
}

#[tokio::test]
async fn record_kill_projects_and_reads_when_the_analytics_queue_is_full() {
    let analytics = start(SinkMode::Full);
    // Occupy the worker and the single queue slot before the kill.
    let filler = distributed::analytics::AnalyticsEvent {
        event_name: "command.crawler.record_kill".into(),
        distinct_id: "dev-ana".into(),
        group_id: None,
        org_id: None,
        timestamp: "2024-01-01T00:00:00.000Z".into(),
        properties: serde_json::Map::new(),
        source: distributed::analytics::AnalyticsSource::Command,
    };
    analytics.client.record(filler.clone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    analytics.client.record(filler.clone());
    analytics.client.record(filler);

    let cell = AggregateCell::<Crawler>::new("dev-ana")
        .unwrap()
        .mount(RecordKill)
        .with_analytics(analytics.client.clone());
    let command_id = distributed_game::cell::command_id_for("mobpit-analytics", "kill-full");
    let identity = CellCommandIdentity::new("mobpit-analytics", "dev-ana", &command_id).unwrap();
    cell.dispatch_idempotent(
        RECORD_KILL,
        &identity,
        json!({ "mob": "pit-1/kill-full", "tier": 2, "name": "hidden-name" }),
        session("dev-ana"),
    )
    .await
    .expect("record_kill succeeds when the analytics queue is full");

    let dir = std::env::temp_dir().join(format!("mobpit-analytics-full-{}", random_hex(8)));
    std::fs::create_dir_all(&dir).unwrap();
    let bus_url = format!("sqlite:{}", dir.join("bus.db").display());
    let db_url = format!("sqlite:{}?mode=rwc", dir.join("service.db").display());
    let pool = open_shared_sqlite(&bus_url).await.unwrap();
    let bus = SqliteBus::new(pool.clone());
    bus.ensure_tables().await.unwrap();
    for message in cell.durable_outbox().unwrap() {
        bus.publish_message(Message::from(message)).await.unwrap();
    }
    let repo = SqliteRepository::connect_and_migrate(&db_url)
        .await
        .unwrap();
    repo.bootstrap_table_schema_for_dev(&read_model_catalog().table_registry().unwrap())
        .await
        .unwrap();
    projection_service(repo)
        .with_bus(SqliteBus::new(pool))
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    let row = read_stats(&db_url).await;
    assert_eq!(row.2, 25);
    assert_eq!(row.3, 1);
    assert!(
        analytics.client.dropped() > 0,
        "full queue must drop analytics, dropped={}",
        analytics.client.dropped()
    );
}

#[tokio::test]
async fn recording_sink_keeps_allowlisted_kill_fields_and_omits_the_name() {
    let (analytics, _, command_id) = settle_kill(SinkMode::Memory).await;
    let sink = analytics.sink.clone().expect("memory sink");
    let mut command = None;
    let mut killed = None;
    for _ in 0..50 {
        analytics.client.flush().await;
        for event in sink.events() {
            if event
                .properties
                .get("command_id")
                .and_then(|value| value.as_str())
                == Some(command_id.as_str())
            {
                command = Some(event.clone());
            }
            if event
                .properties
                .get("domain_event")
                .and_then(|value| value.as_str())
                == Some(mobpit_crawler::MOB_KILLED_EVENT)
            {
                killed = Some(event.clone());
            }
        }
        if command.is_some() && killed.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let command = command.expect("record_kill reached the local sink");
    let killed = killed.expect("crawler.mob_killed reached the local sink");
    assert_eq!(command.distinct_id, "dev-ana");
    assert_eq!(command.properties["outcome"], "ok");
    assert_eq!(killed.properties["xp"], 25);
    assert_eq!(killed.properties["kills"], 1);
    assert!(killed.properties.get("name").is_none());
    assert!(!killed.to_json().to_string().contains("hidden-name"));
    analytics.client.shutdown().await;
}
