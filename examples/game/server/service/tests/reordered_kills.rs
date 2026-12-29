//! A Crawler's `crawler.mob_killed` domain events can reach the bus out of
//! order: celld's outbox Queue retries a refused relay after its
//! `retry_delay` while later kills are relayed at once (a kill settled before
//! the zone server attached its projection bus is the common case). Each
//! event carries the Crawler's whole post-kill state, so a late, older one
//! must not overwrite the newer row.
//!
//! No celld here: the events are the real ones a Crawler commit captures,
//! published onto the SQLite bus in the order a Queue retry produces.

use distributed::bus::{Bus, Message, RunOptions, SqliteBus};
use distributed::outbox::OutboxMessageStatus;
use distributed::outbox_worker::OutboxStore;
use distributed::{Aggregate, AggregateBuilder, InMemoryRepository, SqliteRepository};
use game_demos::common::random_hex;
use mobpit_crawler::{Crawler, RecordKillInput};
use mobpit_service::{open_shared_sqlite, projection_service, read_model_catalog};

/// The domain events of two kills credited to `dev-ana`, oldest first.
async fn two_kills() -> Vec<Message> {
    let events = InMemoryRepository::new();
    let crawlers = events.clone().aggregate::<Crawler>();
    let mut ana = Crawler::default();
    for (mob, tier) in [("pit-1/k0", 2), ("pit-1/k1", 3)] {
        let input = RecordKillInput {
            mob: mob.into(),
            tier,
            name: "ana".into(),
            companion: Some(3),
        };
        // The cell's command causes the event, as a settled fact's does.
        ana.entity_mut().set_causation_id(format!("kill-{mob}"));
        ana.record_kill("dev-ana", input).unwrap();
        crawlers.publish_events().commit(&mut ana).await.unwrap();
    }
    let mut published = events
        .outbox_store()
        .messages_by_status(OutboxMessageStatus::Pending, usize::MAX)
        .await
        .unwrap();
    published.sort_by_key(|message| message.source_sequence);
    let kills: Vec<Message> = published.into_iter().map(Message::from).collect();
    assert_eq!(kills.len(), 2, "one domain event per kill");
    kills
}

#[tokio::test]
async fn a_kill_relayed_late_does_not_roll_player_stats_back() {
    let dir = std::env::temp_dir().join(format!("mobpit-reordered-{}", random_hex(10)));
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

    // The second kill is relayed first; the first one's retry lands after it.
    let mut kills = two_kills().await;
    kills.reverse();
    for kill in kills {
        bus.publish_message(kill).await.unwrap();
    }
    projection_service(repo.clone())
        .with_bus(SqliteBus::new(pool))
        .run(RunOptions::until_idle())
        .await
        .unwrap();

    let rows: Vec<(String, String, i64, i64, i64)> =
        sqlx::query_as("SELECT player_id, name, xp, kills, level FROM player_stats")
            .fetch_all(repo.pool())
            .await
            .unwrap();
    assert_eq!(rows, vec![("dev-ana".into(), "ana".into(), 85, 2, 2)]);
    let _ = std::fs::remove_dir_all(&dir);
}
