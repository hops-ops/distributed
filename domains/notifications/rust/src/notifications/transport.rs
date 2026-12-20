//! Pluggable notification transports and the in-memory development inbox.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::notification::Channel;
use super::template::RenderedNotification;
use crate::error::{ToolkitError, ToolkitResult};

/// Receipt returned by a transport after a send attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportReceipt {
    pub provider_id: String,
    pub delivered: bool,
}

/// Sends a rendered notification on one channel.
pub trait NotificationTransport: Send + Sync {
    fn send(&self, message: &RenderedNotification) -> ToolkitResult<TransportReceipt>;
}

/// One captured development-inbox message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxMessage {
    pub receipt: TransportReceipt,
    pub message: RenderedNotification,
}

/// Shared in-memory preview store for local development and tests.
#[derive(Clone, Default)]
pub struct DevInbox {
    messages: Arc<Mutex<Vec<InboxMessage>>>,
}

impl DevInbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn messages(&self) -> ToolkitResult<Vec<InboxMessage>> {
        self.messages
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| ToolkitError::rejected("dev inbox lock poisoned"))
    }

    pub fn messages_for(&self, principal_id: &str) -> ToolkitResult<Vec<InboxMessage>> {
        Ok(self
            .messages()?
            .into_iter()
            .filter(|entry| entry.message.principal_id == principal_id)
            .collect())
    }

    pub fn clear(&self) -> ToolkitResult<()> {
        self.messages
            .lock()
            .map(|mut guard| guard.clear())
            .map_err(|_| ToolkitError::rejected("dev inbox lock poisoned"))
    }

    fn push(&self, entry: InboxMessage) -> ToolkitResult<()> {
        self.messages
            .lock()
            .map(|mut guard| guard.push(entry))
            .map_err(|_| ToolkitError::rejected("dev inbox lock poisoned"))
    }
}

/// Transport that records rendered messages in a [`DevInbox`].
#[derive(Clone, Default)]
pub struct DevInboxTransport {
    inbox: DevInbox,
}

impl DevInboxTransport {
    pub fn new(inbox: DevInbox) -> Self {
        Self { inbox }
    }

    pub fn inbox(&self) -> &DevInbox {
        &self.inbox
    }
}

impl NotificationTransport for DevInboxTransport {
    fn send(&self, message: &RenderedNotification) -> ToolkitResult<TransportReceipt> {
        if let Some(existing) = self
            .inbox
            .messages()?
            .into_iter()
            .find(|entry| entry.message.notification_id == message.notification_id)
        {
            return Ok(existing.receipt);
        }
        let receipt = TransportReceipt {
            provider_id: format!(
                "dev-{}-{}",
                channel_label(message.channel),
                message.notification_id
            ),
            delivered: true,
        };
        self.inbox.push(InboxMessage {
            receipt: receipt.clone(),
            message: message.clone(),
        })?;
        Ok(receipt)
    }
}

fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::Email => "email",
        Channel::Push => "push",
        Channel::Sms => "sms",
        Channel::InApp => "in_app",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_inbox_captures_rendered_messages() {
        let inbox = DevInbox::new();
        let transport = DevInboxTransport::new(inbox.clone());
        let message = RenderedNotification {
            notification_id: "n1".into(),
            principal_id: "alice".into(),
            category: "billing".into(),
            channel: Channel::Email,
            destination: "ada@example.com".into(),
            subject: "Receipt".into(),
            body: "Thanks".into(),
        };
        let receipt = transport.send(&message).unwrap();
        assert!(receipt.delivered);
        let stored = inbox.messages_for("alice").unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].message.subject, "Receipt");
        inbox.clear().unwrap();
        assert!(inbox.messages().unwrap().is_empty());
    }
}
