//! The `PlayerPresence` cell on the in-process reference host: lifecycle
//! facts from a trusted fact session set online / away / offline, a fact
//! emitted before the current one is ignored, and a command without a
//! stamp is refused.

use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity, CellStreamStore};
use distributed::microsvc::CausalDispatchError;
use distributed::microsvc::{Session, USER_ID_KEY};
use distributed::StreamIdentity;
use distributed_game::cell::command_id_for;
use distributed_game::lifecycle::{
    CONNECTION_LOST, PLAYER_DISCONNECTED, PLAYER_JOINED, PLAYER_LEFT, PLAYER_RECONNECTED,
};
use distributed_game::world::player_presence::{
    mount_player_presence, LifecycleInput, PlayerPresence, STATUS_AWAY, STATUS_OFFLINE,
    STATUS_ONLINE,
};
use distributed_game::FactStamp;
use serde_json::{json, Value};

fn cell() -> AggregateCell<PlayerPresence> {
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("PlayerPresence", "alice").unwrap());
    mount_player_presence(AggregateCell::from_store(store).unwrap())
}

fn session(principal: &str, stamp: Option<&FactStamp>) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, principal);
    if let Some(stamp) = stamp {
        for (key, value) in stamp.session_vars() {
            session.set(key, value);
        }
    }
    session
}

fn stamp(zone: &str, seq: u64, at_ms: u64) -> FactStamp {
    FactStamp {
        zone_id: zone.into(),
        tick: seq,
        emitted_at_ms: at_ms,
        activation: 1,
        seq,
        ..FactStamp::default()
    }
}

async fn dispatch(
    cell: &AggregateCell<PlayerPresence>,
    id: &str,
    command: &str,
    input: Value,
    session: Session,
) -> Result<Value, CausalDispatchError> {
    let identity = CellCommandIdentity::new("test", "alice", command_id_for("t", id)).unwrap();
    cell.dispatch_idempotent(command, &identity, input, session)
        .await
        .map(|r| r.payload().clone())
}

async fn current(cell: &AggregateCell<PlayerPresence>) -> Option<(String, String)> {
    cell.load()
        .await
        .unwrap()
        .and_then(|p| p.current().map(|c| (c.zone.clone(), c.status.clone())))
}

#[tokio::test]
async fn lifecycle_facts_drive_online_away_and_offline() {
    let cell = cell();
    dispatch(
        &cell,
        "join",
        PLAYER_JOINED,
        json!({ "zone": "pit.0.0", "via": "ticket" }),
        session("alice", Some(&stamp("pit.0.0", 1, 1_000))),
    )
    .await
    .unwrap();
    assert_eq!(
        current(&cell).await,
        Some(("pit.0.0".into(), STATUS_ONLINE.into()))
    );

    dispatch(
        &cell,
        "lost",
        CONNECTION_LOST,
        json!({ "zone": "pit.0.0", "grace_ms": 5_000, "cause": "dropped" }),
        session("alice", Some(&stamp("pit.0.0", 2, 1_100))),
    )
    .await
    .unwrap();
    assert_eq!(
        current(&cell).await,
        Some(("pit.0.0".into(), STATUS_AWAY.into()))
    );

    dispatch(
        &cell,
        "back",
        PLAYER_RECONNECTED,
        json!({ "zone": "pit.0.0" }),
        session("alice", Some(&stamp("pit.0.0", 3, 1_200))),
    )
    .await
    .unwrap();
    assert_eq!(
        current(&cell).await,
        Some(("pit.0.0".into(), STATUS_ONLINE.into()))
    );

    dispatch(
        &cell,
        "left",
        PLAYER_LEFT,
        json!({ "zone": "pit.0.0", "reason": "handoff" }),
        session("alice", Some(&stamp("pit.0.0", 4, 1_300))),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "join-b",
        PLAYER_JOINED,
        json!({ "zone": "pit.1.0", "via": "handoff", "from_zone": "pit.0.0" }),
        session("alice", Some(&stamp("pit.1.0", 1, 1_400))),
    )
    .await
    .unwrap();
    assert_eq!(
        current(&cell).await,
        Some(("pit.1.0".into(), STATUS_ONLINE.into()))
    );

    dispatch(
        &cell,
        "gone",
        PLAYER_DISCONNECTED,
        json!({ "zone": "pit.1.0" }),
        session("alice", Some(&stamp("pit.1.0", 2, 2_000))),
    )
    .await
    .unwrap();
    assert_eq!(
        current(&cell).await,
        Some(("pit.1.0".into(), STATUS_OFFLINE.into()))
    );
}

#[tokio::test]
async fn a_late_fact_does_not_overwrite_a_newer_entry() {
    let cell = cell();
    dispatch(
        &cell,
        "join-b",
        PLAYER_JOINED,
        json!({ "zone": "pit.1.0", "via": "handoff", "from_zone": "pit.0.0" }),
        session("alice", Some(&stamp("pit.1.0", 1, 2_000))),
    )
    .await
    .unwrap();
    let receipt = dispatch(
        &cell,
        "late-left",
        PLAYER_LEFT,
        json!({ "zone": "pit.0.0", "reason": "handoff" }),
        session("alice", Some(&stamp("pit.0.0", 4, 1_500))),
    )
    .await
    .unwrap();
    assert_eq!(receipt["applied"], false);
    assert_eq!(
        current(&cell).await,
        Some(("pit.1.0".into(), STATUS_ONLINE.into()))
    );
}

#[tokio::test]
async fn lifecycle_commands_need_a_fact_stamp() {
    let cell = cell();
    assert!(dispatch(
        &cell,
        "no-stamp",
        PLAYER_JOINED,
        json!({ "zone": "pit.0.0", "via": "ticket" }),
        session("alice", None),
    )
    .await
    .is_err());
}

#[test]
fn apply_lifecycle_is_deterministic_and_ignores_late_facts() {
    let mut presence = PlayerPresence::default();
    let join = LifecycleInput {
        zone: "pit.1.0".into(),
        via: Some("handoff".into()),
        from_zone: Some("pit.0.0".into()),
        reason: None,
        grace_ms: None,
        cause: None,
    };
    assert!(presence
        .apply_lifecycle("alice", PLAYER_JOINED, &join, &stamp("pit.1.0", 1, 2_000))
        .unwrap());
    let left = LifecycleInput {
        zone: "pit.0.0".into(),
        via: None,
        from_zone: None,
        reason: Some("handoff".into()),
        grace_ms: None,
        cause: None,
    };
    assert!(!presence
        .apply_lifecycle("alice", PLAYER_LEFT, &left, &stamp("pit.0.0", 4, 1_500))
        .unwrap());
    assert_eq!(
        presence
            .current()
            .map(|c| (c.zone.as_str(), c.status.as_str())),
        Some(("pit.1.0", STATUS_ONLINE))
    );
}

#[tokio::test]
async fn reloaded_history_keeps_reconnect_after_out_of_order_facts() {
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("PlayerPresence", "alice").unwrap());
    let cell = mount_player_presence(AggregateCell::from_store(store.clone()).unwrap());
    dispatch(
        &cell,
        "join-a",
        PLAYER_JOINED,
        json!({ "zone": "pit.0.0", "via": "ticket" }),
        session("alice", Some(&stamp("pit.0.0", 1, 1_000))),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "join-b",
        PLAYER_JOINED,
        json!({ "zone": "pit.1.0", "via": "handoff", "from_zone": "pit.0.0" }),
        session("alice", Some(&stamp("pit.1.0", 3, 3_000))),
    )
    .await
    .unwrap();
    // Late leave from the room already left, and a reconnect that was
    // emitted before the handoff join.
    let late_left = dispatch(
        &cell,
        "late-left",
        PLAYER_LEFT,
        json!({ "zone": "pit.0.0", "reason": "handoff" }),
        session("alice", Some(&stamp("pit.0.0", 2, 2_000))),
    )
    .await
    .unwrap();
    assert_eq!(late_left["applied"], false);

    let restored = mount_player_presence(AggregateCell::from_store(store).unwrap());
    assert_eq!(
        current(&restored).await,
        Some(("pit.1.0".into(), STATUS_ONLINE.into()))
    );
    dispatch(
        &restored,
        "reconnect",
        PLAYER_RECONNECTED,
        json!({ "zone": "pit.1.0" }),
        session("alice", Some(&stamp("pit.1.0", 4, 4_000))),
    )
    .await
    .unwrap();
    let stale_away = dispatch(
        &restored,
        "stale-away",
        CONNECTION_LOST,
        json!({ "zone": "pit.1.0", "grace_ms": 5_000, "cause": "dropped" }),
        session("alice", Some(&stamp("pit.1.0", 3, 3_500))),
    )
    .await
    .unwrap();
    assert_eq!(stale_away["applied"], false);
    assert_eq!(
        current(&restored).await,
        Some(("pit.1.0".into(), STATUS_ONLINE.into()))
    );
}
