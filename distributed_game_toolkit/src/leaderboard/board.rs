//! Configurable leaderboard: sort order, score policy, ranking queries.
//!
//! One [`Leaderboard`] per `board_id`. Ranking is highest-wins or lowest-wins;
//! ties break by earlier timestamp, then player id.

#![allow(missing_docs)]

use std::cmp::Ordering;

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
use crate::error::{contains_id, require_id, LEADERBOARD_ENTRIES_MAX};
use crate::roles::{ADMIN_ROLE, PLAYER_ROLE};

/// Aggregate type (cell `Leaderboard:{board_id}`).
pub const LEADERBOARD: &str = "Leaderboard";
/// Open a board.
pub const OPEN: &str = "leaderboard.open";
/// Submit a score.
pub const SUBMIT: &str = "leaderboard.submit";
/// Freeze the board (no further submissions).
pub const FREEZE: &str = "leaderboard.freeze";

/// Higher score ranks first.
pub const SORT_HIGHEST: &str = "highest";
/// Lower score ranks first.
pub const SORT_LOWEST: &str = "lowest";

/// Keep the best score.
pub const POLICY_BEST: &str = "best";
/// Add to the existing score.
pub const POLICY_CUMULATIVE: &str = "cumulative";
/// Replace the existing score.
pub const POLICY_REPLACE: &str = "replace";

/// Global board.
pub const SCOPE_GLOBAL: &str = "global";
/// Regional board.
pub const SCOPE_REGIONAL: &str = "regional";
/// Guild board.
pub const SCOPE_GUILD: &str = "guild";
/// Friend-filtered board (query-time filter).
pub const SCOPE_FRIEND: &str = "friend";

/// One ranked entry.
#[derive(
    Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
#[serde(deny_unknown_fields)]
pub struct LeaderboardEntry {
    /// Player id.
    pub player_id: String,
    /// Score.
    pub score: i64,
    /// Tie-break timestamp (Unix ms).
    pub at_ms: u64,
    /// 1-based rank after sorting.
    pub rank: u32,
}

/// One leaderboard.
#[derive(Clone, Debug, Default, Serialize, Deserialize, distributed::Snapshot)]
pub struct Leaderboard {
    entity: Entity,
    board_id: String,
    sort_order: String,
    score_policy: String,
    scope: String,
    scope_id: String,
    frozen: bool,
    entries: Vec<LeaderboardEntry>,
}

/// Post-transition board: one `leaderboards` read-model row.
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
pub struct LeaderboardState {
    /// Board id.
    pub board_id: String,
    /// [`SORT_HIGHEST`] or [`SORT_LOWEST`].
    pub sort_order: String,
    /// [`POLICY_BEST`], [`POLICY_CUMULATIVE`], or [`POLICY_REPLACE`].
    pub score_policy: String,
    /// Scope kind.
    pub scope: String,
    /// Scope qualifier (region, guild, …).
    pub scope_id: String,
    /// Frozen after a season close.
    pub frozen: bool,
    /// Entry count.
    pub entry_count: u32,
    /// Ranked entries JSON.
    pub entries_json: String,
}

impl From<&Leaderboard> for LeaderboardState {
    fn from(board: &Leaderboard) -> Self {
        board.state()
    }
}

impl Leaderboard {
    /// Outward state.
    pub fn state(&self) -> LeaderboardState {
        let ranked = self.ranked(None);
        LeaderboardState {
            board_id: self.board_id.clone(),
            sort_order: self.sort_order.clone(),
            score_policy: self.score_policy.clone(),
            scope: self.scope.clone(),
            scope_id: self.scope_id.clone(),
            frozen: self.frozen,
            entry_count: ranked.len() as u32,
            entries_json: serde_json::to_string(&ranked).unwrap_or_else(|_| "[]".into()),
        }
    }

    /// Ranked entries, optionally filtered to `allowed` player ids.
    pub fn ranked(&self, allowed: Option<&[String]>) -> Vec<LeaderboardEntry> {
        let mut entries: Vec<LeaderboardEntry> = self
            .entries
            .iter()
            .filter(|e| allowed.is_none_or(|ids| contains_id(ids, &e.player_id)))
            .cloned()
            .collect();
        let highest = self.sort_order != SORT_LOWEST;
        entries.sort_by(|a, b| cmp_entries(a, b, highest));
        for (index, entry) in entries.iter_mut().enumerate() {
            entry.rank = (index as u32) + 1;
        }
        entries
    }

    /// Top `n` entries.
    pub fn top_n(&self, n: usize, allowed: Option<&[String]>) -> Vec<LeaderboardEntry> {
        self.ranked(allowed).into_iter().take(n).collect()
    }

    /// `radius` entries on each side of `player_id`, including the player.
    pub fn around(
        &self,
        player_id: &str,
        radius: usize,
        allowed: Option<&[String]>,
    ) -> Vec<LeaderboardEntry> {
        let ranked = self.ranked(allowed);
        let Some(index) = ranked.iter().position(|e| e.player_id == player_id) else {
            return Vec::new();
        };
        let start = index.saturating_sub(radius);
        let end = (index + radius + 1).min(ranked.len());
        ranked[start..end].to_vec()
    }

    /// Rank of `player_id`, if present.
    pub fn rank_of(&self, player_id: &str, allowed: Option<&[String]>) -> Option<u32> {
        self.ranked(allowed)
            .into_iter()
            .find(|e| e.player_id == player_id)
            .map(|e| e.rank)
    }

    fn entry_mut(&mut self, player_id: &str) -> Option<&mut LeaderboardEntry> {
        self.entries.iter_mut().find(|e| e.player_id == player_id)
    }
}

fn cmp_entries(a: &LeaderboardEntry, b: &LeaderboardEntry, highest: bool) -> Ordering {
    let score = if highest {
        b.score.cmp(&a.score)
    } else {
        a.score.cmp(&b.score)
    };
    score
        .then(a.at_ms.cmp(&b.at_ms))
        .then(a.player_id.cmp(&b.player_id))
}

fn better(policy_highest: bool, current: i64, incoming: i64) -> bool {
    if policy_highest {
        incoming > current
    } else {
        incoming < current
    }
}

#[sourced(
    entity,
    aggregate_type = "Leaderboard",
    events = "LeaderboardEvent",
    domain_state = LeaderboardState
)]
impl Leaderboard {
    #[event("leaderboard.opened", version = 1, domain)]
    fn opened(
        &mut self,
        board_id: String,
        sort_order: String,
        score_policy: String,
        scope: String,
        scope_id: String,
    ) {
        self.entity.set_id(&board_id);
        self.board_id = board_id;
        self.sort_order = sort_order;
        self.score_policy = score_policy;
        self.scope = scope;
        self.scope_id = scope_id;
        self.frozen = false;
    }

    #[event("leaderboard.score_submitted", version = 1, domain)]
    fn score_submitted(&mut self, player_id: String, score: i64, at_ms: u64) {
        if let Some(entry) = self.entry_mut(&player_id) {
            entry.score = score;
            entry.at_ms = at_ms;
        } else {
            self.entries.push(LeaderboardEntry {
                player_id,
                score,
                at_ms,
                rank: 0,
            });
        }
    }

    #[event("leaderboard.frozen", version = 1, domain)]
    fn frozen_board(&mut self) {
        self.frozen = true;
    }
}

/// [`OPEN`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct OpenBoardInput {
    /// Board id.
    pub board_id: String,
    /// [`SORT_HIGHEST`] or [`SORT_LOWEST`].
    pub sort_order: String,
    /// Score policy.
    pub score_policy: String,
    /// Scope kind.
    pub scope: String,
    /// Scope qualifier.
    pub scope_id: String,
}

/// [`SUBMIT`] input.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct SubmitScoreInput {
    /// Board id.
    pub board_id: String,
    /// Score.
    pub score: i64,
}

/// Board shard.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct BoardIdInput {
    /// Board id.
    pub board_id: String,
}

/// Top-N query (also a command so cells can answer).
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct TopQuery {
    /// Board id.
    pub board_id: String,
    /// How many rows.
    pub n: u32,
    /// Optional friend / guild filter.
    pub allowed_ids: Vec<String>,
}

/// Around-player query.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct AroundQuery {
    /// Board id.
    pub board_id: String,
    /// Player to center on.
    pub player_id: String,
    /// Radius.
    pub radius: u32,
    /// Optional filter.
    pub allowed_ids: Vec<String>,
}

/// Rank query.
#[derive(Debug, Clone, Serialize, Deserialize, distributed::command::CommandInput)]
#[serde(deny_unknown_fields)]
pub struct RankQuery {
    /// Board id.
    pub board_id: String,
    /// Player.
    pub player_id: String,
}

fn is_player(ctx: &CausalCommandContext<'_, Leaderboard>) -> bool {
    ctx.session().has_role(PLAYER_ROLE) || ctx.session().has_role(ADMIN_ROLE)
}

fn is_admin(ctx: &CausalCommandContext<'_, Leaderboard>) -> bool {
    ctx.session().has_role(ADMIN_ROLE) || ctx.session().has_role(TRANSPORT_ROLE)
}

fn parse_sort(value: &str) -> Result<String, String> {
    match value.trim() {
        SORT_HIGHEST => Ok(SORT_HIGHEST.into()),
        SORT_LOWEST => Ok(SORT_LOWEST.into()),
        _ => Err("sort_order must be highest or lowest".into()),
    }
}

fn parse_policy(value: &str) -> Result<String, String> {
    match value.trim() {
        POLICY_BEST => Ok(POLICY_BEST.into()),
        POLICY_CUMULATIVE => Ok(POLICY_CUMULATIVE.into()),
        POLICY_REPLACE => Ok(POLICY_REPLACE.into()),
        _ => Err("score_policy must be best, cumulative, or replace".into()),
    }
}

fn parse_scope(value: &str) -> Result<String, String> {
    match value.trim() {
        SCOPE_GLOBAL => Ok(SCOPE_GLOBAL.into()),
        SCOPE_REGIONAL => Ok(SCOPE_REGIONAL.into()),
        SCOPE_GUILD => Ok(SCOPE_GUILD.into()),
        SCOPE_FRIEND => Ok(SCOPE_FRIEND.into()),
        _ => Err("scope must be global, regional, guild, or friend".into()),
    }
}

async fn handle_open(
    ctx: &CausalCommandContext<'_, Leaderboard>,
    input: OpenBoardInput,
) -> Result<PreparedCommand<Succeeded<LeaderboardState>>, HandlerError> {
    let board_id = require_id("board_id", &input.board_id).map_err(rejected)?;
    let sort_order = parse_sort(&input.sort_order).map_err(rejected)?;
    let score_policy = parse_policy(&input.score_policy).map_err(rejected)?;
    let scope = parse_scope(&input.scope).map_err(rejected)?;
    let scope_id = if input.scope_id.trim().is_empty() {
        String::new()
    } else {
        require_id("scope_id", &input.scope_id).map_err(rejected)?
    };
    let repo = ctx.repo();
    let mut board = match repo.get(&board_id).await? {
        Some(board) => board,
        None => repo.create(),
    };
    if !board.board_id.is_empty() {
        let state = board.state();
        return repo.commit(board)?.succeeded(state);
    }
    board
        .opened(board_id, sort_order, score_policy, scope, scope_id)
        .map_err(rejected)?;
    let state = board.state();
    repo.publish_events().commit(board)?.succeeded(state)
}

async fn handle_submit(
    ctx: &CausalCommandContext<'_, Leaderboard>,
    input: SubmitScoreInput,
) -> Result<PreparedCommand<Succeeded<LeaderboardState>>, HandlerError> {
    let board_id = require_id("board_id", &input.board_id).map_err(rejected)?;
    let player_id = ctx.user_id()?.to_string();
    let now = now_ms(ctx)?;
    let repo = ctx.repo();
    let mut board = repo
        .get(&board_id)
        .await?
        .ok_or_else(|| rejected("no leaderboard"))?;
    if board.frozen {
        return Err(rejected("leaderboard is frozen"));
    }
    let highest = board.sort_order != SORT_LOWEST;
    let next = if let Some(current) = board.entries.iter().find(|e| e.player_id == player_id) {
        match board.score_policy.as_str() {
            POLICY_CUMULATIVE => current.score.saturating_add(input.score),
            POLICY_REPLACE => input.score,
            _ => {
                if better(highest, current.score, input.score) {
                    input.score
                } else {
                    let state = board.state();
                    return repo.commit(board)?.succeeded(state);
                }
            }
        }
    } else {
        if board.entries.len() >= LEADERBOARD_ENTRIES_MAX {
            return Err(rejected(format!(
                "leaderboard is full ({LEADERBOARD_ENTRIES_MAX})"
            )));
        }
        input.score
    };
    board
        .score_submitted(player_id, next, now)
        .map_err(rejected)?;
    let state = board.state();
    repo.publish_events().commit(board)?.succeeded(state)
}

async fn handle_freeze(
    ctx: &CausalCommandContext<'_, Leaderboard>,
    input: BoardIdInput,
) -> Result<PreparedCommand<Succeeded<LeaderboardState>>, HandlerError> {
    let board_id = require_id("board_id", &input.board_id).map_err(rejected)?;
    let repo = ctx.repo();
    let mut board = repo
        .get(&board_id)
        .await?
        .ok_or_else(|| rejected("no leaderboard"))?;
    if board.frozen {
        let state = board.state();
        if let Some(reply) = saga_reply_message(ctx, &state, None)? {
            return repo.outbox(reply).commit(board)?.succeeded(state);
        }
        return repo.commit(board)?.succeeded(state);
    }
    board.frozen_board().map_err(rejected)?;
    let state = board.state();
    if let Some(reply) = saga_reply_message(ctx, &state, None)? {
        repo.publish_events()
            .outbox(reply)
            .commit(board)?
            .succeeded(state)
    } else {
        repo.publish_events().commit(board)?.succeeded(state)
    }
}

macro_rules! board_command {
    ($name:ident, $command:expr, $input:ty, $roles:expr, $guard:expr, $clock:expr, $handler:expr) => {
        struct $name;
        impl<D> PortableCommand<D> for $name
        where
            D: CausalRouteDependencies<Aggregate = Leaderboard> + Send + Sync + 'static,
        {
            fn install(self, routes: Routes<D>) -> Routes<D> {
                let builder = routes
                    .typed_command(
                        typed_command::<$input, Succeeded<LeaderboardState>>($command)
                            .roles($roles),
                    )
                    .shard_by(|input: &$input| input.board_id.clone());
                if $clock {
                    builder
                        .requires(Capability::Clock)
                        .guarded($guard, $handler)
                } else {
                    builder.guarded($guard, $handler)
                }
            }
        }
    };
}

board_command!(
    Open,
    OPEN,
    OpenBoardInput,
    [ADMIN_ROLE],
    is_admin,
    false,
    handle_open
);
board_command!(
    Submit,
    SUBMIT,
    SubmitScoreInput,
    [PLAYER_ROLE, ADMIN_ROLE],
    is_player,
    true,
    handle_submit
);
board_command!(
    Freeze,
    FREEZE,
    BoardIdInput,
    [ADMIN_ROLE, TRANSPORT_ROLE],
    is_admin,
    false,
    handle_freeze
);

/// Install every leaderboard command on service routes.
pub fn install_leaderboard<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Leaderboard> + Send + Sync + 'static,
{
    routes.mount(Open).mount(Submit).mount(Freeze)
}

/// Mount every leaderboard command.
pub fn mount_leaderboard(cell: AggregateCell<Leaderboard>) -> AggregateCell<Leaderboard> {
    cell.mount(Open).mount(Submit).mount(Freeze)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(sort: &str, policy: &str) -> Leaderboard {
        let mut board = Leaderboard::default();
        board
            .opened(
                "b1".into(),
                sort.into(),
                policy.into(),
                SCOPE_GLOBAL.into(),
                String::new(),
            )
            .unwrap();
        board
    }

    #[test]
    fn highest_wins_ties_break_by_earlier_timestamp() {
        let mut board = board(SORT_HIGHEST, POLICY_BEST);
        board.score_submitted("p2".into(), 10, 20).unwrap();
        board.score_submitted("p1".into(), 10, 10).unwrap();
        board.score_submitted("p3".into(), 30, 30).unwrap();
        let top = board.top_n(3, None);
        assert_eq!(top[0].player_id, "p3");
        assert_eq!(top[1].player_id, "p1");
        assert_eq!(top[2].player_id, "p2");
        assert_eq!(board.rank_of("p1", None), Some(2));
        let around = board.around("p1", 1, None);
        assert_eq!(around.len(), 3);
    }

    #[test]
    fn lowest_wins_and_best_only_keeps_the_better_score() {
        let mut board = board(SORT_LOWEST, POLICY_BEST);
        board.score_submitted("p1".into(), 50, 1).unwrap();
        // a worse (higher) score is ignored by the submit handler; simulate keep
        let current = board.entries[0].score;
        assert!(!better(false, current, 80));
        board.score_submitted("p1".into(), 20, 2).unwrap();
        assert_eq!(board.entries[0].score, 20);
        board.score_submitted("p2".into(), 15, 3).unwrap();
        assert_eq!(board.top_n(1, None)[0].player_id, "p2");
    }

    #[test]
    fn friend_filter_limits_ranked_rows() {
        let mut board = board(SORT_HIGHEST, POLICY_REPLACE);
        board.score_submitted("p1".into(), 5, 1).unwrap();
        board.score_submitted("p2".into(), 9, 2).unwrap();
        board.score_submitted("p3".into(), 7, 3).unwrap();
        let friends = vec!["p1".into(), "p3".into()];
        let top = board.top_n(10, Some(&friends));
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].player_id, "p3");
    }
}
