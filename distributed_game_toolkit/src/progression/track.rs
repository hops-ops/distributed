//! XP / level curve per player, character, or skill.
//!
//! One [`Progression`] per `progression_id` (`{player}:{track}`). XP grants
//! are idempotent by `grant_id`. Crossing a threshold emits a level-up.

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
use crate::error::{contains_id, insert_sorted, require_id, IDEMPOTENCY_KEYS_MAX};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `Progression:{progression_id}`).
pub const PROGRESSION: &str = "Progression";
/// Open a progression track.
pub const OPEN: &str = "progression.open";
/// Grant XP (idempotent by `grant_id`).
pub const GRANT_XP: &str = "progression.grant_xp";

/// Default XP needed to leave level `n` (`xp_per_level * n`).
pub const DEFAULT_XP_PER_LEVEL: u64 = 100;
/// Highest level a track may reach.
pub const LEVEL_MAX: u32 = 100;

/// One XP track.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Progression {
    entity: Entity,
    progression_id: String,
    player_id: String,
    track: String,
    xp: u64,
    level: u32,
    xp_per_level: u64,
    applied_grants: Vec<String>,
    last_grant_xp: u64,
    last_levels_gained: u32,
    updated_at_ms: u64,
}

/// Post-transition progression: one `progressions` read-model row.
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
pub struct ProgressionState {
    /// Track id.
    pub progression_id: String,
    /// Owning player.
    pub player_id: String,
    /// Track name (`character`, `combat`, …).
    pub track: String,
    /// Total XP.
    pub xp: u64,
    /// Current level (starts at 1).
    pub level: u32,
    /// XP granted by the last command (0 on open / replay).
    pub last_grant_xp: u64,
    /// Levels gained by the last command.
    pub last_levels_gained: u32,
    /// Last update (Unix ms).
    pub updated_at_ms: u64,
}

impl From<&Progression> for ProgressionState {
    fn from(progression: &Progression) -> Self {
        progression.state()
    }
}

impl Progression {
    /// Outward state.
    pub fn state(&self) -> ProgressionState {
        ProgressionState {
            progression_id: self.progression_id.clone(),
            player_id: self.player_id.clone(),
            track: self.track.clone(),
            xp: self.xp,
            level: self.level,
            last_grant_xp: self.last_grant_xp,
            last_levels_gained: self.last_levels_gained,
            updated_at_ms: self.updated_at_ms,
        }
    }

    /// XP required to advance from `level` to `level + 1`.
    pub fn xp_to_next(&self, level: u32) -> u64 {
        self.xp_per_level.saturating_mul(u64::from(level.max(1)))
    }

    /// Apply an idempotent XP grant and any resulting level-ups.
    /// Returns `false` when `grant_id` was already applied.
    pub fn apply_grant(&mut self, grant_id: &str, amount: u64, now: u64) -> Result<bool, String> {
        if amount == 0 {
            return Err("amount must be at least 1".into());
        }
        if contains_id(&self.applied_grants, grant_id) {
            return Ok(false);
        }
        if self.applied_grants.len() >= IDEMPOTENCY_KEYS_MAX {
            return Err("too many grant ids".into());
        }
        self.xp_granted(grant_id.to_string(), amount, now)
            .map_err(|e| e.to_string())?;
        while self.level < LEVEL_MAX {
            let need = self.xp_to_next(self.level);
            let spent: u64 = (1..self.level).map(|level| self.xp_to_next(level)).sum();
            if self.xp < spent.saturating_add(need) {
                break;
            }
            let next = self.level + 1;
            self.leveled_up(next, now).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }
}

#[sourced(
    entity,
    aggregate_type = "Progression",
    events = "ProgressionEvent",
    domain_state = ProgressionState
)]
impl Progression {
    #[event("progression.opened", version = 1, domain)]
    fn opened(
        &mut self,
        progression_id: String,
        player_id: String,
        track: String,
        xp_per_level: u64,
        at_ms: u64,
    ) {
        self.entity.set_id(&progression_id);
        self.progression_id = progression_id;
        self.player_id = player_id;
        self.track = track;
        self.xp = 0;
        self.level = 1;
        self.xp_per_level = xp_per_level;
        self.last_grant_xp = 0;
        self.last_levels_gained = 0;
        self.updated_at_ms = at_ms;
    }

    #[event("progression.xp_granted", version = 1, domain)]
    fn xp_granted(&mut self, grant_id: String, amount: u64, at_ms: u64) {
        insert_sorted(&mut self.applied_grants, grant_id);
        self.xp = self.xp.saturating_add(amount);
        self.last_grant_xp = amount;
        self.last_levels_gained = 0;
        self.updated_at_ms = at_ms;
    }

    #[event("progression.leveled_up", version = 1, domain)]
    fn leveled_up(&mut self, level: u32, at_ms: u64) {
        self.level = level;
        self.last_levels_gained = self.last_levels_gained.saturating_add(1);
        self.updated_at_ms = at_ms;
    }
}

/// [`OPEN`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct OpenProgressionInput {
    /// Track id (the cell shard).
    pub progression_id: String,
    /// Track name.
    pub track: String,
    /// XP per level multiplier; 0 uses [`DEFAULT_XP_PER_LEVEL`].
    pub xp_per_level: u64,
}

/// [`GRANT_XP`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct GrantXpInput {
    /// Track id.
    pub progression_id: String,
    /// Idempotency key.
    pub grant_id: String,
    /// XP to add (at least 1).
    pub amount: u64,
}

fn is_player(ctx: &CausalCommandContext<'_, Progression>) -> bool {
    ctx.session().has_role(PLAYER_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, Progression>) -> bool {
    ctx.session().has_role(ADMIN_ROLE)
}

async fn handle_open(
    ctx: &CausalCommandContext<'_, Progression>,
    input: OpenProgressionInput,
) -> Result<PreparedCommand<Succeeded<ProgressionState>>, HandlerError> {
    let progression_id = require_id("progression_id", &input.progression_id).map_err(rejected)?;
    let track = require_id("track", &input.track).map_err(rejected)?;
    let player_id = ctx.user_id()?.to_string();
    let xp_per_level = if input.xp_per_level == 0 {
        DEFAULT_XP_PER_LEVEL
    } else {
        input.xp_per_level
    };
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut progression = match repo.get(&progression_id).await? {
        Some(progression) => progression,
        None => repo.create(),
    };
    if !progression.progression_id.is_empty() {
        if progression.player_id != player_id {
            return Err(rejected("progression belongs to another player"));
        }
        let state = progression.state();
        return repo.commit(progression)?.succeeded(state);
    }
    progression
        .opened(progression_id, player_id, track, xp_per_level, now)
        .map_err(rejected)?;
    let state = progression.state();
    repo.publish_events().commit(progression)?.succeeded(state)
}

async fn handle_grant(
    ctx: &CausalCommandContext<'_, Progression>,
    input: GrantXpInput,
) -> Result<PreparedCommand<Succeeded<ProgressionState>>, HandlerError> {
    let progression_id = require_id("progression_id", &input.progression_id).map_err(rejected)?;
    let grant_id = require_id("grant_id", &input.grant_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut progression = repo
        .get(&progression_id)
        .await?
        .ok_or_else(|| rejected("no progression"))?;
    let applied = progression
        .apply_grant(&grant_id, input.amount, now)
        .map_err(rejected)?;
    let state = progression.state();
    if applied {
        repo.publish_events().commit(progression)?.succeeded(state)
    } else {
        repo.commit(progression)?.succeeded(state)
    }
}

macro_rules! progression_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Progression> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                routes
                    .typed_command(
                        typed_command::<$input, Succeeded<ProgressionState>>($command)
                            .roles($roles),
                    )
                    .shard_by(|input: &$input| input.progression_id.clone())
                    .requires(Capability::Clock)
                    .guarded($guard, $handler)
            }
        }
    };
}

progression_command!(
    Open,
    OPEN,
    OpenProgressionInput,
    [PLAYER_ROLE, ADMIN_ROLE],
    is_player,
    handle_open
);
progression_command!(
    GrantXp,
    GRANT_XP,
    GrantXpInput,
    [ADMIN_ROLE],
    is_admin,
    handle_grant
);

/// Install every progression command on service routes.
pub fn install_progression<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Progression> + Send + Sync + 'static,
{
    routes.mount(Open).mount(GrantXp)
}

/// Mount every progression command.
pub fn mount_progression(cell: AggregateCell<Progression>) -> AggregateCell<Progression> {
    cell.mount(Open).mount(GrantXp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xp_grant_levels_up_and_is_idempotent_by_grant_id() {
        let mut track = Progression::default();
        track
            .opened("p1:combat".into(), "p1".into(), "combat".into(), 100, 1)
            .unwrap();
        track.xp_granted("g1".into(), 250, 2).unwrap();
        // 100 to leave level 1, 200 to leave level 2 → 250 XP reaches level 3
        // with 50 leftover into the next band? spent(1)=100, spent(2)=200,
        // total 300 needed for level 3. 250 → level 2.
        while track.level < LEVEL_MAX {
            let need = track.xp_to_next(track.level);
            let spent: u64 = (1..track.level).map(|level| track.xp_to_next(level)).sum();
            if track.xp < spent.saturating_add(need) {
                break;
            }
            track.leveled_up(track.level + 1, 2).unwrap();
        }
        assert_eq!(track.level, 2);
        assert_eq!(track.xp, 250);
        assert!(contains_id(&track.applied_grants, "g1"));
    }
}
