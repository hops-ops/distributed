//! GraphQL read models and RBAC for toolkit aggregates.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agenda::AgendaState;
use crate::entitlements::FeatureFlagState;
use crate::gamification::{
    AchievementState, CommunityLeaderboardState, PointsLedgerState, StreakState,
};
use crate::moderation::ModerationReviewState;
use crate::nurture::{
    ContactState, DripCampaignSagaState, DripCampaignState, ReferralState, SegmentState,
    WaitlistState,
};
use crate::webhooks::WebhookEndpointState;

/// Feature flag query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_feature_flags")]
pub struct ToolkitFeatureFlags {
    #[id("flag_key")]
    pub flag_key: String,
    pub enabled: bool,
    pub rollout_bps: u16,
    #[readmodel(jsonb)]
    pub allow_users: Vec<String>,
}

impl AuthorizedReadModel for ToolkitFeatureFlags {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<FeatureFlagState> for ToolkitFeatureFlags {
    fn from(state: FeatureFlagState) -> Self {
        Self {
            flag_key: state.flag_key,
            enabled: state.enabled,
            rollout_bps: state.rollout_bps,
            allow_users: state.allow_users,
        }
    }
}

/// Webhook endpoint query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_webhook_endpoints")]
pub struct ToolkitWebhookEndpoints {
    #[id("endpoint_id")]
    pub endpoint_id: String,
    pub owner_id: String,
    pub url: String,
    #[readmodel(jsonb)]
    pub events: Vec<String>,
    pub secret_ref: String,
    pub enabled: bool,
}

impl AuthorizedReadModel for ToolkitWebhookEndpoints {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("owner_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<WebhookEndpointState> for ToolkitWebhookEndpoints {
    fn from(state: WebhookEndpointState) -> Self {
        Self {
            endpoint_id: state.endpoint_id,
            owner_id: state.owner_id,
            url: state.url,
            events: state.events,
            secret_ref: state.secret_ref,
            enabled: state.enabled,
        }
    }
}

/// Moderation review query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_moderation_reviews")]
pub struct ToolkitModerationReviews {
    #[id("review_id")]
    pub review_id: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: String,
    #[readmodel(jsonb)]
    pub audit: Value,
}

impl AuthorizedReadModel for ToolkitModerationReviews {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ModerationReviewState> for ToolkitModerationReviews {
    fn from(state: ModerationReviewState) -> Self {
        Self {
            review_id: state.review_id,
            subject_type: state.subject_type,
            subject_id: state.subject_id,
            status: state.status,
            audit: serde_json::to_value(state.audit).unwrap_or(Value::Array(vec![])),
        }
    }
}

/// Agenda job query row: status, spec, next/last run, run count, last error.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_agenda_jobs")]
pub struct ToolkitAgendaJobs {
    #[id("job_id")]
    pub job_id: String,
    pub name: String,
    pub target_command: String,
    #[readmodel(jsonb)]
    pub payload: Value,
    pub spec: String,
    pub status: String,
    pub next_run_ms: Option<i64>,
    pub last_run_ms: Option<i64>,
    pub run_count: u32,
    pub max_runs: Option<u32>,
    pub last_error: Option<String>,
    #[readmodel(jsonb)]
    pub metadata: Value,
}

impl AuthorizedReadModel for ToolkitAgendaJobs {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("machine", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<AgendaState> for ToolkitAgendaJobs {
    fn from(state: AgendaState) -> Self {
        Self {
            job_id: state.job_id,
            name: state.name,
            target_command: state.target_command,
            payload: serde_json::from_str(&state.payload)
                .unwrap_or(Value::Object(Default::default())),
            spec: state.spec,
            status: state.status,
            next_run_ms: state.next_run_ms,
            last_run_ms: state.last_run_ms,
            run_count: state.run_count,
            max_runs: state.max_runs,
            last_error: state.last_error,
            metadata: serde_json::from_str(&state.metadata)
                .unwrap_or(Value::Object(Default::default())),
        }
    }
}

fn json_or_array<T: Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Array(vec![]))
}

fn json_or_object<T: Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Object(Default::default()))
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

/// Contact / lead query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_contacts")]
pub struct ToolkitContacts {
    #[id("contact_id")]
    pub contact_id: String,
    pub org_id: String,
    pub email: String,
    pub user_id: Option<String>,
    pub stage: String,
    #[readmodel(jsonb)]
    pub tags: Value,
    #[readmodel(jsonb)]
    pub attributes: Value,
    pub email_opt_in: bool,
    pub sms_opt_in: bool,
    pub unsubscribed: bool,
    pub last_activity_ms: Option<i64>,
    pub converted_at_ms: Option<i64>,
}

impl AuthorizedReadModel for ToolkitContacts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("machine", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ContactState> for ToolkitContacts {
    fn from(state: ContactState) -> Self {
        Self {
            contact_id: state.contact_id,
            org_id: state.org_id,
            email: state.email,
            user_id: state.user_id,
            stage: state.stage,
            tags: json_or_array(state.tags),
            attributes: json_or_object(state.attributes),
            email_opt_in: state.email_opt_in,
            sms_opt_in: state.sms_opt_in,
            unsubscribed: state.unsubscribed,
            last_activity_ms: state.last_activity_ms,
            converted_at_ms: state.converted_at_ms,
        }
    }
}

/// Segment query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_segments")]
pub struct ToolkitSegments {
    #[id("segment_id")]
    pub segment_id: String,
    pub org_id: String,
    pub name: String,
    #[readmodel(jsonb)]
    pub predicate: Value,
}

impl AuthorizedReadModel for ToolkitSegments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<SegmentState> for ToolkitSegments {
    fn from(state: SegmentState) -> Self {
        Self {
            segment_id: state.segment_id,
            org_id: state.org_id,
            name: state.name,
            predicate: json_or_object(state.predicate),
        }
    }
}

/// Drip campaign definition query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_drip_campaigns")]
pub struct ToolkitDripCampaigns {
    #[id("campaign_id")]
    pub campaign_id: String,
    pub org_id: String,
    pub name: String,
    pub conversion_goal: String,
    #[readmodel(jsonb)]
    pub steps: Value,
}

impl AuthorizedReadModel for ToolkitDripCampaigns {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<DripCampaignState> for ToolkitDripCampaigns {
    fn from(state: DripCampaignState) -> Self {
        Self {
            campaign_id: state.campaign_id,
            org_id: state.org_id,
            name: state.name,
            conversion_goal: state.conversion_goal,
            steps: json_or_array(state.steps),
        }
    }
}

/// Drip enrollment saga query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_drip_enrollments")]
pub struct ToolkitDripEnrollments {
    #[id("saga_id")]
    pub saga_id: String,
    pub campaign_id: String,
    pub contact_id: String,
    pub conversion_goal: String,
    pub status: String,
    pub next_step: u32,
    pub next_run_ms: Option<i64>,
    pub cancel_reason: Option<String>,
    #[readmodel(jsonb)]
    pub last_intent: Value,
}

impl AuthorizedReadModel for ToolkitDripEnrollments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<DripCampaignSagaState> for ToolkitDripEnrollments {
    fn from(state: DripCampaignSagaState) -> Self {
        Self {
            saga_id: state.saga_id,
            campaign_id: state.campaign_id,
            contact_id: state.contact_id,
            conversion_goal: state.conversion_goal,
            status: state.status,
            next_step: state.next_step,
            next_run_ms: state.next_run_ms,
            cancel_reason: state.cancel_reason,
            last_intent: json_or_object(state.last_intent),
        }
    }
}

/// Referral query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_referrals")]
pub struct ToolkitReferrals {
    #[id("referral_id")]
    pub referral_id: String,
    pub org_id: String,
    pub referrer_id: String,
    pub code: String,
    #[readmodel(jsonb)]
    pub attributions: Value,
    pub reward_eligible: bool,
}

impl AuthorizedReadModel for ToolkitReferrals {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("referrer_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<ReferralState> for ToolkitReferrals {
    fn from(state: ReferralState) -> Self {
        Self {
            referral_id: state.referral_id,
            org_id: state.org_id,
            referrer_id: state.referrer_id,
            code: state.code,
            attributions: json_or_array(state.attributions),
            reward_eligible: state.reward_eligible,
        }
    }
}

/// Waitlist query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_waitlists")]
pub struct ToolkitWaitlists {
    #[id("waitlist_id")]
    pub waitlist_id: String,
    pub org_id: String,
    #[readmodel(jsonb)]
    pub entries: Value,
}

impl AuthorizedReadModel for ToolkitWaitlists {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<WaitlistState> for ToolkitWaitlists {
    fn from(state: WaitlistState) -> Self {
        Self {
            waitlist_id: state.waitlist_id,
            org_id: state.org_id,
            entries: json_or_array(state.entries),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moderation_reviews_are_hidden_from_plain_users() {
        let permissions = ToolkitModerationReviews::permissions().by_role();
        assert!(!permissions.contains_key("user"));
        assert!(permissions.contains_key("moderator"));
    }

    #[test]
    fn agenda_jobs_expose_schedule_status_columns() {
        let row = ToolkitAgendaJobs {
            job_id: "j".into(),
            name: "digest".into(),
            target_command: "mail.send".into(),
            payload: serde_json::json!({}),
            spec: "every:300000".into(),
            status: "scheduled".into(),
            next_run_ms: Some(1),
            last_run_ms: None,
            run_count: 0,
            max_runs: None,
            last_error: None,
            metadata: serde_json::json!({}),
        };
        assert_eq!(row.status, "scheduled");
        assert!(ToolkitAgendaJobs::permissions()
            .by_role()
            .contains_key("machine"));
    }
}
