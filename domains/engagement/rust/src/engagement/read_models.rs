//! Gamification read models and permissions.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::gamification::{
    AchievementState, CommunityLeaderboardState, PointsLedgerState, StreakState,
};

pub(crate) fn json_or_array<T: Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Array(vec![]))
}

/// Points ledger query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_points_ledgers")]
pub struct ToolkitPointsLedgers {
    #[id("ledger_id")]
    pub ledger_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub points: i64,
    pub level: u32,
    #[readmodel(jsonb)]
    pub thresholds: Value,
}

impl AuthorizedReadModel for ToolkitPointsLedgers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("subject_id").eq(claim("x-user-id"))),
            )
            .grant("machine", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<PointsLedgerState> for ToolkitPointsLedgers {
    fn from(state: PointsLedgerState) -> Self {
        Self {
            ledger_id: state.ledger_id,
            org_id: state.org_id,
            subject_id: state.subject_id,
            points: state.points,
            level: state.level,
            thresholds: json_or_array(state.thresholds),
        }
    }
}

/// Achievement query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_achievements")]
pub struct ToolkitAchievements {
    #[id("achievement_id")]
    pub achievement_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub name: String,
    pub kind: String,
    pub progress: u32,
    pub target: u32,
    pub unlocked: bool,
}

impl AuthorizedReadModel for ToolkitAchievements {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("subject_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<AchievementState> for ToolkitAchievements {
    fn from(state: AchievementState) -> Self {
        Self {
            achievement_id: state.achievement_id,
            org_id: state.org_id,
            subject_id: state.subject_id,
            name: state.name,
            kind: state.kind,
            progress: state.progress,
            target: state.target,
            unlocked: state.unlocked,
        }
    }
}

/// Streak query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_streaks")]
pub struct ToolkitStreaks {
    #[id("streak_id")]
    pub streak_id: String,
    pub org_id: String,
    pub subject_id: String,
    pub cadence: String,
    pub current: u32,
    pub longest: u32,
    pub last_period: Option<i64>,
    pub grace_periods: u32,
    pub freeze_tokens: u32,
    pub freeze_armed: bool,
}

impl AuthorizedReadModel for ToolkitStreaks {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("subject_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<StreakState> for ToolkitStreaks {
    fn from(state: StreakState) -> Self {
        Self {
            streak_id: state.streak_id,
            org_id: state.org_id,
            subject_id: state.subject_id,
            cadence: state.cadence,
            current: state.current,
            longest: state.longest,
            last_period: state.last_period,
            grace_periods: state.grace_periods,
            freeze_tokens: state.freeze_tokens,
            freeze_armed: state.freeze_armed,
        }
    }
}

/// Community leaderboard query row: rolling 7-day, 30-day, and all-time ranks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_community_leaderboards")]
pub struct ToolkitCommunityLeaderboards {
    #[id("org_id")]
    pub org_id: String,
    pub as_of_ms: i64,
    #[readmodel(jsonb)]
    pub score_events: Value,
    #[readmodel(jsonb)]
    pub rankings_7d: Value,
    #[readmodel(jsonb)]
    pub rankings_30d: Value,
    #[readmodel(jsonb)]
    pub rankings_all_time: Value,
}

impl AuthorizedReadModel for ToolkitCommunityLeaderboards {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CommunityLeaderboardState> for ToolkitCommunityLeaderboards {
    fn from(state: CommunityLeaderboardState) -> Self {
        Self {
            org_id: state.org_id,
            as_of_ms: state.as_of_ms,
            score_events: json_or_array(state.score_events),
            rankings_7d: json_or_array(state.rankings_7d),
            rankings_30d: json_or_array(state.rankings_30d),
            rankings_all_time: json_or_array(state.rankings_all_time),
        }
    }
}
