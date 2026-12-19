//! Notification read models and permissions.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::notifications::{NotificationPreferenceState, NotificationState};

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
