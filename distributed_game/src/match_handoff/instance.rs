//! [`MatchInstance`] aggregate: request, allocate, checkpoint, fail over,
//! settle or abort an instanced match.

use serde::{Deserialize, Serialize};

use super::allocator::AllocatedEndpoint;

/// Stable id of one match instance.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct MatchId(pub String);

impl MatchId {
    /// Wrap a match id.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Borrow the id.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for MatchId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which fleet a match is allocated on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleetTier {
    /// Interruptible capacity for standard matches.
    #[default]
    SpotStandard,
    /// On-demand capacity for ranked matches.
    OnDemandRanked,
}

impl FleetTier {
    /// Label value used in allocator selectors (`spot_standard` /
    /// `on_demand_ranked`).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SpotStandard => "spot_standard",
            Self::OnDemandRanked => "on_demand_ranked",
        }
    }
}

/// One player on a match roster.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "cell", derive(distributed::command::CommandInput))]
pub struct RosterEntry {
    /// Durable player principal (ticket `sub`).
    pub player_id: String,
    /// Play session that requested or joined the match.
    pub play_session_id: String,
}

/// Last durable snapshot of match simulation state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "cell", derive(distributed::command::CommandInput))]
pub struct MatchCheckpoint {
    /// Server generation that wrote the checkpoint.
    pub generation: u64,
    /// Simulation tick.
    pub tick: u64,
    /// Opaque game state.
    pub state_blob: Vec<u8>,
    /// When it was saved (Unix ms).
    pub saved_at: u64,
}

/// How a match ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettlementOutcome {
    /// A winner (or draw label) decided by the game.
    Completed {
        /// Game-defined outcome label.
        result: String,
    },
    /// The match was abandoned without a result.
    Abandoned,
}

/// Reward granted to one player at settlement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerReward {
    /// Player principal.
    pub player_id: String,
    /// Game-defined reward payload (JSON object or scalar).
    pub reward: serde_json::Value,
}

/// Idempotent settlement receipt. A duplicate `receipt_id` is a no-op.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchSettlementReceipt {
    /// Caller-chosen idempotency key.
    pub receipt_id: String,
    /// Match outcome.
    pub outcome: SettlementOutcome,
    /// Per-player rewards.
    pub player_rewards: Vec<PlayerReward>,
    /// When the match settled (Unix ms).
    pub settled_at: u64,
}

/// Lifecycle of a [`MatchInstance`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchPhase {
    /// No request recorded yet.
    #[default]
    Idle,
    /// Match requested from an open-world zone.
    Requested,
    /// Allocator is being asked for a server.
    Allocating,
    /// A server is allocated and the roster may join.
    Active,
    /// Spot interruption (or equivalent) is moving the match.
    FailingOver,
    /// Settled; players return to their open-world zone.
    Settled,
    /// Aborted before settlement.
    Aborted,
}

impl MatchPhase {
    /// Terminal phases accept no further lifecycle commands except an
    /// idempotent duplicate settlement.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Settled | Self::Aborted)
    }
}

/// Command: request a match from an open-world zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestMatch {
    /// Match id (aggregate identity).
    pub match_id: MatchId,
    /// Open-world zone the roster is leaving.
    pub zone_id: String,
    /// Optional party that queued together.
    pub party_id: Option<String>,
    /// Fleet to allocate on.
    pub fleet_tier: FleetTier,
    /// Players who will join the match.
    pub roster: Vec<RosterEntry>,
    /// When the match was requested (Unix ms).
    pub requested_at: u64,
}

/// Stable allocation attempt id for `match_id` at `generation`.
pub fn allocation_attempt_id(match_id: &MatchId, generation: u64) -> String {
    format!("{match_id}:{generation}")
}

/// Domain events of [`MatchInstance`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MatchEvent {
    /// A match was requested from an open-world zone.
    MatchRequested {
        /// Match id.
        match_id: MatchId,
        /// Source zone.
        zone_id: String,
        /// Optional party.
        party_id: Option<String>,
        /// Fleet tier.
        fleet_tier: FleetTier,
        /// Roster.
        roster: Vec<RosterEntry>,
        /// Request time (Unix ms).
        requested_at: u64,
    },
    /// Allocation started.
    MatchAllocating {
        /// Match id.
        match_id: MatchId,
        /// Idempotent allocation attempt (`{match_id}:{generation}`).
        #[serde(default)]
        attempt_id: String,
    },
    /// Winning server recorded for the current attempt before tickets are issued.
    MatchAllocationClaimed {
        /// Match id.
        match_id: MatchId,
        /// Attempt that owns this winner.
        attempt_id: String,
        /// Winning endpoint.
        endpoint: AllocatedEndpoint,
        /// Winner-record version after this claim.
        version: u64,
    },
    /// A server was allocated; generation becomes 1.
    MatchAllocated {
        /// Match id.
        match_id: MatchId,
        /// Allocated endpoint.
        endpoint: AllocatedEndpoint,
        /// Generation after allocation (1 on the first server).
        generation: u64,
    },
    /// A Spot-interruption (or periodic) checkpoint was saved.
    MatchCheckpointSaved {
        /// Match id.
        match_id: MatchId,
        /// Checkpoint.
        checkpoint: MatchCheckpoint,
    },
    /// Failover started; the current server is being replaced.
    MatchFailoverInitiated {
        /// Match id.
        match_id: MatchId,
        /// Generation of the server being replaced.
        generation: u64,
        /// Why failover started (`spot_interruption`, …).
        reason: String,
        /// Idempotent replacement attempt (`{match_id}:{generation+1}`).
        #[serde(default)]
        attempt_id: String,
    },
    /// Failover finished on a new server; generation incremented.
    MatchFailoverCompleted {
        /// Match id.
        match_id: MatchId,
        /// Replacement endpoint.
        endpoint: AllocatedEndpoint,
        /// Generation of the replacement server.
        generation: u64,
    },
    /// A roster player should reconnect with a ticket for `generation`.
    MatchReconnectIssued {
        /// Match id.
        match_id: MatchId,
        /// Player principal.
        player_id: String,
        /// Play session.
        play_session_id: String,
        /// Generation the reconnect ticket is bound to.
        generation: u64,
    },
    /// Match settled; players return to `zone_id`.
    MatchSettled {
        /// Match id.
        match_id: MatchId,
        /// Open-world zone players return to.
        zone_id: String,
        /// Settlement receipt.
        receipt: MatchSettlementReceipt,
    },
    /// Match aborted.
    MatchAborted {
        /// Match id.
        match_id: MatchId,
        /// Why it was aborted.
        reason: String,
    },
}

/// Why a [`MatchInstance`] command was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatchError {
    /// Command is not valid in the current phase.
    InvalidPhase {
        /// Current phase.
        phase: MatchPhase,
        /// Command name.
        command: &'static str,
    },
    /// Match id is empty or roster is empty / malformed.
    InvalidRequest(&'static str),
    /// Checkpoint generation does not match the live server.
    StaleCheckpoint {
        /// Live generation.
        expected: u64,
        /// Checkpoint generation.
        got: u64,
    },
    /// A different receipt was presented after the match already settled.
    SettlementConflict {
        /// Receipt already stored.
        existing: String,
        /// Receipt that was refused.
        incoming: String,
    },
    /// Another allocation attempt is already in flight.
    AttemptConflict {
        /// Attempt already recorded.
        existing: String,
        /// Attempt that was refused.
        incoming: String,
    },
}

impl std::fmt::Display for MatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidPhase { phase, command } => {
                write!(f, "cannot {command} a match in phase {phase:?}")
            }
            Self::InvalidRequest(why) => f.write_str(why),
            Self::StaleCheckpoint { expected, got } => {
                write!(
                    f,
                    "checkpoint generation {got} != live generation {expected}"
                )
            }
            Self::SettlementConflict { existing, incoming } => write!(
                f,
                "match already settled with receipt {existing}, refused {incoming}"
            ),
            Self::AttemptConflict { existing, incoming } => write!(
                f,
                "allocation attempt {existing} is in flight, refused {incoming}"
            ),
        }
    }
}

impl std::error::Error for MatchError {}

/// One instanced match.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchInstance {
    match_id: MatchId,
    phase: MatchPhase,
    zone_id: String,
    party_id: Option<String>,
    fleet_tier: FleetTier,
    roster: Vec<RosterEntry>,
    endpoint: Option<AllocatedEndpoint>,
    generation: u64,
    checkpoint: Option<MatchCheckpoint>,
    settlement: Option<MatchSettlementReceipt>,
    abort_reason: Option<String>,
    allocation_attempt: Option<String>,
    #[serde(default)]
    claimed_attempt: Option<String>,
    #[serde(default)]
    claimed_endpoint: Option<AllocatedEndpoint>,
    #[serde(default)]
    claim_version: u64,
}

impl MatchInstance {
    /// Empty instance (phase [`MatchPhase::Idle`]).
    pub fn new() -> Self {
        Self::default()
    }

    /// Replay `events` onto a fresh instance.
    pub fn replay(events: &[MatchEvent]) -> Self {
        let mut instance = Self::new();
        for event in events {
            instance.apply(event);
        }
        instance
    }

    /// Match id (empty until requested).
    pub fn match_id(&self) -> &MatchId {
        &self.match_id
    }

    /// Current phase.
    pub fn phase(&self) -> MatchPhase {
        self.phase
    }

    /// Open-world zone the roster came from / returns to.
    pub fn zone_id(&self) -> &str {
        &self.zone_id
    }

    /// Party that queued, if any.
    pub fn party_id(&self) -> Option<&str> {
        self.party_id.as_deref()
    }

    /// Fleet tier.
    pub fn fleet_tier(&self) -> FleetTier {
        self.fleet_tier
    }

    /// Roster.
    pub fn roster(&self) -> &[RosterEntry] {
        &self.roster
    }

    /// Current allocated endpoint.
    pub fn endpoint(&self) -> Option<&AllocatedEndpoint> {
        self.endpoint.as_ref()
    }

    /// Live server generation (0 until the first allocation).
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Latest checkpoint.
    pub fn checkpoint(&self) -> Option<&MatchCheckpoint> {
        self.checkpoint.as_ref()
    }

    /// Settlement receipt, once settled.
    pub fn settlement(&self) -> Option<&MatchSettlementReceipt> {
        self.settlement.as_ref()
    }

    /// In-flight allocation attempt, if any.
    pub fn allocation_attempt(&self) -> Option<&str> {
        self.allocation_attempt.as_deref()
    }

    /// Winner recorded for the current attempt, if any.
    pub fn claimed_endpoint(&self) -> Option<&AllocatedEndpoint> {
        match (
            self.allocation_attempt.as_deref(),
            self.claimed_attempt.as_deref(),
        ) {
            (Some(attempt), Some(claimed)) if attempt == claimed => self.claimed_endpoint.as_ref(),
            _ => None,
        }
    }

    /// Version of the winner record. `0` means no winner is stored.
    pub fn claim_version(&self) -> u64 {
        if self.claimed_endpoint().is_some() {
            self.claim_version
        } else {
            0
        }
    }

    /// Record the winning endpoint for `attempt_id` if none is stored yet.
    /// A later claim returns the stored winner and emits nothing.
    pub fn claim_allocation(
        &mut self,
        attempt_id: &str,
        endpoint: AllocatedEndpoint,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        self.require_phase(
            "claim_allocation",
            &[MatchPhase::Allocating, MatchPhase::FailingOver],
        )?;
        if self.allocation_attempt.as_deref() != Some(attempt_id) {
            return Err(MatchError::InvalidRequest("claim attempt does not match"));
        }
        if self.claimed_endpoint().is_some() {
            return Ok(Vec::new());
        }
        if endpoint.allocation_id.is_empty() || endpoint.host.is_empty() {
            return Err(MatchError::InvalidRequest(
                "allocation needs allocation_id and host",
            ));
        }
        Ok(vec![self.emit(MatchEvent::MatchAllocationClaimed {
            match_id: self.match_id.clone(),
            attempt_id: attempt_id.to_string(),
            endpoint,
            version: self.claim_version.saturating_add(1),
        })])
    }

    /// Apply a previously recorded event (replay).
    pub fn apply(&mut self, event: &MatchEvent) {
        match event {
            MatchEvent::MatchRequested {
                match_id,
                zone_id,
                party_id,
                fleet_tier,
                roster,
                ..
            } => {
                self.match_id = match_id.clone();
                self.zone_id = zone_id.clone();
                self.party_id = party_id.clone();
                self.fleet_tier = *fleet_tier;
                self.roster = roster.clone();
                self.phase = MatchPhase::Requested;
            }
            MatchEvent::MatchAllocating { attempt_id, .. } => {
                self.phase = MatchPhase::Allocating;
                if !attempt_id.is_empty() {
                    self.allocation_attempt = Some(attempt_id.clone());
                }
                self.claimed_attempt = None;
                self.claimed_endpoint = None;
                self.claim_version = 0;
            }
            MatchEvent::MatchAllocationClaimed {
                attempt_id,
                endpoint,
                version,
                ..
            } => {
                self.claimed_attempt = Some(attempt_id.clone());
                self.claimed_endpoint = Some(endpoint.clone());
                self.claim_version = *version;
            }
            MatchEvent::MatchAllocated {
                endpoint,
                generation,
                ..
            } => {
                self.endpoint = Some(endpoint.clone());
                self.generation = *generation;
                self.phase = MatchPhase::Active;
                self.allocation_attempt = None;
            }
            MatchEvent::MatchCheckpointSaved { checkpoint, .. } => {
                self.checkpoint = Some(checkpoint.clone());
            }
            MatchEvent::MatchFailoverInitiated { attempt_id, .. } => {
                self.phase = MatchPhase::FailingOver;
                if !attempt_id.is_empty() {
                    self.allocation_attempt = Some(attempt_id.clone());
                }
                self.claimed_attempt = None;
                self.claimed_endpoint = None;
                self.claim_version = 0;
            }
            MatchEvent::MatchFailoverCompleted {
                endpoint,
                generation,
                ..
            } => {
                self.endpoint = Some(endpoint.clone());
                self.generation = *generation;
                self.phase = MatchPhase::Active;
                self.allocation_attempt = None;
            }
            MatchEvent::MatchReconnectIssued { .. } => {}
            MatchEvent::MatchSettled { receipt, .. } => {
                self.settlement = Some(receipt.clone());
                self.phase = MatchPhase::Settled;
            }
            MatchEvent::MatchAborted { reason, .. } => {
                self.abort_reason = Some(reason.clone());
                self.phase = MatchPhase::Aborted;
            }
        }
    }

    fn emit(&mut self, event: MatchEvent) -> MatchEvent {
        self.apply(&event);
        event
    }

    fn require_phase(
        &self,
        command: &'static str,
        allowed: &[MatchPhase],
    ) -> Result<(), MatchError> {
        if allowed.contains(&self.phase) {
            Ok(())
        } else {
            Err(MatchError::InvalidPhase {
                phase: self.phase,
                command,
            })
        }
    }

    /// Request a match from an open-world `zone_id`.
    pub fn request_match(&mut self, request: RequestMatch) -> Result<Vec<MatchEvent>, MatchError> {
        self.require_phase("request_match", &[MatchPhase::Idle])?;
        if request.match_id.as_str().is_empty() {
            return Err(MatchError::InvalidRequest("match_id is empty"));
        }
        if request.zone_id.is_empty() {
            return Err(MatchError::InvalidRequest("zone_id is empty"));
        }
        if request.roster.is_empty() {
            return Err(MatchError::InvalidRequest("roster is empty"));
        }
        if request
            .roster
            .iter()
            .any(|entry| entry.player_id.is_empty() || entry.play_session_id.is_empty())
        {
            return Err(MatchError::InvalidRequest(
                "roster entries need player_id and play_session_id",
            ));
        }
        Ok(vec![self.emit(MatchEvent::MatchRequested {
            match_id: request.match_id,
            zone_id: request.zone_id,
            party_id: request.party_id,
            fleet_tier: request.fleet_tier,
            roster: request.roster,
            requested_at: request.requested_at,
        })])
    }

    /// Mark allocation as started with the default attempt id
    /// (`{match_id}:1`).
    pub fn begin_allocating(&mut self) -> Result<Vec<MatchEvent>, MatchError> {
        let attempt = allocation_attempt_id(&self.match_id, 1);
        self.begin_allocation_attempt(attempt)
    }

    /// Persist allocation intent for `attempt_id` before calling a provider.
    /// The same attempt is idempotent; a different in-flight attempt is refused.
    pub fn begin_allocation_attempt(
        &mut self,
        attempt_id: impl Into<String>,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        let attempt_id = attempt_id.into();
        if attempt_id.is_empty() {
            return Err(MatchError::InvalidRequest("attempt_id is empty"));
        }
        if self.phase == MatchPhase::Allocating {
            return match self.allocation_attempt.as_deref() {
                Some(existing) if existing == attempt_id => Ok(Vec::new()),
                Some(existing) => Err(MatchError::AttemptConflict {
                    existing: existing.to_string(),
                    incoming: attempt_id,
                }),
                None => Ok(Vec::new()),
            };
        }
        self.require_phase("begin_allocating", &[MatchPhase::Requested])?;
        Ok(vec![self.emit(MatchEvent::MatchAllocating {
            match_id: self.match_id.clone(),
            attempt_id,
        })])
    }

    /// Record a successful allocation and become [`MatchPhase::Active`].
    pub fn record_allocation(
        &mut self,
        endpoint: AllocatedEndpoint,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        self.require_phase(
            "record_allocation",
            &[MatchPhase::Requested, MatchPhase::Allocating],
        )?;
        if endpoint.allocation_id.is_empty() || endpoint.host.is_empty() {
            return Err(MatchError::InvalidRequest(
                "allocation needs allocation_id and host",
            ));
        }
        Ok(vec![self.emit(MatchEvent::MatchAllocated {
            match_id: self.match_id.clone(),
            endpoint,
            generation: 1,
        })])
    }

    /// Save a checkpoint of the live generation.
    pub fn save_checkpoint(
        &mut self,
        checkpoint: MatchCheckpoint,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        self.require_phase(
            "save_checkpoint",
            &[MatchPhase::Active, MatchPhase::FailingOver],
        )?;
        if checkpoint.generation != self.generation {
            return Err(MatchError::StaleCheckpoint {
                expected: self.generation,
                got: checkpoint.generation,
            });
        }
        Ok(vec![self.emit(MatchEvent::MatchCheckpointSaved {
            match_id: self.match_id.clone(),
            checkpoint,
        })])
    }

    /// Start failover of the live server and persist the replacement
    /// attempt id (`{match_id}:{generation+1}`) before the provider is called.
    /// Repeating the same in-flight attempt is idempotent.
    pub fn initiate_failover(
        &mut self,
        reason: impl Into<String>,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        let attempt_id = allocation_attempt_id(&self.match_id, self.generation.saturating_add(1));
        if self.phase == MatchPhase::FailingOver {
            return match self.allocation_attempt.as_deref() {
                Some(existing) if existing == attempt_id => Ok(Vec::new()),
                Some(existing) => Err(MatchError::AttemptConflict {
                    existing: existing.to_string(),
                    incoming: attempt_id,
                }),
                None => Ok(Vec::new()),
            };
        }
        self.require_phase("initiate_failover", &[MatchPhase::Active])?;
        Ok(vec![self.emit(MatchEvent::MatchFailoverInitiated {
            match_id: self.match_id.clone(),
            generation: self.generation,
            reason: reason.into(),
            attempt_id,
        })])
    }

    /// Finish failover on `endpoint`: increment generation and emit
    /// [`MatchEvent::MatchReconnectIssued`] for every roster player.
    pub fn complete_failover(
        &mut self,
        endpoint: AllocatedEndpoint,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        self.require_phase("complete_failover", &[MatchPhase::FailingOver])?;
        if endpoint.allocation_id.is_empty() || endpoint.host.is_empty() {
            return Err(MatchError::InvalidRequest(
                "allocation needs allocation_id and host",
            ));
        }
        let generation = self.generation.saturating_add(1);
        let mut events = vec![self.emit(MatchEvent::MatchFailoverCompleted {
            match_id: self.match_id.clone(),
            endpoint,
            generation,
        })];
        for entry in self.roster.clone() {
            events.push(self.emit(MatchEvent::MatchReconnectIssued {
                match_id: self.match_id.clone(),
                player_id: entry.player_id,
                play_session_id: entry.play_session_id,
                generation,
            }));
        }
        Ok(events)
    }

    /// Settle the match. A duplicate `receipt_id` returns no events.
    /// Players are recorded as returning to [`Self::zone_id`].
    pub fn settle(
        &mut self,
        receipt: MatchSettlementReceipt,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        if self.phase == MatchPhase::Settled {
            return match &self.settlement {
                Some(existing) if existing.receipt_id == receipt.receipt_id => Ok(Vec::new()),
                Some(existing) => Err(MatchError::SettlementConflict {
                    existing: existing.receipt_id.clone(),
                    incoming: receipt.receipt_id,
                }),
                None => Err(MatchError::InvalidPhase {
                    phase: self.phase,
                    command: "settle",
                }),
            };
        }
        self.require_phase("settle", &[MatchPhase::Active, MatchPhase::FailingOver])?;
        if receipt.receipt_id.is_empty() {
            return Err(MatchError::InvalidRequest("receipt_id is empty"));
        }
        Ok(vec![self.emit(MatchEvent::MatchSettled {
            match_id: self.match_id.clone(),
            zone_id: self.zone_id.clone(),
            receipt,
        })])
    }

    /// Abort a match that has not settled.
    pub fn abort(&mut self, reason: impl Into<String>) -> Result<Vec<MatchEvent>, MatchError> {
        if self.phase.is_terminal() {
            return Err(MatchError::InvalidPhase {
                phase: self.phase,
                command: "abort",
            });
        }
        self.require_phase(
            "abort",
            &[
                MatchPhase::Requested,
                MatchPhase::Allocating,
                MatchPhase::Active,
                MatchPhase::FailingOver,
            ],
        )?;
        Ok(vec![self.emit(MatchEvent::MatchAborted {
            match_id: self.match_id.clone(),
            reason: reason.into(),
        })])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_handoff::AllocatedEndpoint;

    fn endpoint(id: &str, port: u16) -> AllocatedEndpoint {
        AllocatedEndpoint {
            allocation_id: id.into(),
            host: "127.0.0.1".into(),
            port,
            protocol: "udp".into(),
            region: "local".into(),
            fleet_tier: FleetTier::SpotStandard,
        }
    }

    fn roster() -> Vec<RosterEntry> {
        vec![
            RosterEntry {
                player_id: "alice".into(),
                play_session_id: "s-alice".into(),
            },
            RosterEntry {
                player_id: "bob".into(),
                play_session_id: "s-bob".into(),
            },
        ]
    }

    fn requested() -> MatchInstance {
        let mut m = MatchInstance::new();
        m.request_match(RequestMatch {
            match_id: MatchId::new("m-1"),
            zone_id: "chunk.0.0".into(),
            party_id: Some("party-9".into()),
            fleet_tier: FleetTier::SpotStandard,
            roster: roster(),
            requested_at: 1_000,
        })
        .unwrap();
        m
    }

    fn active() -> MatchInstance {
        let mut m = requested();
        m.begin_allocating().unwrap();
        m.record_allocation(endpoint("alloc-1", 7000)).unwrap();
        m
    }

    fn receipt(id: &str) -> MatchSettlementReceipt {
        MatchSettlementReceipt {
            receipt_id: id.into(),
            outcome: SettlementOutcome::Completed {
                result: "alice".into(),
            },
            player_rewards: vec![PlayerReward {
                player_id: "alice".into(),
                reward: serde_json::json!({"xp": 10}),
            }],
            settled_at: 5_000,
        }
    }

    #[test]
    fn lifecycle_requested_allocating_active_settled() {
        let mut m = MatchInstance::new();
        assert_eq!(m.phase(), MatchPhase::Idle);
        m.request_match(RequestMatch {
            match_id: MatchId::new("m-1"),
            zone_id: "chunk.0.0".into(),
            party_id: None,
            fleet_tier: FleetTier::OnDemandRanked,
            roster: roster(),
            requested_at: 1,
        })
        .unwrap();
        assert_eq!(m.phase(), MatchPhase::Requested);
        assert_eq!(m.zone_id(), "chunk.0.0");
        m.begin_allocating().unwrap();
        assert_eq!(m.phase(), MatchPhase::Allocating);
        m.record_allocation(endpoint("gs-1", 7777)).unwrap();
        assert_eq!(m.phase(), MatchPhase::Active);
        assert_eq!(m.generation(), 1);
        let events = m.settle(receipt("r-1")).unwrap();
        assert_eq!(m.phase(), MatchPhase::Settled);
        match &events[0] {
            MatchEvent::MatchSettled { zone_id, .. } => assert_eq!(zone_id, "chunk.0.0"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn duplicate_settlement_receipt_is_idempotent() {
        let mut m = active();
        m.settle(receipt("r-1")).unwrap();
        let again = m.settle(receipt("r-1")).unwrap();
        assert!(again.is_empty());
        assert_eq!(m.settlement().unwrap().receipt_id, "r-1");
        let conflict = m.settle(receipt("r-2")).unwrap_err();
        assert!(matches!(conflict, MatchError::SettlementConflict { .. }));
    }

    #[test]
    fn failover_bumps_generation_and_issues_reconnects() {
        let mut m = active();
        m.save_checkpoint(MatchCheckpoint {
            generation: 1,
            tick: 40,
            state_blob: vec![1, 2, 3],
            saved_at: 2_000,
        })
        .unwrap();
        m.initiate_failover("spot_interruption").unwrap();
        assert_eq!(m.phase(), MatchPhase::FailingOver);
        let events = m.complete_failover(endpoint("alloc-2", 7001)).unwrap();
        assert_eq!(m.phase(), MatchPhase::Active);
        assert_eq!(m.generation(), 2);
        assert_eq!(m.endpoint().unwrap().allocation_id, "alloc-2");
        let reconnects: Vec<_> = events
            .iter()
            .filter(|e| matches!(e, MatchEvent::MatchReconnectIssued { .. }))
            .collect();
        assert_eq!(reconnects.len(), 2);
        assert!(matches!(
            m.save_checkpoint(MatchCheckpoint {
                generation: 1,
                tick: 41,
                state_blob: vec![],
                saved_at: 3_000,
            }),
            Err(MatchError::StaleCheckpoint { .. })
        ));
    }

    #[test]
    fn abort_from_requested_and_refuse_after_settle() {
        let mut m = requested();
        m.abort("queue_cancelled").unwrap();
        assert_eq!(m.phase(), MatchPhase::Aborted);
        let mut settled = active();
        settled.settle(receipt("r-1")).unwrap();
        assert!(matches!(
            settled.abort("too_late"),
            Err(MatchError::InvalidPhase { .. })
        ));
    }

    #[test]
    fn replay_rebuilds_the_same_state() {
        let mut fresh = MatchInstance::new();
        let mut recorded = Vec::new();
        recorded.extend(
            fresh
                .request_match(RequestMatch {
                    match_id: MatchId::new("m-1"),
                    zone_id: "chunk.0.0".into(),
                    party_id: Some("party-9".into()),
                    fleet_tier: FleetTier::SpotStandard,
                    roster: roster(),
                    requested_at: 1_000,
                })
                .unwrap(),
        );
        recorded.extend(fresh.begin_allocating().unwrap());
        recorded.extend(fresh.record_allocation(endpoint("alloc-1", 7000)).unwrap());
        recorded.extend(fresh.initiate_failover("spot_interruption").unwrap());
        recorded.extend(fresh.complete_failover(endpoint("alloc-2", 7001)).unwrap());
        let replayed = MatchInstance::replay(&recorded);
        assert_eq!(replayed.phase(), MatchPhase::Active);
        assert_eq!(replayed.generation(), 2);
        assert_eq!(replayed.roster().len(), 2);
        assert_eq!(replayed, fresh);
    }

    #[test]
    fn rejects_empty_roster_and_wrong_phase_commands() {
        let mut m = MatchInstance::new();
        assert!(matches!(
            m.request_match(RequestMatch {
                match_id: MatchId::new("m"),
                zone_id: "z".into(),
                party_id: None,
                fleet_tier: FleetTier::SpotStandard,
                roster: vec![],
                requested_at: 0,
            }),
            Err(MatchError::InvalidRequest(_))
        ));
        assert!(matches!(
            m.begin_allocating(),
            Err(MatchError::InvalidPhase { .. })
        ));
    }

    #[test]
    fn allocation_attempt_is_idempotent_and_fences_a_second_attempt() {
        let mut m = requested();
        m.begin_allocation_attempt("m-1:1").unwrap();
        assert!(m.begin_allocation_attempt("m-1:1").unwrap().is_empty());
        assert!(matches!(
            m.begin_allocation_attempt("m-1:other"),
            Err(MatchError::AttemptConflict { .. })
        ));
        m.record_allocation(endpoint("alloc-1", 7000)).unwrap();
        assert_eq!(m.allocation_attempt(), None);
        m.initiate_failover("spot_interruption").unwrap();
        assert_eq!(m.allocation_attempt(), Some("m-1:2"));
        assert!(m.initiate_failover("spot_interruption").unwrap().is_empty());
    }
}
