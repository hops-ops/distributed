//! How a consumer run behaves: when it ends and what it does with failures.
//!
//! These decisions are made by the runner, above the transport. An adapter
//! only receives, acknowledges, and redelivers after a delay.

use std::sync::Arc;
use std::time::Duration;

use super::{DeadLetterSink, FailurePolicy, IdleMember, Shutdown};

/// Default first redelivery delay; it doubles with each delivery.
pub const DEFAULT_RETRY_BACKOFF_BASE: Duration = Duration::from_millis(50);
/// Default ceiling for a redelivery delay.
pub const DEFAULT_RETRY_BACKOFF_MAX: Duration = Duration::from_secs(5);
/// Default number of deliveries after which a still-failing message is given
/// up on.
///
/// With the default backoff (50 ms doubling to 5 s) the first seven retries
/// wait 6.35 s in all and every later one 5 s, so the hundredth and last
/// delivery comes about 7 min 46 s after the first. A dependency that is down for a
/// few minutes (a restart, a failover, a deploy) is retried through without
/// giving anything up; a handler that can never succeed is given up on in
/// minutes instead of blocking its consumer forever. Attempts, not elapsed
/// time, are counted: the backoff is deterministic, so the one number bounds
/// both, and a transport only has to count deliveries.
///
/// An application that would rather wait for a dependency however long it
/// takes sets [`RunOptions::with_max_attempts`]`(u32::MAX)`: at 5 s apart
/// that is longer than any process lives.
pub const DEFAULT_MAX_ATTEMPTS: u32 = 100;
/// Default bound on unsettled deliveries for a multi-lane run.
pub const DEFAULT_LANE_WINDOW: usize = 16;

/// The delay before a failed delivery is redelivered:
/// `base * 2^(attempt - 1)`, capped at `max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryBackoff {
    base: Duration,
    max: Duration,
}

impl RetryBackoff {
    /// Backoff starting at `base` and capped at `max` (at least `base`).
    pub const fn new(base: Duration, max: Duration) -> Self {
        let max = if max.as_nanos() < base.as_nanos() {
            base
        } else {
            max
        };
        Self { base, max }
    }

    /// Redeliver at once. A failing dependency then gets a tight retry loop;
    /// use it only in tests.
    pub fn immediate() -> Self {
        Self::new(Duration::ZERO, Duration::ZERO)
    }

    /// The delay after the `attempt`th delivery (1-based) failed.
    pub fn delay(&self, attempt: u32) -> Duration {
        let doublings = attempt.saturating_sub(1).min(30);
        self.base
            .checked_mul(1u32 << doublings)
            .unwrap_or(self.max)
            .min(self.max)
    }
}

impl Default for RetryBackoff {
    fn default() -> Self {
        Self::new(DEFAULT_RETRY_BACKOFF_BASE, DEFAULT_RETRY_BACKOFF_MAX)
    }
}

/// When a consumer run ends without an error.
#[derive(Clone, Debug)]
pub enum RunUntil {
    /// Keep consuming until the signal is triggered. A quiet source is not a
    /// reason to stop.
    Shutdown(Shutdown),
    /// Return as soon as the source has nothing to deliver. For tests and
    /// one-shot drains.
    Idle,
    /// Return when every consumer of the member's [`IdleGroup`] has nothing
    /// to deliver and none is handling a delivery. For draining several
    /// consumers that publish to each other.
    ///
    /// [`IdleGroup`]: super::IdleGroup
    AllIdle(IdleMember),
}

/// Policy for one consumer run.
#[derive(Clone)]
pub struct RunOptions {
    /// When the run ends.
    pub until: RunUntil,
    /// What happens to a permanent failure.
    pub failure_policy: FailurePolicy,
    /// Spacing of redeliveries.
    pub backoff: RetryBackoff,
    /// Deliveries after which a still-failing message is given up on
    /// (dead-lettered; a projector records it as its terminal failure and
    /// stops). At least 1. [`DEFAULT_MAX_ATTEMPTS`] unless set.
    pub max_attempts: u32,
    /// Where dead letters are stored. A bus fills this with its own sink when
    /// it is `None`; a bare [`run_source`](super::run_source) with no sink ends
    /// the run instead of dead-lettering.
    pub dead_letters: Option<Arc<dyn DeadLetterSink>>,
    /// Maximum received-but-unsettled deliveries when a router runs several
    /// delivery lanes concurrently. Ignored for single-lane routers.
    pub lane_window: usize,
    /// The logical consumer this run belongs to, when it outlives the run.
    ///
    /// A transport that leases a consumer group to one holder at a time
    /// (the SQL buses) presents this id as the holder, so a run that ended
    /// without giving the group back (it failed, or was dropped) is
    /// recognised by the next run of the same consumer, which takes the group
    /// back at once instead of waiting out the lease. Two logical consumers
    /// must use different ids, or they would read the group together; runs of
    /// one consumer must not overlap. [`spawn_service_consumer_loop`] sets one
    /// for its consumer. `None`: every run is a holder of its own.
    ///
    /// [`spawn_service_consumer_loop`]: crate::microsvc::spawn_service_consumer_loop
    pub consumer_id: Option<Arc<str>>,
}

impl Default for RunOptions {
    /// Run until the process ends, retry transient failures
    /// [`DEFAULT_MAX_ATTEMPTS`] times with the default backoff, and
    /// dead-letter permanent failures.
    fn default() -> Self {
        Self {
            until: RunUntil::Shutdown(Shutdown::new()),
            failure_policy: FailurePolicy::default(),
            backoff: RetryBackoff::default(),
            max_attempts: DEFAULT_MAX_ATTEMPTS,
            dead_letters: None,
            lane_window: DEFAULT_LANE_WINDOW,
            consumer_id: None,
        }
    }
}

impl RunOptions {
    /// Run until `shutdown` is triggered.
    pub fn until_shutdown(shutdown: Shutdown) -> Self {
        Self {
            until: RunUntil::Shutdown(shutdown),
            ..Self::default()
        }
    }

    /// Return as soon as the source has nothing to deliver, and redeliver a
    /// failed message at once. For tests and one-shot drains.
    ///
    /// "Nothing to deliver" is the source's to say: a queue or table that is
    /// empty, a log read to its end. A Kafka consumer is idle once it has
    /// joined its group and read every partition assigned to it to its end.
    pub fn until_idle() -> Self {
        Self {
            until: RunUntil::Idle,
            backoff: RetryBackoff::immediate(),
            ..Self::default()
        }
    }

    /// Override the failure policy.
    pub fn with_failure_policy(mut self, policy: FailurePolicy) -> Self {
        self.failure_policy = policy;
        self
    }

    /// Override the redelivery spacing.
    pub fn with_backoff(mut self, backoff: RetryBackoff) -> Self {
        self.backoff = backoff;
        self
    }

    /// Give up on a message once it has been delivered `max_attempts` times
    /// and still fails. Values below 1 are raised to 1; `u32::MAX` retries
    /// for as long as the process runs.
    pub fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.max_attempts = max_attempts.max(1);
        self
    }

    /// Store dead letters in `sink`.
    pub fn with_dead_letters(mut self, sink: Arc<dyn DeadLetterSink>) -> Self {
        self.dead_letters = Some(sink);
        self
    }

    /// Store dead letters in `sink()` unless a sink is already set.
    pub fn or_dead_letters(mut self, sink: impl FnOnce() -> Arc<dyn DeadLetterSink>) -> Self {
        if self.dead_letters.is_none() {
            self.dead_letters = Some(sink());
        }
        self
    }

    /// Bound the received-but-unsettled deliveries of a multi-lane run.
    /// Values below 1 are raised to 1.
    pub fn with_lane_window(mut self, window: usize) -> Self {
        self.lane_window = window.max(1);
        self
    }

    /// Run as the logical consumer `id`: see [`consumer_id`](Self::consumer_id).
    pub fn with_consumer_id(mut self, id: impl Into<Arc<str>>) -> Self {
        self.consumer_id = Some(id.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_from_base_and_stops_at_max() {
        let backoff = RetryBackoff::new(Duration::from_millis(50), Duration::from_millis(300));
        let delays = (1..=5).map(|attempt| backoff.delay(attempt).as_millis());
        assert_eq!(delays.collect::<Vec<_>>(), [50, 100, 200, 300, 300]);
        assert_eq!(backoff.delay(0), Duration::from_millis(50));
        assert_eq!(backoff.delay(u32::MAX), Duration::from_millis(300));
        assert_eq!(RetryBackoff::immediate().delay(9), Duration::ZERO);
        // A max below base is raised to base rather than inverting the range.
        let inverted = RetryBackoff::new(Duration::from_secs(2), Duration::from_secs(1));
        assert_eq!(inverted.delay(4), Duration::from_secs(2));
    }

    #[test]
    fn the_default_run_never_stops_on_its_own_and_gives_up_on_a_retry_in_minutes() {
        let options = RunOptions::default();
        assert!(matches!(&options.until, RunUntil::Shutdown(s) if !s.is_triggered()));
        assert_eq!(options.max_attempts, DEFAULT_MAX_ATTEMPTS);
        // The bound in time: the backoff waited between the deliveries.
        let waited: Duration = (1..DEFAULT_MAX_ATTEMPTS)
            .map(|attempt| options.backoff.delay(attempt))
            .sum();
        assert_eq!(waited, Duration::from_millis(6_350 + 92 * 5_000));
        assert!(
            waited > Duration::from_secs(5 * 60),
            "a short outage is retried through"
        );
        assert!(waited < Duration::from_secs(10 * 60), "{waited:?}");
        assert_eq!(options.failure_policy, FailurePolicy::DeadLetter);
        assert!(options.dead_letters.is_none());
    }

    #[test]
    fn builders_set_what_they_name() {
        let shutdown = Shutdown::new();
        let options = RunOptions::until_shutdown(shutdown.clone())
            .with_max_attempts(0)
            .with_lane_window(0)
            .with_failure_policy(FailurePolicy::Stop);
        shutdown.trigger();
        assert!(matches!(&options.until, RunUntil::Shutdown(s) if s.is_triggered()));
        assert_eq!(options.max_attempts, 1);
        assert_eq!(options.lane_window, 1);
        assert_eq!(options.failure_policy, FailurePolicy::Stop);

        let idle = RunOptions::until_idle();
        assert!(matches!(idle.until, RunUntil::Idle));
        assert_eq!(idle.backoff, RetryBackoff::immediate());

        let first = Arc::new(crate::bus::InMemoryDeadLetters::new());
        let kept = RunOptions::default()
            .with_dead_letters(first.clone())
            .or_dead_letters(|| unreachable!("a sink is already set"));
        assert!(kept.dead_letters.is_some());
        assert!(RunOptions::default()
            .or_dead_letters(|| first)
            .dead_letters
            .is_some());
    }
}
