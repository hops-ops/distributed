//! Close a season, freeze an immutable snapshot, emit reward-grant intents.
//!
//! One [`SeasonRollover`] per `season_id`.

#![allow(missing_docs)]

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::cell_host::AggregateCell;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
    TRANSPORT_ROLE,
};
use distributed::schedule::Capability;
use distributed::{sourced, Entity};
use serde::{Deserialize, Serialize};

use crate::clock::{now_ms, rejected, saga_reply_message};
use crate::error::{require_id, REWARD_BRACKETS_MAX};
use crate::leaderboard::board::LeaderboardEntry;
use crate::roles::ADMIN_ROLE;

/// Aggregate type (cell `SeasonRollover:{season_id}`).
pub const SEASON_ROLLOVER: &str = "SeasonRollover";
/// Configure brackets.
pub const CONFIGURE: &str = "season_rollover.configure";
/// Close the season and freeze standings.
pub const CLOSE: &str = "season_rollover.close";

/// Season is open.
pub const STATUS_OPEN: &str = "open";
/// Season is closed; snapshot is immutable.
pub const STATUS_CLOSED: &str = "closed";

/// Inclusive rank bracket that grants `reward_id`.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct RewardBracket {
    /// Best rank in the bracket (1 = first place).
    pub from_rank: u32,
    /// Worst rank in the bracket.
    pub to_rank: u32,
    /// Reward id.
    pub reward_id: String,
}

/// One reward-grant intent emitted at close.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RewardIntent {
    /// Player.
    pub player_id: String,
    /// Final rank.
    pub rank: u32,
    /// Reward id.
    pub reward_id: String,
}

/// One season rollover.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct SeasonRollover {
    entity: Entity,
    season_id: String,
    board_id: String,
    status: String,
    brackets: Vec<RewardBracket>,
    snapshot: Vec<LeaderboardEntry>,
    rewards: Vec<RewardIntent>,
    closed_at_ms: u64,
}

/// Post-transition rollover: one `season_rollovers` read-model row.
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
pub struct SeasonRolloverState {
    /// Season id.
    pub season_id: String,
    /// Board id.
    pub board_id: String,
    /// [`STATUS_OPEN`] or [`STATUS_CLOSED`].
    pub status: String,
    /// Frozen snapshot JSON.
    pub snapshot_json: String,
    /// Reward intents JSON.
    pub rewards_json: String,
    /// Close time (Unix ms), or 0.
    pub closed_at_ms: u64,
}

impl From<&SeasonRollover> for SeasonRolloverState {
    fn from(rollover: &SeasonRollover) -> Self {
        Self {
            season_id: rollover.season_id.clone(),
            board_id: rollover.board_id.clone(),
            status: rollover.status.clone(),
            snapshot_json: serde_json::to_string(&rollover.snapshot)
                .unwrap_or_else(|_| "[]".into()),
            rewards_json: serde_json::to_string(&rollover.rewards).unwrap_or_else(|_| "[]".into()),
            closed_at_ms: rollover.closed_at_ms,
        }
    }
}

impl SeasonRollover {
    /// Outward state.
    pub fn state(&self) -> SeasonRolloverState {
        SeasonRolloverState::from(self)
    }

    /// Frozen snapshot.
    pub fn frozen_snapshot(&self) -> &[LeaderboardEntry] {
        &self.snapshot
    }

    /// Reward intents.
    pub fn rewards(&self) -> &[RewardIntent] {
        &self.rewards
    }
}

/// Map ranked entries onto brackets.
pub fn reward_intents(
    snapshot: &[LeaderboardEntry],
    brackets: &[RewardBracket],
) -> Vec<RewardIntent> {
    let mut intents = Vec::new();
    for entry in snapshot {
        if let Some(bracket) = brackets
            .iter()
            .find(|b| entry.rank >= b.from_rank && entry.rank <= b.to_rank)
        {
            intents.push(RewardIntent {
                player_id: entry.player_id.clone(),
                rank: entry.rank,
                reward_id: bracket.reward_id.clone(),
            });
        }
    }
    intents
}

#[sourced(
    entity,
    aggregate_type = "SeasonRollover",
    events = "SeasonRolloverEvent",
    domain_state = SeasonRolloverState
)]
impl SeasonRollover {
    #[event("season_rollover.configured", version = 1, domain)]
    fn configured(&mut self, season_id: String, board_id: String, brackets: Vec<RewardBracket>) {
        self.entity.set_id(&season_id);
        self.season_id = season_id;
        self.board_id = board_id;
        self.status = STATUS_OPEN.to_string();
        self.brackets = brackets;
    }

    #[event("season_rollover.closed", version = 1, domain)]
    fn closed(&mut self, snapshot: Vec<LeaderboardEntry>, rewards: Vec<RewardIntent>, at_ms: u64) {
        self.status = STATUS_CLOSED.to_string();
        self.snapshot = snapshot;
        self.rewards = rewards;
        self.closed_at_ms = at_ms;
    }
}

/// [`CONFIGURE`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct ConfigureRolloverInput {
    /// Season id.
    pub season_id: String,
    /// Board to snapshot.
    pub board_id: String,
    /// Reward brackets.
    pub brackets: Vec<RewardBracket>,
}

/// [`CLOSE`] input. The host copies the board's ranked snapshot in.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct CloseSeasonInput {
    /// Season id.
    pub season_id: String,
    /// Ranked final standings.
    pub snapshot: Vec<LeaderboardEntry>,
}

fn is_admin(ctx: &CausalCommandContext<'_, SeasonRollover>) -> bool {
    ctx.session().has_role(ADMIN_ROLE) || ctx.session().has_role(TRANSPORT_ROLE)
}

async fn handle_configure(
    ctx: &CausalCommandContext<'_, SeasonRollover>,
    input: ConfigureRolloverInput,
) -> Result<PreparedCommand<Succeeded<SeasonRolloverState>>, HandlerError> {
    let season_id = require_id("season_id", &input.season_id).map_err(rejected)?;
    let board_id = require_id("board_id", &input.board_id).map_err(rejected)?;
    if input.brackets.is_empty() || input.brackets.len() > REWARD_BRACKETS_MAX {
        return Err(rejected(format!(
            "brackets must be 1..={REWARD_BRACKETS_MAX}"
        )));
    }
    for bracket in &input.brackets {
        if bracket.from_rank == 0 || bracket.to_rank < bracket.from_rank {
            return Err(rejected("invalid reward bracket"));
        }
        require_id("reward_id", &bracket.reward_id).map_err(rejected)?;
    }
    let repo = ctx.repo();
    let mut rollover = match repo.get(&season_id).await? {
        Some(rollover) => rollover,
        None => repo.create(),
    };
    if rollover.status == STATUS_CLOSED {
        return Err(rejected("season is already closed"));
    }
    if !rollover.season_id.is_empty() {
        let state = rollover.state();
        return repo.commit(rollover)?.succeeded(state);
    }
    rollover
        .configured(season_id, board_id, input.brackets)
        .map_err(rejected)?;
    let state = rollover.state();
    repo.publish_events().commit(rollover)?.succeeded(state)
}

async fn handle_close(
    ctx: &CausalCommandContext<'_, SeasonRollover>,
    input: CloseSeasonInput,
) -> Result<PreparedCommand<Succeeded<SeasonRolloverState>>, HandlerError> {
    let season_id = require_id("season_id", &input.season_id).map_err(rejected)?;
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut rollover = repo
        .get(&season_id)
        .await?
        .ok_or_else(|| rejected("no season rollover"))?;
    if rollover.status == STATUS_CLOSED {
        let state = rollover.state();
        if let Some(reply) = saga_reply_message(ctx, &state, None)? {
            return repo.outbox(reply).commit(rollover)?.succeeded(state);
        }
        return repo.commit(rollover)?.succeeded(state);
    }
    if rollover.status != STATUS_OPEN {
        let reason = "season is not open".to_string();
        let state = rollover.state();
        if let Some(reply) = saga_reply_message(ctx, &state, Some(reason.clone()))? {
            return repo.outbox(reply).commit(rollover)?.succeeded(state);
        }
        return Err(rejected(reason));
    }
    let mut snapshot = input.snapshot;
    snapshot.sort_by_key(|e| e.rank);
    let rewards = reward_intents(&snapshot, &rollover.brackets);
    rollover.closed(snapshot, rewards, now).map_err(rejected)?;
    let state = rollover.state();
    if let Some(reply) = saga_reply_message(ctx, &state, None)? {
        repo.publish_events()
            .outbox(reply)
            .commit(rollover)?
            .succeeded(state)
    } else {
        repo.publish_events().commit(rollover)?.succeeded(state)
    }
}

macro_rules! rollover_command {
    ($name:ident, $command:expr, $input:ty, $clock:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = SeasonRollover> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                let builder = routes
                    .typed_command(
                        typed_command::<$input, Succeeded<SeasonRolloverState>>($command)
                            .roles([ADMIN_ROLE, TRANSPORT_ROLE]),
                    )
                    .shard_by(|input: &$input| input.season_id.clone());
                if $clock {
                    builder
                        .requires(Capability::Clock)
                        .guarded(is_admin, $handler)
                } else {
                    builder.guarded(is_admin, $handler)
                }
            }
        }
    };
}

rollover_command!(
    Configure,
    CONFIGURE,
    ConfigureRolloverInput,
    false,
    handle_configure
);
rollover_command!(Close, CLOSE, CloseSeasonInput, true, handle_close);

/// Install every season-rollover command on service routes.
pub fn install_season_rollover<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = SeasonRollover> + Send + Sync + 'static,
{
    routes.mount(Configure).mount(Close)
}

/// Mount every season-rollover command.
pub fn mount_season_rollover(cell: AggregateCell<SeasonRollover>) -> AggregateCell<SeasonRollover> {
    cell.mount(Configure).mount(Close)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_freezes_snapshot_and_emits_bracket_rewards() {
        let mut rollover = SeasonRollover::default();
        rollover
            .configured(
                "s1".into(),
                "b1".into(),
                vec![
                    RewardBracket {
                        from_rank: 1,
                        to_rank: 1,
                        reward_id: "gold".into(),
                    },
                    RewardBracket {
                        from_rank: 2,
                        to_rank: 3,
                        reward_id: "silver".into(),
                    },
                ],
            )
            .unwrap();
        let snapshot = vec![
            LeaderboardEntry {
                player_id: "p1".into(),
                score: 30,
                at_ms: 1,
                rank: 1,
            },
            LeaderboardEntry {
                player_id: "p2".into(),
                score: 20,
                at_ms: 2,
                rank: 2,
            },
        ];
        let rewards = reward_intents(&snapshot, &rollover.brackets);
        rollover.closed(snapshot, rewards, 9).unwrap();
        assert_eq!(rollover.state().status, STATUS_CLOSED);
        assert_eq!(rollover.rewards().len(), 2);
        assert_eq!(rollover.rewards()[0].reward_id, "gold");
        assert_eq!(rollover.rewards()[1].reward_id, "silver");
        assert_eq!(rollover.frozen_snapshot().len(), 2);
    }
}
