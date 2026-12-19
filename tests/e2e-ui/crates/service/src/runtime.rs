//! Process-wide runtime policy for the e2e-ui service: command quotas and
//! the read-model cache the projections commit through.

use std::time::Duration;

use distributed::microsvc::Stores;
use distributed::rate_limit::{InMemoryRateLimiter, Quota, RateLimitPolicy};
use distributed::read_model::{CacheConfig, CachedReadModelStore, ReadModelCache, ReadModelChange};

fn env_enabled(name: &str) -> bool {
    !matches!(
        std::env::var(name).ok().as_deref().map(str::trim),
        Some("0" | "false" | "FALSE" | "off" | "OFF")
    )
}

/// Rate limiting is on unless `E2E_UI_RATE_LIMIT` is `0`/`false`/`off`.
/// Independent of the read-model cache.
pub fn rate_limit_enabled() -> bool {
    env_enabled("E2E_UI_RATE_LIMIT")
}

/// The read-model cache is on unless `E2E_UI_READ_MODEL_CACHE` is
/// `0`/`false`/`off`. Independent of command rate limiting.
pub fn read_model_cache_enabled() -> bool {
    env_enabled("E2E_UI_READ_MODEL_CACHE")
}

/// Per-user, per-command token bucket. High enough for the playground and
/// the behavioral suite; a dedicated suite case installs a tighter limiter.
pub fn command_rate_limiter() -> InMemoryRateLimiter {
    InMemoryRateLimiter::new(RateLimitPolicy::per_principal(Quota {
        burst: 60,
        sustained: 120,
        window: Duration::from_secs(60),
    }))
}

/// TTL and capacity for the process read-model cache.
pub fn read_model_cache_config() -> CacheConfig {
    if read_model_cache_enabled() {
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 1024,
        }
    } else {
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 0,
        }
    }
}

/// The same SQL stores, with projections and internal loads going through
/// [`CachedReadModelStore`]. GraphQL still reads the SQL pool.
pub fn with_cached_read_models<R, L, S>(
    stores: Stores<R, L, S>,
) -> Stores<R, L, CachedReadModelStore<S>> {
    Stores::new(
        stores.events,
        stores.locks,
        CachedReadModelStore::new(stores.read_models, read_model_cache_config()),
    )
}

/// Drop cached rows when a writer commits outside the wrapper (direct
/// projections commit on the event-store repository). A lagged receiver
/// drops the whole cache so a missed change cannot leave a stale entry.
pub fn spawn_read_model_cache_invalidation(
    cache: ReadModelCache,
    mut changes: tokio::sync::broadcast::Receiver<ReadModelChange>,
) {
    tokio::spawn(async move {
        loop {
            match changes.recv().await {
                Ok(change) => cache.invalidate_change(&change),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => cache.invalidate_all(),
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}
