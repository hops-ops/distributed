//! Web-app building blocks that sit on [`distributed`] and
//! [`distributed_identity`].
//!
//! Identity, tenancy, and entitlements live in `distributed_identity` so MCP
//! servers and automation workers can depend on that crate alone. This crate
//! adds feature flags, outbound webhooks, moderation reviews, and the
//! agenda.js-style command scheduler.

pub mod agenda;
pub mod entitlements;
pub mod error;
pub mod moderation;
pub mod projections;
pub mod rbac;
pub mod read_models;
pub mod time;
pub mod webhooks;

pub use agenda::Agenda;
pub use distributed_identity as identity;
pub use entitlements::FeatureFlag;
pub use error::ToolkitError;
pub use moderation::ModerationReview;
pub use webhooks::WebhookEndpoint;
