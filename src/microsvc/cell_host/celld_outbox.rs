//! High-level celld Queue drain lifecycle for aggregate-cell outboxes.

#[cfg(any(target_arch = "wasm32", test))]
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;
#[cfg(any(target_arch = "wasm32", test))]
use std::time::SystemTime;

use worker::Env;
#[cfg(target_arch = "wasm32")]
use worker::{send::SendWrapper, Storage};

#[cfg(any(target_arch = "wasm32", test))]
use super::cell::{AggregateCell, CellBatchCommand, CellWake};
#[cfg(any(target_arch = "wasm32", test))]
use crate::bus::MessagePublisher;
use crate::bus::{CelldQueuePublisher, TransportError};
#[cfg(any(target_arch = "wasm32", test))]
use crate::microsvc::{CausalDispatchError, CausalDispatchResult};
use crate::outbox_worker::OutboxDispatchOutcome;
#[cfg(any(target_arch = "wasm32", test))]
use crate::Aggregate;

/// Conventional celld Queue producer binding for aggregate outboxes.
pub const CELLD_OUTBOX_DEFAULT_BINDING: &str = "OUTBOX";
/// Optional Worker variable overriding the watchdog interval.
pub const CELLD_OUTBOX_DRAIN_INTERVAL_ENV: &str = "OUTBOX_DRAIN_INTERVAL_MS";
/// Default watchdog interval when the Worker variable is absent.
pub const CELLD_OUTBOX_DEFAULT_DRAIN_INTERVAL_MS: u64 = 5_000;
/// Default claim batch sent to celld Queue per drain pass.
pub const CELLD_OUTBOX_DEFAULT_BATCH_SIZE: usize = 100;
/// Default claim lease while a Queue send is in flight.
pub const CELLD_OUTBOX_DEFAULT_LEASE: Duration = Duration::from_secs(30);
/// Default publish-failure ceiling before an outbox row is terminal.
pub const CELLD_OUTBOX_DEFAULT_MAX_ATTEMPTS: u32 = 10_000;

/// Result of attempting the Queue drain after an aggregate-cell commit.
///
/// Once the aggregate state, outbox rows, and watchdog alarm are durable, the
/// command is accepted. Failures after that boundary are reported in
/// [`Self::deferred`] while the alarm owns retry. They must not be turned back
/// into a command rejection: the mutation already happened, and a client retry
/// would only create an ambiguous duplicate command.
#[must_use = "inspect deferred drain diagnostics; the command may already be durably accepted"]
#[derive(Debug, Default)]
pub struct CelldOutboxDrainOutcome {
    /// Counts from the immediate drain pass, when one reached the dispatcher.
    pub dispatch: OutboxDispatchOutcome,
    /// Post-commit failures whose recovery is owned by the durable watchdog.
    pub deferred: Vec<TransportError>,
}

/// Result of one Durable Object alarm wake ([`AggregateCell::alarm`]).
///
/// [`AggregateCell::alarm`]: super::AggregateCell
#[must_use = "inspect fired alarms and deferred drain diagnostics"]
#[derive(Debug, Default)]
pub struct CelldAlarmOutcome {
    /// Domain alarms fired, retried or failed by this wake.
    pub schedules: crate::schedule::ScheduleFireReport,
    /// The outbox drain that followed.
    pub drain: CelldOutboxDrainOutcome,
}

impl CelldOutboxDrainOutcome {
    /// Whether the durable watchdog still owns work from this drain attempt.
    pub fn is_deferred(&self) -> bool {
        !self.deferred.is_empty()
    }
}

/// celld Queue binding and drain policy attached to an [`AggregateCell`](super::AggregateCell).
///
/// Domain aggregates remain transport-independent. The infrastructure-facing
/// cell host selects this binding once. A command arms the watchdog just
/// before a commit that writes outbox or alarm rows (never for a replay, a
/// rejection or a commit with neither); draining publishes and deletes
/// leased SQLite rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CelldOutbox {
    binding: String,
    drain_interval: Duration,
    lease: Duration,
    batch_size: usize,
    max_attempts: u32,
}

impl CelldOutbox {
    /// Configure an outbox binding with framework defaults.
    pub fn new(binding: impl Into<String>) -> Result<Self, TransportError> {
        let binding = binding.into();
        if binding.trim().is_empty() {
            return Err(TransportError::permanent(
                "celld outbox Queue binding must not be empty",
            ));
        }
        Ok(Self {
            binding,
            drain_interval: Duration::from_millis(CELLD_OUTBOX_DEFAULT_DRAIN_INTERVAL_MS),
            lease: CELLD_OUTBOX_DEFAULT_LEASE,
            batch_size: CELLD_OUTBOX_DEFAULT_BATCH_SIZE,
            max_attempts: CELLD_OUTBOX_DEFAULT_MAX_ATTEMPTS,
        })
    }

    /// Resolve and validate a Worker Queue binding, applying the optional
    /// `OUTBOX_DRAIN_INTERVAL_MS` watchdog override.
    pub fn from_env(env: &Env, binding: impl Into<String>) -> Result<Self, TransportError> {
        let mut outbox = Self::new(binding)?;
        // Fail during Durable Object assembly rather than on the first command.
        CelldQueuePublisher::from_env(env, &outbox.binding)?;

        if let Ok(value) = env.var(CELLD_OUTBOX_DRAIN_INTERVAL_ENV) {
            let raw = value.to_string();
            let milliseconds = raw.parse::<u64>().map_err(|_| {
                TransportError::permanent(format!(
                    "{CELLD_OUTBOX_DRAIN_INTERVAL_ENV} must be an integer number of milliseconds"
                ))
            })?;
            outbox = outbox.with_drain_interval(Duration::from_millis(milliseconds))?;
        }
        Ok(outbox)
    }

    pub fn with_drain_interval(mut self, interval: Duration) -> Result<Self, TransportError> {
        if interval < Duration::from_secs(1) {
            return Err(TransportError::permanent(
                "celld outbox drain interval must be at least 1000ms",
            ));
        }
        self.drain_interval = interval;
        Ok(self)
    }

    pub fn with_lease(mut self, lease: Duration) -> Result<Self, TransportError> {
        if lease.is_zero() {
            return Err(TransportError::permanent(
                "celld outbox claim lease must be greater than zero",
            ));
        }
        self.lease = lease;
        Ok(self)
    }

    pub fn with_batch_size(mut self, batch_size: usize) -> Result<Self, TransportError> {
        if batch_size == 0 {
            return Err(TransportError::permanent(
                "celld outbox batch size must be greater than zero",
            ));
        }
        self.batch_size = batch_size;
        Ok(self)
    }

    pub fn with_max_attempts(mut self, max_attempts: u32) -> Result<Self, TransportError> {
        if max_attempts == 0 {
            return Err(TransportError::permanent(
                "celld outbox max attempts must be greater than zero",
            ));
        }
        self.max_attempts = max_attempts;
        Ok(self)
    }

    pub fn binding(&self) -> &str {
        &self.binding
    }

    pub fn drain_interval(&self) -> Duration {
        self.drain_interval
    }

    pub fn lease(&self) -> Duration {
        self.lease
    }

    pub fn batch_size(&self) -> usize {
        self.batch_size
    }

    pub fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) async fn drain<A>(
        &self,
        cell: &AggregateCell<A>,
        env: &Env,
        storage: &SendWrapper<Storage>,
        next_alarm: Option<SystemTime>,
    ) -> Result<CelldOutboxDrainOutcome, TransportError>
    where
        A: Aggregate + Send + Sync + 'static,
    {
        self.drain_with(
            cell,
            || CelldQueuePublisher::from_env(env, &self.binding),
            &WorkerAlarm(storage),
            crate::time::now(),
            next_alarm,
        )
        .await
    }

    /// The one Durable Object alarm slot is shared by this watchdog and the
    /// cell's domain alarms. Every write targets the earliest due time, so a
    /// watchdog rearm never postpones a domain alarm and a far domain alarm
    /// never postpones a drain. A slot already set to wake by then (and not
    /// yet due) is left as it is: that wake re-plans, and setting the alarm
    /// is a durable write. Returns `false` (and leaves the slot alone: never
    /// delete an alarm) when neither wants a wake.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) async fn schedule<W: CelldOutboxAlarm>(
        &self,
        alarm: &W,
        now: SystemTime,
        watchdog: bool,
        next_alarm: Option<SystemTime>,
    ) -> Result<bool, TransportError> {
        let watchdog = watchdog.then(|| now + self.drain_interval);
        let target = match (watchdog, next_alarm) {
            (Some(watchdog), Some(domain)) => Some(watchdog.min(domain)),
            (watchdog, domain) => watchdog.or(domain),
        };
        let Some(target) = target else {
            return Ok(false);
        };
        let armed = alarm.get().await?;
        if !armed.is_some_and(|armed| armed > now && armed <= target) {
            alarm.set(target).await?;
        }
        Ok(true)
    }

    /// Dispatch `commands` through `cell`'s command ledger (see
    /// [`AggregateCell::dispatch_idempotent_batch`]). The watchdog is armed
    /// only before a commit that writes outbox or alarm rows, and the slot
    /// is moved earlier afterwards only if one did: a replay, a rejection or
    /// a commit with neither never touches the alarm.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(super) async fn dispatch<A, W>(
        &self,
        cell: &AggregateCell<A>,
        alarm: &W,
        now: SystemTime,
        commands: Vec<CellBatchCommand>,
    ) -> Vec<Result<CausalDispatchResult, CausalDispatchError>>
    where
        A: Aggregate + Send + Sync + 'static,
        W: CelldOutboxAlarm + Sync,
    {
        // Count the command before anything yields. An alarm firing while
        // this command is suspended must keep the next wake scheduled. The
        // count is memory, not a write.
        let _active = match cell.command_activity().enter() {
            Ok(guard) => guard,
            Err(error) => return vec![Err(CausalDispatchError::Internal(error.to_string()))],
        };
        let wake = CommandWake {
            outbox: self,
            cell,
            alarm,
            now,
            armed: AtomicBool::new(false),
        };
        let results = cell.dispatch_commands(commands, Some(&wake)).await;
        if wake.armed.load(Ordering::SeqCst) {
            // A commit may have armed a domain alarm due before the watchdog:
            // move the slot earlier. Failure is only logged: the watchdog
            // armed before the commit still wakes the cell, which re-plans.
            let rescheduled = match cell.next_schedule_due() {
                Ok(next_alarm) => self.schedule(alarm, now, true, next_alarm).await,
                Err(error) => Err(TransportError::retryable(format!(
                    "cell alarm lookup failed after command: {error}"
                ))),
            };
            if let Err(_error) = rescheduled {
                #[cfg(target_arch = "wasm32")]
                worker::console_error!("cell alarm reschedule failed after command: {_error}");
            }
        }
        results
    }

    #[cfg(any(target_arch = "wasm32", test))]
    async fn drain_with<A, P, PF, W>(
        &self,
        cell: &AggregateCell<A>,
        publisher: PF,
        alarm: &W,
        now: SystemTime,
        next_alarm: Option<SystemTime>,
    ) -> Result<CelldOutboxDrainOutcome, TransportError>
    where
        A: Aggregate + Send + Sync + 'static,
        P: MessagePublisher,
        PF: FnOnce() -> Result<P, TransportError>,
        W: CelldOutboxAlarm,
    {
        let pending = has_pending(cell).await?;
        let watchdog = pending || cell.command_activity().is_active();
        // Arm before Queue I/O, including during an alarm invocation. A crash
        // after Queue acceptance but before deletion retries the stable event
        // ID. With no outbox work and no domain alarm, never delete an alarm:
        // doing so can erase a concurrent command's prearmed wake. The last
        // scheduled alarm simply finds no work.
        self.schedule(alarm, now, watchdog, next_alarm).await?;
        if !pending {
            return Ok(CelldOutboxDrainOutcome::default());
        }
        let publisher = match publisher() {
            Ok(publisher) => publisher,
            Err(error) => {
                return Ok(CelldOutboxDrainOutcome {
                    dispatch: OutboxDispatchOutcome::default(),
                    deferred: vec![error],
                })
            }
        };
        let dispatcher = cell.outbox_dispatcher(
            publisher,
            format!("celld-queue:{}", cell.instance_name()),
            self.lease,
            self.max_attempts,
        );
        match dispatcher.dispatch_batch(self.batch_size).await {
            Ok(dispatch) => Ok(CelldOutboxDrainOutcome {
                dispatch,
                deferred: Vec::new(),
            }),
            Err(error) => Ok(CelldOutboxDrainOutcome {
                dispatch: OutboxDispatchOutcome::default(),
                deferred: vec![error],
            }),
        }
    }
}

/// Tracks only currently executing commands, not durable data. The alarm
/// armed before a commit and the pending SQL rows carry recovery across
/// process loss.
#[cfg(any(target_arch = "wasm32", test))]
#[derive(Default)]
pub(super) struct CommandActivity(Arc<AtomicUsize>);

#[cfg(any(target_arch = "wasm32", test))]
impl CommandActivity {
    pub(super) fn enter(&self) -> Result<CommandGuard, TransportError> {
        self.0
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
                count.checked_add(1)
            })
            .map_err(|_| TransportError::retryable("cell command concurrency limit exceeded"))?;
        Ok(CommandGuard(Arc::clone(&self.0)))
    }
    pub(super) fn is_active(&self) -> bool {
        self.0.load(Ordering::SeqCst) != 0
    }
}

#[cfg(any(target_arch = "wasm32", test))]
pub(super) struct CommandGuard(Arc<AtomicUsize>);
#[cfg(any(target_arch = "wasm32", test))]
impl Drop for CommandGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One dispatch's [`CellWake`]: arms the watchdog at most once, before the
/// first commit that writes outbox or alarm rows.
#[cfg(any(target_arch = "wasm32", test))]
struct CommandWake<'a, A, W>
where
    A: Aggregate + Send + Sync + 'static,
{
    outbox: &'a CelldOutbox,
    cell: &'a AggregateCell<A>,
    alarm: &'a W,
    now: SystemTime,
    armed: AtomicBool,
}

#[cfg(any(target_arch = "wasm32", test))]
impl<A, W> CellWake for CommandWake<'_, A, W>
where
    A: Aggregate + Send + Sync + 'static,
    W: CelldOutboxAlarm + Sync,
{
    fn arm(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        // The Durable Object alarm future is not `Send`; a cell runs on one
        // thread, and the command future that awaits this stays on it.
        Box::pin(worker::send::SendFuture::new(async move {
            if self.armed.load(Ordering::SeqCst) {
                return Ok(());
            }
            let next_alarm = self
                .cell
                .next_schedule_due()
                .map_err(|error| format!("cell alarm storage: {error}"))?;
            self.outbox
                .schedule(self.alarm, self.now, true, next_alarm)
                .await
                .map_err(|error| error.to_string())?;
            self.armed.store(true, Ordering::SeqCst);
            Ok(())
        }))
    }
}

#[cfg(any(target_arch = "wasm32", test))]
#[async_trait::async_trait(?Send)]
pub(super) trait CelldOutboxAlarm {
    /// The time the single Durable Object alarm is set to, if any. A read.
    async fn get(&self) -> Result<Option<SystemTime>, TransportError>;
    /// Set the single Durable Object alarm to `at` (a past `at` fires as
    /// soon as possible).
    async fn set(&self, at: SystemTime) -> Result<(), TransportError>;
}

#[cfg(target_arch = "wasm32")]
pub(super) struct WorkerAlarm<'a>(pub &'a SendWrapper<Storage>);
#[cfg(target_arch = "wasm32")]
#[async_trait::async_trait(?Send)]
impl CelldOutboxAlarm for WorkerAlarm<'_> {
    async fn get(&self) -> Result<Option<SystemTime>, TransportError> {
        let armed = self.0.get_alarm().await.map_err(|error| {
            TransportError::retryable(format!("cannot read celld cell alarm: {error}"))
        })?;
        Ok(armed.map(|ms| SystemTime::UNIX_EPOCH + Duration::from_millis(ms.max(0) as u64)))
    }
    async fn set(&self, at: SystemTime) -> Result<(), TransportError> {
        // An offset from the runtime clock now, so the slot holds `at` itself.
        let offset = at
            .duration_since(crate::time::now())
            .unwrap_or(Duration::ZERO);
        self.0.set_alarm(offset).await.map_err(|error| {
            TransportError::retryable(format!("cannot arm celld cell alarm: {error}"))
        })
    }
}

#[cfg(any(target_arch = "wasm32", test))]
async fn has_pending<A>(cell: &AggregateCell<A>) -> Result<bool, TransportError>
where
    A: Aggregate + Send + Sync + 'static,
{
    use crate::outbox::OutboxMessageStatus;
    use crate::outbox_worker::OutboxStore;
    let store = cell.outbox_store();
    for status in [OutboxMessageStatus::Pending, OutboxMessageStatus::InFlight] {
        if !store
            .messages_by_status(status, 1)
            .await
            .map_err(|error| {
                TransportError::retryable(format!("cannot inspect aggregate cell outbox: {error}"))
            })?
            .is_empty()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::entity::{Entity, EventRecord};
    use crate::outbox::{OutboxMessage, OutboxMessageStatus};
    use crate::outbox_worker::{testing::block_on, OutboxStore};
    use std::sync::Mutex;

    #[derive(Default)]
    struct TestAggregate {
        entity: Entity,
    }
    impl Aggregate for TestAggregate {
        type ReplayError = String;
        fn aggregate_type() -> &'static str {
            "celld_outbox_test"
        }
        fn entity(&self) -> &Entity {
            &self.entity
        }
        fn entity_mut(&mut self) -> &mut Entity {
            &mut self.entity
        }
        fn replay_event(&mut self, _: &EventRecord) -> Result<(), String> {
            Err("test aggregate has no replay events".into())
        }
    }
    #[derive(Clone)]
    struct RecordingPublisher {
        log: Arc<Mutex<Vec<&'static str>>>,
        fail: bool,
    }
    impl MessagePublisher for RecordingPublisher {
        async fn publish(&self, _: crate::bus::Message) -> Result<(), TransportError> {
            self.log.lock().unwrap().push("publish");
            if self.fail {
                Err(TransportError::retryable("Queue unavailable"))
            } else {
                Ok(())
            }
        }
    }

    /// The Durable Object alarm slot. Every `set` is a durable write; `get`
    /// is a read. The runtime clears the slot when the alarm runs: `fire`.
    #[derive(Default)]
    pub(in crate::microsvc::cell_host) struct RecordingAlarm {
        pub log: Arc<Mutex<Vec<&'static str>>>,
        /// Each write's target, as an offset from `NOW`.
        pub targets: Mutex<Vec<Duration>>,
        pub slot: Mutex<Option<SystemTime>>,
        pub fail: bool,
    }
    impl RecordingAlarm {
        pub fn writes(&self) -> usize {
            self.targets.lock().unwrap().len()
        }
        pub fn fire(&self) {
            *self.slot.lock().unwrap() = None;
        }
    }
    #[async_trait::async_trait(?Send)]
    impl CelldOutboxAlarm for RecordingAlarm {
        async fn get(&self) -> Result<Option<SystemTime>, TransportError> {
            Ok(*self.slot.lock().unwrap())
        }
        async fn set(&self, at: SystemTime) -> Result<(), TransportError> {
            self.log.lock().unwrap().push("arm");
            if self.fail {
                return Err(TransportError::retryable("alarm unavailable"));
            }
            self.targets
                .lock()
                .unwrap()
                .push(at.duration_since(NOW).unwrap_or(Duration::ZERO));
            *self.slot.lock().unwrap() = Some(at);
            Ok(())
        }
    }
    pub(in crate::microsvc::cell_host) const NOW: SystemTime = SystemTime::UNIX_EPOCH;

    fn cell(pending: bool) -> AggregateCell<TestAggregate> {
        let cell = AggregateCell::new("aggregate-1").unwrap();
        if pending {
            cell.restore_durable_outbox(vec![OutboxMessage::create(
                "evt-1",
                "test.created",
                vec![1],
            )
            .unwrap()])
                .unwrap();
        }
        cell
    }
    fn fixtures() -> (CelldOutbox, RecordingAlarm, RecordingPublisher) {
        let alarm = RecordingAlarm::default();
        let publisher = RecordingPublisher {
            log: alarm.log.clone(),
            fail: false,
        };
        (CelldOutbox::new("OUTBOX").unwrap(), alarm, publisher)
    }

    #[test]
    fn defaults_are_safe_and_conventional() {
        let outbox = CelldOutbox::new(CELLD_OUTBOX_DEFAULT_BINDING).unwrap();
        assert_eq!(outbox.binding(), "OUTBOX");
        assert_eq!(
            outbox.drain_interval(),
            Duration::from_millis(CELLD_OUTBOX_DEFAULT_DRAIN_INTERVAL_MS)
        );
        assert_eq!(outbox.lease(), CELLD_OUTBOX_DEFAULT_LEASE);
        assert_eq!(outbox.batch_size(), CELLD_OUTBOX_DEFAULT_BATCH_SIZE);
        assert_eq!(outbox.max_attempts(), CELLD_OUTBOX_DEFAULT_MAX_ATTEMPTS);
    }
    #[test]
    fn invalid_policy_values_are_rejected() {
        assert!(CelldOutbox::new(" ").is_err());
        let base = CelldOutbox::new("OUTBOX").unwrap();
        assert!(base
            .clone()
            .with_drain_interval(Duration::from_millis(999))
            .is_err());
        assert!(base.clone().with_lease(Duration::ZERO).is_err());
        assert!(base.clone().with_batch_size(0).is_err());
        assert!(base.with_max_attempts(0).is_err());
    }
    #[test]
    fn arms_before_publish_then_deletes_delivered_rows() {
        block_on(async {
            let cell = cell(true);
            let (outbox, alarm, publisher) = fixtures();
            let result = outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .unwrap();
            assert_eq!(result.dispatch.published, 1);
            assert!(!result.is_deferred());
            assert!(cell.durable_outbox().unwrap().is_empty());
            assert_eq!(*alarm.log.lock().unwrap(), ["arm", "publish"]);
            alarm.fire();
            let (_, _, publisher) = fixtures();
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .unwrap()
                .is_deferred());
            assert_eq!(
                alarm.writes(),
                1,
                "an idle wake neither rearms nor deletes another wake"
            );
        });
    }
    #[test]
    fn a_slot_already_due_by_the_target_is_not_written_again() {
        block_on(async {
            let (outbox, alarm, _) = fixtures();
            let interval = outbox.drain_interval();
            // Empty slot: written.
            assert!(outbox.schedule(&alarm, NOW, true, None).await.unwrap());
            assert_eq!(alarm.writes(), 1);
            // Same target, and an earlier one still to come: left alone.
            outbox.schedule(&alarm, NOW, true, None).await.unwrap();
            let later = NOW + Duration::from_secs(1);
            outbox.schedule(&alarm, later, true, None).await.unwrap();
            assert_eq!(alarm.writes(), 1);
            // An earlier target moves it.
            let soon = NOW + Duration::from_millis(250);
            outbox
                .schedule(&alarm, NOW, true, Some(soon))
                .await
                .unwrap();
            assert_eq!(
                *alarm.targets.lock().unwrap(),
                [interval, Duration::from_millis(250)]
            );
            // A slot no longer in the future (the alarm now running) is
            // rewritten: it will not wake the cell again.
            outbox
                .schedule(&alarm, NOW + Duration::from_millis(250), true, None)
                .await
                .unwrap();
            assert_eq!(alarm.writes(), 3);
        });
    }
    #[test]
    fn retryable_publish_keeps_pending_work_and_already_armed_wake() {
        block_on(async {
            let cell = cell(true);
            let (outbox, alarm, mut publisher) = fixtures();
            publisher.fail = true;
            let result = outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .unwrap();
            assert_eq!(result.dispatch.released, 1);
            let rows = cell.durable_outbox().unwrap();
            assert_eq!(rows[0].status, OutboxMessageStatus::Pending);
            assert_eq!(rows[0].attempts, 1);
            assert_eq!(*alarm.log.lock().unwrap(), ["arm", "publish"]);
        });
    }
    #[test]
    fn alarm_keeps_waking_while_a_command_is_suspended_before_commit() {
        block_on(async {
            let cell = cell(false);
            let (outbox, alarm, publisher) = fixtures();
            // A command in flight holds the activity count (memory only).
            let first = cell.command_activity().enter().unwrap();
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher.clone()), &alarm, NOW, None)
                .await
                .unwrap()
                .is_deferred());
            let second = cell.command_activity().enter().unwrap();
            drop(first);
            alarm.fire();
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher.clone()), &alarm, NOW, None)
                .await
                .unwrap()
                .is_deferred());
            assert_eq!(alarm.writes(), 2, "each wake during a command rearms");
            drop(second);
            alarm.fire();
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .unwrap()
                .is_deferred());
            assert_eq!(alarm.writes(), 2);
        });
    }
    #[test]
    fn binding_failure_is_deferred_with_work_and_wake_retained() {
        block_on(async {
            let cell = cell(true);
            let (outbox, alarm, _) = fixtures();
            let result = outbox
                .drain_with(
                    &cell,
                    || Err::<RecordingPublisher, _>(TransportError::permanent("missing Queue")),
                    &alarm,
                    NOW,
                    None,
                )
                .await
                .unwrap();
            assert_eq!(result.deferred.len(), 1);
            assert_eq!(cell.durable_outbox().unwrap().len(), 1);
            assert_eq!(*alarm.log.lock().unwrap(), ["arm"]);
        });
    }
    #[test]
    fn alarm_failure_prevents_egress_without_losing_committed_rows() {
        block_on(async {
            let cell = cell(true);
            let (outbox, mut alarm, publisher) = fixtures();
            alarm.fail = true;
            assert!(outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .is_err());
            assert_eq!(cell.durable_outbox().unwrap().len(), 1);
            assert_eq!(*alarm.log.lock().unwrap(), ["arm"]);
        });
    }
    #[test]
    fn live_claim_rearms_without_publishing_until_lease_expires() {
        block_on(async {
            let cell = cell(true);
            let (outbox, alarm, publisher) = fixtures();
            cell.outbox_store()
                .claim(crate::outbox_worker::ClaimOutboxMessages::new(
                    "busy",
                    1,
                    Duration::from_secs(60),
                ))
                .await
                .unwrap();
            let result = outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .unwrap();
            assert_eq!(result.dispatch.published, 0);
            assert_eq!(*alarm.log.lock().unwrap(), ["arm"]);
            assert_eq!(
                cell.durable_outbox().unwrap()[0].status,
                OutboxMessageStatus::InFlight
            );
        });
    }

    #[test]
    fn domain_alarm_earlier_than_watchdog_wins_the_slot() {
        block_on(async {
            let cell = cell(true);
            let (outbox, alarm, publisher) = fixtures();
            let soon = NOW + Duration::from_millis(250);
            let result = outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, Some(soon))
                .await
                .unwrap();
            assert_eq!(result.dispatch.published, 1);
            assert_eq!(
                *alarm.targets.lock().unwrap(),
                [Duration::from_millis(250)],
                "a watchdog rearm must never postpone an earlier domain alarm"
            );
        });
    }

    #[test]
    fn watchdog_earlier_than_domain_alarm_keeps_draining() {
        block_on(async {
            let cell = cell(true);
            let (outbox, alarm, publisher) = fixtures();
            let later = NOW + Duration::from_secs(3_600);
            let result = outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, Some(later))
                .await
                .unwrap();
            assert_eq!(result.dispatch.published, 1);
            assert_eq!(
                *alarm.targets.lock().unwrap(),
                [outbox.drain_interval()],
                "a far domain alarm must not starve the outbox watchdog"
            );
        });
    }

    #[test]
    fn idle_cell_arms_only_its_next_domain_alarm() {
        block_on(async {
            let cell = cell(false);
            let (outbox, alarm, publisher) = fixtures();
            let later = NOW + Duration::from_secs(60);
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher.clone()), &alarm, NOW, Some(later))
                .await
                .unwrap()
                .is_deferred());
            assert_eq!(*alarm.targets.lock().unwrap(), [Duration::from_secs(60)]);
            // The next request's drain finds that domain alarm already armed.
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher.clone()), &alarm, NOW, Some(later))
                .await
                .unwrap()
                .is_deferred());
            alarm.fire();
            assert!(!outbox
                .drain_with(&cell, || Ok(publisher), &alarm, NOW, None)
                .await
                .unwrap()
                .is_deferred());
            assert_eq!(
                alarm.writes(),
                1,
                "with no work and no domain alarm the slot is left alone"
            );
        });
    }
}
