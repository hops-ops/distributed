//! Durable `MatchInstance` cell (feature `cell`): the wasm32-clean domain
//! aggregate persisted with `#[sourced]`, typed commands, and a versioned
//! [`MatchStatus`] for outward publication.
//!
//! Allocation intent is committed **before** a provider is called. The
//! attempt id (`{match_id}:{generation}`) is the idempotent allocator key, so
//! a lost provider response or a restarted coordinator reuses the same
//! allocation instead of creating a second server.

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use super::allocator::{AllocatedEndpoint, AllocationRequest, AllocatorError, MatchAllocator};
#[cfg(not(target_arch = "wasm32"))]
use super::allocator::{AllocationWinnerStore, RecordedWinner};
use super::failover::{SpotFailover, SpotFailoverError, SpotFailoverResult};
use super::instance::{
    allocation_attempt_id, FleetTier, MatchCheckpoint, MatchEvent, MatchId, MatchInstance,
    MatchPhase, MatchSettlementReceipt, RequestMatch,
};
use super::ticket::{JoinTicketClaims, JoinTicketKey};

/// Aggregate type (cell `MatchInstance:{match_id}`).
pub const MATCH_INSTANCE: &str = "MatchInstance";
/// Cell kind.
pub const MATCH_KIND: &str = "match";

/// Request a match.
pub const REQUEST: &str = "match.request";
/// Persist allocation intent.
pub const BEGIN_ALLOCATE: &str = "match.begin_allocate";
/// Record a provider allocation.
pub const RECORD_ALLOCATION: &str = "match.record_allocation";
/// Claim the winning allocation for the current attempt.
pub const CLAIM_WINNER: &str = "match.claim_winner";
/// Save a checkpoint.
pub const CHECKPOINT: &str = "match.checkpoint";
/// Persist failover intent.
pub const INITIATE_FAILOVER: &str = "match.initiate_failover";
/// Record the replacement allocation.
pub const COMPLETE_FAILOVER: &str = "match.complete_failover";
/// Settle the match.
pub const SETTLE: &str = "match.settle";
/// Abort the match.
pub const ABORT: &str = "match.abort";

/// Event-sourced match cell.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct MatchAggregate {
    entity: Entity,
    instance: MatchInstance,
}

/// Public match state carried by outward events.
#[derive(
    Clone, Debug, PartialEq, Eq, Serialize, Deserialize, distributed::domain_event::DomainState,
)]
#[domain_state(version = 1)]
pub struct MatchStatus {
    /// Match id (the cell's stream id).
    pub match_id: String,
    /// Lifecycle phase.
    pub phase: String,
    /// Open-world zone.
    pub zone_id: String,
    /// Live generation.
    pub generation: u64,
    /// In-flight allocation attempt, if any.
    pub attempt_id: Option<String>,
    /// Current allocation id, if any.
    pub allocation_id: Option<String>,
}

impl From<&MatchAggregate> for MatchStatus {
    fn from(cell: &MatchAggregate) -> Self {
        Self {
            match_id: cell.instance.match_id().to_string(),
            phase: format!("{:?}", cell.instance.phase()),
            zone_id: cell.instance.zone_id().to_string(),
            generation: cell.instance.generation(),
            attempt_id: cell.instance.allocation_attempt().map(str::to_string),
            allocation_id: cell
                .instance
                .endpoint()
                .map(|endpoint| endpoint.allocation_id.clone()),
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "MatchInstance",
    events = "MatchInstanceEvent",
    domain_state = MatchStatus
)]
impl MatchAggregate {
    #[event("match.requested", version = 1, domain)]
    fn requested(
        &mut self,
        match_id: String,
        zone_id: String,
        party_id: Option<String>,
        fleet_tier: String,
        roster_json: String,
        requested_at: u64,
    ) {
        if self.entity.id().is_empty() {
            self.entity.set_id(match_id.clone());
        }
        let roster = serde_json::from_str(&roster_json).unwrap_or_default();
        self.instance.apply(&MatchEvent::MatchRequested {
            match_id: MatchId::new(match_id),
            zone_id,
            party_id,
            fleet_tier: parse_fleet_tier_lossy(&fleet_tier),
            roster,
            requested_at,
        });
    }

    #[event("match.allocating", version = 1, domain)]
    fn allocating(&mut self, match_id: String, attempt_id: String) {
        self.instance.apply(&MatchEvent::MatchAllocating {
            match_id: MatchId::new(match_id),
            attempt_id,
        });
    }

    #[event("match.allocation_claimed", version = 1)]
    fn allocation_claimed(
        &mut self,
        match_id: String,
        attempt_id: String,
        endpoint_json: String,
        version: u64,
    ) {
        let endpoint = serde_json::from_str(&endpoint_json).expect("endpoint json");
        self.instance.apply(&MatchEvent::MatchAllocationClaimed {
            match_id: MatchId::new(match_id),
            attempt_id,
            endpoint,
            version,
        });
    }

    #[event("match.allocated", version = 1, domain)]
    fn allocated(&mut self, match_id: String, endpoint_json: String, generation: u64) {
        let endpoint = serde_json::from_str(&endpoint_json).expect("endpoint json");
        self.instance.apply(&MatchEvent::MatchAllocated {
            match_id: MatchId::new(match_id),
            endpoint,
            generation,
        });
    }

    #[event("match.checkpoint_saved", version = 1, domain)]
    fn checkpoint_saved(&mut self, match_id: String, checkpoint_json: String) {
        let checkpoint = serde_json::from_str(&checkpoint_json).expect("checkpoint json");
        self.instance.apply(&MatchEvent::MatchCheckpointSaved {
            match_id: MatchId::new(match_id),
            checkpoint,
        });
    }

    #[event("match.failover_initiated", version = 1, domain)]
    fn failover_initiated(
        &mut self,
        match_id: String,
        generation: u64,
        reason: String,
        attempt_id: String,
    ) {
        self.instance.apply(&MatchEvent::MatchFailoverInitiated {
            match_id: MatchId::new(match_id),
            generation,
            reason,
            attempt_id,
        });
    }

    #[event("match.failover_completed", version = 1, domain)]
    fn failover_completed(&mut self, match_id: String, endpoint_json: String, generation: u64) {
        let endpoint = serde_json::from_str(&endpoint_json).expect("endpoint json");
        self.instance.apply(&MatchEvent::MatchFailoverCompleted {
            match_id: MatchId::new(match_id),
            endpoint,
            generation,
        });
    }

    #[event("match.reconnect_issued", version = 1, domain)]
    fn reconnect_issued(
        &mut self,
        match_id: String,
        player_id: String,
        play_session_id: String,
        generation: u64,
    ) {
        self.instance.apply(&MatchEvent::MatchReconnectIssued {
            match_id: MatchId::new(match_id),
            player_id,
            play_session_id,
            generation,
        });
    }

    #[event("match.settled", version = 1, domain)]
    fn settled(&mut self, match_id: String, zone_id: String, receipt_json: String) {
        let receipt = serde_json::from_str(&receipt_json).expect("receipt json");
        self.instance.apply(&MatchEvent::MatchSettled {
            match_id: MatchId::new(match_id),
            zone_id,
            receipt,
        });
    }

    #[event("match.aborted", version = 1, domain)]
    fn aborted(&mut self, match_id: String, reason: String) {
        self.instance.apply(&MatchEvent::MatchAborted {
            match_id: MatchId::new(match_id),
            reason,
        });
    }
}

fn parse_fleet_tier_lossy(value: &str) -> FleetTier {
    match value {
        "on_demand_ranked" | "OnDemandRanked" => FleetTier::OnDemandRanked,
        _ => FleetTier::SpotStandard,
    }
}

impl MatchAggregate {
    /// Domain instance.
    pub fn instance(&self) -> &MatchInstance {
        &self.instance
    }

    /// Outward status.
    pub fn status(&self) -> MatchStatus {
        MatchStatus::from(self)
    }

    fn record_all(&mut self, events: Vec<MatchEvent>) -> Result<(), HandlerError> {
        for event in events {
            match event {
                MatchEvent::MatchRequested {
                    match_id,
                    zone_id,
                    party_id,
                    fleet_tier,
                    roster,
                    requested_at,
                } => self
                    .requested(
                        match_id.to_string(),
                        zone_id,
                        party_id,
                        fleet_tier.as_str().to_string(),
                        serde_json::to_string(&roster).map_err(rejected)?,
                        requested_at,
                    )
                    .map_err(rejected)?,
                MatchEvent::MatchAllocating {
                    match_id,
                    attempt_id,
                } => self
                    .allocating(match_id.to_string(), attempt_id)
                    .map_err(rejected)?,
                MatchEvent::MatchAllocationClaimed {
                    match_id,
                    attempt_id,
                    endpoint,
                    version,
                } => self
                    .allocation_claimed(
                        match_id.to_string(),
                        attempt_id,
                        serde_json::to_string(&endpoint).map_err(rejected)?,
                        version,
                    )
                    .map_err(rejected)?,
                MatchEvent::MatchAllocated {
                    match_id,
                    endpoint,
                    generation,
                } => self
                    .allocated(
                        match_id.to_string(),
                        serde_json::to_string(&endpoint).map_err(rejected)?,
                        generation,
                    )
                    .map_err(rejected)?,
                MatchEvent::MatchCheckpointSaved {
                    match_id,
                    checkpoint,
                } => self
                    .checkpoint_saved(
                        match_id.to_string(),
                        serde_json::to_string(&checkpoint).map_err(rejected)?,
                    )
                    .map_err(rejected)?,
                MatchEvent::MatchFailoverInitiated {
                    match_id,
                    generation,
                    reason,
                    attempt_id,
                } => self
                    .failover_initiated(match_id.to_string(), generation, reason, attempt_id)
                    .map_err(rejected)?,
                MatchEvent::MatchFailoverCompleted {
                    match_id,
                    endpoint,
                    generation,
                } => self
                    .failover_completed(
                        match_id.to_string(),
                        serde_json::to_string(&endpoint).map_err(rejected)?,
                        generation,
                    )
                    .map_err(rejected)?,
                MatchEvent::MatchReconnectIssued {
                    match_id,
                    player_id,
                    play_session_id,
                    generation,
                } => self
                    .reconnect_issued(match_id.to_string(), player_id, play_session_id, generation)
                    .map_err(rejected)?,
                MatchEvent::MatchSettled {
                    match_id,
                    zone_id,
                    receipt,
                } => self
                    .settled(
                        match_id.to_string(),
                        zone_id,
                        serde_json::to_string(&receipt).map_err(rejected)?,
                    )
                    .map_err(rejected)?,
                MatchEvent::MatchAborted { match_id, reason } => self
                    .aborted(match_id.to_string(), reason)
                    .map_err(rejected)?,
            }
        }
        Ok(())
    }
}

/// Command receipt.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandOutput)]
pub struct MatchReceipt {
    /// Phase after the command.
    pub phase: String,
    /// Generation after the command.
    pub generation: u64,
    /// In-flight attempt, if any.
    pub attempt_id: Option<String>,
}

fn receipt(aggregate: &MatchAggregate) -> MatchReceipt {
    MatchReceipt {
        phase: format!("{:?}", aggregate.instance.phase()),
        generation: aggregate.instance.generation(),
        attempt_id: aggregate.instance.allocation_attempt().map(str::to_string),
    }
}

fn rejected(error: impl std::fmt::Display) -> HandlerError {
    HandlerError::Rejected(error.to_string())
}

async fn load_or_create(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    match_id: &str,
) -> Result<distributed::microsvc::AggregateCheckout<MatchAggregate>, HandlerError> {
    let repo = ctx.repo();
    Ok(match repo.get(match_id).await? {
        Some(found) => found,
        None => repo.create(),
    })
}

fn parse_fleet_tier(value: &str) -> Result<FleetTier, HandlerError> {
    match value {
        "spot_standard" | "SpotStandard" => Ok(FleetTier::SpotStandard),
        "on_demand_ranked" | "OnDemandRanked" => Ok(FleetTier::OnDemandRanked),
        other => Err(rejected(format!("unknown fleet_tier {other}"))),
    }
}

/// `match.request` input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct RequestInput {
    /// Match id.
    pub match_id: String,
    /// Open-world zone.
    pub zone_id: String,
    /// Optional party.
    pub party_id: Option<String>,
    /// Fleet tier (`spot_standard` / `on_demand_ranked`).
    pub fleet_tier: String,
    /// Roster.
    pub roster: Vec<super::instance::RosterEntry>,
    /// Request time (Unix ms).
    pub requested_at: u64,
}

/// Attempt / match id input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct MatchIdInput {
    /// Match id.
    pub match_id: String,
}

/// Claim the winning allocation for the current attempt.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct ClaimWinnerInput {
    /// Match id.
    pub match_id: String,
    /// Attempt that produced the endpoint.
    pub attempt_id: String,
    /// Version the caller observed. `0` means no winner was stored.
    pub expected_version: u64,
    /// Provider allocation id.
    pub allocation_id: String,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Protocol.
    pub protocol: String,
    /// Region.
    pub region: String,
    /// Fleet tier.
    pub fleet_tier: String,
}

/// Record allocation input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct RecordAllocationInput {
    /// Match id.
    pub match_id: String,
    /// Attempt that produced the endpoint.
    pub attempt_id: String,
    /// Provider allocation id.
    pub allocation_id: String,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Protocol.
    pub protocol: String,
    /// Region.
    pub region: String,
    /// Fleet tier.
    pub fleet_tier: String,
}

fn endpoint_from(input: &RecordAllocationInput) -> Result<AllocatedEndpoint, HandlerError> {
    Ok(AllocatedEndpoint {
        allocation_id: input.allocation_id.clone(),
        host: input.host.clone(),
        port: input.port,
        protocol: input.protocol.clone(),
        region: input.region.clone(),
        fleet_tier: parse_fleet_tier(&input.fleet_tier)?,
    })
}

/// Checkpoint input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct CheckpointInput {
    /// Match id.
    pub match_id: String,
    /// Checkpoint.
    pub checkpoint: MatchCheckpoint,
}

/// Failover input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct FailoverInput {
    /// Match id.
    pub match_id: String,
    /// Reason.
    pub reason: String,
}

/// Settle input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct SettleInput {
    /// Match id.
    pub match_id: String,
    /// Idempotent receipt id.
    pub receipt_id: String,
    /// Outcome label (`completed` / `abandoned`) or a completed result.
    pub outcome: String,
    /// Settlement time (Unix ms).
    pub settled_at: u64,
}

/// Abort input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
pub struct AbortInput {
    /// Match id.
    pub match_id: String,
    /// Reason.
    pub reason: String,
}

async fn handle_request(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: RequestInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    let mut domain = aggregate.instance.clone();
    let events = domain
        .request_match(RequestMatch {
            match_id: MatchId::new(input.match_id),
            zone_id: input.zone_id,
            party_id: input.party_id,
            fleet_tier: parse_fleet_tier(&input.fleet_tier)?,
            roster: input.roster,
            requested_at: input.requested_at,
        })
        .map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_begin_allocate(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: MatchIdInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    let mut domain = aggregate.instance.clone();
    let attempt = allocation_attempt_id(domain.match_id(), 1);
    let events = domain.begin_allocation_attempt(attempt).map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_claim_winner(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: ClaimWinnerInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    if aggregate.instance.claimed_endpoint().is_some() {
        let receipt = receipt(&aggregate);
        return ctx.repo().commit(aggregate)?.succeeded(receipt);
    }
    if aggregate.instance.claim_version() != input.expected_version {
        return Err(rejected(format!(
            "allocation winner version {} != {}",
            aggregate.instance.claim_version(),
            input.expected_version
        )));
    }
    let endpoint = AllocatedEndpoint {
        allocation_id: input.allocation_id,
        host: input.host,
        port: input.port,
        protocol: input.protocol,
        region: input.region,
        fleet_tier: parse_fleet_tier(&input.fleet_tier)?,
    };
    let mut domain = aggregate.instance.clone();
    let events = domain
        .claim_allocation(&input.attempt_id, endpoint)
        .map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_record_allocation(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: RecordAllocationInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    if let Some(existing) = aggregate.instance.allocation_attempt() {
        if existing != input.attempt_id {
            return Err(rejected(format!(
                "allocation attempt {existing} != {}",
                input.attempt_id
            )));
        }
    }
    if let Some(claimed) = aggregate.instance.claimed_endpoint() {
        if claimed.allocation_id != input.allocation_id {
            return Err(rejected(format!(
                "allocation {} is not the recorded winner {}",
                input.allocation_id, claimed.allocation_id
            )));
        }
    }
    let mut domain = aggregate.instance.clone();
    let events = domain
        .record_allocation(endpoint_from(&input)?)
        .map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_checkpoint(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: CheckpointInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    let mut domain = aggregate.instance.clone();
    let events = domain.save_checkpoint(input.checkpoint).map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_initiate_failover(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: FailoverInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    let mut domain = aggregate.instance.clone();
    let events = domain.initiate_failover(input.reason).map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_complete_failover(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: RecordAllocationInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    if let Some(existing) = aggregate.instance.allocation_attempt() {
        if existing != input.attempt_id {
            return Err(rejected(format!(
                "allocation attempt {existing} != {}",
                input.attempt_id
            )));
        }
    }
    if let Some(claimed) = aggregate.instance.claimed_endpoint() {
        if claimed.allocation_id != input.allocation_id {
            return Err(rejected(format!(
                "allocation {} is not the recorded winner {}",
                input.allocation_id, claimed.allocation_id
            )));
        }
    }
    let mut domain = aggregate.instance.clone();
    let events = domain
        .complete_failover(endpoint_from(&input)?)
        .map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_settle(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: SettleInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    let mut domain = aggregate.instance.clone();
    let outcome = if input.outcome == "abandoned" {
        super::instance::SettlementOutcome::Abandoned
    } else {
        super::instance::SettlementOutcome::Completed {
            result: input.outcome,
        }
    };
    let events = domain
        .settle(MatchSettlementReceipt {
            receipt_id: input.receipt_id,
            outcome,
            player_rewards: Vec::new(),
            settled_at: input.settled_at,
        })
        .map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

async fn handle_abort(
    ctx: &CausalCommandContext<'_, MatchAggregate>,
    input: AbortInput,
) -> Result<PreparedCommand<Succeeded<MatchReceipt>>, HandlerError> {
    let mut aggregate = load_or_create(ctx, &input.match_id).await?;
    let mut domain = aggregate.instance.clone();
    let events = domain.abort(input.reason).map_err(rejected)?;
    aggregate.record_all(events)?;
    let receipt = receipt(&aggregate);
    ctx.repo()
        .publish_events()
        .commit(aggregate)?
        .succeeded(receipt)
}

macro_rules! match_command {
    ($mount:ident, $handler:ident, $command:expr, $input:ty) => {
        struct $mount;
        impl<D> PortableCommand<D> for $mount
        where
            D: CausalRouteDependencies<Aggregate = MatchAggregate> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<$input, Succeeded<MatchReceipt>>($command))
                    .shard_by(|input: &$input| input.match_id.clone())
                    .handle($handler)
            }
        }
    };
}

match_command!(Request, handle_request, REQUEST, RequestInput);
match_command!(
    BeginAllocate,
    handle_begin_allocate,
    BEGIN_ALLOCATE,
    MatchIdInput
);
match_command!(
    RecordAllocation,
    handle_record_allocation,
    RECORD_ALLOCATION,
    RecordAllocationInput
);
match_command!(
    ClaimWinner,
    handle_claim_winner,
    CLAIM_WINNER,
    ClaimWinnerInput
);
match_command!(Checkpoint, handle_checkpoint, CHECKPOINT, CheckpointInput);
match_command!(
    InitiateFailover,
    handle_initiate_failover,
    INITIATE_FAILOVER,
    FailoverInput
);
match_command!(
    CompleteFailover,
    handle_complete_failover,
    COMPLETE_FAILOVER,
    RecordAllocationInput
);
match_command!(Settle, handle_settle, SETTLE, SettleInput);
match_command!(Abort, handle_abort, ABORT, AbortInput);

/// Mount every match command on native [`Routes`] (a `Service` that
/// [`route_aggregate`](distributed::microsvc::cell_host::CelldCommandHost::route_aggregate)
/// will address as `MatchInstance/{match_id}`).
pub fn match_instance_routes<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = MatchAggregate> + Send + Sync + 'static,
{
    routes
        .mount(Request)
        .mount(BeginAllocate)
        .mount(RecordAllocation)
        .mount(ClaimWinner)
        .mount(Checkpoint)
        .mount(InitiateFailover)
        .mount(CompleteFailover)
        .mount(Settle)
        .mount(Abort)
}

/// Mount every match command on a `MatchInstance` cell.
pub fn mount_match_instance(cell: AggregateCell<MatchAggregate>) -> AggregateCell<MatchAggregate> {
    cell.mount(Request)
        .mount(BeginAllocate)
        .mount(RecordAllocation)
        .mount(ClaimWinner)
        .mount(Checkpoint)
        .mount(InitiateFailover)
        .mount(CompleteFailover)
        .mount(Settle)
        .mount(Abort)
}

/// Durable Spot failover: commit intent, allocate with the stable attempt
/// id, then commit the replacement. A restart resumes from the cell.
pub async fn durable_spot_failover<A: MatchAllocator>(
    cell: &AggregateCell<MatchAggregate>,
    allocator: &A,
    ticket_key: &JoinTicketKey,
    checkpoint: MatchCheckpoint,
    now_ms: u64,
    command_id: impl Fn(&str) -> String,
    session: distributed::microsvc::Session,
) -> Result<SpotFailoverResult, SpotFailoverError> {
    let loaded = cell
        .load()
        .await
        .map_err(|e| SpotFailoverError::Allocate(super::allocator::AllocatorError(e.to_string())))?
        .ok_or(SpotFailoverError::NotActive(MatchPhase::Idle))?;
    let match_id = loaded.instance.match_id().to_string();
    if loaded.instance.phase() == MatchPhase::Active {
        dispatch(
            cell,
            &command_id("checkpoint"),
            CHECKPOINT,
            serde_json::json!({ "match_id": match_id, "checkpoint": checkpoint }),
            session.clone(),
        )
        .await?;
        dispatch(
            cell,
            &command_id("initiate"),
            INITIATE_FAILOVER,
            serde_json::json!({ "match_id": match_id, "reason": "spot_interruption" }),
            session.clone(),
        )
        .await?;
    } else if loaded.instance.phase() != MatchPhase::FailingOver {
        return Err(SpotFailoverError::NotActive(loaded.instance.phase()));
    }

    let current = cell
        .load()
        .await
        .map_err(|e| SpotFailoverError::Allocate(super::allocator::AllocatorError(e.to_string())))?
        .ok_or(SpotFailoverError::NotActive(MatchPhase::Idle))?;
    let attempt_id = current
        .instance
        .allocation_attempt()
        .unwrap_or("")
        .to_string();
    let previous_allocation_id = current
        .instance
        .endpoint()
        .map(|endpoint| endpoint.allocation_id.clone());
    let candidate = allocator
        .allocate(AllocationRequest {
            match_id: current.instance.match_id().clone(),
            fleet_tier: current.instance.fleet_tier(),
            region: current
                .instance
                .endpoint()
                .map(|endpoint| endpoint.region.clone())
                .unwrap_or_default(),
            labels: Default::default(),
            attempt_id: attempt_id.clone(),
        })
        .await
        .map_err(SpotFailoverError::Allocate)?;
    let endpoint = claim_committed_winner(
        cell,
        &match_id,
        &attempt_id,
        &candidate,
        &command_id,
        session.clone(),
    )
    .await?;
    if endpoint.allocation_id != candidate.allocation_id {
        let _ = allocator.release(&candidate.allocation_id).await;
    }
    dispatch(
        cell,
        &command_id("complete"),
        COMPLETE_FAILOVER,
        serde_json::json!({
            "match_id": match_id,
            "attempt_id": attempt_id,
            "allocation_id": endpoint.allocation_id,
            "host": endpoint.host,
            "port": endpoint.port,
            "protocol": endpoint.protocol,
            "region": endpoint.region,
            "fleet_tier": endpoint.fleet_tier.as_str(),
        }),
        session,
    )
    .await?;

    let done = cell
        .load()
        .await
        .map_err(|e| SpotFailoverError::Allocate(super::allocator::AllocatorError(e.to_string())))?
        .ok_or(SpotFailoverError::NotActive(MatchPhase::Idle))?;
    let generation = done.instance.generation();
    let expires_at_ms = now_ms.saturating_add(SpotFailover::new().ticket_ttl_ms);
    let mut tickets = Vec::new();
    for entry in done.instance.roster() {
        let ticket = ticket_key.sign(&JoinTicketClaims {
            match_id: done.instance.match_id().clone(),
            player_id: entry.player_id.clone(),
            play_session_id: entry.play_session_id.clone(),
            endpoint: endpoint.clone(),
            generation,
            issued_at_ms: now_ms,
            expires_at_ms,
        });
        tickets.push((entry.player_id.clone(), ticket));
    }
    Ok(SpotFailoverResult {
        events: Vec::new(),
        tickets,
        generation,
        allocation_id: endpoint.allocation_id,
        previous_allocation_id,
    })
}

/// Commit `candidate` as the attempt winner, or reload the winner already
/// stored when the expected-version write loses.
pub async fn claim_committed_winner(
    cell: &AggregateCell<MatchAggregate>,
    match_id: &str,
    attempt_id: &str,
    candidate: &AllocatedEndpoint,
    command_id: &impl Fn(&str) -> String,
    session: distributed::microsvc::Session,
) -> Result<AllocatedEndpoint, SpotFailoverError> {
    let loaded = cell
        .load()
        .await
        .map_err(|e| SpotFailoverError::Allocate(AllocatorError(e.to_string())))?
        .ok_or(SpotFailoverError::NotActive(MatchPhase::Idle))?;
    if let Some(winner) = loaded.instance.claimed_endpoint().cloned() {
        return Ok(winner);
    }
    let expected_version = loaded.instance.claim_version();
    let claimed = dispatch(
        cell,
        &command_id("claim"),
        CLAIM_WINNER,
        serde_json::json!({
            "match_id": match_id,
            "attempt_id": attempt_id,
            "expected_version": expected_version,
            "allocation_id": candidate.allocation_id,
            "host": candidate.host,
            "port": candidate.port,
            "protocol": candidate.protocol,
            "region": candidate.region,
            "fleet_tier": candidate.fleet_tier.as_str(),
        }),
        session,
    )
    .await;
    let reloaded = cell
        .load()
        .await
        .map_err(|e| SpotFailoverError::Allocate(AllocatorError(e.to_string())))?
        .ok_or(SpotFailoverError::NotActive(MatchPhase::Idle))?;
    if let Some(winner) = reloaded.instance.claimed_endpoint().cloned() {
        return Ok(winner);
    }
    claimed?;
    Err(SpotFailoverError::Allocate(AllocatorError(
        "allocation winner was not recorded".into(),
    )))
}

/// Winner store backed by the sourced match cell.
#[cfg(not(target_arch = "wasm32"))]
pub struct CellWinnerStore {
    cell: std::sync::Arc<AggregateCell<MatchAggregate>>,
    match_id: String,
    session: distributed::microsvc::Session,
}

#[cfg(not(target_arch = "wasm32"))]
impl CellWinnerStore {
    /// Store winners on `cell` for `match_id`.
    pub fn new(
        cell: std::sync::Arc<AggregateCell<MatchAggregate>>,
        match_id: impl Into<String>,
        session: distributed::microsvc::Session,
    ) -> Self {
        Self {
            cell,
            match_id: match_id.into(),
            session,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl AllocationWinnerStore for CellWinnerStore {
    fn load<'a>(
        &'a self,
        _attempt_id: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<(u64, Option<AllocatedEndpoint>), AllocatorError>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let loaded = self
                .cell
                .load()
                .await
                .map_err(|e| AllocatorError(e.to_string()))?;
            Ok(match loaded {
                Some(aggregate) => (
                    aggregate.instance.claim_version(),
                    aggregate.instance.claimed_endpoint().cloned(),
                ),
                None => (0, None),
            })
        })
    }

    fn claim<'a>(
        &'a self,
        attempt_id: &'a str,
        endpoint: AllocatedEndpoint,
        expected_version: u64,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<RecordedWinner, AllocatorError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let winner = claim_committed_winner(
                &self.cell,
                &self.match_id,
                attempt_id,
                &endpoint,
                &|step| {
                    crate::cell::command_id_for(
                        "winner",
                        &format!("{attempt_id}-{expected_version}-{step}"),
                    )
                },
                self.session.clone(),
            )
            .await
            .map_err(|e| AllocatorError(e.to_string()))?;
            let loaded = self
                .cell
                .load()
                .await
                .map_err(|e| AllocatorError(e.to_string()))?;
            let version = loaded
                .as_ref()
                .map(|aggregate| aggregate.instance.claim_version())
                .unwrap_or(1);
            Ok(RecordedWinner {
                attempt_id: attempt_id.to_string(),
                endpoint: winner,
                version,
            })
        })
    }
}

async fn dispatch(
    cell: &AggregateCell<MatchAggregate>,
    command_id: &str,
    command: &str,
    input: serde_json::Value,
    session: distributed::microsvc::Session,
) -> Result<(), SpotFailoverError> {
    let identity = distributed::microsvc::cell_host::CellCommandIdentity::new(
        "match",
        "match-handoff",
        command_id,
    )
    .map_err(|e| SpotFailoverError::Allocate(super::allocator::AllocatorError(e.to_string())))?;
    cell.dispatch_idempotent(command, &identity, input, session)
        .await
        .map(|_| ())
        .map_err(|e| SpotFailoverError::Allocate(super::allocator::AllocatorError(e.to_string())))
}
