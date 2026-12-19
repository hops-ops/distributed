use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::*;
use crate::clock::{Clock, ManualClock};
use crate::microsvc::Session;

fn session_for(user: &str) -> Session {
    let mut session = Session::new();
    session.set(crate::microsvc::USER_ID_KEY, user);
    session
}

fn limiter(quota: Quota, clock: ManualClock) -> InMemoryRateLimiter {
    InMemoryRateLimiter::with_clock(
        RateLimitPolicy::per_principal(quota),
        Arc::new(clock) as Arc<dyn Clock>,
    )
}

#[tokio::test]
async fn token_bucket_enforces_burst_and_refills_after_the_window() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH);
    let limiter = limiter(Quota::per_window(2, Duration::from_secs(10)), clock.clone());
    let session = session_for("alice");

    let first = limiter
        .check(RateLimitRequest {
            session: &session,
            command: "todo.create",
        })
        .await
        .unwrap();
    assert!(first.allowed, "{first:?}");
    assert_eq!(first.remaining, 1);

    let second = limiter
        .check(RateLimitRequest {
            session: &session,
            command: "todo.create",
        })
        .await
        .unwrap();
    assert!(second.allowed, "{second:?}");
    assert_eq!(second.remaining, 0);

    let denied = limiter
        .check(RateLimitRequest {
            session: &session,
            command: "todo.create",
        })
        .await
        .unwrap();
    assert!(!denied.allowed, "{denied:?}");
    assert_eq!(denied.remaining, 0);
    assert!(denied.retry_after.is_some());

    clock.advance(Duration::from_secs(10));
    let after = limiter
        .check(RateLimitRequest {
            session: &session,
            command: "todo.create",
        })
        .await
        .unwrap();
    assert!(after.allowed, "window should have refilled: {after:?}");
}

#[tokio::test]
async fn principals_do_not_share_quota() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH);
    let limiter = limiter(Quota::per_window(1, Duration::from_secs(60)), clock);
    let alice = session_for("alice");
    let bob = session_for("bob");

    assert!(
        limiter
            .check(RateLimitRequest {
                session: &alice,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
    assert!(
        !limiter
            .check(RateLimitRequest {
                session: &alice,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
    assert!(
        limiter
            .check(RateLimitRequest {
                session: &bob,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed,
        "bob must have his own bucket"
    );
}

#[tokio::test]
async fn sliding_window_resets_after_the_configured_window() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH);
    let limiter = InMemoryRateLimiter::with_clock(
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(5)))
            .algorithm(RateLimitAlgorithm::SlidingWindow),
        Arc::new(clock.clone()) as Arc<dyn Clock>,
    );
    let session = session_for("alice");
    assert!(
        limiter
            .check(RateLimitRequest {
                session: &session,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
    assert!(
        !limiter
            .check(RateLimitRequest {
                session: &session,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
    clock.advance(Duration::from_secs(5));
    assert!(
        limiter
            .check(RateLimitRequest {
                session: &session,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
}

#[test]
fn key_extraction_covers_user_api_key_ip_and_command() {
    let mut session = Session::new();
    session.set(crate::microsvc::USER_ID_KEY, "alice");
    session.set(API_KEY_CLAIM, "k-1");
    session.set(CLIENT_IP_CLAIM, "203.0.113.9");
    let policy =
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(1))).keys([
            KeyPart::Principal,
            KeyPart::api_key(),
            KeyPart::ip(),
            KeyPart::Command,
        ]);
    assert_eq!(
        extract_rate_limit_key(&policy, &session, "todo.create"),
        "user:5:alice;api:9:x-api-key;val:3:k-1;ip:15:x-forwarded-for;val:11:203.0.113.9;cmd:11:todo.create;"
    );
}

#[test]
fn claim_values_containing_the_separator_do_not_share_a_key() {
    let policy =
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(1))).keys([
            KeyPart::Claim {
                name: "tenant".into(),
            },
            KeyPart::Claim {
                name: "region".into(),
            },
        ]);
    let mut left = Session::new();
    left.set("tenant", "a|b");
    left.set("region", "c");
    let mut right = Session::new();
    right.set("tenant", "a");
    right.set("region", "b|c");
    assert_ne!(
        extract_rate_limit_key(&policy, &left, "todo.create"),
        extract_rate_limit_key(&policy, &right, "todo.create"),
        "claim boundaries must not depend on the characters inside a value"
    );
}

#[test]
fn a_missing_claim_does_not_share_a_key_with_the_literal_anonymous() {
    let policy =
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(1))).keys([
            KeyPart::Claim {
                name: "tenant".into(),
            },
        ]);
    let missing = Session::new();
    let mut literal = Session::new();
    literal.set("tenant", "anonymous");
    assert_ne!(
        extract_rate_limit_key(&policy, &missing, "todo.create"),
        extract_rate_limit_key(&policy, &literal, "todo.create"),
        "a missing claim must not share a bucket with the value anonymous"
    );
}

#[tokio::test]
async fn store_backed_limiter_uses_the_adapter() {
    let store = InMemoryRateLimitStore::new();
    let limiter = StoreRateLimiter::new(
        store,
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(30))),
    );
    let session = session_for("alice");
    assert!(
        limiter
            .check(RateLimitRequest {
                session: &session,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
    assert!(
        !limiter
            .check(RateLimitRequest {
                session: &session,
                command: "todo.create",
            })
            .await
            .unwrap()
            .allowed
    );
}
