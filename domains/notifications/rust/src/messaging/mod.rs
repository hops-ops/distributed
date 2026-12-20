//! Notification delivery, preferences, and templates.
//!
//! Delivery stays independently mountable through
//! [`crate::notifications::mount_notification_dispatch`].

pub mod projections;
pub mod read_models;

pub use crate::notifications::{
    mount_notification_dispatch, Notification, NotificationPreference, NotificationTransport,
};
