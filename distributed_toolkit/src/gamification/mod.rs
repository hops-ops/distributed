//! Universal gamification: points, levels, achievements, streaks, and
//! community leaderboards.
//!
//! These aggregates are tenant-scoped (`org_id`) so the same modules work
//! for SaaS products, Skool-style communities, and games. Point awards and
//! achievement progress are idempotent on `source_event_id`.

mod achievement;
mod leaderboard;
mod points;
mod streak;

pub use achievement::{
    Achievement, AchievementDefinedDomainEvent, AchievementEvent, AchievementKind,
    AchievementProgressRecordedDomainEvent, AchievementState, AchievementUnlockedDomainEvent,
};
pub use leaderboard::{
    CommunityLeaderboard, CommunityLeaderboardEvent, CommunityLeaderboardOpenedDomainEvent,
    CommunityLeaderboardPointsRecordedDomainEvent, CommunityLeaderboardPointsRevokedDomainEvent,
    CommunityLeaderboardRefreshedDomainEvent, CommunityLeaderboardState, LeaderboardWindow,
    RankedMember, ScoreEvent,
};
pub use points::{
    skool_level_thresholds, LevelThreshold, PointsLedger, PointsLedgerAwardedDomainEvent,
    PointsLedgerConfiguredDomainEvent, PointsLedgerEvent, PointsLedgerOpenedDomainEvent,
    PointsLedgerRevokedDomainEvent, PointsLedgerState, PointsLedgerUnlockedDomainEvent,
};
pub use streak::{
    Streak, StreakActivityRecordedDomainEvent, StreakCadence, StreakEvent,
    StreakFreezeGrantedDomainEvent, StreakMilestoneReachedDomainEvent, StreakOpenedDomainEvent,
    StreakState,
};
