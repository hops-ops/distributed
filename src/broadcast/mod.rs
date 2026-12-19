//! WebSocket and Server-Sent Events broadcaster for general web apps.
//!
//! [`BroadcastHub`] fans events out to local subscribers. [`router`] mounts
//! Axum WebSocket and SSE endpoints that authorize each subscribe against
//! the request [`Session`](crate::microsvc::Session). The hub is a
//! [`MessageRouter`](crate::bus::MessageRouter): point a bus `subscribe` at
//! it and declarative [`EventRoute`] rules copy matching domain events onto
//! channels.
//!
//! Requires the `broadcast` feature (implies `http`).
//!
//! ```ignore
//! use std::sync::Arc;
//! use distributed::broadcast::{self, BroadcastHub};
//! use distributed::bus::{Bus, BusConsumer, InMemoryBus, RunOptions};
//!
//! let hub = Arc::new(
//!     BroadcastHub::builder()
//!         .route("todo.created", "public:todos")
//!         .route("todo.created", "user:{owner_id}")
//!         .build(),
//! );
//! let app = broadcast::router(Arc::clone(&hub));
//! # let _ = app;
//! ```
//!
//! Channel names:
//!
//! - `public:…` — anyone may subscribe
//! - `user:{id}` — only that [`Session::user_id`](crate::microsvc::Session::user_id)
//! - `org:{id}` — session claim [`ORG_ID_KEY`] must match
//! - `private:…` / `presence:…` — any authenticated session
//! - other names — denied unless a custom [`ChannelAuthorizer`] admits them
//!
//! Presence channels emit `presence.join` / `presence.leave`.
//!
//! **Trust boundary:** identity is taken from HTTP headers. Deploy behind a
//! proxy that strips client-supplied identity headers. See [`Session`](crate::microsvc::Session).

mod authorizer;
mod channel;
mod error;
mod http;
mod hub;
mod protocol;

pub use authorizer::{
    is_authenticated, is_own_org_channel, is_own_user_channel, require_authenticated,
    ChannelAuthorizer, DefaultChannelAuthorizer, ORG_ID_KEY,
};
pub use channel::{interpolate_channel, ChannelKind, ChannelName, MAX_CHANNEL_NAME_LEN};
pub use error::BroadcastError;
pub use http::{router, SSE_PATH, WS_PATH};
pub use hub::{
    BroadcastHub, BroadcastHubBuilder, ConnectionSubscriptions, EventRoute, HistoryReplay,
    PresenceMember, DEFAULT_CHANNEL_CAPACITY, DEFAULT_HISTORY, DEFAULT_MAX_CHANNELS,
    DEFAULT_MAX_SUBSCRIPTIONS,
};
pub use protocol::{rfc3339_utc, BroadcastMessage, ClientFrame, ServerFrame};

#[cfg(test)]
mod tests;
