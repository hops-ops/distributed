//! GraphQL read models and RBAC for toolkit aggregates.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agenda::AgendaState;
use crate::billing::{BillingAccountState, BillingWebhookReceiptState, SubscriptionState};
use crate::entitlements::FeatureFlagState;
use crate::moderation::ModerationReviewState;
use crate::notifications::{NotificationPreferenceState, NotificationState};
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
