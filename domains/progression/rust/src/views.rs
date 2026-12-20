//! Authorized rows and projection descriptors.

#![allow(missing_docs)]

use distributed::graphql::claim;
use distributed::graphql::col;
use distributed::graphql::read;
use distributed::graphql::AuthorizedReadModel;
use distributed::graphql::ModelPermissions;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::leaderboard::board::{
    LeaderboardFrozenDomainEvent, LeaderboardOpenedDomainEvent,
    LeaderboardScoreSubmittedDomainEvent,
};
use crate::leaderboard::season_rollover::{
    SeasonRolloverClosedDomainEvent, SeasonRolloverConfiguredDomainEvent,
};
use crate::progression::achievement::{
    AchievementClaimedDomainEvent, AchievementInitializedDomainEvent,
    AchievementProgressedDomainEvent,
};
use crate::progression::quest_tracker::{
    QuestTrackerAbandonedDomainEvent, QuestTrackerAcceptedDomainEvent,
    QuestTrackerAdvancedDomainEvent, QuestTrackerCompletedDomainEvent,
    QuestTrackerInitializedDomainEvent, QuestTrackerResetDomainEvent,
};
use crate::progression::season_pass::{
    SeasonPassOpenedDomainEvent, SeasonPassPremiumUnlockedDomainEvent,
    SeasonPassRewardClaimedDomainEvent, SeasonPassXpGrantedDomainEvent,
};
use crate::progression::track::{
    ProgressionLeveledUpDomainEvent, ProgressionOpenedDomainEvent, ProgressionXpGrantedDomainEvent,
};
use crate::roles::PLAYER_ROLE;

/// One `progressions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("progressions")]
pub struct Progressions {
    /// Track id.
    #[id("progression_id")]
    pub progression_id: String,
    /// Player.
    pub player_id: String,
    /// Track name.
    pub track: String,
    /// Total XP.
    pub xp: i64,
    /// Level.
    pub level: i64,
    /// Last grant amount.
    pub last_grant_xp: i64,
    /// Levels gained by the last grant.
    pub last_levels_gained: i64,
    /// Last update.
    pub updated_at_ms: i64,
}

/// One `quest_trackers` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("quest_trackers")]
pub struct QuestTrackers {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Active quests.
    pub active_ids: Vec<String>,
    /// Completed quests.
    pub complete_ids: Vec<String>,
    /// Quest log JSON.
    pub quests_json: String,
}

/// One `season_passes` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("season_passes")]
pub struct SeasonPasses {
    /// Pass id.
    #[id("pass_id")]
    pub pass_id: String,
    /// Player.
    pub player_id: String,
    /// Season.
    pub season_id: String,
    /// Season XP.
    pub xp: i64,
    /// Highest unlocked tier.
    pub unlocked_tier: i64,
    /// Premium unlocked.
    pub premium: bool,
    /// Claimed free tiers.
    pub claimed_free: Vec<i64>,
    /// Claimed premium tiers.
    pub claimed_premium: Vec<i64>,
    /// Last claimed reward.
    pub last_claim_reward: String,
}

/// One `achievements` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("achievements")]
pub struct Achievements {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Unlocked ids.
    pub unlocked_ids: Vec<String>,
    /// Claimed ids.
    pub claimed_ids: Vec<String>,
    /// Progress JSON.
    pub entries_json: String,
    /// Last claimed reward.
    pub last_claim_reward: String,
}

/// One `leaderboards` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("leaderboards")]
pub struct Leaderboards {
    /// Board id.
    #[id("board_id")]
    pub board_id: String,
    /// Sort order.
    pub sort_order: String,
    /// Score policy.
    pub score_policy: String,
    /// Scope kind.
    pub scope: String,
    /// Scope qualifier.
    pub scope_id: String,
    /// Frozen.
    pub frozen: bool,
    /// Entry count.
    pub entry_count: i64,
    /// Ranked entries JSON.
    pub entries_json: String,
}

/// One `season_rollovers` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("season_rollovers")]
pub struct SeasonRollovers {
    /// Season id.
    #[id("season_id")]
    pub season_id: String,
    /// Board id.
    pub board_id: String,
    /// `open` or `closed`.
    pub status: String,
    /// Snapshot JSON.
    pub snapshot_json: String,
    /// Reward intents JSON.
    pub rewards_json: String,
    /// Close time.
    pub closed_at_ms: i64,
}

impl AuthorizedReadModel for Progressions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for QuestTrackers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for SeasonPasses {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Achievements {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for Leaderboards {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for SeasonRollovers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

/// Upsert a [`Progressions`] row.
#[allow(non_snake_case)]
pub fn SaveProgression() -> Mutation<()> {
    mutation_file!("src/progression/mutations/save_progression.mutation.graphql")
}

/// Upsert a [`QuestTrackers`] row.
#[allow(non_snake_case)]
pub fn SaveQuestTracker() -> Mutation<()> {
    mutation_file!("src/progression/mutations/save_quest_tracker.mutation.graphql")
}

/// Upsert a [`SeasonPasses`] row.
#[allow(non_snake_case)]
pub fn SaveSeasonPass() -> Mutation<()> {
    mutation_file!("src/progression/mutations/save_season_pass.mutation.graphql")
}

/// Upsert an [`Achievements`] row.
#[allow(non_snake_case)]
pub fn SaveAchievement() -> Mutation<()> {
    mutation_file!("src/progression/mutations/save_achievement.mutation.graphql")
}

/// Upsert a [`Leaderboards`] row.
#[allow(non_snake_case)]
pub fn SaveLeaderboard() -> Mutation<()> {
    mutation_file!("src/progression/mutations/save_leaderboard.mutation.graphql")
}

/// Upsert a [`SeasonRollovers`] row.
#[allow(non_snake_case)]
pub fn SaveSeasonRollover() -> Mutation<()> {
    mutation_file!("src/progression/mutations/save_season_rollover.mutation.graphql")
}

distributed::projection! {
    pub const PROGRESSIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_progressions",
        version: 1,
        model: Progressions,
        source: aggregate_snapshot,
        on {
            events: [
                ProgressionOpenedDomainEvent,
                ProgressionXpGrantedDomainEvent,
                ProgressionLeveledUpDomainEvent,
            ],
            mutation: SaveProgression,
            input: { progression: body },
        },
    };
}

distributed::projection! {
    pub const QUEST_TRACKERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_quest_trackers",
        version: 1,
        model: QuestTrackers,
        source: aggregate_snapshot,
        on {
            events: [
                QuestTrackerInitializedDomainEvent,
                QuestTrackerAcceptedDomainEvent,
                QuestTrackerAdvancedDomainEvent,
                QuestTrackerCompletedDomainEvent,
                QuestTrackerAbandonedDomainEvent,
                QuestTrackerResetDomainEvent,
            ],
            mutation: SaveQuestTracker,
            input: { tracker: body },
        },
    };
}

distributed::projection! {
    pub const SEASON_PASSES: ProjectionDescriptor<EventualOnly> = {
        name: "project_season_passes",
        version: 1,
        model: SeasonPasses,
        source: aggregate_snapshot,
        on {
            events: [
                SeasonPassOpenedDomainEvent,
                SeasonPassXpGrantedDomainEvent,
                SeasonPassPremiumUnlockedDomainEvent,
                SeasonPassRewardClaimedDomainEvent,
            ],
            mutation: SaveSeasonPass,
            input: { pass: body },
        },
    };
}

distributed::projection! {
    pub const ACHIEVEMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_achievements",
        version: 1,
        model: Achievements,
        source: aggregate_snapshot,
        on {
            events: [
                AchievementInitializedDomainEvent,
                AchievementProgressedDomainEvent,
                AchievementClaimedDomainEvent,
            ],
            mutation: SaveAchievement,
            input: { achievement: body },
        },
    };
}

distributed::projection! {
    pub const LEADERBOARDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_leaderboards",
        version: 1,
        model: Leaderboards,
        source: aggregate_snapshot,
        on {
            events: [
                LeaderboardOpenedDomainEvent,
                LeaderboardScoreSubmittedDomainEvent,
                LeaderboardFrozenDomainEvent,
            ],
            mutation: SaveLeaderboard,
            input: { leaderboard: body },
        },
    };
}

distributed::projection! {
    pub const SEASON_ROLLOVERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_season_rollovers",
        version: 1,
        model: SeasonRollovers,
        source: aggregate_snapshot,
        on {
            events: [
                SeasonRolloverConfiguredDomainEvent,
                SeasonRolloverClosedDomainEvent,
            ],
            mutation: SaveSeasonRollover,
            input: { rollover: body },
        },
    };
}
