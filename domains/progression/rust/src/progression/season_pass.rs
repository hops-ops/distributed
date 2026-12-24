//! Season-pass tier unlocks with free and premium tracks.
//!
//! One [`SeasonPass`] per `{player}:{season}`. Reward claims are idempotent.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::{now_ms, rejected};
use crate::error::{contains_id, require_id, SEASON_TIERS_MAX};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `SeasonPass:{pass_id}`).
pub const SEASON_PASS: &str = "SeasonPass";
/// Open a season pass.
pub const OPEN: &str = "season_pass.open";
/// Grant season XP.
pub const GRANT_XP: &str = "season_pass.grant_xp";
/// Unlock the premium track.
pub const UNLOCK_PREMIUM: &str = "season_pass.unlock_premium";
/// Claim a tier reward.
pub const CLAIM: &str = "season_pass.claim";

/// Free track.
pub const TRACK_FREE: &str = "free";
/// Premium track.
pub const TRACK_PREMIUM: &str = "premium";

/// One season-pass tier.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct SeasonTier {
    /// Tier number (1-based).
    pub tier: u32,
    /// Season XP required to unlock.
    pub xp_required: u64,
    /// Free-track reward id.
    pub free_reward: String,
    /// Premium-track reward id.
    pub premium_reward: String,
}

/// One player's season pass.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct SeasonPass {
    entity: Entity,
    pass_id: String,
    player_id: String,
    season_id: String,
    xp: u64,
    premium: bool,
    tiers: Vec<SeasonTier>,
    claimed_free: Vec<u32>,
    claimed_premium: Vec<u32>,
    applied_grants: Vec<String>,
    last_claim_reward: String,
    updated_at_ms: u64,
}

/// Post-transition pass: one `season_passes` read-model row.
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
pub struct SeasonPassState {
    /// Pass id.
    pub pass_id: String,
    /// Player.
    pub player_id: String,
    /// Season.
    pub season_id: String,
    /// Season XP.
    pub xp: u64,
    /// Highest unlocked tier.
    pub unlocked_tier: u32,
    /// Premium track unlocked.
    pub premium: bool,
    /// Claimed free tiers.
    pub claimed_free: Vec<i64>,
    /// Claimed premium tiers.
    pub claimed_premium: Vec<i64>,
    /// Last claimed reward id.
    pub last_claim_reward: String,
}

impl From<&SeasonPass> for SeasonPassState {
    fn from(pass: &SeasonPass) -> Self {
        pass.state()
    }
}

impl SeasonPass {
    /// Outward state.
    pub fn state(&self) -> SeasonPassState {
        SeasonPassState {
            pass_id: self.pass_id.clone(),
            player_id: self.player_id.clone(),
            season_id: self.season_id.clone(),
            xp: self.xp,
            unlocked_tier: self.unlocked_tier(),
            premium: self.premium,
            claimed_free: self.claimed_free.iter().map(|t| i64::from(*t)).collect(),
            claimed_premium: self.claimed_premium.iter().map(|t| i64::from(*t)).collect(),
            last_claim_reward: self.last_claim_reward.clone(),
        }
    }

    /// Highest tier whose XP requirement is met.
    pub fn unlocked_tier(&self) -> u32 {
        self.tiers
            .iter()
            .filter(|tier| self.xp >= tier.xp_required)
            .map(|tier| tier.tier)
            .max()
            .unwrap_or(0)
    }

    fn tier(&self, tier: u32) -> Option<&SeasonTier> {
        self.tiers.iter().find(|t| t.tier == tier)
    }

    /// Claim one unlocked tier reward. The same claim is a no-op.
    pub fn claim(
        &mut self,
        actor: &str,
        admin: bool,
        tier: u32,
        track: &str,
        now_ms: u64,
    ) -> Result<SeasonPassState, String> {
        if self.player_id != actor && !admin {
            return Err("not your season pass".into());
        }
        let track = track.trim();
        if track != TRACK_FREE && track != TRACK_PREMIUM {
            return Err("track must be free or premium".into());
        }
        let Some(def) = self.tier(tier) else {
            return Err("no such tier".into());
        };
        if self.xp < def.xp_required {
            return Err("tier is locked".into());
        }
        if track == TRACK_PREMIUM && !self.premium {
            return Err("premium track is locked".into());
        }
        let already = if track == TRACK_PREMIUM {
            self.claimed_premium.contains(&tier)
        } else {
            self.claimed_free.contains(&tier)
        };
        if already {
            return Ok(self.state());
        }
        self.reward_claimed(track.to_string(), tier, now_ms)
            .map_err(|e| e.to_string())?;
        Ok(self.state())
    }
}

#[sourced(
    entity,
    aggregate_type = "SeasonPass",
    events = "SeasonPassEvent",
    domain_state = SeasonPassState
)]
impl SeasonPass {
    #[event("season_pass.opened", version = 1, domain)]
    fn opened(
        &mut self,
        pass_id: String,
        player_id: String,
        season_id: String,
        tiers: Vec<SeasonTier>,
        at_ms: u64,
    ) {
        self.entity.set_id(&pass_id);
        self.pass_id = pass_id;
        self.player_id = player_id;
        self.season_id = season_id;
        self.tiers = tiers;
        self.updated_at_ms = at_ms;
    }

    #[event("season_pass.xp_granted", version = 1, domain)]
    fn xp_granted(&mut self, grant_id: String, amount: u64, at_ms: u64) {
        crate::error::insert_sorted(&mut self.applied_grants, grant_id);
        self.xp = self.xp.saturating_add(amount);
        self.updated_at_ms = at_ms;
    }

    #[event("season_pass.premium_unlocked", version = 1, domain)]
    fn premium_unlocked(&mut self, at_ms: u64) {
        self.premium = true;
        self.updated_at_ms = at_ms;
    }

    #[event("season_pass.reward_claimed", version = 1, domain)]
    fn reward_claimed(&mut self, track: String, tier: u32, at_ms: u64) {
        if track == TRACK_PREMIUM {
            if !self.claimed_premium.contains(&tier) {
                self.claimed_premium.push(tier);
                self.claimed_premium.sort();
            }
        } else if !self.claimed_free.contains(&tier) {
            self.claimed_free.push(tier);
            self.claimed_free.sort();
        }
        if let Some(def) = self.tiers.iter().find(|t| t.tier == tier) {
            self.last_claim_reward = if track == TRACK_PREMIUM {
                def.premium_reward.clone()
            } else {
                def.free_reward.clone()
            };
        }
        self.updated_at_ms = at_ms;
    }
}

/// [`OPEN`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct OpenSeasonPassInput {
    /// Pass id (the cell shard).
    pub pass_id: String,
    /// Season id.
    pub season_id: String,
    /// Tiers.
    pub tiers: Vec<SeasonTier>,
}

/// [`GRANT_XP`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct GrantPassXpInput {
    /// Pass id.
    pub pass_id: String,
    /// Idempotency key.
    pub grant_id: String,
    /// XP to add.
    pub amount: u64,
}

/// [`UNLOCK_PREMIUM`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct PassIdInput {
    /// Pass id.
    pub pass_id: String,
}

/// [`CLAIM`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ClaimPassInput {
    /// Pass id.
    pub pass_id: String,
    /// Tier to claim.
    pub tier: u32,
    /// [`TRACK_FREE`] or [`TRACK_PREMIUM`].
    pub track: String,
}

fn is_player(ctx: &CausalCommandContext<'_, SeasonPass>) -> bool {
    ctx.session().has_role(PLAYER_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, SeasonPass>) -> bool {
    ctx.session().has_role(ADMIN_ROLE)
}

async fn handle_open(
    ctx: &CausalCommandContext<'_, SeasonPass>,
    input: OpenSeasonPassInput,
) -> Result<PreparedCommand<Succeeded<SeasonPassState>>, HandlerError> {
    let pass_id = require_id("pass_id", &input.pass_id).map_err(rejected)?;
    let season_id = require_id("season_id", &input.season_id).map_err(rejected)?;
    if input.tiers.is_empty() || input.tiers.len() > SEASON_TIERS_MAX {
        return Err(rejected(format!("tiers must be 1..={SEASON_TIERS_MAX}")));
    }
    let mut tiers = input.tiers;
    for tier in &tiers {
        if tier.tier == 0 {
            return Err(rejected("tier must be at least 1"));
        }
        require_id("free_reward", &tier.free_reward).map_err(rejected)?;
        require_id("premium_reward", &tier.premium_reward).map_err(rejected)?;
    }
    tiers.sort_by_key(|t| t.tier);
    let player_id = pass_id
        .split_once(':')
        .map(|(player, _)| player.to_string())
        .filter(|player| !player.is_empty())
        .ok_or_else(|| rejected("pass_id must be {player_id}:{season_id}"))?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut pass = match repo.get(&pass_id).await? {
        Some(pass) => pass,
        None => repo.create(),
    };
    if !pass.pass_id.is_empty() {
        let state = pass.state();
        return repo.commit(pass)?.succeeded(state);
    }
    pass.opened(pass_id, player_id, season_id, tiers, now)
        .map_err(rejected)?;
    let state = pass.state();
    repo.publish_events().commit(pass)?.succeeded(state)
}

async fn handle_grant(
    ctx: &CausalCommandContext<'_, SeasonPass>,
    input: GrantPassXpInput,
) -> Result<PreparedCommand<Succeeded<SeasonPassState>>, HandlerError> {
    let pass_id = require_id("pass_id", &input.pass_id).map_err(rejected)?;
    let grant_id = require_id("grant_id", &input.grant_id).map_err(rejected)?;
    if input.amount == 0 {
        return Err(rejected("amount must be at least 1"));
    }
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut pass = repo
        .get(&pass_id)
        .await?
        .ok_or_else(|| rejected("no season pass"))?;
    if contains_id(&pass.applied_grants, &grant_id) {
        let state = pass.state();
        return repo.commit(pass)?.succeeded(state);
    }
    pass.xp_granted(grant_id, input.amount, now)
        .map_err(rejected)?;
    let state = pass.state();
    repo.publish_events().commit(pass)?.succeeded(state)
}

async fn handle_premium(
    ctx: &CausalCommandContext<'_, SeasonPass>,
    input: PassIdInput,
) -> Result<PreparedCommand<Succeeded<SeasonPassState>>, HandlerError> {
    let pass_id = require_id("pass_id", &input.pass_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut pass = repo
        .get(&pass_id)
        .await?
        .ok_or_else(|| rejected("no season pass"))?;
    if pass.premium {
        let state = pass.state();
        return repo.commit(pass)?.succeeded(state);
    }
    pass.premium_unlocked(now).map_err(rejected)?;
    let state = pass.state();
    repo.publish_events().commit(pass)?.succeeded(state)
}

async fn handle_claim(
    ctx: &CausalCommandContext<'_, SeasonPass>,
    input: ClaimPassInput,
) -> Result<PreparedCommand<Succeeded<SeasonPassState>>, HandlerError> {
    let pass_id = require_id("pass_id", &input.pass_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut pass = repo
        .get(&pass_id)
        .await?
        .ok_or_else(|| rejected("no season pass"))?;
    let before = pass.state();
    let state = pass
        .claim(
            ctx.user_id()?,
            ctx.session().has_role(ADMIN_ROLE),
            input.tier,
            &input.track,
            now,
        )
        .map_err(rejected)?;
    if state == before {
        return repo.commit(pass)?.succeeded(state);
    }
    repo.publish_events().commit(pass)?.succeeded(state)
}

macro_rules! pass_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = SeasonPass> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<SeasonPassState>>($command).roles($roles),
                    )
                    .shard_by(|input: &$input| input.pass_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

pass_command!(
    Open,
    OPEN,
    OpenSeasonPassInput,
    [ADMIN_ROLE],
    is_admin,
    handle_open
);
pass_command!(
    GrantXp,
    GRANT_XP,
    GrantPassXpInput,
    [ADMIN_ROLE],
    is_admin,
    handle_grant
);
pass_command!(
    UnlockPremium,
    UNLOCK_PREMIUM,
    PassIdInput,
    [ADMIN_ROLE],
    is_admin,
    handle_premium
);
pass_command!(
    Claim,
    CLAIM,
    ClaimPassInput,
    [PLAYER_ROLE, ADMIN_ROLE],
    is_player,
    handle_claim
);

/// Install every season-pass command on service routes.
pub fn install_season_pass<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = SeasonPass> + Send + Sync + 'static,
{
    routes
        .mount(Open)
        .mount(GrantXp)
        .mount(UnlockPremium)
        .mount(Claim)
}

/// Mount every season-pass command.
pub fn mount_season_pass(cell: AggregateCell<SeasonPass>) -> AggregateCell<SeasonPass> {
    cell.mount(Open)
        .mount(GrantXp)
        .mount(UnlockPremium)
        .mount(Claim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_requires_unlock_and_is_idempotent() {
        let mut pass = SeasonPass::default();
        pass.opened(
            "p1:s1".into(),
            "p1".into(),
            "s1".into(),
            vec![SeasonTier {
                tier: 1,
                xp_required: 50,
                free_reward: "free-1".into(),
                premium_reward: "prem-1".into(),
            }],
            1,
        )
        .unwrap();
        assert_eq!(pass.unlocked_tier(), 0);
        pass.xp_granted("g1".into(), 50, 2).unwrap();
        assert_eq!(pass.unlocked_tier(), 1);
        let claimed = pass.claim("p1", false, 1, TRACK_FREE, 3).unwrap();
        assert_eq!(claimed.last_claim_reward, "free-1");
        let replay = pass.claim("p1", false, 1, TRACK_FREE, 4).unwrap();
        assert_eq!(replay.claimed_free, vec![1]);
        assert_eq!(
            pass.claim("p2", false, 1, TRACK_FREE, 5).unwrap_err(),
            "not your season pass"
        );
        assert!(!pass.premium);
    }
}
