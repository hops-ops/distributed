//! Outbox-backed multi-channel notifications.
//!
//! A [`Notification`] is queued on its own stream. Callers stage a
//! [`dispatch_outbox_message`] so the bus delivers `toolkit.notification.dispatch`.
//! [`dispatch`] renders a template, honours [`NotificationPreference`], and
//! hands the message to a [`NotificationTransport`]. Local development and
//! tests use [`DevInboxTransport`] so rendered mail, push, SMS, and in-app
//! messages can be inspected without provider API keys.

mod dispatch;
mod notification;
mod preference;
mod template;
mod transport;

pub use dispatch::{
    dispatch, dispatch_outbox_message, mount_notification_dispatch, DispatchRequest,
    DispatchRuntime, DISPATCH_COMMAND,
};
pub use notification::{
    Channel, DeliveryStatus, Notification, NotificationDeliveredDomainEvent,
    NotificationFailedDomainEvent, NotificationQueuedDomainEvent, NotificationReadDomainEvent,
    NotificationSentDomainEvent, NotificationState, QueueNotification,
};
pub use preference::{
    NotificationPreference, NotificationPreferenceSetDomainEvent, NotificationPreferenceState,
};
pub use template::{render_template, NotificationTemplate, RenderedNotification};
pub use transport::{
    DevInbox, DevInboxTransport, InboxMessage, NotificationTransport, TransportReceipt,
};
