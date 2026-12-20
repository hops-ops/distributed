//! Agenda scheduling and outbound webhooks.

pub mod projections;
pub mod read_models;

pub use crate::agenda::Agenda;
pub use crate::webhooks::WebhookEndpoint;
