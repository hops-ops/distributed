//! Authorized rows and projection descriptors.

#![allow(missing_docs)]

use distributed::graphql::read;
use distributed::graphql::AuthorizedReadModel;
use distributed::graphql::ModelPermissions;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::lobby::{
    LobbyBackfillChangedDomainEvent, LobbyClosedDomainEvent, LobbyCreatedDomainEvent,
    LobbyHostLeftDomainEvent, LobbyInvitedDomainEvent, LobbyJoinCodeChangedDomainEvent,
    LobbyJoinedDomainEvent, LobbyKickedDomainEvent, LobbyLeftDomainEvent, LobbyMapVotedDomainEvent,
    LobbyMatchLaunchedDomainEvent, LobbyReadyChangedDomainEvent, LobbyRuleVotedDomainEvent,
    LobbyVisibilityChangedDomainEvent,
};
use crate::matchmaking::{
    MatchmakingPoolConfiguredDomainEvent, MatchmakingPoolMatchAcceptedDomainEvent,
    MatchmakingPoolMatchDeclinedDomainEvent, MatchmakingPoolMatchFormedDomainEvent,
    MatchmakingPoolMatchProposedDomainEvent, MatchmakingPoolPartyEnqueuedDomainEvent,
    MatchmakingPoolReadyCheckExpiredDomainEvent, MatchmakingPoolSoloEnqueuedDomainEvent,
    MatchmakingPoolTicketCancelledDomainEvent,
};
use crate::roles::PLAYER_ROLE;
use crate::skill_rating::{
    SkillRatingInitializedDomainEvent, SkillRatingOutcomeAppliedDomainEvent,
    SkillRatingSeasonResetDomainEvent,
};

/// One `matchmaking_pools` row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("matchmaking_pools")]
pub struct MatchmakingPools {
    /// Pool shard (`{game_mode}:{region}`).
    #[id("pool_id")]
    pub pool_id: String,
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// `open` or `ready_check`.
    pub status: String,
    /// Teams per match.
    pub team_count: i64,
    /// Players per team.
    pub team_size: i64,
    /// Starting MMR window.
    pub initial_mmr_spread: f64,
    /// Window growth per second of wait.
    pub mmr_widen_per_second: f64,
    /// Cap on the widened window.
    pub max_spread: f64,
    /// Ready-check timeout.
    pub ready_check_timeout_ms: i64,
    /// Ranked pool.
    pub is_ranked: bool,
    /// Tickets waiting.
    pub queued_count: i64,
    /// Players currently queued.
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
    pub matches_formed: i64,
}

/// One `skill_ratings` row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("skill_ratings")]
pub struct SkillRatings {
    /// Rating shard (`{player_id}:{ladder_id}`).
    #[id("rating_id")]
    pub rating_id: String,
    /// Player.
    pub player_id: String,
    /// Ladder.
    pub ladder_id: String,
    /// `elo` or `glicko2`.
    pub algorithm: String,
    /// Displayed rating.
    pub rating: f64,
    /// Rating deviation.
    pub rd: f64,
    /// Volatility.
    pub volatility: f64,
    /// Settled matches.
    pub games_played: i64,
    /// Placement matches required.
    pub placement_required: i64,
    /// Placement matches played.
    pub placement_played: i64,
    /// Still in placement.
    pub in_placement: bool,
    /// Current season.
    pub season_id: String,
}

/// One `lobbies` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("lobbies")]
pub struct Lobbies {
    /// Lobby id.
    #[id("lobby_id")]
    pub lobby_id: String,
    /// `pre_match` or `custom`.
    pub kind: String,
    /// `open`, `launched`, or `closed`.
    pub status: String,
    /// Current host.
    pub host_id: String,
    /// Visibility.
    pub visibility: String,
    /// Members.
    pub member_ids: Vec<String>,
    /// Ready members.
    pub ready_ids: Vec<String>,
    /// Every member is ready.
    pub all_ready: bool,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// True when a private join code is set.
    pub has_join_code: bool,
    /// Plurality map.
    pub selected_map: String,
    /// Plurality rule set.
    pub selected_rule: String,
    /// Backfill enabled.
    pub backfill: bool,
    /// Slot cap.
    pub max_slots: i64,
    /// Launch roster after a successful launch.
    pub launch_roster: Vec<String>,
    /// Map chosen at launch.
    pub launch_map: String,
    /// Rule set chosen at launch.
    pub launch_rule: String,
}

impl AuthorizedReadModel for MatchmakingPools {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for SkillRatings {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Lobbies {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

/// Upsert a [`MatchmakingPools`] row.
#[allow(non_snake_case)]
pub fn SaveMatchmakingPool() -> Mutation<()> {
    mutation_file!("src/matches/mutations/save_matchmaking_pool.mutation.graphql")
}

/// Upsert a [`SkillRatings`] row.
#[allow(non_snake_case)]
pub fn SaveSkillRating() -> Mutation<()> {
    mutation_file!("src/matches/mutations/save_skill_rating.mutation.graphql")
}

/// Upsert a [`Lobbies`] row.
#[allow(non_snake_case)]
pub fn SaveLobby() -> Mutation<()> {
    mutation_file!("src/matches/mutations/save_lobby.mutation.graphql")
}

distributed::projection! {
    pub const MATCHMAKING_POOLS: ProjectionDescriptor<EventualOnly> = {
        name: "project_matchmaking_pools",
        version: 1,
        model: MatchmakingPools,
        source: aggregate_snapshot,
        on {
            events: [
                MatchmakingPoolConfiguredDomainEvent,
                MatchmakingPoolSoloEnqueuedDomainEvent,
                MatchmakingPoolPartyEnqueuedDomainEvent,
                MatchmakingPoolTicketCancelledDomainEvent,
                MatchmakingPoolMatchProposedDomainEvent,
                MatchmakingPoolMatchAcceptedDomainEvent,
                MatchmakingPoolMatchFormedDomainEvent,
                MatchmakingPoolMatchDeclinedDomainEvent,
                MatchmakingPoolReadyCheckExpiredDomainEvent,
            ],
            mutation: SaveMatchmakingPool,
            input: { pool: body },
        },
    };
}

distributed::projection! {
    pub const SKILL_RATINGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_skill_ratings",
        version: 1,
        model: SkillRatings,
        source: aggregate_snapshot,
        on {
            events: [
                SkillRatingInitializedDomainEvent,
                SkillRatingOutcomeAppliedDomainEvent,
                SkillRatingSeasonResetDomainEvent,
            ],
            mutation: SaveSkillRating,
            input: { rating: body },
        },
    };
}

distributed::projection! {
    pub const LOBBIES: ProjectionDescriptor<EventualOnly> = {
        name: "project_lobbies",
        version: 1,
        model: Lobbies,
        source: aggregate_snapshot,
        on {
            events: [
                LobbyCreatedDomainEvent,
                LobbyJoinedDomainEvent,
                LobbyLeftDomainEvent,
                LobbyHostLeftDomainEvent,
                LobbyInvitedDomainEvent,
                LobbyKickedDomainEvent,
                LobbyReadyChangedDomainEvent,
                LobbyVisibilityChangedDomainEvent,
                LobbyJoinCodeChangedDomainEvent,
                LobbyMapVotedDomainEvent,
                LobbyRuleVotedDomainEvent,
                LobbyBackfillChangedDomainEvent,
                LobbyMatchLaunchedDomainEvent,
                LobbyClosedDomainEvent,
            ],
            mutation: SaveLobby,
            input: { lobby: body },
        },
    };
}
