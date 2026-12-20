//! Achievement unlock tracking with idempotent reward claims.
//!
//! One [`Achievement`] cell per player.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::rejected;
use crate::error::{
    contains_id, insert_sorted, require_id, ACHIEVEMENTS_MAX, IDEMPOTENCY_KEYS_MAX,
};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `Achievement:{player_id}`).
pub const ACHIEVEMENT: &str = "Achievement";
/// Create an empty achievement log.
pub const INITIALIZE: &str = "achievement.initialize";
/// Advance or unlock an achievement.
pub const PROGRESS: &str = "achievement.progress";
/// Claim an unlocked achievement's reward.
pub const CLAIM: &str = "achievement.claim";

/// One achievement's progress.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementProgress {
    /// Achievement id.
    pub achievement_id: String,
    /// Current progress.
    pub current: u32,
    /// Target to unlock.
    pub target: u32,
    /// Unlocked.
    pub unlocked: bool,
    /// Reward claimed.
    pub claimed: bool,
    /// Reward id.
    pub reward_id: String,
}

/// One player's achievements.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Achievement {
    entity: Entity,
    player_id: String,
    entries: Vec<AchievementProgress>,
    applied_events: Vec<String>,
    last_claim_reward: String,
}

/// Post-transition achievements: one `achievements` read-model row.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::domain_event::DomainState,
    distributed::command::CommandOutput,
)]
#[domain_state(version = 1)]
pub struct AchievementState {
    /// Principal.
    pub player_id: String,
    /// Unlocked achievement ids.
    pub unlocked_ids: Vec<String>,
    /// Claimed achievement ids.
    pub claimed_ids: Vec<String>,
    /// Progress JSON.
    pub entries_json: String,
    /// Last claimed reward id.
    pub last_claim_reward: String,
}

impl From<&Achievement> for AchievementState {
    fn from(log: &Achievement) -> Self {
        log.state()
    }
}

impl Achievement {
    /// Outward state.
    pub fn state(&self) -> AchievementState {
        AchievementState {
            player_id: self.player_id.clone(),
            unlocked_ids: self
                .entries
                .iter()
                .filter(|e| e.unlocked)
                .map(|e| e.achievement_id.clone())
                .collect(),
            claimed_ids: self
                .entries
                .iter()
                .filter(|e| e.claimed)
                .map(|e| e.achievement_id.clone())
                .collect(),
            entries_json: serde_json::to_string(&self.entries).unwrap_or_else(|_| "[]".into()),
            last_claim_reward: self.last_claim_reward.clone(),
        }
    }

    fn entry(&self, achievement_id: &str) -> Option<&AchievementProgress> {
        self.entries
            .iter()
            .find(|e| e.achievement_id == achievement_id)
    }
}

#[sourced(
    entity,
    aggregate_type = "Achievement",
    events = "AchievementEvent",
    domain_state = AchievementState
)]
impl Achievement {
    #[event("achievement.initialized", version = 1, domain)]
    fn initialized(&mut self, player_id: String) {
        self.entity.set_id(&player_id);
        self.player_id = player_id;
    }

    #[event("achievement.progressed", version = 1, domain)]
    fn progressed(
        &mut self,
        achievement_id: String,
        amount: u32,
        target: u32,
        reward_id: String,
        event_id: String,
    ) {
        insert_sorted(&mut self.applied_events, event_id);
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.achievement_id == achievement_id)
        {
            entry.current = entry.current.saturating_add(amount).min(entry.target);
            if entry.current >= entry.target {
                entry.unlocked = true;
            }
        } else {
            let current = amount.min(target);
            self.entries.push(AchievementProgress {
                achievement_id,
                current,
                target,
                unlocked: current >= target,
                claimed: false,
                reward_id,
            });
        }
    }

    #[event("achievement.claimed", version = 1, domain)]
    fn claimed(&mut self, achievement_id: String) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.achievement_id == achievement_id)
        {
            entry.claimed = true;
            self.last_claim_reward = entry.reward_id.clone();
        }
    }
}

/// Shard-only input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct AchievementPlayerInput {
    /// Player id.
    pub player_id: String,
}

/// [`PROGRESS`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ProgressAchievementInput {
    /// Player id.
    pub player_id: String,
    /// Achievement id.
    pub achievement_id: String,
    /// Amount to add.
    pub amount: u32,
    /// Target (used when the achievement is first seen).
    pub target: u32,
    /// Reward id.
    pub reward_id: String,
    /// Idempotency key.
    pub event_id: String,
}

/// [`CLAIM`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ClaimAchievementInput {
    /// Player id.
    pub player_id: String,
    /// Achievement id.
    pub achievement_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, Achievement>) -> bool {
    ctx.session().has_role(PLAYER_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, Achievement>) -> bool {
    ctx.session().has_role(ADMIN_ROLE)
}

async fn handle_initialize(
    ctx: &CausalCommandContext<'_, Achievement>,
    input: AchievementPlayerInput,
) -> Result<PreparedCommand<Succeeded<AchievementState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    if ctx.user_id()? != player_id {
        return Err(rejected("not your achievements"));
    }
    let repo = ctx.repo();
    let mut log = match repo.get(&player_id).await? {
        Some(log) => log,
        None => repo.create(),
    };
    if !log.player_id.is_empty() {
        let state = log.state();
        return repo.commit(log)?.succeeded(state);
    }
    log.initialized(player_id).map_err(rejected)?;
    let state = log.state();
    repo.publish_events().commit(log)?.succeeded(state)
}

async fn handle_progress(
    ctx: &CausalCommandContext<'_, Achievement>,
    input: ProgressAchievementInput,
) -> Result<PreparedCommand<Succeeded<AchievementState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let achievement_id = require_id("achievement_id", &input.achievement_id).map_err(rejected)?;
    let reward_id = require_id("reward_id", &input.reward_id).map_err(rejected)?;
    let event_id = require_id("event_id", &input.event_id).map_err(rejected)?;
    if input.amount == 0 || input.target == 0 {
        return Err(rejected("amount and target must be at least 1"));
    }
    let repo = ctx.repo();
    let mut log = match repo.get(&player_id).await? {
        Some(log) => log,
        None => repo.create(),
    };
    if log.player_id.is_empty() {
        log.initialized(player_id.clone()).map_err(rejected)?;
    }
    if contains_id(&log.applied_events, &event_id) {
        let state = log.state();
        return repo.commit(log)?.succeeded(state);
    }
    if log.applied_events.len() >= IDEMPOTENCY_KEYS_MAX {
        return Err(rejected("too many event ids"));
    }
    if log.entry(&achievement_id).is_none() && log.entries.len() >= ACHIEVEMENTS_MAX {
        return Err(rejected(format!("at most {ACHIEVEMENTS_MAX} achievements")));
    }
    log.progressed(
        achievement_id,
        input.amount,
        input.target,
        reward_id,
        event_id,
    )
    .map_err(rejected)?;
    let state = log.state();
    repo.publish_events().commit(log)?.succeeded(state)
}

async fn handle_claim(
    ctx: &CausalCommandContext<'_, Achievement>,
    input: ClaimAchievementInput,
) -> Result<PreparedCommand<Succeeded<AchievementState>>, HandlerError> {
    let player_id = require_id("player_id", &input.player_id).map_err(rejected)?;
    let achievement_id = require_id("achievement_id", &input.achievement_id).map_err(rejected)?;
    if ctx.user_id()? != player_id {
        return Err(rejected("not your achievements"));
    }
    let repo = ctx.repo();
    let mut log = repo
        .get(&player_id)
        .await?
        .ok_or_else(|| rejected("no achievements"))?;
    let Some(entry) = log.entry(&achievement_id) else {
        return Err(rejected("no such achievement"));
    };
    if !entry.unlocked {
        return Err(rejected("achievement is locked"));
    }
    if entry.claimed {
        let state = log.state();
        return repo.commit(log)?.succeeded(state);
    }
    log.claimed(achievement_id).map_err(rejected)?;
    let state = log.state();
    repo.publish_events().commit(log)?.succeeded(state)
}

macro_rules! achievement_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Achievement> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<AchievementState>>($command)
                            .roles($roles),
                    )
                    .shard_by(|input: &$input| input.player_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

achievement_command!(
    Initialize,
    INITIALIZE,
    AchievementPlayerInput,
    [PLAYER_ROLE],
    is_player,
    handle_initialize
);
achievement_command!(
    Progress,
    PROGRESS,
    ProgressAchievementInput,
    [ADMIN_ROLE],
    is_admin,
    handle_progress
);
achievement_command!(
    Claim,
    CLAIM,
    ClaimAchievementInput,
    [PLAYER_ROLE],
    is_player,
    handle_claim
);

/// Install every achievement command on service routes.
pub fn install_achievement<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Achievement> + Send + Sync + 'static,
{
    routes.mount(Initialize).mount(Progress).mount(Claim)
}

/// Mount every achievement command.
pub fn mount_achievement(cell: AggregateCell<Achievement>) -> AggregateCell<Achievement> {
    cell.mount(Initialize).mount(Progress).mount(Claim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlock_then_claim_is_idempotent() {
        let mut log = Achievement::default();
        log.initialized("p1".into()).unwrap();
        log.progressed("a1".into(), 1, 1, "badge".into(), "e1".into())
            .unwrap();
        assert!(log.entry("a1").unwrap().unlocked);
        log.claimed("a1".into()).unwrap();
        log.claimed("a1".into()).unwrap();
        assert!(log.entry("a1").unwrap().claimed);
        assert_eq!(log.state().claimed_ids, vec!["a1"]);
    }
}
