//! HTTP rate-limit response headers.

use axum::http::{HeaderMap, HeaderName, HeaderValue};

use super::RateLimitDecision;

const RETRY_AFTER: HeaderName = HeaderName::from_static("retry-after");
const LIMIT: HeaderName = HeaderName::from_static("ratelimit-limit");
const REMAINING: HeaderName = HeaderName::from_static("ratelimit-remaining");
const RESET: HeaderName = HeaderName::from_static("ratelimit-reset");

/// Write `RateLimit-*` headers, and `Retry-After` when the request was refused.
pub fn apply_rate_limit_headers(headers: &mut HeaderMap, decision: &RateLimitDecision) {
    insert_u64(headers, LIMIT, u64::from(decision.limit));
    insert_u64(headers, REMAINING, u64::from(decision.remaining));
    if !decision.allowed {
        let retry_after = decision.retry_after_secs();
        insert_u64(headers, RESET, retry_after);
        insert_u64(headers, RETRY_AFTER, retry_after);
    }
}

fn insert_u64(headers: &mut HeaderMap, name: HeaderName, value: u64) {
    if let Ok(value) = HeaderValue::from_str(&value.to_string()) {
        headers.insert(name, value);
    }
}
