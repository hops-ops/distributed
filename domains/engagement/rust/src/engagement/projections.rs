//! Projection descriptors and mutations for the engagement feature.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

use crate::engagement::read_models::{
    ToolkitAchievements, ToolkitCommunityLeaderboards, ToolkitPointsLedgers, ToolkitStreaks,
};
use crate::gamification::{
    AchievementDefinedDomainEvent, AchievementProgressRecordedDomainEvent,
    AchievementUnlockedDomainEvent, CommunityLeaderboardOpenedDomainEvent,
    CommunityLeaderboardPointsRecordedDomainEvent, CommunityLeaderboardPointsRevokedDomainEvent,
    CommunityLeaderboardRefreshedDomainEvent, PointsLedgerAwardedDomainEvent,
    PointsLedgerConfiguredDomainEvent, PointsLedgerOpenedDomainEvent,
    PointsLedgerRevokedDomainEvent, StreakActivityRecordedDomainEvent,
    StreakFreezeGrantedDomainEvent, StreakOpenedDomainEvent,
};

save_mutation!(
    SavePointsLedger,
    "src/mutations/save_points_ledger.mutation.graphql"
);

save_mutation!(
    SaveAchievement,
    "src/mutations/save_achievement.mutation.graphql"
);

save_mutation!(SaveStreak, "src/mutations/save_streak.mutation.graphql");

save_mutation!(
    SaveCommunityLeaderboard,
    "src/mutations/save_community_leaderboard.mutation.graphql"
);

distributed::projection! {
    pub const POINTS_LEDGERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_points_ledgers",
        version: 1,
        model: ToolkitPointsLedgers,
        source: aggregate_snapshot,
        on {
            events: [
                PointsLedgerOpenedDomainEvent,
                PointsLedgerConfiguredDomainEvent,
                PointsLedgerAwardedDomainEvent,
                PointsLedgerRevokedDomainEvent,
            ],
            mutation: SavePointsLedger,
            input: { ledger: body },
        },
    };
}

distributed::projection! {
    pub const ACHIEVEMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_achievements",
        version: 1,
        model: ToolkitAchievements,
        source: aggregate_snapshot,
        on {
            events: [
                AchievementDefinedDomainEvent,
                AchievementProgressRecordedDomainEvent,
                AchievementUnlockedDomainEvent,
            ],
            mutation: SaveAchievement,
            input: { achievement: body },
        },
    };
}

distributed::projection! {
    pub const STREAKS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_streaks",
        version: 1,
        model: ToolkitStreaks,
        source: aggregate_snapshot,
        on {
            events: [
                StreakOpenedDomainEvent,
                StreakFreezeGrantedDomainEvent,
                StreakActivityRecordedDomainEvent,
            ],
            mutation: SaveStreak,
            input: { streak: body },
        },
    };
}

distributed::projection! {
    pub const COMMUNITY_LEADERBOARDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_community_leaderboards",
        version: 1,
        model: ToolkitCommunityLeaderboards,
        source: aggregate_snapshot,
        on {
            events: [
                CommunityLeaderboardOpenedDomainEvent,
                CommunityLeaderboardPointsRecordedDomainEvent,
                CommunityLeaderboardPointsRevokedDomainEvent,
                CommunityLeaderboardRefreshedDomainEvent,
            ],
            mutation: SaveCommunityLeaderboard,
            input: { leaderboard: body },
        },
    };
}
