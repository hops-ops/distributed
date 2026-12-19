//! Quota, algorithm, and session key extraction.

use std::time::Duration;

use super::RateLimitError;
use crate::microsvc::{Session, USER_ID_KEY};

/// Session claim a gateway may inject for an API key.
pub const API_KEY_CLAIM: &str = "x-api-key";
/// Session claim a gateway may inject for the client IP.
pub const CLIENT_IP_CLAIM: &str = "x-forwarded-for";

/// Burst plus a sustained window.
///
/// A token bucket holds [`burst`](Self::burst) tokens and refills
/// [`sustained`](Self::sustained) tokens every [`window`](Self::window).
/// A sliding window admits at most [`sustained`](Self::sustained) requests
/// in [`window`](Self::window); [`burst`](Self::burst) is reported as the
/// `RateLimit-Limit` ceiling when it is larger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quota {
    /// Token-bucket capacity, and the advertised limit when it exceeds
    /// `sustained`.
    pub burst: u32,
    /// Tokens (or requests) per [`window`](Self::window).
    pub sustained: u32,
    /// Refill / sliding-window duration.
    pub window: Duration,
}

impl Quota {
    /// A quota of `sustained` requests per `window`, with the same burst.
    pub fn per_window(sustained: u32, window: Duration) -> Self {
        Self {
            burst: sustained,
            sustained,
            window,
        }
    }

    /// Reject a quota that cannot admit anyone.
    pub fn validate(&self) -> Result<(), RateLimitError> {
        if self.burst == 0 || self.sustained == 0 {
            return Err(RateLimitError::InvalidQuota(
                "rate-limit burst and sustained quota must be positive".into(),
            ));
        }
        if self.window.is_zero() {
            return Err(RateLimitError::InvalidQuota(
                "rate-limit window must be positive".into(),
            ));
        }
        Ok(())
    }

    /// Ceiling advertised on `RateLimit-Limit`.
    pub fn limit(&self, algorithm: RateLimitAlgorithm) -> u32 {
        match algorithm {
            RateLimitAlgorithm::TokenBucket => self.burst,
            RateLimitAlgorithm::SlidingWindow => self.sustained.max(self.burst),
        }
    }
}

/// How quota is counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RateLimitAlgorithm {
    /// Token bucket: burst capacity, sustained refill.
    #[default]
    TokenBucket,
    /// Sliding window of request timestamps.
    SlidingWindow,
}

/// One component of a rate-limit key, read from the [`Session`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyPart {
    /// [`USER_ID_KEY`] (`x-user-id`). Missing values become `anonymous`.
    UserId,
    /// The same identity as [`UserId`](Self::UserId); named for callers that
    /// think in principals rather than user ids.
    Principal,
    /// API key under [`API_KEY_CLAIM`], or a caller-chosen claim.
    ApiKey {
        /// Session claim that holds the key.
        claim: String,
    },
    /// Client IP under [`CLIENT_IP_CLAIM`], or a caller-chosen claim.
    Ip {
        /// Session claim that holds the IP.
        claim: String,
    },
    /// The command or route name passed to the limiter.
    Command,
    /// An arbitrary session claim.
    Claim {
        /// Session claim name.
        name: String,
    },
}

impl KeyPart {
    /// API key under [`API_KEY_CLAIM`].
    pub fn api_key() -> Self {
        Self::ApiKey {
            claim: API_KEY_CLAIM.into(),
        }
    }

    /// Client IP under [`CLIENT_IP_CLAIM`].
    pub fn ip() -> Self {
        Self::Ip {
            claim: CLIENT_IP_CLAIM.into(),
        }
    }
}

/// How keys are built and which quota they share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RateLimitPolicy {
    /// Quota applied to every extracted key.
    pub quota: Quota,
    /// Counting algorithm.
    pub algorithm: RateLimitAlgorithm,
    /// Key components, joined with `|`. Defaults to user id + command.
    pub keys: Vec<KeyPart>,
}

impl RateLimitPolicy {
    /// Per-user, per-command token bucket with `quota`.
    pub fn per_principal(quota: Quota) -> Self {
        Self {
            quota,
            algorithm: RateLimitAlgorithm::TokenBucket,
            keys: vec![KeyPart::UserId, KeyPart::Command],
        }
    }

    /// Use `algorithm` instead of the default token bucket.
    pub fn algorithm(mut self, algorithm: RateLimitAlgorithm) -> Self {
        self.algorithm = algorithm;
        self
    }

    /// Replace the key components.
    pub fn keys(mut self, keys: impl IntoIterator<Item = KeyPart>) -> Self {
        self.keys = keys.into_iter().collect();
        self
    }
}

/// Build the store key for `session` and `command` under `policy`.
pub fn extract_rate_limit_key(
    policy: &RateLimitPolicy,
    session: &Session,
    command: &str,
) -> String {
    let parts = if policy.keys.is_empty() {
        vec![KeyPart::UserId, KeyPart::Command]
    } else {
        policy.keys.clone()
    };
    parts
        .iter()
        .map(|part| key_part_value(part, session, command))
        .collect::<Vec<_>>()
        .join("|")
}

fn key_part_value(part: &KeyPart, session: &Session, command: &str) -> String {
    match part {
        KeyPart::UserId | KeyPart::Principal => session
            .user_id()
            .or_else(|| session.get(USER_ID_KEY))
            .filter(|value| !value.is_empty())
            .unwrap_or("anonymous")
            .to_string(),
        KeyPart::ApiKey { claim } | KeyPart::Ip { claim } | KeyPart::Claim { name: claim } => {
            session
                .get(claim)
                .filter(|value| !value.is_empty())
                .unwrap_or("anonymous")
                .to_string()
        }
        KeyPart::Command => {
            if command.is_empty() {
                "unknown".into()
            } else {
                command.to_string()
            }
        }
    }
}
