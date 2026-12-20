//! Notification aggregate and delivery tracking.

use std::collections::BTreeMap;

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Delivery channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Email,
    Push,
    Sms,
    InApp,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::Push => "push",
            Self::Sms => "sms",
            Self::InApp => "in_app",
        }
    }

    pub fn parse(value: &str) -> ToolkitResult<Self> {
        match value {
            "email" => Ok(Self::Email),
            "push" => Ok(Self::Push),
            "sms" => Ok(Self::Sms),
            "in_app" => Ok(Self::InApp),
            other => Err(ToolkitError::rejected(format!(
                "unknown notification channel '{other}'"
            ))),
        }
    }
}

/// Delivery lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    #[default]
    Queued,
    Sent,
    Delivered,
    Failed,
    Read,
}

impl DeliveryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Failed => "failed",
            Self::Read => "read",
        }
    }
}

/// Input for [`Notification::queue`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueNotification {
    pub notification_id: String,
    pub principal_id: String,
    pub category: String,
    pub channel: Channel,
    pub destination: String,
    pub template_key: String,
    pub template_vars: BTreeMap<String, String>,
    pub queued_at_ms: i64,
}

/// Public notification state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct NotificationState {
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

/// One outbound notification and its delivery status.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "notification_id")]
pub struct Notification {
    #[serde(skip, default)]
    pub entity: Entity,
    pub notification_id: String,
    pub principal_id: String,
    pub category: String,
    pub channel: Option<Channel>,
    pub destination: String,
    pub template_key: String,
    pub template_vars: BTreeMap<String, String>,
    pub status: DeliveryStatus,
    pub rendered_subject: String,
    pub rendered_body: String,
    pub last_error: Option<String>,
    pub provider_id: Option<String>,
    pub queued_at_ms: i64,
    pub sent_at_ms: Option<i64>,
    pub delivered_at_ms: Option<i64>,
    pub read_at_ms: Option<i64>,
}

impl From<&Notification> for NotificationState {
    fn from(notification: &Notification) -> Self {
        Self {
            notification_id: notification.notification_id.clone(),
            principal_id: notification.principal_id.clone(),
            category: notification.category.clone(),
            channel: notification
                .channel
                .map(Channel::as_str)
                .unwrap_or_default()
                .to_string(),
            destination: notification.destination.clone(),
            template_key: notification.template_key.clone(),
            template_vars: serde_json::to_string(&notification.template_vars)
                .unwrap_or_else(|_| "{}".into()),
            status: notification.status.as_str().to_string(),
            rendered_subject: notification.rendered_subject.clone(),
            rendered_body: notification.rendered_body.clone(),
            last_error: notification.last_error.clone(),
            provider_id: notification.provider_id.clone(),
            queued_at_ms: notification.queued_at_ms,
            sent_at_ms: notification.sent_at_ms,
            delivered_at_ms: notification.delivered_at_ms,
            read_at_ms: notification.read_at_ms,
        }
    }
}

impl Notification {
    pub fn is_created(&self) -> bool {
        !self.notification_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "NotificationEvent",
    aggregate_type = "toolkit.notification",
    domain_state = NotificationState,
)]
#[allow(clippy::too_many_arguments)]
impl Notification {
    pub fn queue(&mut self, input: QueueNotification) -> ToolkitResult<()> {
        if self.is_created() {
            if self.notification_id == input.notification_id.trim() {
                return Ok(());
            }
            return Err(ToolkitError::rejected("notification already exists"));
        }
        let notification_id = require_nonempty(&input.notification_id, "notification_id")?;
        let principal_id = require_nonempty(&input.principal_id, "principal_id")?;
        let category = require_nonempty(&input.category, "category")?;
        let destination = require_nonempty(&input.destination, "destination")?;
        let template_key = require_nonempty(&input.template_key, "template_key")?;
        self.record_queued(
            notification_id,
            principal_id,
            category,
            input.channel,
            destination,
            template_key,
            input.template_vars,
            input.queued_at_ms,
        )?;
        Ok(())
    }

    #[event("toolkit.notification.queued", version = 1, domain)]
    fn record_queued(
        &mut self,
        notification_id: String,
        principal_id: String,
        category: String,
        channel: Channel,
        destination: String,
        template_key: String,
        template_vars: BTreeMap<String, String>,
        queued_at_ms: i64,
    ) {
        self.entity.set_id(&notification_id);
        self.notification_id = notification_id;
        self.principal_id = principal_id;
        self.category = category;
        self.channel = Some(channel);
        self.destination = destination;
        self.template_key = template_key;
        self.template_vars = template_vars;
        self.status = DeliveryStatus::Queued;
        self.rendered_subject.clear();
        self.rendered_body.clear();
        self.last_error = None;
        self.queued_at_ms = queued_at_ms;
        self.provider_id = None;
        self.sent_at_ms = None;
        self.delivered_at_ms = None;
        self.read_at_ms = None;
    }

    pub fn mark_sent(
        &mut self,
        subject: impl Into<String>,
        body: impl Into<String>,
        provider_id: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("notification not found"));
        }
        if matches!(
            self.status,
            DeliveryStatus::Sent | DeliveryStatus::Delivered | DeliveryStatus::Read
        ) {
            return Ok(());
        }
        if self.status == DeliveryStatus::Failed {
            return Err(ToolkitError::rejected("failed notification cannot be sent"));
        }
        self.record_sent(subject.into(), body.into(), provider_id.into(), at_ms)?;
        Ok(())
    }

    #[event("toolkit.notification.sent", version = 1, domain)]
    fn record_sent(
        &mut self,
        rendered_subject: String,
        rendered_body: String,
        provider_id: String,
        sent_at_ms: i64,
    ) {
        self.status = DeliveryStatus::Sent;
        self.rendered_subject = rendered_subject;
        self.rendered_body = rendered_body;
        self.provider_id = if provider_id.is_empty() {
            None
        } else {
            Some(provider_id)
        };
        self.sent_at_ms = Some(sent_at_ms);
        self.last_error = None;
    }

    pub fn mark_delivered(&mut self, at_ms: i64) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("notification not found"));
        }
        if matches!(
            self.status,
            DeliveryStatus::Delivered | DeliveryStatus::Read
        ) {
            return Ok(());
        }
        if self.status != DeliveryStatus::Sent {
            return Err(ToolkitError::rejected(
                "notification must be sent before delivery",
            ));
        }
        self.record_delivered(at_ms)?;
        Ok(())
    }

    #[event("toolkit.notification.delivered", version = 1, domain)]
    fn record_delivered(&mut self, delivered_at_ms: i64) {
        self.status = DeliveryStatus::Delivered;
        self.delivered_at_ms = Some(delivered_at_ms);
    }

    pub fn mark_failed(&mut self, error: impl Into<String>, at_ms: i64) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("notification not found"));
        }
        if matches!(
            self.status,
            DeliveryStatus::Delivered | DeliveryStatus::Read
        ) {
            return Err(ToolkitError::rejected("delivered notification cannot fail"));
        }
        if self.status == DeliveryStatus::Failed {
            return Ok(());
        }
        let error = require_nonempty(&error.into(), "error")?;
        self.record_failed(error, at_ms)?;
        Ok(())
    }

    #[event("toolkit.notification.failed", version = 1, domain)]
    fn record_failed(&mut self, error: String, failed_at_ms: i64) {
        self.status = DeliveryStatus::Failed;
        self.last_error = Some(error);
        self.sent_at_ms = self.sent_at_ms.or(Some(failed_at_ms));
    }

    pub fn mark_read(&mut self, at_ms: i64) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("notification not found"));
        }
        if self.channel != Some(Channel::InApp) {
            return Err(ToolkitError::rejected(
                "only in-app notifications can be marked read",
            ));
        }
        if self.status == DeliveryStatus::Read {
            return Ok(());
        }
        if !matches!(
            self.status,
            DeliveryStatus::Sent | DeliveryStatus::Delivered
        ) {
            return Err(ToolkitError::rejected(
                "in-app notification must be sent before it can be read",
            ));
        }
        self.record_read(at_ms)?;
        Ok(())
    }

    #[event("toolkit.notification.read", version = 1, domain)]
    fn record_read(&mut self, read_at_ms: i64) {
        self.status = DeliveryStatus::Read;
        self.read_at_ms = Some(read_at_ms);
        if self.delivered_at_ms.is_none() {
            self.delivered_at_ms = Some(read_at_ms);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queued() -> Notification {
        let mut notification = Notification::default();
        notification
            .queue(QueueNotification {
                notification_id: "n1".into(),
                principal_id: "alice".into(),
                category: "billing".into(),
                channel: Channel::InApp,
                destination: "alice".into(),
                template_key: "invoice.paid".into(),
                template_vars: BTreeMap::new(),
                queued_at_ms: 10,
            })
            .unwrap();
        notification
    }

    #[test]
    fn in_app_lifecycle_reaches_read() {
        let mut notification = queued();
        notification.mark_sent("Hi", "Body", "dev-1", 11).unwrap();
        notification.mark_delivered(12).unwrap();
        notification.mark_read(13).unwrap();
        assert_eq!(notification.status, DeliveryStatus::Read);
        notification.mark_read(14).unwrap();
    }

    #[test]
    fn email_cannot_be_marked_read() {
        let mut notification = Notification::default();
        notification
            .queue(QueueNotification {
                notification_id: "n2".into(),
                principal_id: "alice".into(),
                category: "billing".into(),
                channel: Channel::Email,
                destination: "ada@example.com".into(),
                template_key: "invoice.paid".into(),
                template_vars: BTreeMap::new(),
                queued_at_ms: 10,
            })
            .unwrap();
        notification.mark_sent("Hi", "Body", "dev-2", 11).unwrap();
        assert!(notification.mark_read(12).is_err());
    }
}
