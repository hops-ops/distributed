//! GraphQL read models and RBAC for toolkit aggregates.

use distributed::graphql::{claim, col, lit, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agenda::AgendaState;
use crate::billing::{BillingAccountState, BillingWebhookReceiptState, SubscriptionState};
use crate::community::{BoardState, CommentState, CommunityEventState, PostState, ReactionState};
use crate::courses::{CertificateState, CourseState, EnrollmentState, LessonProgressState};
use crate::entitlements::FeatureFlagState;
use crate::gamification::{
    AchievementState, CommunityLeaderboardState, PointsLedgerState, StreakState,
};
use crate::moderation::ModerationReviewState;
use crate::notifications::{NotificationPreferenceState, NotificationState};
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

/// Notification query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_notifications")]
pub struct ToolkitNotifications {
    #[id("notification_id")]
    pub notification_id: String,
    pub principal_id: String,
    pub category: String,
    pub channel: String,
    pub destination: String,
    pub template_key: String,
    pub template_vars: String,
    pub status: String,
    pub rendered_subject: String,
    pub rendered_body: String,
    pub last_error: Option<String>,
    pub provider_id: Option<String>,
    pub queued_at_ms: i64,
    pub sent_at_ms: Option<i64>,
    pub delivered_at_ms: Option<i64>,
    pub read_at_ms: Option<i64>,
}

impl AuthorizedReadModel for ToolkitNotifications {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<NotificationState> for ToolkitNotifications {
    fn from(state: NotificationState) -> Self {
        Self {
            notification_id: state.notification_id,
            principal_id: state.principal_id,
            category: state.category,
            channel: state.channel,
            destination: state.destination,
            template_key: state.template_key,
            template_vars: state.template_vars,
            status: state.status,
            rendered_subject: state.rendered_subject,
            rendered_body: state.rendered_body,
            last_error: state.last_error,
            provider_id: state.provider_id,
            queued_at_ms: state.queued_at_ms,
            sent_at_ms: state.sent_at_ms,
            delivered_at_ms: state.delivered_at_ms,
            read_at_ms: state.read_at_ms,
        }
    }
}

/// Notification preference query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_notification_preferences")]
pub struct ToolkitNotificationPreferences {
    #[id("preference_id")]
    pub preference_id: String,
    pub principal_id: String,
    pub category: String,
    pub email: bool,
    pub push: bool,
    pub sms: bool,
    pub in_app: bool,
}

impl AuthorizedReadModel for ToolkitNotificationPreferences {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<NotificationPreferenceState> for ToolkitNotificationPreferences {
    fn from(state: NotificationPreferenceState) -> Self {
        Self {
            preference_id: state.preference_id,
            principal_id: state.principal_id,
            category: state.category,
            email: state.email,
            push: state.push,
            sms: state.sms,
            in_app: state.in_app,
        }
    }
}

/// Billing account query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_billing_accounts")]
pub struct ToolkitBillingAccounts {
    #[id("account_id")]
    pub account_id: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub provider: String,
    pub customer_id: Option<String>,
    pub email: String,
}

impl AuthorizedReadModel for ToolkitBillingAccounts {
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

impl From<BillingAccountState> for ToolkitBillingAccounts {
    fn from(state: BillingAccountState) -> Self {
        Self {
            account_id: state.account_id,
            subject_kind: state.subject_kind,
            subject_id: state.subject_id,
            provider: state.provider,
            customer_id: state.customer_id,
            email: state.email,
        }
    }
}

/// Subscription query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_subscriptions")]
pub struct ToolkitSubscriptions {
    #[id("subscription_id")]
    pub subscription_id: String,
    pub account_id: String,
    pub provider: String,
    pub provider_subscription_id: String,
    pub plan: String,
    pub status: String,
    pub current_period_end_ms: Option<i64>,
    pub cancel_at_period_end: bool,
}

impl AuthorizedReadModel for ToolkitSubscriptions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<SubscriptionState> for ToolkitSubscriptions {
    fn from(state: SubscriptionState) -> Self {
        Self {
            subscription_id: state.subscription_id,
            account_id: state.account_id,
            provider: state.provider,
            provider_subscription_id: state.provider_subscription_id,
            plan: state.plan,
            status: state.status,
            current_period_end_ms: state.current_period_end_ms,
            cancel_at_period_end: state.cancel_at_period_end,
        }
    }
}

/// Processed billing webhook receipt query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_billing_webhook_receipts")]
pub struct ToolkitBillingWebhookReceipts {
    #[id("receipt_id")]
    pub receipt_id: String,
    pub provider: String,
    pub event_id: String,
    pub event_kind: String,
    pub processed_at_ms: i64,
}

impl AuthorizedReadModel for ToolkitBillingWebhookReceipts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant("admin", read().all_columns())
    }
}

impl From<BillingWebhookReceiptState> for ToolkitBillingWebhookReceipts {
    fn from(state: BillingWebhookReceiptState) -> Self {
        Self {
            receipt_id: state.receipt_id,
            provider: state.provider,
            event_id: state.event_id,
            event_kind: state.event_kind,
            processed_at_ms: state.processed_at_ms,
        }
    }
}

/// Board / space query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_boards")]
pub struct ToolkitBoards {
    #[id("board_id")]
    pub board_id: String,
    pub org_id: String,
    pub name: String,
    pub visibility: String,
    pub posting: String,
    pub entitlement_key: Option<String>,
    #[readmodel(jsonb)]
    pub pinned_post_ids: Vec<String>,
    pub archived: bool,
}

impl AuthorizedReadModel for ToolkitBoards {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read().all_columns().rows(col("archived").eq(lit(false))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<BoardState> for ToolkitBoards {
    fn from(state: BoardState) -> Self {
        Self {
            board_id: state.board_id,
            org_id: state.org_id,
            name: state.name,
            visibility: state.visibility,
            posting: state.posting,
            entitlement_key: state.entitlement_key,
            pinned_post_ids: state.pinned_post_ids,
            archived: state.archived,
        }
    }
}

/// Post query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_posts")]
pub struct ToolkitPosts {
    #[id("post_id")]
    pub post_id: String,
    pub board_id: String,
    pub org_id: String,
    pub author_id: String,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub locked: bool,
    pub deleted: bool,
    pub flagged: bool,
    pub flag_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl AuthorizedReadModel for ToolkitPosts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .columns([
                        "post_id",
                        "board_id",
                        "org_id",
                        "author_id",
                        "title",
                        "body",
                        "pinned",
                        "locked",
                        "deleted",
                        "flagged",
                        "created_at_ms",
                        "updated_at_ms",
                    ])
                    .rows(col("deleted").eq(lit(false))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<PostState> for ToolkitPosts {
    fn from(state: PostState) -> Self {
        Self {
            post_id: state.post_id,
            board_id: state.board_id,
            org_id: state.org_id,
            author_id: state.author_id,
            title: state.title,
            body: state.body,
            pinned: state.pinned,
            locked: state.locked,
            deleted: state.deleted,
            flagged: state.flagged,
            flag_reason: state.flag_reason,
            created_at_ms: state.created_at_ms,
            updated_at_ms: state.updated_at_ms,
        }
    }
}

/// Comment query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_comments")]
pub struct ToolkitComments {
    #[id("comment_id")]
    pub comment_id: String,
    pub post_id: String,
    pub board_id: String,
    pub org_id: String,
    pub author_id: String,
    pub parent_comment_id: Option<String>,
    pub body: String,
    pub deleted: bool,
    pub flagged: bool,
    pub flag_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl AuthorizedReadModel for ToolkitComments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .columns([
                        "comment_id",
                        "post_id",
                        "board_id",
                        "org_id",
                        "author_id",
                        "parent_comment_id",
                        "body",
                        "deleted",
                        "flagged",
                        "created_at_ms",
                        "updated_at_ms",
                    ])
                    .rows(col("deleted").eq(lit(false))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CommentState> for ToolkitComments {
    fn from(state: CommentState) -> Self {
        Self {
            comment_id: state.comment_id,
            post_id: state.post_id,
            board_id: state.board_id,
            org_id: state.org_id,
            author_id: state.author_id,
            parent_comment_id: state.parent_comment_id,
            body: state.body,
            deleted: state.deleted,
            flagged: state.flagged,
            flag_reason: state.flag_reason,
            created_at_ms: state.created_at_ms,
            updated_at_ms: state.updated_at_ms,
        }
    }
}

/// Reaction query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_reactions")]
pub struct ToolkitReactions {
    #[id("reaction_id")]
    pub reaction_id: String,
    pub principal_id: String,
    pub target_kind: String,
    pub target_id: String,
    pub emoji: String,
    pub active: bool,
}

impl AuthorizedReadModel for ToolkitReactions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ReactionState> for ToolkitReactions {
    fn from(state: ReactionState) -> Self {
        Self {
            reaction_id: state.reaction_id,
            principal_id: state.principal_id,
            target_kind: state.target_kind,
            target_id: state.target_id,
            emoji: state.emoji,
            active: state.active,
        }
    }
}

/// Community event query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_community_events")]
pub struct ToolkitCommunityEvents {
    #[id("event_id")]
    pub event_id: String,
    pub org_id: String,
    pub board_id: Option<String>,
    pub title: String,
    pub description: String,
    pub starts_at_ms: i64,
    pub ends_at_ms: i64,
    pub capacity: Option<u32>,
    pub status: String,
    #[readmodel(jsonb)]
    pub rsvps: Value,
}

impl AuthorizedReadModel for ToolkitCommunityEvents {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CommunityEventState> for ToolkitCommunityEvents {
    fn from(state: CommunityEventState) -> Self {
        Self {
            event_id: state.event_id,
            org_id: state.org_id,
            board_id: state.board_id,
            title: state.title,
            description: state.description,
            starts_at_ms: state.starts_at_ms,
            ends_at_ms: state.ends_at_ms,
            capacity: state.capacity,
            status: state.status,
            rsvps: serde_json::to_value(state.rsvps).unwrap_or(Value::Array(vec![])),
        }
    }
}

/// Course catalog query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_courses")]
pub struct ToolkitCourses {
    #[id("course_id")]
    pub course_id: String,
    pub org_id: String,
    pub title: String,
    pub description: String,
    pub status: String,
    pub required_entitlement: Option<String>,
    pub min_member_level: Option<u32>,
    pub sequential: bool,
    /// Lesson metadata without `content_ref`. Users read this catalog.
    #[readmodel(jsonb)]
    pub catalog: Value,
    /// Full modules including `content_ref`. Hidden from the `user` role.
    #[readmodel(jsonb)]
    pub modules: Value,
}

impl AuthorizedReadModel for ToolkitCourses {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .columns([
                        "course_id",
                        "org_id",
                        "title",
                        "description",
                        "status",
                        "required_entitlement",
                        "min_member_level",
                        "sequential",
                        "catalog",
                    ])
                    .rows(col("status").eq(lit("published"))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CourseState> for ToolkitCourses {
    fn from(state: CourseState) -> Self {
        Self {
            course_id: state.course_id,
            org_id: state.org_id,
            title: state.title,
            description: state.description,
            status: state.status,
            required_entitlement: state.required_entitlement,
            min_member_level: state.min_member_level,
            sequential: state.sequential,
            catalog: serde_json::to_value(crate::courses::public_catalog_from_modules(
                &state.modules,
            ))
            .unwrap_or(Value::Array(vec![])),
            modules: serde_json::to_value(state.modules).unwrap_or(Value::Array(vec![])),
        }
    }
}

/// Enrollment query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_enrollments")]
pub struct ToolkitEnrollments {
    #[id("enrollment_id")]
    pub enrollment_id: String,
    pub course_id: String,
    pub org_id: String,
    pub principal_id: String,
    pub status: String,
    pub enrolled_at_ms: i64,
    pub percent_complete: u8,
    pub quizzes_passed: bool,
    #[readmodel(jsonb)]
    pub completed_lesson_ids: Vec<String>,
}

impl AuthorizedReadModel for ToolkitEnrollments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<EnrollmentState> for ToolkitEnrollments {
    fn from(state: EnrollmentState) -> Self {
        Self {
            enrollment_id: state.enrollment_id,
            course_id: state.course_id,
            org_id: state.org_id,
            principal_id: state.principal_id,
            status: state.status,
            enrolled_at_ms: state.enrolled_at_ms,
            percent_complete: state.percent_complete,
            quizzes_passed: state.quizzes_passed,
            completed_lesson_ids: state.completed_lesson_ids,
        }
    }
}

/// Lesson progress query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_lesson_progress")]
pub struct ToolkitLessonProgress {
    #[id("progress_id")]
    pub progress_id: String,
    pub enrollment_id: String,
    pub course_id: String,
    pub lesson_id: String,
    pub principal_id: String,
    pub status: String,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub quiz_score: Option<u8>,
    pub quiz_passed: bool,
}

impl AuthorizedReadModel for ToolkitLessonProgress {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<LessonProgressState> for ToolkitLessonProgress {
    fn from(state: LessonProgressState) -> Self {
        Self {
            progress_id: state.progress_id,
            enrollment_id: state.enrollment_id,
            course_id: state.course_id,
            lesson_id: state.lesson_id,
            principal_id: state.principal_id,
            status: state.status,
            started_at_ms: state.started_at_ms,
            completed_at_ms: state.completed_at_ms,
            quiz_score: state.quiz_score,
            quiz_passed: state.quiz_passed,
        }
    }
}

/// Certificate query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_certificates")]
pub struct ToolkitCertificates {
    #[id("certificate_id")]
    pub certificate_id: String,
    pub course_id: String,
    pub enrollment_id: String,
    pub principal_id: String,
    pub verification_code: String,
    pub issued_at_ms: i64,
    pub revoked: bool,
}

impl AuthorizedReadModel for ToolkitCertificates {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("principal_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<CertificateState> for ToolkitCertificates {
    fn from(state: CertificateState) -> Self {
        Self {
            certificate_id: state.certificate_id,
            course_id: state.course_id,
            enrollment_id: state.enrollment_id,
            principal_id: state.principal_id,
            verification_code: state.verification_code,
            issued_at_ms: state.issued_at_ms,
            revoked: state.revoked,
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

    #[test]
    fn enrollments_are_scoped_to_the_principal() {
        let permissions = ToolkitEnrollments::permissions().by_role();
        assert!(permissions.contains_key("user"));
        assert!(permissions.contains_key("admin"));
        assert!(ToolkitCertificates::permissions()
            .by_role()
            .contains_key("user"));
    }

    #[test]
    fn course_catalog_omits_content_refs() {
        let course = crate::courses::CourseState {
            course_id: "c1".into(),
            org_id: "org-1".into(),
            title: "Onboarding".into(),
            description: String::new(),
            status: "published".into(),
            required_entitlement: Some("pro".into()),
            min_member_level: Some(1),
            sequential: true,
            modules: vec![crate::courses::CourseModule {
                module_id: "m1".into(),
                title: "Week 1".into(),
                drip_delay_days: Some(2),
                lessons: vec![crate::courses::Lesson {
                    lesson_id: "l1".into(),
                    title: "Intro".into(),
                    kind: crate::courses::LessonKind::Text,
                    content_ref: "secret:intro".into(),
                    drip_delay_days: None,
                    required: true,
                    quiz_pass_percent: None,
                }],
            }],
        };
        let row = ToolkitCourses::from(course);
        let catalog = row.catalog.to_string();
        assert!(!catalog.contains("secret:intro"));
        assert!(!catalog.contains("content_ref"));
        assert!(row.modules.to_string().contains("secret:intro"));
        assert!(ToolkitCourses::permissions().by_role().contains_key("user"));
        assert!(ToolkitPosts::permissions()
            .by_role()
            .contains_key("moderator"));
        assert!(ToolkitComments::permissions()
            .by_role()
            .contains_key("moderator"));
    }
}
