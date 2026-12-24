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
    /// [`USER_ID_KEY`] (`x-user-id`). A missing value is encoded as missing,
    /// distinct from a present claim whose text is `anonymous`.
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
    /// Key components, encoded so part boundaries and missing claims stay
    /// distinct. Defaults to user id + command.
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
///
/// Each part is length-prefixed, and a missing claim is marked missing, so
/// `("a|b", "c")` and `("a", "b|c")` do not share a bucket and a missing
/// claim does not collide with the literal value `anonymous`.
pub fn extract_rate_limit_key(
    policy: &RateLimitPolicy,
    session: &Session,
    command: &str,
) -> String {
    let default_parts = [KeyPart::UserId, KeyPart::Command];
    let parts = if policy.keys.is_empty() {
        default_parts.as_slice()
    } else {
        policy.keys.as_slice()
    };
    let mut key = String::new();
    for part in parts {
        encode_key_part(&mut key, part, session, command);
    }
    key
}

fn encode_key_part(key: &mut String, part: &KeyPart, session: &Session, command: &str) {
    match part {
        KeyPart::UserId | KeyPart::Principal => {
            push_optional(key, "user", present(session_user_id(session)));
        }
        KeyPart::ApiKey { claim } => {
            push_named_claim(key, "api", claim, present(session.get(claim)));
        }
        KeyPart::Ip { claim } => {
            push_named_claim(key, "ip", claim, present(session.get(claim)));
        }
        KeyPart::Claim { name } => {
            push_named_claim(key, "claim", name, present(session.get(name)));
        }
        KeyPart::Command => {
            push_optional(key, "cmd", present(Some(command)));
        }
    }
}

fn session_user_id(session: &Session) -> Option<&str> {
    session.user_id().or_else(|| session.get(USER_ID_KEY))
}

fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

fn push_named_claim(key: &mut String, tag: &str, claim: &str, value: Option<&str>) {
    push_present(key, tag, claim);
    push_optional(key, "val", value);
}

fn push_optional(key: &mut String, tag: &str, value: Option<&str>) {
    match value {
        Some(value) => push_present(key, tag, value),
        None => {
            key.push_str(tag);
            key.push_str(":m;");
        }
    }
}

fn push_present(key: &mut String, tag: &str, value: &str) {
    key.push_str(tag);
    key.push(':');
    key.push_str(&value.len().to_string());
    key.push(':');
    key.push_str(value);
    key.push(';');
}
