//! The `ContentRollout` cell on the in-process reference host, driven by a
//! `ManualClock`: only a content admin starts a rollout, the cell freezes →
//! applies → settles on its own schedule, one rollout at a time, and a zone
//! following it (`zone_step`) freezes, then switches and resumes.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use distributed::clock::ManualClock;
use distributed::microsvc::cell_host::{
    AggregateCell, CellCommandIdentity, CellStreamStore, CelldCommandHost, InternalHttpSecret,
};
use distributed::microsvc::CausalDispatchError;
use distributed::microsvc::{Routes, Service, Session, ROLE_KEY, USER_ID_KEY};
use distributed::{AggregateRepository, StreamIdentity};
use distributed_game::cell::command_id_for;
use distributed_game::world::content_rollout::{
    content_rollout_routes, mount_content_rollout, verify_manifest, zone_step, ContentRollout,
    ZoneStep, CONTENT_ADMIN_ROLE, PHASE_APPLIED, PHASE_FREEZING, PHASE_RUNNING, START,
};
use serde_json::{json, Value};

const T0: u64 = 1_700_000_000_000;

fn cell(clock: &ManualClock) -> AggregateCell<ContentRollout> {
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("ContentRollout", "world").unwrap())
            .with_clock(clock.clone());
    mount_content_rollout(AggregateCell::from_store(store).unwrap())
}

fn session(admin: bool) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "admin:dev");
    if admin {
        session.set(ROLE_KEY, CONTENT_ADMIN_ROLE);
    }
    session
}

async fn start(
    cell: &AggregateCell<ContentRollout>,
    id: &str,
    version: &str,
    admin: bool,
) -> Result<Value, CausalDispatchError> {
    let identity = CellCommandIdentity::new("test", "admin:dev", command_id_for("t", id)).unwrap();
    let input = json!({
        "world": "world", "version": version, "notes": format!("{version} notes"),
        "freeze_ms": 2_000, "hard": false,
    });
    cell.dispatch_idempotent(START, &identity, input, session(admin))
        .await
        .map(|r| r.payload().clone())
}

async fn state(
    cell: &AggregateCell<ContentRollout>,
) -> distributed_game::world::content_rollout::ContentState {
    cell.load().await.unwrap().expect("rollout").state()
}

#[tokio::test]
async fn an_admin_rolls_content_out_on_the_cells_own_schedule() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(T0));
    let cell = cell(&clock);

    assert!(
        start(&cell, "a", "frostfall", false).await.is_err(),
        "not a content admin"
    );
    let receipt = start(&cell, "b", "frostfall", true).await.unwrap();
    assert_eq!(receipt["phase"], PHASE_FREEZING);
    let s = state(&cell).await;
    assert_eq!((s.version.as_str(), s.target.as_str()), ("", "frostfall"));
    assert_eq!(s.notes, "frostfall notes");
    assert_eq!(s.manifest_url, None);
    assert_eq!(s.target_manifest_url, None);
    assert!(
        start(&cell, "c", "emberfall", true).await.is_err(),
        "one rollout at a time"
    );
    // A zone following it freezes, once.
    assert_eq!(zone_step(&s, "", false), ZoneStep::Freeze);
    assert_eq!(zone_step(&s, "", true), ZoneStep::Stay);

    // The freeze holds for `freeze_ms`, then the version applies.
    clock.advance(Duration::from_millis(1_999));
    assert!(cell.fire_due_schedules().await.unwrap().fired.is_empty());
    clock.advance(Duration::from_millis(1));
    assert_eq!(cell.fire_due_schedules().await.unwrap().fired.len(), 1);
    let s = state(&cell).await;
    assert_eq!(s.phase, PHASE_APPLIED);
    assert_eq!(s.version, "frostfall");
    assert_eq!(zone_step(&s, "", true), ZoneStep::Apply("frostfall".into()));

    // …and the rollout settles; a zone that slept through it catches up.
    clock.advance(Duration::from_millis(3_000));
    assert_eq!(cell.fire_due_schedules().await.unwrap().fired.len(), 1);
    let s = state(&cell).await;
    assert_eq!(s.phase, PHASE_RUNNING);
    assert_eq!(
        zone_step(&s, "", false),
        ZoneStep::Apply("frostfall".into())
    );
    assert_eq!(zone_step(&s, "frostfall", false), ZoneStep::Stay);
    assert!(
        start(&cell, "d", "frostfall", true).await.is_err(),
        "that version is live"
    );
    start(&cell, "e", "emberfall", true).await.unwrap();
}

#[test]
fn route_aggregate_addresses_the_world_shard() {
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("ContentRollout", "world").unwrap());
    let repo = AggregateRepository::<_, ContentRollout>::new(store);
    let service = Arc::new(
        Service::new()
            .named("rollout-route")
            .routes(content_rollout_routes(Routes::new().with_repo(repo))),
    );
    CelldCommandHost::new(
        "http://127.0.0.1:1",
        service,
        InternalHttpSecret::new("test-only-internal-secret-32-bytes").unwrap(),
    )
    .unwrap()
    .route_aggregate::<ContentRollout>()
    .expect("rollout commands declare the world shard");
}

#[tokio::test]
async fn a_rebuilt_cell_replays_the_scheduled_rollout() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(T0));
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("ContentRollout", "world").unwrap())
            .with_clock(clock.clone());
    let cell = mount_content_rollout(AggregateCell::from_store(store.clone()).unwrap());
    start(&cell, "rebuild", "frostfall", true).await.unwrap();
    clock.advance(Duration::from_millis(2_000));
    assert_eq!(cell.fire_due_schedules().await.unwrap().fired.len(), 1);
    clock.advance(Duration::from_millis(3_000));
    assert_eq!(cell.fire_due_schedules().await.unwrap().fired.len(), 1);
    drop(cell);

    let rebuilt = mount_content_rollout(AggregateCell::from_store(store).unwrap());
    let s = rebuilt.load().await.unwrap().expect("rollout").state();
    assert_eq!(s.phase, PHASE_RUNNING);
    assert_eq!(s.version, "frostfall");
}

#[tokio::test]
async fn a_rollout_can_carry_a_cdn_chunk_index_pointer() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(T0));
    let cell = cell(&clock);
    let identity =
        CellCommandIdentity::new("test", "admin:dev", command_id_for("t", "manifest")).unwrap();
    let sha = "ab".repeat(32);
    let input = json!({
        "world": "world",
        "version": "openworld",
        "notes": "cdn chunks",
        "freeze_ms": 2_000,
        "hard": false,
        "manifest_url": "https://cdn.example/world/openworld/index.json",
        "manifest_sha256": sha,
    });
    cell.dispatch_idempotent(START, &identity, input, session(true))
        .await
        .unwrap();
    let s = state(&cell).await;
    assert_eq!(
        s.target_manifest_url.as_deref(),
        Some("https://cdn.example/world/openworld/index.json")
    );
    assert_eq!(s.target_manifest_sha256.as_deref(), Some(sha.as_str()));
    assert_eq!(s.manifest_url, None);

    clock.advance(Duration::from_millis(2_000));
    assert_eq!(cell.fire_due_schedules().await.unwrap().fired.len(), 1);
    let s = state(&cell).await;
    assert_eq!(s.version, "openworld");
    assert_eq!(
        s.manifest_url.as_deref(),
        Some("https://cdn.example/world/openworld/index.json")
    );
    assert_eq!(s.manifest_sha256.as_deref(), Some(sha.as_str()));
    assert_eq!(s.target_manifest_url, None);

    let bad = CellCommandIdentity::new("test", "admin:dev", command_id_for("t", "bad")).unwrap();
    clock.advance(Duration::from_millis(3_000));
    cell.fire_due_schedules().await.unwrap();
    assert!(cell
        .dispatch_idempotent(
            START,
            &bad,
            json!({
                "world": "world", "version": "broken", "notes": "",
                "freeze_ms": 2_000, "hard": false,
                "manifest_url": "https://cdn.example/world/broken/index.json",
            }),
            session(true),
        )
        .await
        .is_err());

    // Every phase change left as an outward event.
    let events: Vec<_> = cell
        .durable_outbox()
        .unwrap()
        .into_iter()
        .map(|m| m.event_type)
        .collect();
    for name in ["content.freezing", "content.applied", "content.settled"] {
        assert!(
            events
                .iter()
                .any(|e| e.contains(name.split('.').nth(1).unwrap())),
            "{name} in {events:?}"
        );
    }
}

#[tokio::test]
async fn a_verified_manifest_survives_reload_and_a_bad_pack_rolls_back() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(T0));
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("ContentRollout", "world").unwrap())
            .with_clock(clock.clone());
    let cell = mount_content_rollout(AggregateCell::from_store(store.clone()).unwrap());
    let body = br#"{"chunks":["pit.0.0"]}"#;
    let sha = {
        use sha2::{Digest, Sha256};
        Sha256::digest(body)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    assert!(verify_manifest(body, &sha));
    assert!(!verify_manifest(b"tampered", &sha));

    let identity =
        CellCommandIdentity::new("test", "admin:dev", command_id_for("t", "good")).unwrap();
    cell.dispatch_idempotent(
        START,
        &identity,
        json!({
            "world": "world",
            "version": "frostfall",
            "notes": "good",
            "freeze_ms": 2_000,
            "hard": false,
            "manifest_url": "https://cdn.example/mobpit/frostfall/index.json",
            "manifest_sha256": sha,
        }),
        session(true),
    )
    .await
    .unwrap();

    let restored = mount_content_rollout(AggregateCell::from_store(store.clone()).unwrap());
    let freezing = state(&restored).await;
    assert_eq!(freezing.phase, PHASE_FREEZING);
    assert_eq!(freezing.target, "frostfall");

    clock.advance(Duration::from_millis(2_000));
    restored.fire_due_schedules().await.unwrap();
    clock.advance(Duration::from_millis(3_000));
    restored.fire_due_schedules().await.unwrap();
    assert_eq!(state(&restored).await.version, "frostfall");

    let bad = CellCommandIdentity::new("test", "admin:dev", command_id_for("t", "bad")).unwrap();
    restored
        .dispatch_idempotent(
            START,
            &bad,
            json!({
                "world": "world",
                "version": "emberfall",
                "notes": "bad pack",
                "freeze_ms": 2_000,
                "hard": false,
            }),
            session(true),
        )
        .await
        .unwrap();
    clock.advance(Duration::from_millis(2_000));
    restored.fire_due_schedules().await.unwrap();
    clock.advance(Duration::from_millis(3_000));
    restored.fire_due_schedules().await.unwrap();
    assert_eq!(state(&restored).await.version, "emberfall");

    let rollback =
        CellCommandIdentity::new("test", "admin:dev", command_id_for("t", "rollback")).unwrap();
    restored
        .dispatch_idempotent(
            START,
            &rollback,
            json!({
                "world": "world",
                "version": "frostfall",
                "notes": "rollback",
                "freeze_ms": 2_000,
                "hard": true,
                "manifest_url": "https://cdn.example/mobpit/frostfall/index.json",
                "manifest_sha256": sha,
            }),
            session(true),
        )
        .await
        .unwrap();
    clock.advance(Duration::from_millis(2_000));
    restored.fire_due_schedules().await.unwrap();
    let rolled = state(&restored).await;
    assert_eq!(rolled.version, "frostfall");
    assert_eq!(rolled.manifest_sha256.as_deref(), Some(sha.as_str()));
}
