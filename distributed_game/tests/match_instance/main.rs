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
use distributed_game::match_handoff::cell::{
    durable_spot_failover, match_instance_routes, mount_match_instance, MatchAggregate,
    BEGIN_ALLOCATE, COMPLETE_FAILOVER, INITIATE_FAILOVER, RECORD_ALLOCATION, REQUEST,
};
use distributed_game::match_handoff::{
    allocation_attempt_id, AllocatedEndpoint, AllocationRequest, AllocatorError, InMemoryAllocator,
    JoinTicketKey, MatchAllocator, MatchCheckpoint, MatchId, MatchPhase, RosterEntry,
};
use serde_json::{json, Value};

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
