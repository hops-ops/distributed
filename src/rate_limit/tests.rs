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
        "alice|k-1|203.0.113.9|todo.create"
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
