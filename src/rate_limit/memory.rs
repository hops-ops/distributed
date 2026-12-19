//! In-process token-bucket and sliding-window counters.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use async_trait::async_trait;

use super::{
    RateLimitAlgorithm, RateLimitDecision, RateLimitError, RateLimitPolicy, RateLimitRequest,
    RateLimitStore, RateLimiter, StoreRateLimiter,
};
use crate::clock::Clock;

/// Soft cap on distinct keys held by one in-memory store. When the map is
/// full the oldest-touched key is dropped so a flood of unique principals
/// cannot grow without bound.
const DEFAULT_MAX_KEYS: usize = 16_384;

#[derive(Clone, Debug)]
struct TokenBucket {
    tokens: f64,
    last_refill: SystemTime,
    last_seen: SystemTime,
}

#[derive(Clone, Debug)]
struct SlidingWindow {
    hits: VecDeque<SystemTime>,
    last_seen: SystemTime,
}

#[derive(Clone, Debug)]
enum KeyState {
    TokenBucket(TokenBucket),
    SlidingWindow(SlidingWindow),
}

impl KeyState {
    fn last_seen(&self) -> SystemTime {
        match self {
            Self::TokenBucket(bucket) => bucket.last_seen,
            Self::SlidingWindow(window) => window.last_seen,
        }
    }
}

/// In-memory [`RateLimitStore`].
#[derive(Clone)]
pub struct InMemoryRateLimitStore {
    inner: Arc<Mutex<HashMap<String, KeyState>>>,
    max_keys: usize,
}

impl Default for InMemoryRateLimitStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryRateLimitStore {
    /// An empty store.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            max_keys: DEFAULT_MAX_KEYS,
        }
    }

    fn consume_locked(
        &self,
        key: &str,
        quota: &super::Quota,
        algorithm: RateLimitAlgorithm,
        now: SystemTime,
    ) -> Result<RateLimitDecision, RateLimitError> {
        quota.validate()?;
        let mut map = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if map.len() >= self.max_keys && !map.contains_key(key) {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, state)| state.last_seen())
                .map(|(key, _)| key.clone())
            {
                map.remove(&oldest);
            }
        }
        match algorithm {
            RateLimitAlgorithm::TokenBucket => consume_token_bucket(&mut map, key, quota, now),
            RateLimitAlgorithm::SlidingWindow => consume_sliding_window(&mut map, key, quota, now),
        }
    }
}

#[async_trait]
impl RateLimitStore for InMemoryRateLimitStore {
    async fn consume(
        &self,
        key: &str,
        quota: &super::Quota,
        algorithm: RateLimitAlgorithm,
        now: SystemTime,
    ) -> Result<RateLimitDecision, RateLimitError> {
        self.consume_locked(key, quota, algorithm, now)
    }
}

/// Process-local [`RateLimiter`] with token-bucket or sliding-window counting.
#[derive(Clone)]
pub struct InMemoryRateLimiter {
    inner: StoreRateLimiter<InMemoryRateLimitStore>,
}

impl InMemoryRateLimiter {
    /// A limiter that enforces `policy` with the process clock.
    pub fn new(policy: RateLimitPolicy) -> Self {
        Self {
            inner: StoreRateLimiter::new(InMemoryRateLimitStore::new(), policy),
        }
    }

    /// Drive time from `clock`.
    pub fn with_clock(policy: RateLimitPolicy, clock: Arc<dyn Clock>) -> Self {
        Self {
            inner: StoreRateLimiter::new(InMemoryRateLimitStore::new(), policy).with_clock(clock),
        }
    }

    /// The policy this limiter enforces.
    pub fn policy(&self) -> &RateLimitPolicy {
        self.inner.policy()
    }
}

impl Default for InMemoryRateLimiter {
    fn default() -> Self {
        Self::new(RateLimitPolicy::per_principal(super::Quota::per_window(
            60,
            Duration::from_secs(60),
        )))
    }
}

#[async_trait]
impl RateLimiter for InMemoryRateLimiter {
    async fn check(
        &self,
        request: RateLimitRequest<'_>,
    ) -> Result<RateLimitDecision, RateLimitError> {
        self.inner.check(request).await
    }
}

fn consume_token_bucket(
    map: &mut HashMap<String, KeyState>,
    key: &str,
    quota: &super::Quota,
    now: SystemTime,
) -> Result<RateLimitDecision, RateLimitError> {
    let limit = quota.limit(RateLimitAlgorithm::TokenBucket);
    let refill_per_sec = quota.sustained as f64 / quota.window.as_secs_f64();
    let state = map.entry(key.to_string()).or_insert_with(|| {
        KeyState::TokenBucket(TokenBucket {
            tokens: quota.burst as f64,
            last_refill: now,
            last_seen: now,
        })
    });
    let KeyState::TokenBucket(bucket) = state else {
        *state = KeyState::TokenBucket(TokenBucket {
            tokens: quota.burst as f64,
            last_refill: now,
            last_seen: now,
        });
        return consume_token_bucket(map, key, quota, now);
    };
    bucket.last_seen = now;
    let elapsed = now
        .duration_since(bucket.last_refill)
        .unwrap_or(Duration::ZERO);
    if !elapsed.is_zero() {
        bucket.tokens =
            (bucket.tokens + elapsed.as_secs_f64() * refill_per_sec).min(quota.burst as f64);
        bucket.last_refill = now;
    }
    if bucket.tokens >= 1.0 {
        bucket.tokens -= 1.0;
        let remaining = bucket.tokens.floor() as u32;
        Ok(RateLimitDecision::allow(remaining, limit))
    } else {
        let missing = 1.0 - bucket.tokens;
        let wait_secs = if refill_per_sec > 0.0 {
            missing / refill_per_sec
        } else {
            quota.window.as_secs_f64()
        };
        Ok(RateLimitDecision::deny(
            Duration::from_secs_f64(wait_secs.max(0.001)),
            limit,
        ))
    }
}

fn consume_sliding_window(
    map: &mut HashMap<String, KeyState>,
    key: &str,
    quota: &super::Quota,
    now: SystemTime,
) -> Result<RateLimitDecision, RateLimitError> {
    let limit = quota.limit(RateLimitAlgorithm::SlidingWindow);
    let state = map.entry(key.to_string()).or_insert_with(|| {
        KeyState::SlidingWindow(SlidingWindow {
            hits: VecDeque::new(),
            last_seen: now,
        })
    });
    let KeyState::SlidingWindow(window) = state else {
        *state = KeyState::SlidingWindow(SlidingWindow {
            hits: VecDeque::new(),
            last_seen: now,
        });
        return consume_sliding_window(map, key, quota, now);
    };
    window.last_seen = now;
    while window
        .hits
        .front()
        .is_some_and(|hit| now.duration_since(*hit).unwrap_or(Duration::ZERO) >= quota.window)
    {
        window.hits.pop_front();
    }
    if (window.hits.len() as u32) < quota.sustained {
        window.hits.push_back(now);
        let remaining = quota.sustained.saturating_sub(window.hits.len() as u32);
        Ok(RateLimitDecision::allow(remaining, limit))
    } else {
        let retry_after = window
            .hits
            .front()
            .and_then(|oldest| {
                oldest
                    .checked_add(quota.window)
                    .and_then(|ready| ready.duration_since(now).ok())
            })
            .unwrap_or(quota.window);
        Ok(RateLimitDecision::deny(retry_after, limit))
    }
}
