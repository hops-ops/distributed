//! Opt-in product analytics for command dispatch and committed domain events.
//!
//! Enable the `analytics` feature, start an [`AnalyticsClient`] with a sink,
//! and attach the client to a [`crate::microsvc::Service`] with
//! [`crate::microsvc::Service::with_analytics`], or to a native
//! [`crate::microsvc::cell_host::AggregateCell`] with
//! [`crate::microsvc::cell_host::AggregateCell::with_analytics`]. Every typed
//! command that reaches [`crate::microsvc::Service::dispatch_causal`] — HTTP,
//! GraphQL, gRPC, the bus, and in-process callers — then records an
//! [`AnalyticsEvent`] without changing handler code.
//!
//! Capture never blocks or fails a command. Events enter a bounded queue; a
//! background task batches them to an [`AnalyticsSink`]. A full queue or a
//! down sink increments [`AnalyticsClient::dropped`] and logs a warning.
//!
//! See the [analytics guide](https://github.com/hops-ops/distributed/blob/main/docs/guides/analytics.md).

mod client;
mod config;
mod event;
mod filter;
mod forwarder;
mod identity;
mod middleware;
mod properties;
mod redact;
mod sink;
mod time;

#[cfg(test)]
mod tests;

pub use client::AnalyticsClient;
pub use config::AnalyticsConfig;
pub use event::{AnalyticsEvent, AnalyticsSource};
pub use forwarder::{AnalyticsBusForwarder, EventMapping, ForwarderConfigError};
pub use middleware::{AnalyticsCommandMiddleware, CommandCapture};
pub use sink::{
    AnalyticsSink, AnalyticsSinkError, InMemoryAnalyticsSink, PostHogSink, WebhookAnalyticsSink,
};

/// Default field names stripped from analytics properties.
pub const DEFAULT_REDACT_KEYS: &[&str] = &[
    "password",
    "token",
    "secret",
    "api_key",
    "apikey",
    "authorization",
    "email",
    "ssn",
    "credit_card",
    "creditcard",
];
