//! The `MatchInstance` cell: request, persist allocation intent, record a
//! fenced allocation, and resume Spot failover after a lost provider
//! response or a coordinator restart.

use std::sync::Arc;

use distributed::microsvc::cell_host::{
    AggregateCell, CellCommandIdentity, CellStreamStore, CelldCommandHost, InternalHttpSecret,
};
use distributed::microsvc::{Routes, Service, Session, USER_ID_KEY};
use distributed::{AggregateRepository, StreamIdentity};
use distributed_game::cell::command_id_for;
use distributed_game::facts::BoxFuture;
use distributed_game::match_handoff::cell::{
    durable_spot_failover, match_instance_routes, mount_match_instance, CellWinnerStore,
    MatchAggregate, BEGIN_ALLOCATE, CLAIM_WINNER, COMPLETE_FAILOVER, INITIATE_FAILOVER,
    RECORD_ALLOCATION, REQUEST, SETTLE,
};
use distributed_game::match_handoff::{
    allocation_attempt_id, AgonesAllocator, AgonesConfig, AllocatedEndpoint, AllocationRequest,
    AllocatorError, InMemoryAllocator, JoinTicketClaims, JoinTicketError, JoinTicketKey,
    JsonHttpClient, MatchAllocator, MatchCheckpoint, MatchId, MatchPhase, RosterEntry,
};
use serde_json::{json, Value};
use std::sync::Mutex;

fn cell() -> AggregateCell<MatchAggregate> {
    let store = CellStreamStore::for_identity(StreamIdentity::new("MatchInstance", "m-1").unwrap());
    mount_match_instance(AggregateCell::from_store(store).unwrap())
}

fn session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "matchmaker");
    session
}

async fn dispatch(
    cell: &AggregateCell<MatchAggregate>,
    id: &str,
    command: &str,
    input: Value,
) -> Value {
    let identity = CellCommandIdentity::new("test", "m-1", command_id_for("t", id)).unwrap();
    cell.dispatch_idempotent(command, &identity, input, session())
        .await
        .unwrap()
        .payload()
        .clone()
}

async fn load(cell: &AggregateCell<MatchAggregate>) -> MatchAggregate {
    cell.load().await.unwrap().expect("match")
}

fn roster() -> Vec<RosterEntry> {
    vec![RosterEntry {
        player_id: "alice".into(),
        play_session_id: "s-a".into(),
    }]
}

async fn requested_active(cell: &AggregateCell<MatchAggregate>) {
    dispatch(
        cell,
        "req",
        REQUEST,
        json!({
            "match_id": "m-1",
            "zone_id": "chunk.0.0",
            "party_id": null,
            "fleet_tier": "spot_standard",
            "roster": roster(),
            "requested_at": 1
        }),
    )
    .await;
    dispatch(cell, "begin", BEGIN_ALLOCATE, json!({ "match_id": "m-1" })).await;
    dispatch(
        cell,
        "alloc",
        RECORD_ALLOCATION,
        json!({
            "match_id": "m-1",
            "attempt_id": "m-1:1",
            "allocation_id": "gs-1",
            "host": "127.0.0.1",
            "port": 7000,
            "protocol": "udp",
            "region": "local",
            "fleet_tier": "spot_standard"
        }),
    )
    .await;
}

#[tokio::test]
async fn allocation_intent_is_persisted_and_fenced() {
    let cell = cell();
    dispatch(
        &cell,
        "req",
        REQUEST,
        json!({
            "match_id": "m-1",
            "zone_id": "chunk.0.0",
            "party_id": null,
            "fleet_tier": "spot_standard",
            "roster": roster(),
            "requested_at": 1
        }),
    )
    .await;
    let first = dispatch(&cell, "begin", BEGIN_ALLOCATE, json!({ "match_id": "m-1" })).await;
    assert_eq!(first["attempt_id"], "m-1:1");
    let again = dispatch(
        &cell,
        "begin-2",
        BEGIN_ALLOCATE,
        json!({ "match_id": "m-1" }),
    )
    .await;
    assert_eq!(again["attempt_id"], "m-1:1");
    let loaded = load(&cell).await;
    assert_eq!(loaded.instance().phase(), MatchPhase::Allocating);
    assert_eq!(loaded.instance().allocation_attempt(), Some("m-1:1"));
}

struct LoseOnce {
    inner: InMemoryAllocator,
    lose: std::sync::atomic::AtomicBool,
}

impl MatchAllocator for LoseOnce {
    fn allocate<'a>(
        &'a self,
        request: AllocationRequest,
    ) -> distributed_game::facts::BoxFuture<'a, Result<AllocatedEndpoint, AllocatorError>> {
        Box::pin(async move {
            let endpoint = self.inner.allocate(request).await?;
            if self.lose.swap(false, std::sync::atomic::Ordering::SeqCst) {
                return Err(AllocatorError("lost response".into()));
            }
            Ok(endpoint)
        })
    }

    fn release<'a>(
        &'a self,
        allocation_id: &'a str,
    ) -> distributed_game::facts::BoxFuture<'a, Result<(), AllocatorError>> {
        self.inner.release(allocation_id)
    }
}

#[tokio::test]
async fn durable_failover_resumes_after_lost_response_and_restart() {
    let cell = cell();
    requested_active(&cell).await;
    let allocator = LoseOnce {
        inner: InMemoryAllocator::new("local"),
        lose: std::sync::atomic::AtomicBool::new(true),
    };
    let key = JoinTicketKey::new("secret");
    let checkpoint = MatchCheckpoint {
        generation: 1,
        tick: 9,
        state_blob: b"ckpt".to_vec(),
        saved_at: 10,
    };
    let first = durable_spot_failover(
        &cell,
        &allocator,
        &key,
        checkpoint.clone(),
        20,
        |step| command_id_for("t", &format!("fail-{step}")),
        session(),
    )
    .await;
    assert!(first.is_err());
    let mid = load(&cell).await;
    assert_eq!(mid.instance().phase(), MatchPhase::FailingOver);
    assert_eq!(
        mid.instance().allocation_attempt(),
        Some(allocation_attempt_id(&MatchId::new("m-1"), 2).as_str())
    );
    assert_eq!(allocator.inner.live().len(), 1);
    let kept = allocator.inner.live()[0].allocation_id.clone();

    // Restart: a new coordinator sees FailingOver and reuses the attempt.
    let resumed = durable_spot_failover(
        &cell,
        &allocator,
        &key,
        checkpoint,
        30,
        |step| command_id_for("t", &format!("resume-{step}")),
        session(),
    )
    .await
    .unwrap();
    assert_eq!(resumed.allocation_id, kept);
    assert_eq!(resumed.generation, 2);
    assert_eq!(allocator.inner.live().len(), 1);
    let done = load(&cell).await;
    assert_eq!(done.instance().phase(), MatchPhase::Active);
    assert_eq!(done.instance().generation(), 2);
}

#[tokio::test]
async fn complete_failover_rejects_a_stale_attempt() {
    let cell = cell();
    requested_active(&cell).await;
    dispatch(
        &cell,
        "init",
        INITIATE_FAILOVER,
        json!({ "match_id": "m-1", "reason": "spot_interruption" }),
    )
    .await;
    let identity = CellCommandIdentity::new("test", "m-1", command_id_for("t", "stale")).unwrap();
    let err = cell
        .dispatch_idempotent(
            COMPLETE_FAILOVER,
            &identity,
            json!({
                "match_id": "m-1",
                "attempt_id": "m-1:99",
                "allocation_id": "gs-x",
                "host": "127.0.0.1",
                "port": 7001,
                "protocol": "udp",
                "region": "local",
                "fleet_tier": "spot_standard"
            }),
            session(),
        )
        .await;
    assert!(err.is_err());
    assert_eq!(
        load(&cell).await.instance().phase(),
        MatchPhase::FailingOver
    );
}

#[test]
fn route_aggregate_addresses_the_match_shard() {
    let store = CellStreamStore::for_identity(StreamIdentity::new("MatchInstance", "m-1").unwrap());
    let repo = AggregateRepository::<_, MatchAggregate>::new(store);
    let service = Arc::new(
        Service::new()
            .named("match-route")
            .routes(match_instance_routes(Routes::new().with_repo(repo))),
    );
    CelldCommandHost::new(
        "http://127.0.0.1:1",
        service,
        InternalHttpSecret::new("test-only-internal-secret-32-bytes").unwrap(),
    )
    .unwrap()
    .route_aggregate::<MatchAggregate>()
    .expect("match commands declare the match_id shard");
}

#[tokio::test]
async fn concurrent_begin_allocate_keeps_one_attempt() {
    let cell = Arc::new(cell());
    dispatch(
        &cell,
        "req",
        REQUEST,
        json!({
            "match_id": "m-1",
            "zone_id": "chunk.0.0",
            "party_id": null,
            "fleet_tier": "spot_standard",
            "roster": roster(),
            "requested_at": 1
        }),
    )
    .await;
    let left = {
        let cell = cell.clone();
        tokio::spawn(async move {
            dispatch(
                &cell,
                "begin-a",
                BEGIN_ALLOCATE,
                json!({ "match_id": "m-1" }),
            )
            .await
        })
    };
    let right = {
        let cell = cell.clone();
        tokio::spawn(async move {
            dispatch(
                &cell,
                "begin-b",
                BEGIN_ALLOCATE,
                json!({ "match_id": "m-1" }),
            )
            .await
        })
    };
    let first = left.await.unwrap();
    let second = right.await.unwrap();
    assert_eq!(first["attempt_id"], "m-1:1");
    assert_eq!(second["attempt_id"], "m-1:1");
    let loaded = load(&cell).await;
    assert_eq!(loaded.instance().phase(), MatchPhase::Allocating);
    assert_eq!(loaded.instance().allocation_attempt(), Some("m-1:1"));
}

#[tokio::test]
async fn concurrent_durable_failovers_share_one_replacement() {
    let cell = Arc::new(cell());
    requested_active(&cell).await;
    let allocator = Arc::new(InMemoryAllocator::new("local"));
    let checkpoint = MatchCheckpoint {
        generation: 1,
        tick: 9,
        state_blob: b"ckpt".to_vec(),
        saved_at: 10,
    };
    let left = {
        let cell = cell.clone();
        let allocator = allocator.clone();
        let checkpoint = checkpoint.clone();
        tokio::spawn(async move {
            let key = JoinTicketKey::new("secret");
            durable_spot_failover(
                &cell,
                allocator.as_ref(),
                &key,
                checkpoint,
                20,
                |step| command_id_for("t", &format!("left-{step}")),
                session(),
            )
            .await
        })
    };
    let right = {
        let cell = cell.clone();
        let allocator = allocator.clone();
        tokio::spawn(async move {
            let key = JoinTicketKey::new("secret");
            durable_spot_failover(
                &cell,
                allocator.as_ref(),
                &key,
                checkpoint,
                21,
                |step| command_id_for("t", &format!("right-{step}")),
                session(),
            )
            .await
        })
    };
    let first = left.await.unwrap();
    let second = right.await.unwrap();
    assert!(
        first.is_ok() || second.is_ok(),
        "at least one coordinator must finish failover"
    );
    assert_eq!(allocator.live().len(), 1);
    let done = load(&cell).await;
    assert_eq!(done.instance().phase(), MatchPhase::Active);
    assert_eq!(done.instance().generation(), 2);
    if let (Ok(a), Ok(b)) = (&first, &second) {
        assert_eq!(a.allocation_id, b.allocation_id);
    }
}

const ATTEMPT_ANNOTATION: &str = "distributed.game/attempt-id";

struct StaggeredAgones {
    servers: Arc<Mutex<Vec<Value>>>,
    visible: Arc<Mutex<Vec<String>>>,
    next_name: String,
}

impl JsonHttpClient for StaggeredAgones {
    fn post_json<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a [(String, String)],
        body: &'a Value,
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
        let attempt = body["spec"]["metadata"]["annotations"][ATTEMPT_ANNOTATION]
            .as_str()
            .unwrap_or("")
            .to_string();
        let name = self.next_name.clone();
        let server = json!({
            "metadata": {
                "name": name,
                "annotations": { ATTEMPT_ANNOTATION: attempt },
            },
            "status": {
                "state": "Allocated",
                "address": "10.0.0.8",
                "ports": [{ "port": 7008 }]
            }
        });
        self.servers.lock().unwrap().push(server.clone());
        self.visible.lock().unwrap().push(name);
        Box::pin(async move { Ok((201, server)) })
    }

    fn get_json<'a>(
        &'a self,
        _url: &'a str,
        _headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
        let visible = self.visible.lock().unwrap().clone();
        let items: Vec<Value> = self
            .servers
            .lock()
            .unwrap()
            .iter()
            .filter(|server| {
                visible
                    .iter()
                    .any(|name| server["metadata"]["name"].as_str() == Some(name.as_str()))
            })
            .cloned()
            .collect();
        Box::pin(async move { Ok((200, json!({ "items": items }))) })
    }

    fn delete<'a>(
        &'a self,
        url: &'a str,
        _headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<u16, AllocatorError>> {
        let name = url.rsplit('/').next().unwrap_or("").to_string();
        self.servers
            .lock()
            .unwrap()
            .retain(|server| server["metadata"]["name"].as_str() != Some(name.as_str()));
        self.visible
            .lock()
            .unwrap()
            .retain(|visible| visible != &name);
        Box::pin(async move { Ok(200) })
    }
}

fn gameserver(name: &str, attempt: &str) -> Value {
    json!({
        "metadata": {
            "name": name,
            "annotations": { ATTEMPT_ANNOTATION: attempt },
        },
        "status": {
            "state": "Allocated",
            "address": "10.0.0.4",
            "ports": [{ "port": 7004 }]
        }
    })
}

#[tokio::test]
async fn two_allocators_keep_the_committed_winner_until_failover() {
    let cell = Arc::new(cell());
    dispatch(
        &cell,
        "req",
        REQUEST,
        json!({
            "match_id": "m-1",
            "zone_id": "pit.0.0",
            "party_id": null,
            "fleet_tier": "spot_standard",
            "roster": roster(),
            "requested_at": 1
        }),
    )
    .await;
    dispatch(&cell, "begin", BEGIN_ALLOCATE, json!({ "match_id": "m-1" })).await;

    let attempt = allocation_attempt_id(&MatchId::new("m-1"), 1);
    let servers = Arc::new(Mutex::new(vec![gameserver("gs-b", &attempt)]));
    let store = Arc::new(CellWinnerStore::new(cell.clone(), "m-1", session()));
    let first = AgonesAllocator::new(
        AgonesConfig::new("https://k8s.example", "games", "iad"),
        StaggeredAgones {
            servers: servers.clone(),
            visible: Arc::new(Mutex::new(vec!["gs-b".into()])),
            next_name: "gs-a".into(),
        },
    )
    .with_winner_store(store.clone());
    let request = AllocationRequest {
        match_id: MatchId::new("m-1"),
        fleet_tier: distributed_game::match_handoff::FleetTier::SpotStandard,
        region: "iad".into(),
        labels: Default::default(),
        attempt_id: attempt.clone(),
    };
    let winner = first.allocate(request.clone()).await.unwrap();
    assert_eq!(winner.allocation_id, "gs-b");

    servers.lock().unwrap().push(gameserver("gs-a", &attempt));
    let second = AgonesAllocator::new(
        AgonesConfig::new("https://k8s.example", "games", "iad"),
        StaggeredAgones {
            servers: servers.clone(),
            visible: Arc::new(Mutex::new(vec!["gs-a".into(), "gs-b".into()])),
            next_name: "gs-c".into(),
        },
    )
    .with_winner_store(store);
    let again = second.allocate(request).await.unwrap();
    assert_eq!(again.allocation_id, "gs-b");
    let live: Vec<String> = servers
        .lock()
        .unwrap()
        .iter()
        .map(|server| server["metadata"]["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(live, vec!["gs-b".to_string()]);

    dispatch(
        &cell,
        "claim",
        CLAIM_WINNER,
        json!({
            "match_id": "m-1",
            "attempt_id": attempt,
            "expected_version": 0,
            "allocation_id": winner.allocation_id,
            "host": winner.host,
            "port": winner.port,
            "protocol": winner.protocol,
            "region": winner.region,
            "fleet_tier": "spot_standard"
        }),
    )
    .await;
    dispatch(
        &cell,
        "record",
        RECORD_ALLOCATION,
        json!({
            "match_id": "m-1",
            "attempt_id": "m-1:1",
            "allocation_id": winner.allocation_id,
            "host": winner.host,
            "port": winner.port,
            "protocol": winner.protocol,
            "region": winner.region,
            "fleet_tier": "spot_standard"
        }),
    )
    .await;

    let key = JoinTicketKey::new("secret");
    let old_ticket = key.sign(&JoinTicketClaims {
        match_id: MatchId::new("m-1"),
        player_id: "alice".into(),
        play_session_id: "s-a".into(),
        endpoint: winner.clone(),
        generation: 1,
        issued_at_ms: 10,
        expires_at_ms: 10_000,
    });
    key.verify(old_ticket.as_str(), &MatchId::new("m-1"), 1, 20)
        .unwrap();
    assert_eq!(
        load(&cell)
            .await
            .instance()
            .endpoint()
            .unwrap()
            .allocation_id,
        "gs-b"
    );

    let replacement = AllocatedEndpoint {
        allocation_id: "gs-next".into(),
        host: "10.0.0.9".into(),
        port: 7009,
        protocol: "udp".into(),
        region: "iad".into(),
        fleet_tier: distributed_game::match_handoff::FleetTier::SpotStandard,
    };
    dispatch(
        &cell,
        "checkpoint",
        distributed_game::match_handoff::cell::CHECKPOINT,
        json!({
            "match_id": "m-1",
            "checkpoint": { "generation": 1, "tick": 3, "state_blob": [], "saved_at": 11 }
        }),
    )
    .await;
    dispatch(
        &cell,
        "initiate",
        INITIATE_FAILOVER,
        json!({ "match_id": "m-1", "reason": "spot_interruption" }),
    )
    .await;
    dispatch(
        &cell,
        "claim-2",
        CLAIM_WINNER,
        json!({
            "match_id": "m-1",
            "attempt_id": "m-1:2",
            "expected_version": 0,
            "allocation_id": replacement.allocation_id,
            "host": replacement.host,
            "port": replacement.port,
            "protocol": replacement.protocol,
            "region": replacement.region,
            "fleet_tier": "spot_standard"
        }),
    )
    .await;
    dispatch(
        &cell,
        "complete",
        COMPLETE_FAILOVER,
        json!({
            "match_id": "m-1",
            "attempt_id": "m-1:2",
            "allocation_id": replacement.allocation_id,
            "host": replacement.host,
            "port": replacement.port,
            "protocol": replacement.protocol,
            "region": replacement.region,
            "fleet_tier": "spot_standard"
        }),
    )
    .await;
    let failed = load(&cell).await;
    assert_eq!(failed.instance().generation(), 2);
    assert_eq!(
        failed.instance().endpoint().unwrap().allocation_id,
        "gs-next"
    );
    assert!(matches!(
        key.verify(old_ticket.as_str(), &MatchId::new("m-1"), 2, 20),
        Err(JoinTicketError::StaleGeneration { .. })
    ));

    let receipt = json!({
        "match_id": "m-1",
        "receipt_id": "settle-1",
        "outcome": "completed",
        "settled_at": 30
    });
    dispatch(&cell, "settle", SETTLE, receipt.clone()).await;
    dispatch(&cell, "settle-again", SETTLE, receipt).await;
    let settled = load(&cell).await;
    assert_eq!(settled.instance().phase(), MatchPhase::Settled);
    assert_eq!(
        settled.instance().settlement().unwrap().receipt_id,
        "settle-1"
    );
    assert_eq!(settled.instance().zone_id(), "pit.0.0");
}
