//! Per-principal rate limiting for command dispatch.
//!
//! A [`RateLimiter`] decides whether one [`RateLimitRequest`] is inside its
//! [`Quota`]. [`InMemoryRateLimiter`] keeps token-bucket or sliding-window
//! state in process; [`StoreRateLimiter`] delegates the same decision to a
//! [`RateLimitStore`] so a deployment can share counters across processes.
//!
//! [`Service::with_rate_limit`](crate::microsvc::Service::with_rate_limit)
//! checks the limiter in [`Service`](crate::microsvc::Service) dispatch
//! **before** the typed command loads its aggregate or runs its handler.
//! HTTP answers a refusal with `429`, `Retry-After`, and the `RateLimit-*`
//! headers.

mod memory;
mod policy;

#[cfg(feature = "http")]
mod http;

use std::error::Error;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use crate::clock::{Clock, SystemClock};
use crate::microsvc::Session;

pub use memory::{InMemoryRateLimitStore, InMemoryRateLimiter};
pub use policy::{
    extract_rate_limit_key, KeyPart, Quota, RateLimitAlgorithm, RateLimitPolicy, API_KEY_CLAIM,
    CLIENT_IP_CLAIM,
};

#[cfg(feature = "http")]
pub use http::apply_rate_limit_headers;

/// One admission check: the session the transport built, and the command
/// (or route) name the quota is scoped to.
#[derive(Clone, Copy, Debug)]
pub struct RateLimitRequest<'a> {
    /// Session claims the transport handed the command.
    pub session: &'a Session,
    /// Command or route name (`order.create`, `POST /order.create`, …).
    pub command: &'a str,
}

/// Outcome of one [`RateLimiter::check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimitDecision {
    /// Whether the request may proceed.
    pub allowed: bool,
    /// Quota remaining after this decision. `0` when refused.
    pub remaining: u32,
    /// How long the caller should wait before retrying. `None` when allowed.
    pub retry_after: Option<Duration>,
    /// Configured ceiling this decision was measured against (`burst` for a
    /// token bucket, `sustained` for a sliding window).
    pub limit: u32,
}

impl RateLimitDecision {
    /// An allowed decision with `remaining` quota left.
    pub fn allow(remaining: u32, limit: u32) -> Self {
        Self {
            allowed: true,
            remaining,
            retry_after: None,
            limit,
        }
    }

    /// A refused decision. `retry_after` is at least one second so a
    /// `Retry-After` header is never `0`.
    pub fn deny(retry_after: Duration, limit: u32) -> Self {
        Self {
            allowed: false,
            remaining: 0,
            retry_after: Some(retry_after.max(Duration::from_secs(1))),
            limit,
        }
    }

    /// Whole seconds for `Retry-After` / `RateLimit-Reset`.
    pub fn retry_after_secs(&self) -> u64 {
        self.retry_after
            .map(|duration| duration.as_secs().max(1))
            .unwrap_or(0)
    }
}

/// Why a limiter could not decide.
#[derive(Debug)]
pub enum RateLimitError {
    /// The quota itself is unusable (zero burst, empty window, …).
    InvalidQuota(String),
    /// The backing store failed. Dispatch fails closed.
    Store(String),
}

impl fmt::Display for RateLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidQuota(message) | Self::Store(message) => f.write_str(message),
        }
    }
}

impl Error for RateLimitError {}

/// Admission control keyed by a principal extracted from the session.
#[async_trait]
pub trait RateLimiter: Send + Sync {
    /// Consume one unit of quota for `request`, or refuse it.
    async fn check(
        &self,
        request: RateLimitRequest<'_>,
    ) -> Result<RateLimitDecision, RateLimitError>;
}

/// Shared counter store for a [`StoreRateLimiter`].
///
/// Implement this against Redis, SQL, or any other durable map when several
/// processes must share one quota. The in-memory implementation is
/// [`InMemoryRateLimitStore`].
#[async_trait]
pub trait RateLimitStore: Send + Sync {
    /// Consume one unit of `quota` for `key` at `now`.
    async fn consume(
        &self,
        key: &str,
        quota: &Quota,
        algorithm: RateLimitAlgorithm,
        now: std::time::SystemTime,
    ) -> Result<RateLimitDecision, RateLimitError>;
}

/// [`RateLimiter`] that extracts a key from the session and asks a
/// [`RateLimitStore`] to consume quota.
#[derive(Clone)]
pub struct StoreRateLimiter<S> {
    store: S,
    policy: RateLimitPolicy,
    clock: Arc<dyn Clock>,
}

impl<S> StoreRateLimiter<S> {
    /// A limiter over `store` with `policy` and the process clock.
    pub fn new(store: S, policy: RateLimitPolicy) -> Self {
        Self {
            store,
            policy,
            clock: Arc::new(SystemClock),
        }
    }

    /// Drive time from `clock` (tests use [`crate::clock::ManualClock`]).
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The policy this limiter enforces.
    pub fn policy(&self) -> &RateLimitPolicy {
        &self.policy
    }
}

#[async_trait]
impl<S> RateLimiter for StoreRateLimiter<S>
where
    S: RateLimitStore,
{
    async fn check(
        &self,
        request: RateLimitRequest<'_>,
    ) -> Result<RateLimitDecision, RateLimitError> {
        self.policy.quota.validate()?;
        let key = extract_rate_limit_key(&self.policy, request.session, request.command);
        self.store
            .consume(
                &key,
                &self.policy.quota,
                self.policy.algorithm,
                self.clock.now(),
            )
            .await
    }
}

/// Check `limiter` for `session` and `command`. `Ok(decision)` when allowed;
/// `Err(decision)` when the quota is exhausted.
pub async fn enforce(
    limiter: &dyn RateLimiter,
    session: &Session,
    command: &str,
) -> Result<RateLimitDecision, RateLimitDecision> {
    match limiter.check(RateLimitRequest { session, command }).await {
        Ok(decision) if decision.allowed => Ok(decision),
        Ok(decision) => Err(decision),
        Err(_) => Err(RateLimitDecision::deny(Duration::from_secs(1), 0)),
    }
}

#[cfg(test)]
mod tests;
