//! Outbox staging and transport dispatch for queued notifications.

use distributed::outbox::OutboxMessage;
use serde::{Deserialize, Serialize};

use super::notification::{DeliveryStatus, Notification};
use super::preference::NotificationPreference;
use super::template::NotificationTemplate;
use super::transport::NotificationTransport;
use crate::error::{ToolkitError, ToolkitResult};

/// Command the outbox worker delivers after a notification is queued.
pub const DISPATCH_COMMAND: &str = "toolkit.notification.dispatch";

/// Payload staged on the outbox for [`DISPATCH_COMMAND`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchRequest {
    pub notification_id: String,
}

/// Stage a dispatch command for a queued notification.
pub fn dispatch_outbox_message(notification: &Notification) -> ToolkitResult<OutboxMessage> {
    if !notification.is_created() {
        return Err(ToolkitError::rejected("notification not found"));
    }
    if notification.status != DeliveryStatus::Queued {
        return Err(ToolkitError::rejected(
            "only queued notifications can be staged on the outbox",
        ));
    }
    let payload = serde_json::to_vec(&DispatchRequest {
        notification_id: notification.notification_id.clone(),
    })
    .map_err(|error| ToolkitError::rejected(error.to_string()))?;
    OutboxMessage::create_to(
        format!("{}:dispatch", notification.notification_id),
        DISPATCH_COMMAND,
        DISPATCH_COMMAND,
        payload,
    )
    .map_err(|error| ToolkitError::rejected(error.to_string()))
}

/// Render, apply preferences, send, and record delivery on the aggregate.
pub fn dispatch(
    notification: &mut Notification,
    preference: Option<&NotificationPreference>,
    templates: &[NotificationTemplate],
    transport: &dyn NotificationTransport,
    now_ms: i64,
) -> ToolkitResult<()> {
    if !notification.is_created() {
        return Err(ToolkitError::rejected("notification not found"));
    }
    if notification.status != DeliveryStatus::Queued {
        return Ok(());
    }
    let channel = notification
        .channel
        .ok_or_else(|| ToolkitError::rejected("notification channel is missing"))?;
    if preference.is_some_and(|pref| !pref.allows(channel)) {
        notification.mark_failed("channel disabled by preference", now_ms)?;
        return Ok(());
    }
    let template = templates
        .iter()
        .find(|template| template.key == notification.template_key && template.channel == channel)
        .ok_or_else(|| {
            ToolkitError::rejected(format!(
                "no template '{}' for channel {}",
                notification.template_key,
                channel.as_str()
            ))
        })?;
    let rendered = template.render(
        &notification.notification_id,
        &notification.principal_id,
        &notification.category,
        &notification.destination,
        &notification.template_vars,
    )?;
    match transport.send(&rendered) {
        Ok(receipt) => {
            notification.mark_sent(&rendered.subject, &rendered.body, now_ms)?;
            if receipt.delivered {
                notification.mark_delivered(now_ms)?;
            }
            Ok(())
        }
        Err(error) => {
            notification.mark_failed(error.to_string(), now_ms)?;
            Ok(())
        }
    }
}
