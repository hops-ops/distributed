use std::collections::{HashMap, VecDeque};
use std::future::{poll_fn, Future};
use std::pin::{pin, Pin};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use futures_util::future::{select, Either};
use futures_util::stream::{FuturesUnordered, StreamExt};

use crate::bus::source::{MessageSource, ReceivedMessage};
use crate::bus::{DeadLetter, FailureAction, MessageRouter, RunOptions, RunUntil};
use crate::bus::{Message, MessageKind, TransportError, TransportErrorKind};

/// Consume `source` with `router` until [`RunOptions::until`] says to stop.
///
/// For each delivery the runner dispatches to the router and then settles:
///
/// - success, or a message the router has no handler for: acknowledge;
/// - a retryable failure: redeliver after [`RunOptions::backoff`], or
///   dead-letter once [`RunOptions::max_attempts`] deliveries have failed.
///   For an [ordered](MessageRouter::ordered) router the runner retries the
///   delivery itself, holding it through the backoff, so no later delivery
///   is handled first; its last attempt goes to
///   [`dispatch_final`](MessageRouter::dispatch_final);
/// - a permanent failure, including a delivery the transport could not
///   decode: [`RunOptions::failure_policy`].
///
/// Dead-lettering stores the message in [`RunOptions::dead_letters`] and then
/// acknowledges the delivery. If there is no sink, or the sink fails, the
/// delivery is handed back to the transport and the run ends with an error:
/// a message is never acknowledged without being handled or stored.
///
/// The run returns `Ok(())` when its shutdown signal is triggered (after
/// settling the delivery in hand) or, with [`RunUntil::Idle`], when the source
/// has nothing to deliver ([`RunUntil::AllIdle`]: when its whole group has
/// nothing to deliver). A receive or settle error ends the run with that
/// error; effects already committed make the redelivery safe.
///
/// When the router declares several [delivery lanes](MessageRouter::delivery_lanes)
/// and the source [settles independently](MessageSource::settles_independently),
/// unless the router is [ordered](MessageRouter::ordered), lanes run concurrently while each keeps receive order, and a delivery is
/// settled once every lane that received it has finished. See
/// `docs/consumer-delivery-lanes.md`.
pub async fn run_source<R, S>(
    router: Arc<R>,
    source: S,
    options: RunOptions,
) -> Result<(), TransportError>
where
    R: MessageRouter,
    S: MessageSource,
{
    let until = options.until.clone();
    // An ordered router always runs sequentially: the laned runner hands a
    // failed delivery back to the transport, which may deliver a later one
    // first.
    let laned = router.delivery_lanes() > 1 && !router.ordered();
    let outcome = if laned && source.settles_independently() {
        LaneRun::new(router, source, options).run().await
    } else {
        run_sequential(router, source, options).await
    };
    if let RunUntil::AllIdle(member) = &until {
        member.leave();
    }
    outcome
}

async fn run_sequential<R, S>(
    router: Arc<R>,
    mut source: S,
    options: RunOptions,
) -> Result<(), TransportError>
where
    R: MessageRouter,
    S: MessageSource,
{
    let outcome = receive_sequentially(router.as_ref(), &mut source, &options).await;
    finish(&mut source, outcome).await
}

async fn receive<S: MessageSource>(
    source: &mut S,
    service: Option<&str>,
    transport: &str,
) -> Result<Option<S::Received>, TransportError> {
    #[cfg(not(feature = "metrics"))]
    let _ = (service, transport);
    #[cfg(feature = "metrics")]
    let started = std::time::Instant::now();
    let result = source.recv().await;
    #[cfg(feature = "metrics")]
    {
        let outcome = match &result {
            Ok(Some(_)) => "received",
            Ok(None) => "empty",
            Err(_) => "error",
        };
        crate::metrics::Timing::Receive.observe(
            service,
            &[("transport", transport), ("outcome", outcome)],
            started.elapsed(),
        );
    }
    result
}

async fn receive_sequentially<R, S>(
    router: &R,
    source: &mut S,
    options: &RunOptions,
) -> Result<(), TransportError>
where
    R: MessageRouter,
    S: MessageSource,
{
    let service = router.consumer_group();
    let consumer = consumer_name(router);
    let transport = source.transport_name();

    while let Some(received) = next_delivery(source, &options.until, service, transport).await? {
        #[cfg(feature = "metrics")]
        let _timer = DeliveryTimer::start(service, transport, &received);
        let mut attempt = received.attempts();
        let result = if let Some(error) = received.decode_error() {
            let error = TransportError::new(error.kind(), error.message());
            Err(router.undecodable(received.message(), error))
        } else if !router.handles(received.message().kind, received.message().name()) {
            settle_ignored(service, transport, received).await?;
            continue;
        } else {
            let _dispatching = dispatching(&options.until);
            let message = received.message();
            loop {
                let last = attempt >= options.max_attempts;
                let result = dispatch(router, message, last).await;
                let error = match &result {
                    Err(error)
                        if router.ordered()
                            && !last
                            && error.is_retryable()
                            && !error.should_retain_and_stop() =>
                    {
                        error
                    }
                    _ => break result,
                };
                // An ordered router's delivery is retried here, held, so the
                // transport cannot deliver a later message first.
                let delay = options.backoff.delay(attempt);
                let failed = FailedDelivery {
                    consumer: consumer.as_deref(),
                    subscriber: router.consumer_scope(),
                    received: &received,
                    attempt,
                    error,
                };
                failed.log(FailureAction::Nack, Some(delay));
                let label = metric_message(&received);
                record_transport_failure(
                    service,
                    transport,
                    label.as_deref(),
                    error.kind(),
                    FailureAction::Nack,
                );
                if !hold(delay, &options.until).await {
                    // Shut down while holding it: hand it back untouched.
                    use crate::telemetry::transport_outcome::NACK;
                    let kind = message.kind;
                    settle_and_record(
                        service,
                        transport,
                        label.as_deref(),
                        kind,
                        NACK,
                        NACK,
                        || received.nack(Duration::ZERO),
                    )
                    .await?;
                    return Ok(());
                }
                attempt = attempt.saturating_add(1);
            }
        };
        settle_result(
            service,
            consumer.as_deref(),
            router.consumer_scope(),
            transport,
            options,
            received,
            attempt,
            result,
        )
        .await?;
    }
    Ok(())
}

/// Wait `delay` before retrying a held delivery. `false` when the run's
/// shutdown signal came first. Without a Tokio runtime there is no timer,
/// and the retry is immediate, as the in-memory bus's redelivery is; a zero
/// delay never touches the timer.
async fn hold(delay: Duration, until: &RunUntil) -> bool {
    #[cfg(feature = "runtime-tokio")]
    if !delay.is_zero() {
        let wait = pin!(tokio::time::sleep(delay));
        return match until {
            RunUntil::Shutdown(shutdown) => {
                matches!(select(wait, shutdown.triggered()).await, Either::Left(_))
            }
            RunUntil::Idle | RunUntil::AllIdle(_) => {
                wait.await;
                true
            }
        };
    }
    let _ = delay;
    match until {
        RunUntil::Shutdown(shutdown) => !shutdown.is_triggered(),
        RunUntil::Idle | RunUntil::AllIdle(_) => true,
    }
}

/// The durable consumer `router` runs as: its group, with its scope. A
/// service runs several consumers in one group name, so a dead letter names
/// the consumer, not the service.
fn consumer_name<R: MessageRouter>(router: &R) -> Option<String> {
    router
        .consumer_group()
        .map(|group| crate::bus::topology::scoped_group(group, router))
}

/// End a run: let the source write what it still holds. The run's own error
/// wins over one from finishing.
async fn finish<S: MessageSource>(
    source: &mut S,
    outcome: Result<(), TransportError>,
) -> Result<(), TransportError> {
    let finished = source.finish().await;
    match (outcome, finished) {
        (Err(error), Err(finish_error)) => {
            #[cfg(feature = "failure-logs")]
            crate::failure::Failure::new(
                "transport",
                "finish",
                "transport",
                "stop",
                finish_error.kind().as_str(),
            )
            .emit(None);
            #[cfg(not(feature = "failure-logs"))]
            tracing::warn!(%finish_error, "a source failed to finish after its run failed");
            Err(error)
        }
        (outcome, finished) => outcome.and(finished),
    }
}

/// Give every other future of the task one turn.
///
/// A source may hand a failed delivery straight back (the in-memory bus
/// ignores the redelivery delay, and [`RetryBackoff::immediate`] asks for
/// none), so a consumer that keeps retrying would otherwise never return
/// `Pending`: the consumers run beside it, and the timers that would stop
/// it, would never be polled again.
///
/// [`RetryBackoff::immediate`]: crate::bus::RetryBackoff::immediate
async fn yield_now() {
    let mut yielded = false;
    poll_fn(|cx| {
        if yielded {
            return Poll::Ready(());
        }
        yielded = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await
}

/// Mark a dispatch for the run's [`IdleGroup`](crate::bus::IdleGroup), if it
/// has one.
fn dispatching(until: &RunUntil) -> Option<crate::bus::idle::Dispatching> {
    match until {
        RunUntil::AllIdle(member) => Some(member.dispatching()),
        RunUntil::Idle | RunUntil::Shutdown(_) => None,
    }
}

/// The next delivery, or `None` when the run should end.
///
/// Yields first, so a run returns to its executor at least once per delivery
/// whatever the source does.
async fn next_delivery<S: MessageSource>(
    source: &mut S,
    until: &RunUntil,
    service: Option<&str>,
    transport: &str,
) -> Result<Option<S::Received>, TransportError> {
    yield_now().await;
    let recv_error = |error: TransportError| {
        #[cfg(feature = "failure-logs")]
        crate::failure::Failure::new(
            "transport",
            "receive",
            "transport",
            "stop",
            error.kind().as_str(),
        )
        .emit(service);
        record_transport_failure(
            service,
            transport,
            None,
            error.kind(),
            crate::telemetry::failure_action::RECV_ERROR,
        );
        error
    };
    let shutdown = match until {
        RunUntil::Idle => {
            return receive(source, service, transport)
                .await
                .map_err(recv_error)
        }
        RunUntil::AllIdle(member) => loop {
            let activity = member.activity();
            if let Some(received) = receive(source, service, transport)
                .await
                .map_err(recv_error)?
            {
                return Ok(Some(received));
            }
            if member.found_empty(activity) {
                return Ok(None);
            }
            select(pin!(source.ready()), pin!(member.changed(activity))).await;
        },
        RunUntil::Shutdown(shutdown) => shutdown,
    };
    loop {
        if shutdown.is_triggered() {
            return Ok(None);
        }
        match select(
            pin!(receive(source, service, transport)),
            shutdown.triggered(),
        )
        .await
        {
            Either::Left((Ok(Some(received)), _)) => return Ok(Some(received)),
            Either::Left((Ok(None), _)) => {}
            Either::Left((Err(error), _)) => return Err(recv_error(error)),
            Either::Right(_) => return Ok(None),
        }
        if let Either::Right(_) = select(pin!(source.ready()), shutdown.triggered()).await {
            return Ok(None);
        }
    }
}

/// No handler for this message: acknowledge it. A fan-out transport may
/// deliver events this consumer does not handle, and those are not failures.
async fn settle_ignored<M: ReceivedMessage>(
    service: Option<&str>,
    transport: &str,
    received: M,
) -> Result<(), TransportError> {
    let kind = received.message().kind;
    settle_and_record(
        service,
        transport,
        None,
        kind,
        crate::telemetry::transport_outcome::ACK,
        crate::telemetry::transport_outcome::IGNORED,
        || received.ack(),
    )
    .await
}

/// Settle one delivery according to how handling it went.
///
/// Every failed delivery is logged once, here, whatever happens to it next:
/// a retry at `warn`, anything that gives up on it or ends the run at
/// `error`. See [`log_failed_delivery`].
///
/// `attempt` is the delivery's attempt: [`ReceivedMessage::attempts`], or
/// more when the runner retried it in place.
///
/// Returns `Err` when the run must end.
#[expect(
    clippy::too_many_arguments,
    reason = "the consumer's identity, the run's policy and the delivery with its outcome"
)]
async fn settle_result<M: ReceivedMessage>(
    service: Option<&str>,
    consumer: Option<&str>,
    subscriber: Option<&str>,
    transport: &str,
    options: &RunOptions,
    received: M,
    attempt: u32,
    result: Result<(), TransportError>,
) -> Result<(), TransportError> {
    use crate::telemetry::transport_outcome::{ACK, DEAD_LETTER, LOG_AND_ACK, NACK};

    let kind = received.message().kind;
    let label = metric_message(&received);
    let label = label.as_deref();
    let error = match result {
        Ok(()) => {
            return settle_and_record(service, transport, label, kind, ACK, ACK, || received.ack())
                .await
        }
        Err(error) => error,
    };
    let failed = FailedDelivery {
        consumer,
        subscriber,
        received: &received,
        attempt,
        error: &error,
    };
    if error.should_retain_and_stop() {
        failed.log(FailureAction::Stop, None);
        record_transport_failure(service, transport, label, error.kind(), NACK);
        settle_and_record(service, transport, label, kind, NACK, NACK, || {
            received.nack(Duration::ZERO)
        })
        .await?;
        return Err(error);
    }
    let attempts = attempt;
    let action = options
        .failure_policy
        .resolve(&error, attempts, options.max_attempts);
    let delay = (action == FailureAction::Nack).then(|| options.backoff.delay(attempts));
    failed.log(action, delay);
    record_transport_failure(service, transport, label, error.kind(), action);
    let hand_back = |received: M| {
        settle_and_record(service, transport, label, kind, NACK, NACK, || {
            received.nack(Duration::ZERO)
        })
    };
    match action {
        FailureAction::Nack => {
            let delay = delay.unwrap_or_default();
            settle_and_record(service, transport, label, kind, NACK, NACK, || {
                received.nack(delay)
            })
            .await
        }
        FailureAction::DeadLetter => {
            let Some(sink) = options.dead_letters.as_deref() else {
                hand_back(received).await?;
                return Err(TransportError::permanent(format!(
                    "no dead-letter sink is configured for a failed message: {error}"
                )));
            };
            let dead = DeadLetter {
                message: received.message().clone(),
                reason: error.to_string(),
                consumer: consumer.unwrap_or_default().to_owned(),
                subscriber: subscriber.map(str::to_owned),
                error_kind: error.kind(),
                attempts,
                failed_at_ms: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| {
                        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
                    }),
            };
            if let Err(sink_error) = sink.dead_letter(dead).await {
                hand_back(received).await?;
                return Err(sink_error);
            }
            settle_and_record(service, transport, label, kind, ACK, DEAD_LETTER, || {
                received.ack()
            })
            .await
        }
        FailureAction::LogAndAck => {
            settle_and_record(service, transport, label, kind, ACK, LOG_AND_ACK, || {
                received.ack()
            })
            .await
        }
        FailureAction::Stop => Err(error),
    }
}

/// A delivery that failed, and whose it was.
struct FailedDelivery<'a, M> {
    /// The durable consumer: its group with its scope.
    consumer: Option<&'a str>,
    /// The projector the consumer runs, if it runs one; `None` for a
    /// service's handler consumer.
    subscriber: Option<&'a str>,
    received: &'a M,
    /// Which attempt failed.
    attempt: u32,
    error: &'a TransportError,
}

impl<M: ReceivedMessage> FailedDelivery<'_, M> {
    /// One log line for this failure and what the runner does about it:
    /// `warn` for a retry (with the backoff chosen), `error` for a dead
    /// letter, a dropped message or a stopped run.
    ///
    /// Nothing is rate-limited or suppressed: a retried delivery logs once
    /// per attempt, as often as the backoff allows.
    fn log(&self, action: FailureAction, backoff: Option<Duration>) {
        #[cfg(not(feature = "failure-logs"))]
        let message = self.received.message();
        #[cfg(feature = "failure-logs")]
        let _ = self.received;
        let (consumer, subscriber, error) = (
            self.consumer.unwrap_or_default(),
            self.subscriber,
            self.error,
        );
        #[cfg(not(feature = "failure-logs"))]
        let (message_name, message_id) = (message.name(), message.id().unwrap_or_default());
        let (attempt, error_kind) = (self.attempt, error.kind().as_str());
        macro_rules! log {
            ($level:ident, $($rest:tt)+) => {{
                #[cfg(feature="failure-logs")]
                tracing::$level!(
                    target: "distributed.failure", schema_version = 1u64,
                    component = "transport", operation = "delivery", category = "transport",
                    action = crate::telemetry::failure_action_label(action),
                    consumer, subscriber, attempt, error_kind, $($rest)+
                );
                #[cfg(not(feature="failure-logs"))]
                tracing::$level!(
                    consumer,
                    subscriber,
                    message_name,
                    message_id,
                    attempt,
                    error_kind,
                    %error,
                    $($rest)+
                )
            }};
        }
        match action {
            FailureAction::Nack => log!(
                warn,
                backoff_ms = backoff.unwrap_or_default().as_millis() as u64,
                "a delivery failed; it will be redelivered after the backoff"
            ),
            FailureAction::DeadLetter => log!(
                error,
                "a delivery failed; giving up on it and dead-lettering it"
            ),
            FailureAction::LogAndAck => log!(
                error,
                "a delivery failed; dropping it under FailurePolicy::LogAndAck"
            ),
            FailureAction::Stop => log!(
                error,
                "a delivery failed; the consumer stops and leaves it unsettled"
            ),
        }
    }
}

/// The `message` label of a transport metric: the name of a message this
/// consumer handles (a bounded set), or `None` (`unknown`) when the
/// transport could not decode the delivery and its name is not to be
/// trusted.
fn metric_message<M: ReceivedMessage>(received: &M) -> Option<String> {
    if received.decode_error().is_some() {
        None
    } else {
        Some(received.message().name().to_owned())
    }
}

// --- delivery lanes ------------------------------------------------------

type LaneDone = (u64, usize, Result<(), TransportError>);
type LaneFuture<'r> = Pin<Box<dyn Future<Output = LaneDone> + Send + 'r>>;
type RecvOutput<S> = (
    S,
    Result<Option<<S as MessageSource>::Received>, TransportError>,
);
type RecvFuture<'s, S> = Pin<Box<dyn Future<Output = RecvOutput<S>> + Send + 's>>;

// One timer per delivery, including queueing, ordered retry backoff and
// settlement. Concurrent lanes share the same delivery.
#[cfg(feature = "metrics")]
struct DeliveryTimer {
    started: std::time::Instant,
    service: Option<String>,
    transport: &'static str,
    attempt: &'static str,
}

#[cfg(feature = "metrics")]
impl DeliveryTimer {
    fn start(
        service: Option<&str>,
        transport: &'static str,
        received: &impl ReceivedMessage,
    ) -> Self {
        Self {
            started: std::time::Instant::now(),
            service: service.map(str::to_owned),
            transport,
            attempt: crate::telemetry::attempt_bucket(received.attempts()),
        }
    }
}

#[cfg(feature = "metrics")]
impl Drop for DeliveryTimer {
    fn drop(&mut self) {
        crate::metrics::Timing::InFlight.observe(
            self.service.as_deref(),
            &[
                ("transport", self.transport),
                ("attempt_bucket", self.attempt),
            ],
            self.started.elapsed(),
        );
    }
}

struct InFlight<M> {
    #[cfg(feature = "metrics")]
    _timer: DeliveryTimer,
    received: M,
    message: Arc<Message>,
    remaining: usize,
    stop: Option<TransportError>,
    retryable: Option<TransportError>,
    permanent: Option<TransportError>,
}

enum Step<S: MessageSource> {
    Received(RecvOutput<S>),
    Lane(LaneDone),
}

/// Concurrent lanes over one ordered source. See `docs/consumer-delivery-lanes.md`.
struct LaneRun<'r, R, S: MessageSource + 'r> {
    router: Arc<R>,
    options: RunOptions,
    transport: &'static str,
    source: Option<S>,
    receiving: Option<RecvFuture<'r, S>>,
    running: FuturesUnordered<LaneFuture<'r>>,
    lane_busy: Vec<bool>,
    lane_halted: Vec<bool>,
    queues: Vec<VecDeque<u64>>,
    in_flight: HashMap<u64, InFlight<S::Received>>,
    next_sequence: u64,
    /// Set when the source drained (`Ok(None)`) or failed to receive.
    source_finished: Option<Result<(), TransportError>>,
    stop_error: Option<TransportError>,
}

impl<'r, R, S> LaneRun<'r, R, S>
where
    R: MessageRouter + 'r,
    S: MessageSource + 'r,
{
    fn new(router: Arc<R>, source: S, options: RunOptions) -> Self {
        let lanes = router.delivery_lanes().min(crate::bus::LaneSet::MAX_LANES);
        let transport = source.transport_name();
        Self {
            router,
            options,
            transport,
            source: Some(source),
            receiving: None,
            running: FuturesUnordered::new(),
            lane_busy: vec![false; lanes],
            lane_halted: vec![false; lanes],
            queues: vec![VecDeque::new(); lanes],
            in_flight: HashMap::new(),
            next_sequence: 0,
            source_finished: None,
            stop_error: None,
        }
    }

    fn service(&self) -> Option<String> {
        self.router.consumer_group().map(str::to_owned)
    }

    fn stopping(&self) -> bool {
        self.stop_error.is_some() || self.source_finished.is_some()
    }

    async fn run(mut self) -> Result<(), TransportError> {
        loop {
            self.start_idle_lanes().await;
            if self.receiving.is_none()
                && !self.stopping()
                && self.in_flight.len() < self.options.lane_window.max(1)
            {
                if let Some(mut source) = self.source.take() {
                    let until = self.options.until.clone();
                    let service = self.service();
                    let transport = self.transport;
                    self.receiving = Some(Box::pin(async move {
                        let result =
                            next_delivery(&mut source, &until, service.as_deref(), transport).await;
                        (source, result)
                    }));
                }
            }
            if self.in_flight.is_empty() && self.receiving.is_none() && self.stopping() {
                let outcome = match self.stop_error.take() {
                    Some(error) => Err(error),
                    None => self.source_finished.take().unwrap_or(Ok(())),
                };
                return match self.source.as_mut() {
                    Some(source) => finish(source, outcome).await,
                    None => outcome,
                };
            }

            let running = &mut self.running;
            let receiving = &mut self.receiving;
            let step: Step<S> = poll_fn(|cx| {
                if let Poll::Ready(Some(done)) = running.poll_next_unpin(cx) {
                    return Poll::Ready(Step::Lane(done));
                }
                if let Some(future) = receiving.as_mut() {
                    if let Poll::Ready(output) = future.as_mut().poll(cx) {
                        return Poll::Ready(Step::Received(output));
                    }
                }
                Poll::Pending
            })
            .await;
            match step {
                Step::Received((source, result)) => {
                    self.receiving = None;
                    self.source = Some(source);
                    self.accept(result).await;
                }
                Step::Lane((sequence, lane, result)) => {
                    self.lane_busy[lane] = false;
                    self.finish_lane(sequence, lane, result).await;
                }
            }
        }
    }

    /// Start the next queued delivery on every idle lane. A halted lane NAKs
    /// its queued deliveries instead of running them.
    async fn start_idle_lanes(&mut self) {
        for lane in 0..self.queues.len() {
            while self.lane_halted[lane] {
                let Some(sequence) = self.queues[lane].pop_front() else {
                    break;
                };
                let halted = TransportError::retryable(
                    "delivery lane halted after a stop-class failure; delivery retained",
                );
                self.finish_lane(sequence, lane, Err(halted)).await;
            }
            if self.lane_busy[lane] {
                continue;
            }
            let Some(sequence) = self.queues[lane].pop_front() else {
                continue;
            };
            let Some(entry) = self.in_flight.get(&sequence) else {
                continue;
            };
            let router = Arc::clone(&self.router);
            let message = Arc::clone(&entry.message);
            let dispatching = dispatching(&self.options.until);
            self.lane_busy[lane] = true;
            self.running.push(Box::pin(async move {
                let _dispatching = dispatching;
                let result = dispatch_lane(router.as_ref(), &message, lane).await;
                (sequence, lane, result)
            }));
        }
    }

    async fn accept(&mut self, result: Result<Option<S::Received>, TransportError>) {
        let service = self.service();
        let service = service.as_deref();
        let received = match result {
            Ok(Some(received)) => received,
            Ok(None) => {
                self.source_finished = Some(Ok(()));
                return;
            }
            Err(error) => {
                self.source_finished = Some(Err(error));
                return;
            }
        };
        #[cfg(feature = "metrics")]
        let _timer = DeliveryTimer::start(service, self.transport, &received);
        if let Some(error) = received.decode_error() {
            let error = TransportError::new(error.kind(), error.message());
            let error = self.router.undecodable(received.message(), error);
            let consumer = consumer_name(self.router.as_ref());
            let attempt = received.attempts();
            let outcome = settle_result(
                service,
                consumer.as_deref(),
                self.router.consumer_scope(),
                self.transport,
                &self.options,
                received,
                attempt,
                Err(error),
            )
            .await;
            self.record_stop(outcome);
            return;
        }
        let lanes = self
            .router
            .lanes_for(received.message().kind, received.message().name());
        if lanes.is_empty() {
            let outcome = settle_ignored(service, self.transport, received).await;
            self.record_stop(outcome);
            return;
        }
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        let message = Arc::new(received.message().clone());
        let mut remaining = 0;
        let lane_count = self.queues.len();
        for lane in lanes.iter().filter(|lane| *lane < lane_count) {
            self.queues[lane].push_back(sequence);
            remaining += 1;
        }
        self.in_flight.insert(
            sequence,
            InFlight {
                #[cfg(feature = "metrics")]
                _timer,
                received,
                message,
                remaining,
                stop: None,
                retryable: None,
                permanent: None,
            },
        );
        if remaining == 0 {
            // Lanes beyond this runner's range cannot run; keep it retryable.
            let error = TransportError::retryable("delivery lane out of range");
            self.settle_entry(sequence, Some(error)).await;
        }
    }

    async fn finish_lane(
        &mut self,
        sequence: u64,
        lane: usize,
        result: Result<(), TransportError>,
    ) {
        let stops = |error: &TransportError, options: &RunOptions| {
            error.should_retain_and_stop()
                || options
                    .failure_policy
                    .resolve(error, 1, options.max_attempts)
                    == FailureAction::Stop
        };
        let Some(entry) = self.in_flight.get_mut(&sequence) else {
            return;
        };
        entry.remaining = entry.remaining.saturating_sub(1);
        if let Err(error) = result {
            if stops(&error, &self.options) {
                self.lane_halted[lane] = true;
                entry.stop.get_or_insert(error);
            } else if error.is_retryable() {
                entry.retryable.get_or_insert(error);
            } else {
                entry.permanent.get_or_insert(error);
            }
        }
        if entry.remaining == 0 {
            self.settle_entry(sequence, None).await;
        }
    }

    /// Settle a delivery whose lanes all finished. A stop-class failure wins,
    /// then any retryable failure (so a delivery that may still succeed is
    /// redelivered), then a permanent one.
    async fn settle_entry(&mut self, sequence: u64, extra: Option<TransportError>) {
        let Some(entry) = self.in_flight.remove(&sequence) else {
            return;
        };
        let error = entry.stop.or(entry.retryable).or(extra).or(entry.permanent);
        let service = self.service();
        let consumer = consumer_name(self.router.as_ref());
        let attempt = entry.received.attempts();
        let outcome = settle_result(
            service.as_deref(),
            consumer.as_deref(),
            self.router.consumer_scope(),
            self.transport,
            &self.options,
            entry.received,
            attempt,
            error.map_or(Ok(()), Err),
        )
        .await;
        self.record_stop(outcome);
    }

    fn record_stop(&mut self, outcome: Result<(), TransportError>) {
        if let Err(error) = outcome {
            self.stop_error.get_or_insert(error);
        }
    }
}

async fn dispatch_lane<R: MessageRouter>(
    router: &R,
    message: &Message,
    lane: usize,
) -> Result<(), TransportError> {
    #[cfg(feature = "otel")]
    {
        use tracing::Instrument as _;

        let span = transport_receive_span(message);
        crate::trace_context::set_span_parent_from_metadata_if_no_current_span(
            &span,
            &message.metadata,
        );
        return router.dispatch_lane(message, lane).instrument(span).await;
    }

    #[cfg(not(feature = "otel"))]
    {
        router.dispatch_lane(message, lane).await
    }
}

async fn settle_and_record<F, Fut>(
    service: Option<&str>,
    transport: &str,
    message: Option<&str>,
    kind: MessageKind,
    settle_action: &'static str,
    outcome: &'static str,
    settle: F,
) -> Result<(), TransportError>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<(), TransportError>>,
{
    match settle().await {
        Ok(()) => {
            record_transport_message(service, transport, kind, outcome);
            Ok(())
        }
        Err(error) => {
            #[cfg(feature = "failure-logs")]
            crate::failure::Failure::new(
                "transport",
                "settle",
                "transport",
                crate::telemetry::settle_failure_action(settle_action),
                error.kind().as_str(),
            )
            .emit(service);
            record_transport_failure(
                service,
                transport,
                message,
                error.kind(),
                crate::telemetry::settle_failure_action(settle_action),
            );
            Err(error)
        }
    }
}

/// Dispatch one delivery; `last` when it is the delivery's last attempt.
async fn dispatch<R: MessageRouter>(
    router: &R,
    message: &Message,
    last: bool,
) -> Result<(), TransportError> {
    let work = async {
        if last {
            router.dispatch_final(message).await
        } else {
            router.dispatch(message).await
        }
    };
    #[cfg(feature = "otel")]
    {
        use tracing::Instrument as _;

        let span = transport_receive_span(message);
        crate::trace_context::set_span_parent_from_metadata_if_no_current_span(
            &span,
            &message.metadata,
        );
        return work.instrument(span).await;
    }

    #[cfg(not(feature = "otel"))]
    {
        work.await
    }
}

#[cfg(feature = "otel")]
fn transport_receive_span(message: &Message) -> tracing::Span {
    crate::telemetry::transport_receive_span(message)
}

fn record_transport_message(
    service: Option<&str>,
    transport: &str,
    kind: MessageKind,
    outcome: &str,
) {
    #[cfg(feature = "metrics")]
    crate::metrics::record_transport_message(service, transport, kind, outcome);
    #[cfg(not(feature = "metrics"))]
    let _ = (service, transport, kind, outcome);
}

fn record_transport_failure<A>(
    service: Option<&str>,
    transport: &str,
    message: Option<&str>,
    kind: TransportErrorKind,
    action: A,
) where
    A: IntoFailureActionLabel,
{
    #[cfg(feature = "metrics")]
    crate::metrics::record_transport_failure(
        service,
        transport,
        message.unwrap_or(crate::telemetry::metric_values::UNKNOWN_MESSAGE),
        crate::telemetry::transport_failure_class(kind),
        action.into_failure_action_label(),
    );
    #[cfg(not(feature = "metrics"))]
    {
        let _ = (service, transport, message, kind);
        let _ = action.into_failure_action_label();
    }
}

trait IntoFailureActionLabel {
    fn into_failure_action_label(self) -> &'static str;
}

impl IntoFailureActionLabel for FailureAction {
    fn into_failure_action_label(self) -> &'static str {
        crate::telemetry::failure_action_label(self)
    }
}

impl IntoFailureActionLabel for &'static str {
    fn into_failure_action_label(self) -> &'static str {
        self
    }
}
