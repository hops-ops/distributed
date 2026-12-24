//! Mob Pit integration of the open-world game features: chunk streaming
//! names, proximity voice plans, match handoff tickets, and a content
//! rollout that carries a CDN chunk-index pointer.

use std::time::{Duration, SystemTime};

use distributed::clock::ManualClock;
use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity, CellStreamStore};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::StreamIdentity;
use distributed_game::cell::command_id_for;
use distributed_game::match_handoff::cell::{
    mount_match_instance, BEGIN_ALLOCATE, CLAIM_WINNER, RECORD_ALLOCATION, REQUEST,
};
use distributed_game::match_handoff::{
    AllocationRequest, FleetTier, InMemoryAllocator, JoinTicketClaims, JoinTicketKey,
    MatchAllocator, MatchId, MatchPhase,
};
use distributed_game::proximity_voice::{
    compute_subscription_delta, InMemoryVoiceProvider, ProximityVoiceRouter, SharedVoiceSafety,
    SubscriptionGate, VoiceParticipantState, VoiceRoomProvider,
};
use distributed_game::world::chunk_grid::ChunkCoord;
use distributed_game::world::content_rollout::{mount_content_rollout, CONTENT_ADMIN_ROLE, START};
use mobpit_rooms::{room_grid, streaming_rooms};
use serde_json::json;
use std::sync::Arc;

#[test]
fn pit_rooms_stream_through_the_chunk_grid() {
    let grid = room_grid();
    assert_eq!(grid.zone_id(ChunkCoord::new(0, 0)), "pit.0.0");
    let around = streaming_rooms("pit.1.-1", 1);
    assert_eq!(around.len(), 9);
    assert!(around.iter().any(|id| id == "pit.1.-1"));
    assert!(around.iter().any(|id| id == "pit.0.-1"));
}

#[test]
fn nearby_pit_players_are_audible_and_a_far_room_is_not() {
    let router = ProximityVoiceRouter::new(room_grid());
    let size = game_sim_room_size();
    let mut listener = VoiceParticipantState::new("ana", [1.0, 0.0, 1.0], "pit.0.0");
    listener.hearing_config.max_distance = size * 3.0;
    let mut near = VoiceParticipantState::new("bea", [size + 1.0, 0.0, 1.0], "pit.1.0");
    near.hearing_config.max_distance = size * 3.0;
    let mut far = VoiceParticipantState::new("cyd", [size * 4.0, 0.0, 1.0], "pit.4.0");
    far.hearing_config.max_distance = size * 3.0;
    let plan = router.plan_for(&listener, &[listener.clone(), near, far]);
    let speakers: Vec<_> = plan
        .speakers
        .iter()
        .map(|speaker| speaker.speaker_id.as_str())
        .collect();
    assert_eq!(speakers, vec!["bea"]);
}

fn game_sim_room_size() -> f32 {
    mobpit_rooms::room_grid().chunk_size
}

#[tokio::test]
async fn a_pit_match_claim_keeps_the_first_ticket_endpoint() {
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("MatchInstance", "pit-match").unwrap());
    let cell = mount_match_instance(AggregateCell::from_store(store).unwrap());
    let session = {
        let mut session = Session::new();
        session.set(USER_ID_KEY, "matchmaker");
        session
    };
    async fn dispatch(
        cell: &AggregateCell<distributed_game::match_handoff::cell::MatchAggregate>,
        session: &Session,
        id: &str,
        command: &str,
        input: serde_json::Value,
    ) {
        let identity =
            CellCommandIdentity::new("test", "pit-match", command_id_for("t", id)).unwrap();
        cell.dispatch_idempotent(command, &identity, input, session.clone())
            .await
            .unwrap();
    }
    dispatch(
        &cell,
        &session,
        "req",
        REQUEST,
        json!({
            "match_id": "pit-match",
            "zone_id": "pit.0.0",
            "party_id": null,
            "fleet_tier": "spot_standard",
            "roster": [{ "player_id": "ana", "play_session_id": "s-ana" }],
            "requested_at": 1
        }),
    )
    .await;
    dispatch(
        &cell,
        &session,
        "begin",
        BEGIN_ALLOCATE,
        json!({ "match_id": "pit-match" }),
    )
    .await;

    let allocator = InMemoryAllocator::new("local");
    let endpoint = allocator
        .allocate(AllocationRequest {
            match_id: MatchId::new("pit-match"),
            fleet_tier: FleetTier::SpotStandard,
            region: "local".into(),
            labels: Default::default(),
            attempt_id: "pit-match:1".into(),
        })
        .await
        .unwrap();
    dispatch(
        &cell,
        &session,
        "claim",
        CLAIM_WINNER,
        json!({
            "match_id": "pit-match",
            "attempt_id": "pit-match:1",
            "expected_version": 0,
            "allocation_id": endpoint.allocation_id,
            "host": endpoint.host,
            "port": endpoint.port,
            "protocol": endpoint.protocol,
            "region": endpoint.region,
            "fleet_tier": "spot_standard"
        }),
    )
    .await;
    dispatch(
        &cell,
        &session,
        "record",
        RECORD_ALLOCATION,
        json!({
            "match_id": "pit-match",
            "attempt_id": "pit-match:1",
            "allocation_id": endpoint.allocation_id,
            "host": endpoint.host,
            "port": endpoint.port,
            "protocol": endpoint.protocol,
            "region": endpoint.region,
            "fleet_tier": "spot_standard"
        }),
    )
    .await;
    let loaded = cell.load().await.unwrap().unwrap();
    assert_eq!(loaded.instance().phase(), MatchPhase::Active);
    assert_eq!(
        loaded.instance().endpoint().unwrap().allocation_id,
        endpoint.allocation_id
    );

    let key = JoinTicketKey::new("pit-secret");
    let ticket = key.sign(&JoinTicketClaims {
        match_id: MatchId::new("pit-match"),
        player_id: "ana".into(),
        play_session_id: "s-ana".into(),
        endpoint: endpoint.clone(),
        generation: 1,
        issued_at_ms: 10,
        expires_at_ms: 10_000,
    });
    key.verify(ticket.as_str(), &MatchId::new("pit-match"), 1, 20)
        .unwrap();
}

#[tokio::test]
async fn a_content_rollout_publishes_the_chunk_index_pointer() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(1_700_000_000_000));
    let store =
        CellStreamStore::for_identity(StreamIdentity::new("ContentRollout", "world").unwrap())
            .with_clock(clock.clone());
    let cell = mount_content_rollout(AggregateCell::from_store(store).unwrap());
    let mut session = Session::new();
    session.set(USER_ID_KEY, "admin:mobpit");
    session.set(ROLE_KEY, CONTENT_ADMIN_ROLE);
    let identity =
        CellCommandIdentity::new("test", "world", command_id_for("t", "manifest")).unwrap();
    let sha = "cd".repeat(32);
    cell.dispatch_idempotent(
        START,
        &identity,
        json!({
            "world": "world",
            "version": "frostfall",
            "notes": "chunk index",
            "freeze_ms": 1_000,
            "hard": false,
            "manifest_url": "https://cdn.example/mobpit/frostfall/index.json",
            "manifest_sha256": sha,
        }),
        session,
    )
    .await
    .unwrap();
    clock.advance(Duration::from_millis(1_000));
    assert_eq!(cell.fire_due_schedules().await.unwrap().fired.len(), 1);
    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.version, "frostfall");
    assert_eq!(
        state.manifest_url.as_deref(),
        Some("https://cdn.example/mobpit/frostfall/index.json")
    );
    assert_eq!(state.manifest_sha256.as_deref(), Some(sha.as_str()));
}

#[test]
fn pit_voice_follows_distance_rooms_mute_block_and_stale_reconnect() {
    let size = room_grid().chunk_size;
    let mut safety = SharedVoiceSafety::new();
    let router = ProximityVoiceRouter::new(room_grid()).with_safety(Arc::new(safety.clone()));
    let mut observer = VoiceParticipantState::new("obs", [1.0, 0.0, 1.0], "pit.0.0");
    observer.hearing_config.max_distance = size * 2.0;
    let mut ana = VoiceParticipantState::new("ana", [2.0, 0.0, 1.0], "pit.0.0");
    ana.hearing_config.max_distance = size * 2.0;
    let mut bea = VoiceParticipantState::new("bea", [3.0, 0.0, 1.0], "pit.0.0");
    bea.hearing_config.max_distance = size * 2.0;

    let provider = InMemoryVoiceProvider::new();
    let near = router.plan_for(&observer, &[observer.clone(), ana.clone(), bea.clone()]);
    let ids: Vec<_> = near.speakers.iter().map(|s| s.speaker_id.clone()).collect();
    assert_eq!(ids, vec!["ana".to_string(), "bea".to_string()]);
    provider
        .sync_subscriptions(
            "pit",
            "obs",
            &compute_subscription_delta(
                &distributed_game::proximity_voice::VoiceSubscriptionPlan {
                    listener_id: "obs".into(),
                    speakers: Vec::new(),
                },
                &near,
            ),
        )
        .unwrap();
    assert_eq!(provider.subscriptions("pit", "obs"), vec!["ana", "bea"]);

    bea.position = [size * 3.0, 0.0, 1.0];
    let far = router.plan_for(&observer, &[observer.clone(), ana.clone(), bea.clone()]);
    assert_eq!(
        far.speakers
            .iter()
            .map(|s| s.speaker_id.as_str())
            .collect::<Vec<_>>(),
        vec!["ana"]
    );

    ana.position = [size + 1.0, 0.0, 1.0];
    let crossed = router.plan_for(&observer, &[observer.clone(), ana.clone(), bea.clone()]);
    assert!(crossed.speakers.iter().any(|s| s.speaker_id == "ana"));

    safety.mute("obs", "ana");
    let muted = ProximityVoiceRouter::new(room_grid())
        .with_safety(Arc::new(safety.clone()))
        .plan_for(&observer, &[observer.clone(), ana.clone(), bea.clone()]);
    assert!(muted.speakers.iter().all(|s| s.speaker_id != "ana"));
    let ana_hears = ProximityVoiceRouter::new(room_grid())
        .with_safety(Arc::new(safety.clone()))
        .plan_for(&ana, &[observer.clone(), ana.clone()]);
    assert!(ana_hears.speakers.iter().any(|s| s.speaker_id == "obs"));

    safety.block("obs", "bea");
    bea.position = [3.0, 0.0, 1.0];
    let blocked = ProximityVoiceRouter::new(room_grid())
        .with_safety(Arc::new(safety.clone()))
        .plan_for(&observer, &[observer.clone(), ana.clone(), bea.clone()]);
    assert!(blocked.speakers.is_empty());

    let mut gate = SubscriptionGate::new();
    gate.set_blocked(["bea".to_string()]);
    let fresh = gate
        .accept(2, &["ana".to_string(), "bea".to_string()])
        .unwrap();
    assert_eq!(fresh, vec!["ana".to_string()]);
    assert!(gate.accept(1, &["bea".to_string()]).is_none());
    provider
        .sync_subscriptions("pit", "obs", &compute_subscription_delta(&near, &blocked))
        .unwrap();
    assert!(provider.subscriptions("pit", "obs").is_empty());
}
