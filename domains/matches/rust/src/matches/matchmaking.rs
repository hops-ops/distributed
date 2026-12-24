//! Matchmaking pools keyed by `(game_mode, region)`.
//!
//! One [`MatchmakingPool`] per `{game_mode}:{region}`. Solo tickets and full
//! party tickets share a queue. Enqueue is admin-only: the matchmaker
//! resolves party membership from `distributed_domain_groups::party::Party` and MMR from
//! [`crate::skill_rating::SkillRating`] before writing a ticket. A matching
//! pass widens each ticket's MMR window with wait time, never splits a
//! party across teams, proposes a match, and runs a ready-check. Queue
//! dodges drop the declining tickets and requeue accepting players at
//! priority. [`MatchFormed`] is the handoff payload for instanced server
//! allocation.
//!
//! Times come from the host clock (`ctx.now()`), never from the caller.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::schedule::schedule_guard;
use distributed::microsvc::{
    AggregateCheckout, CausalCommandContext, CausalRouteDependencies, HandlerError,
    PortableCommand, Routes,
};
use distributed::schedule::{Capability, Schedule};
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

use crate::clock::{now_ms, rejected};
use crate::error::{
    pool_shard, require_id, validate_mmr, PARTY_MEMBERS_MAX, QUEUE_MAX, TEAM_COUNT_MAX,
    TEAM_SIZE_MAX,
};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `MatchmakingPool:{game_mode}:{region}`).
pub const MATCHMAKING_POOL: &str = "MatchmakingPool";
/// Create or replace pool configuration (admin).
pub const CONFIGURE: &str = "matchmaking.configure";
/// Enqueue a solo ticket. Admin / matchmaker only: MMR comes from SkillRating.
pub const ENQUEUE_SOLO: &str = "matchmaking.enqueue_solo";
/// Enqueue a full party ticket. Admin / matchmaker only: roster and MMR
/// come from the Party aggregate and SkillRating.
pub const ENQUEUE_PARTY: &str = "matchmaking.enqueue_party";
/// Cancel the caller's ticket.
pub const CANCEL: &str = "matchmaking.cancel";
/// Run one matching pass (admin).
pub const RUN_MATCHING: &str = "matchmaking.run_matching";
/// Accept a proposed match.
pub const ACCEPT_MATCH: &str = "matchmaking.accept_match";
/// Decline a proposed match (queue dodge).
pub const DECLINE_MATCH: &str = "matchmaking.decline_match";
/// Expire a ready-check whose timeout has elapsed (admin).
pub const EXPIRE_READY_CHECK: &str = "matchmaking.expire_ready_check";

/// Pool is accepting tickets.
pub const STATUS_OPEN: &str = "open";
/// A match is in ready-check.
pub const STATUS_READY_CHECK: &str = "ready_check";

/// Event name recorded when a match is proposed.
pub const MATCH_PROPOSED: &str = "matchmaking.match_proposed";
/// Event name recorded when every player accepts.
pub const MATCH_FORMED: &str = "matchmaking.match_formed";

/// One queued solo player or party.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueueTicket {
    /// Ticket id (`solo:{player_id}` or `party:{party_id}`).
    pub ticket_id: String,
    /// Party id when this is a party ticket.
    pub party_id: String,
    /// Players on the ticket. A party is never split.
    pub player_ids: Vec<String>,
    /// Ticket MMR (solo rating, or party average).
    pub mmr: f64,
    /// When the ticket entered the queue (host clock, Unix ms).
    pub queued_at_ms: u64,
    /// Accepting players requeued after a dodge sort first.
    pub priority: bool,
}

/// A proposed match waiting on ready-check.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProposedMatch {
    /// Match id.
    pub match_id: String,
    /// Every player on the roster.
    pub roster: Vec<String>,
    /// Teams as player-id lists. Parties stay intact on one team.
    pub teams: Vec<Vec<String>>,
    /// Ticket ids reserved by this proposal.
    pub ticket_ids: Vec<String>,
    /// Tickets reserved by this proposal, including party membership.
    pub reserved_tickets: Vec<QueueTicket>,
    /// Players who have accepted.
    pub accepted_ids: Vec<String>,
    /// When the proposal was made (Unix ms).
    pub proposed_at_ms: u64,
    /// Ready-check deadline (Unix ms).
    pub expires_at_ms: u64,
}

/// Formed match ready for instanced server allocation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MatchFormed {
    /// Match id.
    pub match_id: String,
    /// Every player on the roster.
    pub roster: Vec<String>,
    /// Teams as player-id lists.
    pub teams: Vec<Vec<String>>,
    /// Pool region.
    pub region: String,
    /// Pool game mode.
    pub game_mode: String,
    /// Ranked pool flag.
    pub is_ranked: bool,
}

/// Configuration recorded when a pool is created or replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoolConfig {
    /// Pool shard.
    pub pool_id: String,
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// Teams per match.
    pub team_count: u32,
    /// Players per team.
    pub team_size: u32,
    /// Starting MMR window.
    pub initial_mmr_spread: f64,
    /// Window growth per second of wait.
    pub mmr_widen_per_second: f64,
    /// Cap on the widened window.
    pub max_spread: f64,
    /// Ready-check timeout.
    pub ready_check_timeout_ms: u64,
    /// Ranked pool.
    pub is_ranked: bool,
}

/// One matchmaking pool.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct MatchmakingPool {
    entity: Entity,
    pool_id: String,
    game_mode: String,
    region: String,
    status: String,
    team_count: u32,
    team_size: u32,
    initial_mmr_spread: f64,
    mmr_widen_per_second: f64,
    max_spread: f64,
    ready_check_timeout_ms: u64,
    is_ranked: bool,
    tickets: Vec<QueueTicket>,
    pending: Option<ProposedMatch>,
    last_formed: Option<MatchFormed>,
    matches_formed: u32,
    proposals_made: u32,
}

/// Post-transition pool: one `matchmaking_pools` read-model row.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Serialize,
    Deserialize,
    distributed::domain_event::DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct MatchmakingPoolState {
    /// Pool shard (`{game_mode}:{region}`).
    pub pool_id: String,
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// [`STATUS_OPEN`] or [`STATUS_READY_CHECK`].
    pub status: String,
    /// Teams per match.
    pub team_count: u32,
    /// Players per team.
    pub team_size: u32,
    /// Starting MMR window.
    pub initial_mmr_spread: f64,
    /// Window growth per second of wait.
    pub mmr_widen_per_second: f64,
    /// Cap on the widened window.
    pub max_spread: f64,
    /// Ready-check timeout.
    pub ready_check_timeout_ms: u64,
    /// Ranked pool.
    pub is_ranked: bool,
    /// Tickets waiting.
    pub queued_count: u32,
    /// Player ids currently queued.
    pub queued_player_ids: Vec<String>,
    /// Proposed match id, or empty.
    pub pending_match_id: String,
    /// Last formed match id, or empty.
    pub last_match_id: String,
    /// Last formed roster.
    pub last_roster: Vec<String>,
    /// Last formed teams, flattened as `team_index:player_id`.
    pub last_teams: Vec<String>,
    /// Matches formed so far.
    pub matches_formed: u32,
}

impl From<&MatchmakingPool> for MatchmakingPoolState {
    fn from(pool: &MatchmakingPool) -> Self {
        let mut queued_player_ids: Vec<String> = pool
            .tickets
            .iter()
            .flat_map(|ticket| ticket.player_ids.iter().cloned())
            .collect();
        queued_player_ids.sort();
        Self {
            pool_id: pool.pool_id.clone(),
            game_mode: pool.game_mode.clone(),
            region: pool.region.clone(),
            status: pool.status.clone(),
            team_count: pool.team_count,
            team_size: pool.team_size,
            initial_mmr_spread: pool.initial_mmr_spread,
            mmr_widen_per_second: pool.mmr_widen_per_second,
            max_spread: pool.max_spread,
            ready_check_timeout_ms: pool.ready_check_timeout_ms,
            is_ranked: pool.is_ranked,
            queued_count: pool.tickets.len() as u32,
            queued_player_ids,
            pending_match_id: pool
                .pending
                .as_ref()
                .map(|pending| pending.match_id.clone())
                .unwrap_or_default(),
            last_match_id: pool
                .last_formed
                .as_ref()
                .map(|formed| formed.match_id.clone())
                .unwrap_or_default(),
            last_roster: pool
                .last_formed
                .as_ref()
                .map(|formed| formed.roster.clone())
                .unwrap_or_default(),
            last_teams: pool
                .last_formed
                .as_ref()
                .map(|formed| {
                    formed
                        .teams
                        .iter()
                        .enumerate()
                        .flat_map(|(index, team)| {
                            team.iter()
                                .map(move |player_id| format!("{index}:{player_id}"))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            matches_formed: pool.matches_formed,
        }
    }
}

#[sourced(
    entity,
    aggregate_type = "MatchmakingPool",
    events = "MatchmakingPoolEvent",
    domain_state = MatchmakingPoolState
)]
impl MatchmakingPool {
    #[event("matchmaking.configured", version = 1, domain)]
    fn configured(&mut self, config: PoolConfig) {
        self.entity.set_id(&config.pool_id);
        self.pool_id = config.pool_id;
        self.game_mode = config.game_mode;
        self.region = config.region;
        self.status = STATUS_OPEN.to_string();
        self.team_count = config.team_count;
        self.team_size = config.team_size;
        self.initial_mmr_spread = config.initial_mmr_spread;
        self.mmr_widen_per_second = config.mmr_widen_per_second;
        self.max_spread = config.max_spread;
        self.ready_check_timeout_ms = config.ready_check_timeout_ms;
        self.is_ranked = config.is_ranked;
    }

    #[event("matchmaking.solo_enqueued", version = 1, domain)]
    fn solo_enqueued(&mut self, ticket: QueueTicket) {
        self.tickets.push(ticket);
    }

    #[event("matchmaking.party_enqueued", version = 1, domain)]
    fn party_enqueued(&mut self, ticket: QueueTicket) {
        self.tickets.push(ticket);
    }

    #[event("matchmaking.ticket_cancelled", version = 1, domain)]
    fn ticket_cancelled(&mut self, ticket_id: String) {
        self.tickets.retain(|ticket| ticket.ticket_id != ticket_id);
    }

    #[event("matchmaking.match_proposed", version = 1, domain)]
    fn match_proposed(&mut self, pending: ProposedMatch) {
        self.tickets
            .retain(|ticket| !pending.ticket_ids.iter().any(|id| id == &ticket.ticket_id));
        self.status = STATUS_READY_CHECK.to_string();
        self.proposals_made = self.proposals_made.saturating_add(1);
        self.pending = Some(pending);
    }

    #[event("matchmaking.match_accepted", version = 1, domain)]
    fn match_accepted(&mut self, player_id: String) {
        if let Some(pending) = self.pending.as_mut() {
            if !pending.accepted_ids.iter().any(|id| id == &player_id) {
                pending.accepted_ids.push(player_id);
                pending.accepted_ids.sort();
            }
        }
    }

    #[event("matchmaking.match_formed", version = 1, domain)]
    fn match_formed(&mut self, formed: MatchFormed) {
        self.pending = None;
        self.status = STATUS_OPEN.to_string();
        self.last_formed = Some(formed);
        self.matches_formed = self.matches_formed.saturating_add(1);
    }

    #[event("matchmaking.match_declined", version = 1, domain)]
    fn match_declined(&mut self, requeued: Vec<QueueTicket>) {
        self.pending = None;
        self.status = STATUS_OPEN.to_string();
        self.tickets.extend(requeued);
    }

    #[event("matchmaking.ready_check_expired", version = 1, domain)]
    fn ready_check_expired(&mut self, requeued: Vec<QueueTicket>) {
        self.pending = None;
        self.status = STATUS_OPEN.to_string();
        self.tickets.extend(requeued);
    }
}

impl MatchmakingPool {
    /// Outward state.
    pub fn state(&self) -> MatchmakingPoolState {
        MatchmakingPoolState::from(self)
    }

    /// Waiting tickets.
    pub fn tickets(&self) -> &[QueueTicket] {
        &self.tickets
    }

    /// Match currently in ready-check.
    pub fn pending(&self) -> Option<&ProposedMatch> {
        self.pending.as_ref()
    }

    /// Last formed match, if any.
    pub fn last_formed(&self) -> Option<&MatchFormed> {
        self.last_formed.as_ref()
    }

    /// Configure the pool. Reconfigure is allowed while the queue is idle.
    pub fn configure(
        &mut self,
        input: &ConfigurePoolInput,
    ) -> Result<MatchmakingPoolState, String> {
        let game_mode = require_id("game_mode", &input.game_mode)?;
        let region = require_id("region", &input.region)?;
        let pool_id = pool_shard(&game_mode, &region)?;
        if !self.pool_id.is_empty() && self.pool_id != pool_id {
            return Err("pool id does not match game_mode and region".into());
        }
        if self.pending.is_some() {
            return Err("cannot reconfigure during a ready-check".into());
        }
        if !self.tickets.is_empty() {
            return Err("cannot reconfigure while tickets are queued".into());
        }
        validate_pool_config(input)?;
        self.configured(PoolConfig {
            pool_id,
            game_mode,
            region,
            team_count: input.team_count,
            team_size: input.team_size,
            initial_mmr_spread: crate::error::canonical_f64(input.initial_mmr_spread),
            mmr_widen_per_second: crate::error::canonical_f64(input.mmr_widen_per_second),
            max_spread: crate::error::canonical_f64(input.max_spread),
            ready_check_timeout_ms: input.ready_check_timeout_ms,
            is_ranked: input.is_ranked,
        })
        .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Enqueue a solo player.
    pub fn enqueue_solo(
        &mut self,
        player_id: &str,
        mmr: f64,
        now_ms: u64,
    ) -> Result<MatchmakingPoolState, String> {
        self.require_open()?;
        let player_id = require_id("player_id", player_id)?;
        let mmr = validate_mmr("mmr", mmr)?;
        if self.player_queued_or_pending(&player_id) {
            return Err("player already queued".into());
        }
        if self.tickets.len() >= QUEUE_MAX {
            return Err(format!("queue is full ({QUEUE_MAX})"));
        }
        let ticket = QueueTicket {
            ticket_id: format!("solo:{player_id}"),
            party_id: String::new(),
            player_ids: vec![player_id],
            mmr,
            queued_at_ms: now_ms,
            priority: false,
        };
        self.solo_enqueued(ticket).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Enqueue a full party. The party occupies consecutive slots on one team.
    /// The caller is the trusted matchmaker, which resolved membership from
    /// the Party aggregate and MMR from SkillRating.
    pub fn enqueue_party(
        &mut self,
        input: &EnqueuePartyInput,
        now_ms: u64,
    ) -> Result<MatchmakingPoolState, String> {
        self.require_open()?;
        let party_id = require_id("party_id", &input.party_id)?;
        if input.members.is_empty() {
            return Err("party ticket needs at least one member".into());
        }
        if input.members.len() > PARTY_MEMBERS_MAX {
            return Err(format!("party is larger than {PARTY_MEMBERS_MAX}"));
        }
        if input.members.len() as u32 > self.team_size {
            return Err("party is larger than team size".into());
        }
        let mut player_ids = Vec::new();
        let mut mmr_sum = 0.0;
        for member in &input.members {
            let player_id = require_id("player_id", &member.player_id)?;
            let mmr = validate_mmr("mmr", member.mmr)?;
            if player_ids.iter().any(|id| id == &player_id) {
                return Err("duplicate party member".into());
            }
            if self.player_queued_or_pending(&player_id) {
                return Err("player already queued".into());
            }
            mmr_sum += mmr;
            player_ids.push(player_id);
        }
        if self
            .tickets
            .iter()
            .any(|ticket| ticket.party_id == party_id)
        {
            return Err("party already queued".into());
        }
        if self.tickets.len() >= QUEUE_MAX {
            return Err(format!("queue is full ({QUEUE_MAX})"));
        }
        player_ids.sort();
        let ticket = QueueTicket {
            ticket_id: format!("party:{party_id}"),
            party_id,
            player_ids,
            mmr: mmr_sum / input.members.len() as f64,
            queued_at_ms: now_ms,
            priority: false,
        };
        self.party_enqueued(ticket).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Cancel the ticket that contains `player_id`. Missing ticket is a no-op.
    pub fn cancel(&mut self, player_id: &str) -> Result<MatchmakingPoolState, String> {
        self.require_configured()?;
        let player_id = require_id("player_id", player_id)?;
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.roster.iter().any(|id| id == &player_id))
        {
            return Err("cannot cancel during a ready-check".into());
        }
        let Some(ticket_id) = self
            .tickets
            .iter()
            .find(|ticket| ticket.player_ids.iter().any(|id| id == &player_id))
            .map(|ticket| ticket.ticket_id.clone())
        else {
            return Ok(self.state());
        };
        self.ticket_cancelled(ticket_id)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Form at most one match from the current queue.
    pub fn run_matching(&mut self, now_ms: u64) -> Result<MatchmakingPoolState, String> {
        self.require_open()?;
        let Some(proposal) = propose_match(self, now_ms) else {
            return Ok(self.state());
        };
        self.match_proposed(proposal).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Accept the pending match. When every roster player has accepted,
    /// emit [`MatchFormed`].
    pub fn accept_match(
        &mut self,
        player_id: &str,
        match_id: &str,
        now_ms: u64,
    ) -> Result<MatchmakingPoolState, String> {
        let player_id = require_id("player_id", player_id)?;
        let match_id = require_id("match_id", match_id)?;
        let pending = self
            .pending
            .as_ref()
            .ok_or_else(|| "no match is pending".to_string())?;
        if pending.match_id != match_id {
            return Err("match_id does not match the pending proposal".into());
        }
        if now_ms >= pending.expires_at_ms {
            return Err("ready-check has expired".into());
        }
        if !pending.roster.iter().any(|id| id == &player_id) {
            return Err("player is not on the pending roster".into());
        }
        if !pending.accepted_ids.iter().any(|id| id == &player_id) {
            self.match_accepted(player_id.clone())
                .map_err(|e| e.to_string())?;
        }
        let ready = self.pending.as_ref().is_some_and(|pending| {
            pending
                .roster
                .iter()
                .all(|id| pending.accepted_ids.iter().any(|accepted| accepted == id))
        });
        if ready {
            let pending = self.pending.clone().expect("pending match");
            let formed = MatchFormed {
                match_id: pending.match_id,
                roster: pending.roster,
                teams: pending.teams,
                region: self.region.clone(),
                game_mode: self.game_mode.clone(),
                is_ranked: self.is_ranked,
            };
            self.match_formed(formed).map_err(|e| e.to_string())?;
        }
        Ok(self.state())
    }

    /// Decline the pending match. The declining ticket is dropped; accepting
    /// tickets requeue at priority.
    pub fn decline_match(
        &mut self,
        player_id: &str,
        match_id: &str,
        now_ms: u64,
    ) -> Result<MatchmakingPoolState, String> {
        let player_id = require_id("player_id", player_id)?;
        let match_id = require_id("match_id", match_id)?;
        let pending = self
            .pending
            .clone()
            .ok_or_else(|| "no match is pending".to_string())?;
        if pending.match_id != match_id {
            return Err("match_id does not match the pending proposal".into());
        }
        if now_ms >= pending.expires_at_ms {
            return Err("ready-check has expired".into());
        }
        if !pending.roster.iter().any(|id| id == &player_id) {
            return Err("player is not on the pending roster".into());
        }
        let requeued = requeue_after_dodge(&pending, Some(&player_id), now_ms);
        self.match_declined(requeued).map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    /// Expire the ready-check. Players who accepted requeue at priority;
    /// players who did not accept are treated as dodges.
    pub fn expire_ready_check(
        &mut self,
        match_id: &str,
        now_ms: u64,
    ) -> Result<MatchmakingPoolState, String> {
        let match_id = require_id("match_id", match_id)?;
        let Some(pending) = self.pending.clone() else {
            return Ok(self.state());
        };
        if pending.match_id != match_id {
            // A stale timeout for an earlier proposal must not expire a later one.
            return Ok(self.state());
        }
        if now_ms < pending.expires_at_ms {
            return Err("ready-check has not expired".into());
        }
        let requeued = requeue_after_dodge(&pending, None, now_ms);
        self.ready_check_expired(requeued)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }

    fn require_configured(&self) -> Result<(), String> {
        if self.pool_id.is_empty() {
            Err("pool is not configured".into())
        } else {
            Ok(())
        }
    }

    fn require_open(&self) -> Result<(), String> {
        self.require_configured()?;
        if self.status != STATUS_OPEN {
            Err("pool is in a ready-check".into())
        } else {
            Ok(())
        }
    }

    fn player_queued_or_pending(&self, player_id: &str) -> bool {
        self.tickets
            .iter()
            .any(|ticket| ticket.player_ids.iter().any(|id| id == player_id))
            || self
                .pending
                .as_ref()
                .is_some_and(|pending| pending.roster.iter().any(|id| id == player_id))
    }
}

fn validate_pool_config(input: &ConfigurePoolInput) -> Result<(), String> {
    if input.team_count == 0 || input.team_count > TEAM_COUNT_MAX {
        return Err(format!("team_count must be 1..={TEAM_COUNT_MAX}"));
    }
    if input.team_size == 0 || input.team_size > TEAM_SIZE_MAX {
        return Err(format!("team_size must be 1..={TEAM_SIZE_MAX}"));
    }
    validate_mmr("initial_mmr_spread", input.initial_mmr_spread)?;
    validate_mmr("mmr_widen_per_second", input.mmr_widen_per_second)?;
    validate_mmr("max_spread", input.max_spread)?;
    if input.initial_mmr_spread < 0.0 || input.mmr_widen_per_second < 0.0 || input.max_spread < 0.0
    {
        return Err("MMR spreads must be >= 0".into());
    }
    if input.max_spread < input.initial_mmr_spread {
        return Err("max_spread must be >= initial_mmr_spread".into());
    }
    if input.ready_check_timeout_ms == 0 {
        return Err("ready_check_timeout_ms must be > 0".into());
    }
    Ok(())
}

/// Widened MMR window for a ticket at `now_ms`.
pub fn widened_spread(pool: &MatchmakingPool, ticket: &QueueTicket, now_ms: u64) -> f64 {
    let waited_ms = now_ms.saturating_sub(ticket.queued_at_ms);
    let waited_s = waited_ms as f64 / 1000.0;
    (pool.initial_mmr_spread + pool.mmr_widen_per_second * waited_s).min(pool.max_spread)
}

fn tickets_compatible(
    pool: &MatchmakingPool,
    left: &QueueTicket,
    right: &QueueTicket,
    now_ms: u64,
) -> bool {
    let delta = (left.mmr - right.mmr).abs();
    delta <= widened_spread(pool, left, now_ms) && delta <= widened_spread(pool, right, now_ms)
}

fn propose_match(pool: &MatchmakingPool, now_ms: u64) -> Option<ProposedMatch> {
    let needed = (pool.team_count * pool.team_size) as usize;
    if needed == 0 {
        return None;
    }
    let mut ordered: Vec<&QueueTicket> = pool.tickets.iter().collect();
    ordered.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(a.queued_at_ms.cmp(&b.queued_at_ms))
            .then(a.ticket_id.cmp(&b.ticket_id))
    });
    for seed in &ordered {
        if seed.player_ids.len() as u32 > pool.team_size {
            continue;
        }
        let mut group: Vec<&QueueTicket> = vec![*seed];
        let mut players = seed.player_ids.len();
        for other in &ordered {
            if other.ticket_id == seed.ticket_id {
                continue;
            }
            if other.player_ids.len() as u32 > pool.team_size {
                continue;
            }
            if players + other.player_ids.len() > needed {
                continue;
            }
            if !tickets_compatible(pool, seed, other, now_ms) {
                continue;
            }
            group.push(*other);
            players += other.player_ids.len();
            if players == needed {
                break;
            }
        }
        if players != needed {
            continue;
        }
        let Some(teams) = assign_teams(&group, pool.team_count, pool.team_size) else {
            continue;
        };
        let mut roster: Vec<String> = teams.iter().flatten().cloned().collect();
        roster.sort();
        let reserved_tickets: Vec<QueueTicket> =
            group.iter().map(|ticket| (*ticket).clone()).collect();
        let ticket_ids: Vec<String> = reserved_tickets
            .iter()
            .map(|ticket| ticket.ticket_id.clone())
            .collect();
        let match_id = format!("{}-p{}", pool.pool_id, pool.proposals_made + 1);
        return Some(ProposedMatch {
            match_id,
            roster,
            teams,
            ticket_ids,
            reserved_tickets,
            accepted_ids: Vec::new(),
            proposed_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(pool.ready_check_timeout_ms),
        });
    }
    None
}

fn assign_teams(
    tickets: &[&QueueTicket],
    team_count: u32,
    team_size: u32,
) -> Option<Vec<Vec<String>>> {
    let mut ordered = tickets.to_vec();
    ordered.sort_by(|a, b| {
        b.player_ids
            .len()
            .cmp(&a.player_ids.len())
            .then(b.mmr.total_cmp(&a.mmr))
            .then(a.ticket_id.cmp(&b.ticket_id))
    });
    let mut teams: Vec<Vec<String>> = vec![Vec::new(); team_count as usize];
    let mut team_mmr = vec![0.0f64; team_count as usize];
    for ticket in ordered {
        let mut best: Option<usize> = None;
        for (index, team) in teams.iter().enumerate() {
            if team.len() + ticket.player_ids.len() > team_size as usize {
                continue;
            }
            match best {
                None => best = Some(index),
                Some(current) => {
                    let better_mmr = team_mmr[index] < team_mmr[current];
                    let same_mmr = (team_mmr[index] - team_mmr[current]).abs() < f64::EPSILON;
                    let fewer = team.len() < teams[current].len();
                    if better_mmr || (same_mmr && fewer) {
                        best = Some(index);
                    }
                }
            }
        }
        let index = best?;
        team_mmr[index] += ticket.mmr * ticket.player_ids.len() as f64;
        teams[index].extend(ticket.player_ids.iter().cloned());
    }
    if teams.iter().any(|team| team.len() != team_size as usize) {
        return None;
    }
    for team in &mut teams {
        team.sort();
    }
    Some(teams)
}

fn requeue_after_dodge(
    pending: &ProposedMatch,
    decliner: Option<&str>,
    now_ms: u64,
) -> Vec<QueueTicket> {
    let mut requeued = Vec::new();
    for ticket in &pending.reserved_tickets {
        let ticket_declined =
            decliner.is_some_and(|player_id| ticket.player_ids.iter().any(|id| id == player_id));
        let ticket_accepted = ticket
            .player_ids
            .iter()
            .all(|id| pending.accepted_ids.iter().any(|accepted| accepted == id));
        if ticket_declined || !ticket_accepted {
            continue;
        }
        requeued.push(QueueTicket {
            queued_at_ms: ticket.queued_at_ms.min(now_ms),
            priority: true,
            ..ticket.clone()
        });
    }
    requeued
}

/// [`CONFIGURE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ConfigurePoolInput {
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// Teams per match.
    pub team_count: u32,
    /// Players per team.
    pub team_size: u32,
    /// Starting MMR window.
    pub initial_mmr_spread: f64,
    /// Window growth per second of wait.
    pub mmr_widen_per_second: f64,
    /// Cap on the widened window.
    pub max_spread: f64,
    /// Ready-check timeout in milliseconds.
    pub ready_check_timeout_ms: u64,
    /// Ranked pool.
    pub is_ranked: bool,
}

/// [`ENQUEUE_SOLO`] input. Issued by the trusted matchmaker after reading
/// the player's SkillRating.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct EnqueueSoloInput {
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// Player to queue.
    pub player_id: String,
    /// Ticket MMR resolved from SkillRating.
    pub mmr: f64,
}

/// One party member on a queue ticket.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PartyTicketMember {
    /// Player id.
    pub player_id: String,
    /// Member MMR.
    pub mmr: f64,
}

/// [`ENQUEUE_PARTY`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct EnqueuePartyInput {
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// Party id.
    pub party_id: String,
    /// Full party roster. The party is never split.
    pub members: Vec<PartyTicketMember>,
}

/// Pool shard only.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PoolIdInput {
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
}

/// [`EXPIRE_READY_CHECK`] input. The match id fences a stale timeout.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ExpireReadyCheckInput {
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// Proposal this timeout belongs to.
    pub match_id: String,
}

/// Ready-check response.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct MatchResponseInput {
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// Proposed match id.
    pub match_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, MatchmakingPool>) -> bool {
    ctx.session().has_role(PLAYER_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, MatchmakingPool>) -> bool {
    ctx.session().has_role(ADMIN_ROLE)
}

fn is_admin_or_schedule(ctx: &CausalCommandContext<'_, MatchmakingPool>) -> bool {
    is_admin(ctx) || schedule_guard(ctx)
}

fn shard_pool(game_mode: &str, region: &str) -> String {
    pool_shard(game_mode, region).unwrap_or_default()
}

const READY_CHECK_SCHEDULE: &str = "ready-check";

async fn load_pool(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    game_mode: &str,
    region: &str,
    create: bool,
) -> Result<(String, AggregateCheckout<MatchmakingPool>), HandlerError> {
    let pool_id = pool_shard(game_mode, region).map_err(rejected)?;
    let repo = ctx.repo();
    let pool = match repo.get(&pool_id).await? {
        Some(pool) => pool,
        None if create => repo.create(),
        None => return Err(rejected("no pool")),
    };
    Ok((pool_id, pool))
}

async fn handle_configure(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: ConfigurePoolInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, true).await?;
    let state = pool.configure(&input).map_err(rejected)?;
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_enqueue_solo(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: EnqueueSoloInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let now = now_ms(ctx)?;
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let state = pool
        .enqueue_solo(&input.player_id, input.mmr, now)
        .map_err(rejected)?;
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_enqueue_party(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: EnqueuePartyInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let now = now_ms(ctx)?;
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let state = pool.enqueue_party(&input, now).map_err(rejected)?;
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_cancel(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: PoolIdInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let player_id = ctx.user_id()?.to_string();
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let before = pool.tickets.len();
    let state = pool.cancel(&player_id).map_err(rejected)?;
    if pool.tickets.len() == before {
        return ctx.repo().commit(pool)?.succeeded(state);
    }
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_run_matching(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: PoolIdInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let now = now_ms(ctx)?;
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let before = pool.pending.is_some();
    let state = pool.run_matching(now).map_err(rejected)?;
    if pool.pending.is_some() == before {
        return ctx.repo().commit(pool)?.succeeded(state);
    }
    if let Some(pending) = pool.pending() {
        let due = SystemTime::UNIX_EPOCH + Duration::from_millis(pending.expires_at_ms);
        ctx.schedule(
            Schedule::at(
                READY_CHECK_SCHEDULE,
                due,
                EXPIRE_READY_CHECK,
                &ExpireReadyCheckInput {
                    game_mode: input.game_mode.clone(),
                    region: input.region.clone(),
                    match_id: pending.match_id.clone(),
                },
            )
            .map_err(rejected)?,
        )?;
    }
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_accept(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: MatchResponseInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let player_id = ctx.user_id()?.to_string();
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let now = now_ms(ctx)?;
    let state = pool
        .accept_match(&player_id, &input.match_id, now)
        .map_err(rejected)?;
    if pool.pending().is_none() {
        ctx.cancel_schedule(READY_CHECK_SCHEDULE)?;
    }
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_decline(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: MatchResponseInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let player_id = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let state = pool
        .decline_match(&player_id, &input.match_id, now)
        .map_err(rejected)?;
    ctx.cancel_schedule(READY_CHECK_SCHEDULE)?;
    ctx.repo().publish_events().commit(pool)?.succeeded(state)
}

async fn handle_expire(
    ctx: &CausalCommandContext<'_, MatchmakingPool>,
    input: ExpireReadyCheckInput,
) -> Result<PreparedCommand<Succeeded<MatchmakingPoolState>>, HandlerError> {
    let now = now_ms(ctx)?;
    let (_pool_id, mut pool) = load_pool(ctx, &input.game_mode, &input.region, false).await?;
    let before = pool.pending().map(|pending| pending.match_id.clone());
    let state = pool
        .expire_ready_check(&input.match_id, now)
        .map_err(rejected)?;
    if before.as_deref() == Some(input.match_id.as_str()) && pool.pending().is_none() {
        ctx.repo().publish_events().commit(pool)?.succeeded(state)
    } else {
        ctx.repo().commit(pool)?.succeeded(state)
    }
}

macro_rules! pool_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = MatchmakingPool> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(typed_command::<$input, Succeeded<MatchmakingPoolState>>(
                        $command,
                    ))
                    .roles($roles)
                    .requires(Capability::Clock)
                    .requires(Capability::Scheduling)
                    .shard_by(|input: &$input| shard_pool(&input.game_mode, &input.region))
                    .guarded($guard, $handler)
            }
        }
    };
}

pool_command!(
    Configure,
    CONFIGURE,
    ConfigurePoolInput,
    [ADMIN_ROLE],
    is_admin,
    handle_configure
);
pool_command!(
    EnqueueSolo,
    ENQUEUE_SOLO,
    EnqueueSoloInput,
    [ADMIN_ROLE],
    is_admin,
    handle_enqueue_solo
);
pool_command!(
    EnqueueParty,
    ENQUEUE_PARTY,
    EnqueuePartyInput,
    [ADMIN_ROLE],
    is_admin,
    handle_enqueue_party
);
pool_command!(
    Cancel,
    CANCEL,
    PoolIdInput,
    [PLAYER_ROLE, ADMIN_ROLE],
    is_player,
    handle_cancel
);
struct RunMatching;
impl<D> PortableCommand<D> for RunMatching
where
    D: CausalRouteDependencies<Aggregate = MatchmakingPool> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<PoolIdInput, Succeeded<MatchmakingPoolState>>(RUN_MATCHING),
            )
            .roles([ADMIN_ROLE])
            .requires(Capability::Clock)
            .requires(Capability::Scheduling)
            .shard_by(|input: &PoolIdInput| shard_pool(&input.game_mode, &input.region))
            .guarded(is_admin, handle_run_matching)
    }
}
pool_command!(
    AcceptMatch,
    ACCEPT_MATCH,
    MatchResponseInput,
    [PLAYER_ROLE, ADMIN_ROLE],
    is_player,
    handle_accept
);
pool_command!(
    DeclineMatch,
    DECLINE_MATCH,
    MatchResponseInput,
    [PLAYER_ROLE, ADMIN_ROLE],
    is_player,
    handle_decline
);
struct ExpireReadyCheck;
impl<D> PortableCommand<D> for ExpireReadyCheck
where
    D: CausalRouteDependencies<Aggregate = MatchmakingPool> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<
                ExpireReadyCheckInput,
                Succeeded<MatchmakingPoolState>,
            >(EXPIRE_READY_CHECK))
            .roles([ADMIN_ROLE, distributed::microsvc::schedule::SCHEDULE_ROLE])
            .requires(Capability::Clock)
            .shard_by(|input: &ExpireReadyCheckInput| shard_pool(&input.game_mode, &input.region))
            .guarded(is_admin_or_schedule, handle_expire)
    }
}

/// Mount every matchmaking command on a cell.
pub fn mount_matchmaking(cell: AggregateCell<MatchmakingPool>) -> AggregateCell<MatchmakingPool> {
    cell.mount(Configure)
        .mount(EnqueueSolo)
        .mount(EnqueueParty)
        .mount(Cancel)
        .mount(RunMatching)
        .mount(AcceptMatch)
        .mount(DeclineMatch)
        .mount(ExpireReadyCheck)
}

/// Mount every matchmaking command on SOA [`Routes`].
pub fn mount_matchmaking_routes<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = MatchmakingPool> + Send + Sync + 'static,
{
    routes
        .mount(Configure)
        .mount(EnqueueSolo)
        .mount(EnqueueParty)
        .mount(Cancel)
        .mount(RunMatching)
        .mount(AcceptMatch)
        .mount(DeclineMatch)
        .mount(ExpireReadyCheck)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> ConfigurePoolInput {
        ConfigurePoolInput {
            game_mode: "ranked".into(),
            region: "us-east".into(),
            team_count: 2,
            team_size: 1,
            initial_mmr_spread: 50.0,
            mmr_widen_per_second: 25.0,
            max_spread: 200.0,
            ready_check_timeout_ms: 10_000,
            is_ranked: true,
        }
    }

    fn configured() -> MatchmakingPool {
        let mut pool = MatchmakingPool::default();
        pool.configure(&config()).unwrap();
        pool
    }

    #[test]
    fn solo_players_within_the_initial_window_form_a_match() {
        let mut pool = configured();
        pool.enqueue_solo("p1", 1500.0, 1_000).unwrap();
        pool.enqueue_solo("p2", 1530.0, 1_000).unwrap();
        pool.run_matching(1_000).unwrap();
        let pending = pool.pending().cloned().expect("proposal");
        assert_eq!(pending.roster, vec!["p1", "p2"]);
        pool.accept_match("p1", &pending.match_id, 1_000).unwrap();
        pool.accept_match("p2", &pending.match_id, 1_000).unwrap();
        let formed = pool.last_formed().cloned().expect("formed");
        assert_eq!(formed.game_mode, "ranked");
        assert_eq!(formed.region, "us-east");
        assert!(formed.is_ranked);
        assert_eq!(formed.teams.len(), 2);
        assert_eq!(pool.state().last_match_id, formed.match_id);
    }

    #[test]
    fn mmr_window_widens_with_wait_time_until_distant_players_match() {
        let mut pool = configured();
        pool.enqueue_solo("p1", 1500.0, 0).unwrap();
        pool.enqueue_solo("p2", 1600.0, 0).unwrap();
        pool.run_matching(0).unwrap();
        assert!(
            pool.pending().is_none(),
            "100 MMR is outside the initial 50"
        );
        pool.run_matching(2_000).unwrap();
        assert!(
            pool.pending().is_some(),
            "after 2s the window is 50 + 50 = 100"
        );
    }

    #[test]
    fn party_tickets_stay_on_one_team() {
        let mut pool = MatchmakingPool::default();
        let mut input = config();
        input.team_size = 2;
        pool.configure(&input).unwrap();
        pool.enqueue_party(
            &EnqueuePartyInput {
                game_mode: "ranked".into(),
                region: "us-east".into(),
                party_id: "party-a".into(),
                members: vec![
                    PartyTicketMember {
                        player_id: "a1".into(),
                        mmr: 1500.0,
                    },
                    PartyTicketMember {
                        player_id: "a2".into(),
                        mmr: 1510.0,
                    },
                ],
            },
            0,
        )
        .unwrap();
        pool.enqueue_solo("b1", 1505.0, 0).unwrap();
        pool.enqueue_solo("b2", 1495.0, 0).unwrap();
        pool.run_matching(0).unwrap();
        let pending = pool.pending().expect("proposal");
        let party_together = pending
            .teams
            .iter()
            .any(|team| team.contains(&"a1".into()) && team.contains(&"a2".into()));
        assert!(party_together, "{:?}", pending.teams);
        assert!(pool
            .tickets()
            .iter()
            .all(|ticket| ticket.party_id != "party-a" || ticket.player_ids.len() == 2));
    }

    #[test]
    fn oversized_party_cannot_queue() {
        let mut pool = configured();
        let err = pool
            .enqueue_party(
                &EnqueuePartyInput {
                    game_mode: "ranked".into(),
                    region: "us-east".into(),
                    party_id: "party-a".into(),
                    members: vec![
                        PartyTicketMember {
                            player_id: "a1".into(),
                            mmr: 1500.0,
                        },
                        PartyTicketMember {
                            player_id: "a2".into(),
                            mmr: 1500.0,
                        },
                    ],
                },
                0,
            )
            .unwrap_err();
        assert!(err.contains("team size"), "{err}");
    }

    #[test]
    fn decline_requeues_accepters_at_priority_and_drops_the_dodger() {
        let mut pool = configured();
        pool.enqueue_solo("p1", 1500.0, 0).unwrap();
        pool.enqueue_solo("p2", 1500.0, 0).unwrap();
        pool.run_matching(0).unwrap();
        let match_id = pool.pending().unwrap().match_id.clone();
        pool.accept_match("p1", &match_id, 1_000).unwrap();
        pool.decline_match("p2", &match_id, 1_000).unwrap();
        assert!(pool.pending().is_none());
        assert_eq!(pool.tickets().len(), 1);
        assert_eq!(pool.tickets()[0].player_ids, vec!["p1"]);
        assert!(pool.tickets()[0].priority);
        assert!(pool
            .tickets()
            .iter()
            .all(|ticket| !ticket.player_ids.iter().any(|id| id == "p2")));
    }

    #[test]
    fn expire_ready_check_requeues_only_players_who_accepted() {
        let mut pool = configured();
        pool.enqueue_solo("p1", 1500.0, 0).unwrap();
        pool.enqueue_solo("p2", 1500.0, 0).unwrap();
        pool.run_matching(0).unwrap();
        let match_id = pool.pending().unwrap().match_id.clone();
        pool.accept_match("p1", &match_id, 1_000).unwrap();
        let early = pool.expire_ready_check(&match_id, 5_000).unwrap_err();
        assert!(early.contains("not expired"), "{early}");
        pool.expire_ready_check(&match_id, 10_000).unwrap();
        assert_eq!(pool.tickets().len(), 1);
        assert_eq!(pool.tickets()[0].player_ids, vec!["p1"]);
        assert!(pool.tickets()[0].priority);
        let _ = match_id;
    }

    #[test]
    fn a_later_proposal_gets_a_new_id_and_rejects_a_stale_accept() {
        let mut pool = configured();
        pool.enqueue_solo("p1", 1500.0, 0).unwrap();
        pool.enqueue_solo("p2", 1500.0, 0).unwrap();
        pool.run_matching(0).unwrap();
        let first = pool.pending().unwrap().match_id.clone();
        pool.decline_match("p2", &first, 1_000).unwrap();
        pool.enqueue_solo("p1", 1500.0, 1_000).unwrap();
        pool.enqueue_solo("p2", 1500.0, 1_000).unwrap();
        pool.run_matching(1_000).unwrap();
        let second = pool.pending().unwrap().match_id.clone();
        assert_ne!(first, second);
        let stale = pool.accept_match("p1", &first, 1_000).unwrap_err();
        assert!(stale.contains("does not match"), "{stale}");
        pool.expire_ready_check(&first, 20_000).unwrap();
        assert_eq!(pool.pending().unwrap().match_id, second);
    }

    #[test]
    fn accept_after_the_ready_check_deadline_is_rejected() {
        let mut pool = configured();
        pool.enqueue_solo("p1", 1500.0, 0).unwrap();
        pool.enqueue_solo("p2", 1500.0, 0).unwrap();
        pool.run_matching(0).unwrap();
        let match_id = pool.pending().unwrap().match_id.clone();
        let err = pool.accept_match("p1", &match_id, 10_000).unwrap_err();
        assert!(err.contains("expired"), "{err}");
    }

    #[test]
    fn widened_spread_caps_at_max_spread() {
        let pool = configured();
        let ticket = QueueTicket {
            ticket_id: "solo:p1".into(),
            party_id: String::new(),
            player_ids: vec!["p1".into()],
            mmr: 1500.0,
            queued_at_ms: 0,
            priority: false,
        };
        assert_eq!(widened_spread(&pool, &ticket, 0), 50.0);
        assert_eq!(widened_spread(&pool, &ticket, 100_000), 200.0);
    }
}
