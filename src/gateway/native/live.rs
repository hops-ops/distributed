use crate::gateway::delivery::*;
use crate::graphql::follow;
use futures_util::{future::BoxFuture, stream::BoxStream, StreamExt};
use std::{
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

pub(super) type LiveSource = BoxStream<'static, Result<serde_json::Value, String>>;
pub(super) type LiveSourceFactory =
    Arc<dyn Fn(serde_json::Value) -> BoxFuture<'static, Result<LiveSource, String>> + Send + Sync>;

/// Tokio channels, Arc frames and an aborting task handle for the portable
/// live state machine.
pub(super) struct Native;
pub(super) struct Outlet {
    frames: mpsc::Sender<Arc<LiveFrame>>,
    end: oneshot::Sender<LiveEnd>,
}
impl LiveOutlet<Arc<LiveFrame>> for Outlet {
    fn offer(&mut self, frame: Arc<LiveFrame>) -> bool {
        self.frames.try_send(frame).is_ok()
    }
    fn close(self, end: LiveEnd) {
        let _ = self.end.send(end);
    }
}
pub(super) struct Driver(tokio::task::AbortHandle);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl LiveRuntime for Native {
    type Frame = Arc<LiveFrame>;
    type Outlet = Outlet;
    type Source = LiveSourceFactory;
    type Driver = Driver;
    fn frame(frame: &Arc<LiveFrame>) -> &LiveFrame {
        frame
    }
}

/// Native stream drivers are owned by their groups; removing the last consumer
/// aborts the upstream and releases its socket/stream, including on disconnect.
pub(super) struct NativeLive {
    state: Mutex<LiveCoordinator<Native>>,
    limits: LiveLimits,
    started: Instant,
}
pub(super) struct LiveLease {
    id: u64,
    owner: Arc<NativeLive>,
    frames: mpsc::Receiver<Arc<LiveFrame>>,
    end: oneshot::Receiver<LiveEnd>,
    expiry: u64,
    terminal: Option<LiveEnd>,
    /// For a consumer that asked for differences.
    sent: Option<Sent>,
}
/// How many frames a consumer was sent, and the last one of them.
#[derive(Default)]
struct Sent {
    frames: u64,
    last: Option<Arc<LiveFrame>>,
}
impl Drop for LiveLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.owner.state.lock() {
            state.leave(self.id);
        }
    }
}
impl LiveLease {
    pub(super) async fn next(&mut self) -> Result<Option<Arc<LiveFrame>>, LiveEnd> {
        loop {
            let remaining = Duration::from_secs(self.expiry.saturating_sub(super::now()));
            if remaining.is_zero() {
                return Err(LiveEnd::AuthExpired);
            }
            if let Some(end) = self.terminal {
                if end != LiveEnd::Complete {
                    return Err(end);
                }
                let frame = self.frames.recv().await;
                return self.unexpired(frame);
            }
            tokio::select! { biased;
                end = &mut self.end => { self.terminal = Some(end.unwrap_or(LiveEnd::ResetRequired)); },
                _ = tokio::time::sleep(remaining) => return Err(LiveEnd::AuthExpired),
                frame = self.frames.recv() => return self.unexpired(frame),
            }
        }
    }
    /// What the consumer is sent for `frame`, the next one: what changed since
    /// the last one it was sent, if it asked for that and this is known, or all
    /// of it. Only its number is this consumer's own.
    pub(super) fn text(&mut self, frame: Arc<LiveFrame>) -> String {
        let Some(sent) = &mut self.sent else {
            return frame.complete(None);
        };
        sent.frames += 1;
        let last = sent.last.replace(frame.clone());
        last.and_then(|last| frame.difference(&last, sent.frames))
            .unwrap_or_else(|| frame.complete(Some(sent.frames)))
    }
    fn unexpired<T>(&self, frame: T) -> Result<T, LiveEnd> {
        if super::now() >= self.expiry {
            Err(LiveEnd::AuthExpired)
        } else {
            Ok(frame)
        }
    }
    // A reset/expiry interrupts a blocked network queue. Normal completion
    // preserves all already-queued frames before the terminal complete packet.
    pub(super) async fn interrupted(&mut self) -> LiveEnd {
        let remaining = Duration::from_secs(self.expiry.saturating_sub(super::now()));
        if remaining.is_zero() {
            return LiveEnd::AuthExpired;
        }
        let end = match self.terminal {
            Some(end) => end,
            None => tokio::select! {
                end = &mut self.end => *self.terminal.insert(end.unwrap_or(LiveEnd::ResetRequired)),
                _ = tokio::time::sleep(remaining) => return LiveEnd::AuthExpired,
            },
        };
        if end != LiveEnd::Complete {
            return end;
        }
        tokio::time::sleep(remaining).await;
        LiveEnd::AuthExpired
    }
}

impl NativeLive {
    pub(super) fn new(limits: LiveLimits) -> Result<Arc<Self>, super::GatewayError> {
        let state =
            LiveCoordinator::new(limits).map_err(|_| super::GatewayError("invalid live limits"))?;
        Ok(Arc::new(Self {
            state: Mutex::new(state),
            limits,
            started: Instant::now(),
        }))
    }
    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
    pub(super) fn counts(&self) -> LiveCounts {
        self.state
            .lock()
            .map_or_else(|_| LiveCounts::default(), |state| state.counts())
    }
    /// Join the shared read that `request` asks for. Whether this consumer
    /// wants `differences` is its own business and not part of `request`.
    pub(super) fn join(
        self: &Arc<Self>,
        admission: OriginAdmission,
        request: serde_json::Value,
        differences: bool,
        freshness: Option<FreshnessContext>,
        source: LiveSourceFactory,
    ) -> Result<LiveLease, DeliveryError> {
        let expiry = admission.expires_at;
        let input = LiveInput {
            admission,
            request,
            freshness,
            source,
        };
        let (frames, receiver) = mpsc::channel(self.limits.queue_frames);
        let (end, end_receiver) = oneshot::channel();
        let joined = self
            .state
            .lock()
            .map_err(|_| DeliveryError::Unavailable)?
            .join(input, Outlet { frames, end }, self.now_ms(), super::now())?;
        if joined.start {
            let weak = Arc::downgrade(self);
            let generation = joined.generation;
            let lifetime = Duration::from_millis(self.limits.lifetime_ms);
            // The group owns the abort handle; the driver holds only Weak so
            // the coordinator can be dropped cleanly.
            let driver = tokio::spawn(async move {
                let end = tokio::time::timeout(lifetime, drive(weak.clone(), generation))
                    .await
                    .unwrap_or(LiveEnd::ResetRequired);
                if let Some(owner) = weak.upgrade() {
                    if let Ok(mut state) = owner.state.lock() {
                        state.end(generation, end);
                    }
                }
            });
            let driver = Driver(driver.abort_handle());
            if let Ok(mut state) = self.state.lock() {
                state.attach(generation, driver);
            }
        }
        Ok(LiveLease {
            id: joined.id,
            owner: self.clone(),
            frames: receiver,
            end: end_receiver,
            expiry,
            terminal: None,
            sent: differences.then(Sent::default),
        })
    }
    fn upstream(&self, generation: u64, differences: bool) -> Option<LiveInput<LiveSourceFactory>> {
        let mut state = self.state.lock().ok()?;
        state.upstream(generation, differences, super::now())
    }
    /// Whether none of the group's consumers was sent anything.
    fn is_unread(&self, generation: u64) -> bool {
        let state = self.state.lock();
        state.is_ok_and(|state| state.last(generation).is_none())
    }
    /// Hand on the next frame of the upstream, which is `payload`, with what it
    /// says changed. `None` when nobody is left to read it, and an error when
    /// it cannot be shared.
    fn emit(
        &self,
        generation: u64,
        input: &LiveInput<LiveSourceFactory>,
        payload: serde_json::Value,
        changes: Option<String>,
    ) -> Result<Option<Arc<LiveFrame>>, DeliveryError> {
        let limit = self.limits.frame_bytes;
        let frame = LiveFrame::from_origin(&input.admission, payload, None, limit)?;
        let Ok(mut state) = self.state.lock() else {
            return Ok(None);
        };
        // What the upstream sent last, and so what the changes are to, is what
        // the group has last: one that was no news to it has the same content.
        let frame = Arc::new(match (state.last(generation), changes) {
            (Some(last), Some(changes)) => frame.follows(last, changes),
            _ => frame,
        });
        let is_read = state.emit(generation, Some(frame.clone()), self.now_ms(), super::now());
        Ok(is_read.then_some(frame))
    }
}
async fn drive(owner: Weak<NativeLive>, generation: u64) -> LiveEnd {
    // How many differences did not fit since the last one that did.
    let mut misfits = 0;
    loop {
        // An upstream that was opened again starts with a complete frame, so a
        // second misfit is no accident and would come again. As any reader of
        // differences, this one then asks for complete frames.
        let differences = misfits < 2;
        let input = owner.upgrade();
        let Some(input) = input.and_then(|owner| owner.upstream(generation, differences)) else {
            return LiveEnd::AuthExpired;
        };
        let expiry = Duration::from_secs(input.admission.expires_at.saturating_sub(super::now()));
        let run = async {
            let mut stream = (input.source)(input.request.clone()).await?;
            let mut last: Option<Arc<LiveFrame>> = None;
            while let Some(frame) = stream.next().await {
                let frame = frame?;
                let changes = LiveFrame::changes(&frame);
                let Some(payload) = follow(last.as_ref().map(|last| last.payload()), frame) else {
                    // Opening it again repairs this, unless there was nothing
                    // that the frame could have followed.
                    if last.is_none() || !differences {
                        return Err("the frames of the upstream do not follow".to_owned());
                    }
                    misfits += 1;
                    tracing::warn!(
                        misfits,
                        "a difference of a shared live upstream does not fit"
                    );
                    return Ok(None);
                };
                if changes.is_some() {
                    misfits = 0;
                }
                // Without an owner, or a consumer: the last one left, or moved
                // to an older upstream of the same read.
                let Some(owner) = owner.upgrade() else {
                    return Ok(Some(LiveEnd::ConsumerLeft));
                };
                last = match owner.emit(generation, &input, payload, changes) {
                    Ok(None) => return Ok(Some(LiveEnd::ConsumerLeft)),
                    Ok(frame) => frame,
                    Err(DeliveryError::Unavailable) if owner.is_unread(generation) => {
                        tracing::warn!("a live read above `frame_bytes` is not shared");
                        return Ok(Some(LiveEnd::Alone));
                    }
                    Err(error) => return Err(format!("a frame cannot be shared: {error}")),
                };
            }
            Ok(Some(LiveEnd::Complete))
        };
        match tokio::time::timeout(expiry, run).await {
            Ok(Ok(Some(end))) => return end,
            Ok(Err(reason)) if super::now() < input.admission.expires_at => {
                tracing::warn!(reason, "shared live upstream failed");
                return LiveEnd::ResetRequired;
            }
            // Its frames no longer followed each other; or the credential
            // expired, which the origin may notice first: reauthenticate with a
            // remaining unexpired consumer.
            _ => continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::FutureExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // The sharing rules are tested on the portable LiveCoordinator. This
    // covers only the adapter: spawned driver, Tokio queues and abort on leave.
    fn request() -> serde_json::Value {
        serde_json::json!({"query":"subscription Watch { rows { title } }"})
    }
    fn admission(request: &serde_json::Value) -> OriginAdmission {
        let identity = OriginIdentity {
            application: "app".into(),
            endpoint: "origin".into(),
            schema_hash: "schema".into(),
            protocol_hash: "protocol".into(),
            authorization_generation: "policy".into(),
            cache_scope: "alice".into(),
        };
        OriginAdmission {
            key: OperationKey::from_origin(&identity, request).unwrap(),
            identity,
            operation: "operation".into(),
            validator: "v1".into(),
            validated_at: super::super::now(),
            expires_at: super::super::now() + 30,
            policy: SnapshotPolicy::Current,
        }
    }
    fn frame(position: u64) -> serde_json::Value {
        serde_json::json!({"data":{"rows":[{"title":"unchanged"}]},"extensions":{"distributed":{
            "protocolVersion":1,"schemaHash":"schema","authorizationGeneration":"policy","cacheScope":"alice","operation":"operation",
            "snapshot":{"recordsComplete":true,"indexesComparable":true,"records":[],"indexes":[{"projection":"rows","scopeToken":"scope","position":position.to_string()}],"observations":["proof"]},
            "live":{"mode":"resumable","reset":false,"cursors":[{"projection":"rows","position":position.to_string(),"token":"t"}]}
        }}})
    }
    struct DropCount(Arc<AtomicUsize>);
    impl Drop for DropCount {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    async fn soon<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), future)
            .await
            .unwrap()
    }
    async fn wait(condition: impl Fn() -> bool) {
        soon(async {
            while !condition() {
                tokio::task::yield_now().await;
            }
        })
        .await;
    }

    #[tokio::test]
    async fn leases_receive_frames_and_the_last_leave_aborts_the_upstream() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let (sender, receiver) = mpsc::unbounded_channel();
        let receiver = Arc::new(Mutex::new(Some(receiver)));
        let dropped = Arc::new(AtomicUsize::new(0));
        let guard = dropped.clone();
        let factory: LiveSourceFactory = Arc::new(move |_| {
            let receiver = receiver.lock().unwrap().take();
            let guard = DropCount(guard.clone());
            async move {
                let receiver = receiver.ok_or_else(|| "source opened twice".to_owned())?;
                Ok(futures_util::stream::unfold(
                    (receiver, guard),
                    |(mut receiver, guard)| async move {
                        receiver
                            .recv()
                            .await
                            .map(|frame| (Ok(frame), (receiver, guard)))
                    },
                )
                .boxed())
            }
            .boxed()
        });
        let request = request();
        let mut first = live
            .join(
                admission(&request),
                request.clone(),
                false,
                None,
                factory.clone(),
            )
            .unwrap();
        let mut second = live
            .join(admission(&request), request, false, None, factory)
            .unwrap();
        assert_eq!((live.counts().groups, live.counts().consumers), (1, 2));
        sender.send(frame(1)).unwrap();
        assert_eq!(first.next().await.unwrap().unwrap().payload(), &frame(1));
        assert_eq!(second.next().await.unwrap().unwrap().payload(), &frame(1));
        drop(first);
        assert_eq!(live.counts().consumers, 1);
        assert_eq!(dropped.load(Ordering::SeqCst), 0);
        drop(second);
        wait(|| dropped.load(Ordering::SeqCst) == 1).await;
        assert_eq!((live.counts().groups, live.counts().consumers), (0, 0));
    }

    /// An origin closes the upstream when the credential that opened it
    /// expires, at the second at which this side would reopen it.
    #[tokio::test]
    async fn an_origin_that_ends_an_expired_upstream_resets_no_remaining_consumer() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let expires_at = super::super::now() + 2;
        let opened = Arc::new(AtomicUsize::new(0));
        let opens = opened.clone();
        let ends_at_expiry: LiveSourceFactory = Arc::new(move |_| {
            opens.fetch_add(1, Ordering::SeqCst);
            async move {
                Ok(futures_util::stream::once(async move {
                    while super::super::now() < expires_at {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    Err("token expired".to_owned())
                })
                .boxed())
            }
            .boxed()
        });
        let stays: LiveSourceFactory = Arc::new(|_| {
            async {
                Ok(futures_util::stream::iter([Ok(frame(1))])
                    .chain(futures_util::stream::pending())
                    .boxed())
            }
            .boxed()
        });
        let request = request();
        let mut expiring = admission(&request);
        expiring.expires_at = expires_at;
        let mut expired = live
            .join(expiring, request.clone(), false, None, ends_at_expiry)
            .unwrap();
        // The upstream is open with this credential before another one joins.
        wait(|| opened.load(Ordering::SeqCst) == 1 || super::super::now() >= expires_at).await;
        let mut remaining = live
            .join(admission(&request), request, false, None, stays)
            .unwrap();
        assert_eq!(expired.next().await.unwrap_err(), LiveEnd::AuthExpired);
        assert_eq!(
            remaining.next().await.unwrap().unwrap().payload(),
            &frame(1)
        );
    }

    fn resume(position: u64) -> serde_json::Value {
        let mut request = request();
        let cursors = &frame(position)["extensions"]["distributed"]["live"]["cursors"];
        request["extensions"]["distributed"]["resume"] = serde_json::json!({ "cursors": cursors });
        request
    }
    /// The answer at `position`, as the `number`th frame of a subscription.
    fn numbered(position: u64, number: u64) -> serde_json::Value {
        let mut frame = titled(position);
        frame["extensions"]["distributed"]["live"]["frame"] = number.into();
        frame
    }
    /// Each position has another title.
    fn titled(position: u64) -> serde_json::Value {
        let mut frame = frame(position);
        frame["data"]["rows"][0]["title"] = format!("title {position}").into();
        frame["extensions"]["distributed"]["snapshot"] = serde_json::json!({
            "scopeToken":"scope","recordsComplete":true,"indexesComparable":true,
            "records":[{"path":["rows","0"],"model":"Row","scopeToken":"row","tombstone":false,"incarnation":"1","revision":position.to_string()}],
            "indexes":[{"projection":"rows","scopeToken":"scope","position":position.to_string(),"resume":{"projection":"rows","position":position.to_string(),"token":"t"}}],
            "observations":[],
        });
        frame
    }
    /// What changed from the answer before `position` to the one there.
    fn difference(position: u64, number: u64) -> serde_json::Value {
        let mut change = serde_json::json!({"data":null,"extensions":{"distributed":{"protocolVersion":1,"difference":{
            "frame":number,
            "change":{"items":[[0,{"fields":{"title":{"value":format!("title {position}")}},"revision":["1",position.to_string()]}]]},
        }}}});
        change["extensions"]["distributed"]["difference"]["indexes"] =
            titled(position)["extensions"]["distributed"]["snapshot"]["indexes"].clone();
        change
    }
    /// An upstream that a test speaks for, and what it was asked at each
    /// opening.
    struct Origin {
        asked: Arc<Mutex<Vec<serde_json::Value>>>,
        opened: mpsc::UnboundedReceiver<mpsc::UnboundedSender<serde_json::Value>>,
        factory: LiveSourceFactory,
    }
    impl Origin {
        fn new() -> Self {
            let asked = Arc::<Mutex<Vec<_>>>::default();
            let (open, opened) = mpsc::unbounded_channel();
            let requests = asked.clone();
            let factory: LiveSourceFactory = Arc::new(move |request| {
                requests.lock().unwrap().push(request);
                let (sender, receiver) = mpsc::unbounded_channel();
                open.send(sender).unwrap();
                async move {
                    Ok(futures_util::stream::unfold(receiver, |mut frames| async {
                        frames.recv().await.map(|frame| (Ok(frame), frames))
                    })
                    .boxed())
                }
                .boxed()
            });
            Self {
                asked,
                opened,
                factory,
            }
        }
        fn join(&self, live: &Arc<NativeLive>, differences: bool) -> Consumer {
            self.join_with(live, request(), differences)
        }
        fn join_with(
            &self,
            live: &Arc<NativeLive>,
            request: serde_json::Value,
            differences: bool,
        ) -> Consumer {
            let (admission, factory) = (admission(&request), self.factory.clone());
            let lease = live.join(admission, request, differences, None, factory);
            Consumer {
                lease: lease.unwrap(),
                shown: None,
            }
        }
        async fn open(&mut self) -> mpsc::UnboundedSender<serde_json::Value> {
            soon(self.opened.recv()).await.unwrap()
        }
    }
    /// A client that reads frames as its protocol says.
    struct Consumer {
        lease: LiveLease,
        shown: Option<serde_json::Value>,
    }
    impl Consumer {
        /// The next frame as it was sent.
        async fn next(&mut self) -> serde_json::Value {
            let frame = soon(self.lease.next()).await.unwrap().unwrap();
            let sent: serde_json::Value = serde_json::from_str(&self.lease.text(frame)).unwrap();
            self.shown = follow(self.shown.as_ref(), sent.clone());
            assert!(self.shown.is_some(), "does not follow: {sent}");
            sent
        }
    }

    #[tokio::test]
    async fn one_upstream_serves_consumers_with_and_without_differences() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut plain = origin.join(&live, false);
        let mut asked = origin.join(&live, true);
        assert_eq!((live.counts().groups, live.counts().consumers), (1, 2));
        let upstream = origin.open().await;
        assert_eq!(
            origin.asked.lock().unwrap()[0]["extensions"]["distributed"],
            serde_json::json!({"differences": true})
        );
        upstream.send(numbered(1, 1)).unwrap();
        upstream.send(difference(2, 2)).unwrap();
        // The upstream's number of a frame is nobody else's.
        assert_eq!(plain.next().await, titled(1));
        assert_eq!(plain.next().await, titled(2));
        assert_eq!(asked.next().await, numbered(1, 1));
        assert_eq!(asked.next().await, difference(2, 2));
        assert_eq!(asked.shown, Some(numbered(2, 2)));
        // Whoever joins late is sent a complete frame first.
        let mut late = origin.join(&live, true);
        assert_eq!(late.next().await, numbered(1, 1));
        assert_eq!(late.next().await, difference(2, 2));
        // A frame that the upstream sends complete is complete for everybody.
        upstream.send(numbered(3, 3)).unwrap();
        for consumer in [&mut asked, &mut late] {
            assert_eq!(consumer.next().await, numbered(3, 3));
        }
        assert_eq!(plain.next().await, titled(3));
        assert_eq!(live.counts().upstreams, 1);
    }

    #[tokio::test]
    async fn a_consumer_that_was_not_sent_the_frame_before_gets_a_complete_one() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut first = origin.join(&live, true);
        let upstream = origin.open().await;
        upstream.send(numbered(4, 1)).unwrap();
        upstream.send(difference(5, 2)).unwrap();
        assert_eq!(first.next().await, numbered(4, 1));
        assert_eq!(first.next().await, difference(5, 2));
        // It resumes alone, and shares from the first equal cursor on.
        let mut resumed = origin.join_with(&live, resume(4), true);
        let own = origin.open().await;
        own.send(numbered(5, 1)).unwrap();
        assert_eq!(resumed.next().await, numbered(5, 1));
        wait(|| live.counts().handoffs == 1).await;
        upstream.send(difference(6, 3)).unwrap();
        assert_eq!(first.next().await, difference(6, 3));
        assert_eq!(resumed.next().await, numbered(6, 2));
        upstream.send(difference(7, 4)).unwrap();
        assert_eq!(first.next().await, difference(7, 4));
        assert_eq!(resumed.next().await, difference(7, 3));
        assert_eq!(resumed.shown, Some(numbered(7, 3)));
    }

    #[tokio::test]
    async fn a_difference_that_does_not_fit_is_repaired_before_anyone_sees_it() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut consumer = origin.join(&live, true);
        let mut plain = origin.join(&live, false);
        let upstream = origin.open().await;
        upstream.send(numbered(1, 1)).unwrap();
        // The frame between them was lost.
        upstream.send(difference(3, 3)).unwrap();
        let again = origin.open().await;
        assert!(upstream.is_closed());
        let mut goes_on = resume(1);
        goes_on["extensions"]["distributed"]["differences"] = true.into();
        assert_eq!(origin.asked.lock().unwrap()[1], goes_on);
        again.send(numbered(3, 1)).unwrap();
        again.send(difference(4, 2)).unwrap();
        assert_eq!(consumer.next().await, numbered(1, 1));
        assert_eq!(consumer.next().await, numbered(3, 2));
        assert_eq!(consumer.next().await, difference(4, 3));
        for position in [1, 3, 4] {
            assert_eq!(plain.next().await, titled(position));
        }
        assert_eq!((live.counts().groups, live.counts().resets), (1, 0));
    }

    /// The first difference that does not fit is an accident; one that does fit
    /// says that it was. After two, the origin is asked for complete frames.
    #[tokio::test]
    async fn after_two_misfits_the_upstream_is_asked_for_complete_frames() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut consumer = origin.join(&live, true);
        let mut upstream = origin.open().await;
        upstream.send(numbered(1, 1)).unwrap();
        assert_eq!(consumer.next().await, numbered(1, 1));
        // Each time a difference fits, and the one after that does not.
        for round in 1..4 {
            upstream.send(difference(2 * round, 2)).unwrap();
            let sent = consumer.next().await;
            assert_eq!(sent, difference(2 * round, 2 * round));
            upstream.send(difference(9, 9)).unwrap();
            upstream = origin.open().await;
            upstream.send(numbered(2 * round + 1, 1)).unwrap();
            let sent = consumer.next().await;
            assert_eq!(sent, numbered(2 * round + 1, 2 * round + 1));
        }
        // The second one in a row.
        upstream.send(difference(9, 9)).unwrap();
        let upstream = origin.open().await;
        let asked = origin.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 5);
        for (n, asked) in asked.iter().enumerate() {
            let differences = &asked["extensions"]["distributed"]["differences"];
            assert_eq!(*differences == true, n < 4, "{n}: {asked}");
        }
        for position in [8, 9] {
            upstream.send(titled(position)).unwrap();
            assert_eq!(consumer.next().await, numbered(position, position));
        }
        // What was not asked for and does not fit either: there is nothing
        // left to try.
        upstream.send(difference(10, 9)).unwrap();
        let end = consumer.lease.next().await.unwrap_err();
        assert_eq!(end, LiveEnd::ResetRequired);
        assert_eq!(live.counts().upstreams, 5);
    }

    /// Whoever was sent nothing goes on alone. Whoever was has to start again,
    /// as its frames would, and then goes on alone.
    #[tokio::test]
    async fn an_answer_too_large_to_share_is_no_reset_for_who_was_sent_nothing() {
        let live = NativeLive::new(LiveLimits {
            frame_bytes: numbered(1, 1).to_string().len(),
            ..Default::default()
        })
        .unwrap();
        let mut large = numbered(2, 2);
        large["data"]["rows"][0]["title"] = "one that is longer".into();
        let mut origin = Origin::new();
        for (sent, end, resets) in [(0, LiveEnd::Alone, 0), (1, LiveEnd::ResetRequired, 2)] {
            let mut consumers = [origin.join(&live, true), origin.join(&live, false)];
            let upstream = origin.open().await;
            for number in 1..=sent {
                upstream.send(numbered(1, number)).unwrap();
                for consumer in &mut consumers {
                    consumer.next().await;
                }
            }
            large["extensions"]["distributed"]["live"]["frame"] = (sent + 1).into();
            upstream.send(large.clone()).unwrap();
            for consumer in &mut consumers {
                assert_eq!(soon(consumer.lease.next()).await.unwrap_err(), end);
            }
            assert_eq!((live.counts().groups, live.counts().resets), (0, resets));
        }
    }

    /// The gateway does not try again by itself: whoever still wants to read
    /// does, at its own pace, and all who do so together open one upstream.
    #[tokio::test]
    async fn an_upstream_that_cannot_be_opened_is_not_tried_again() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let opened = Arc::new(AtomicUsize::new(0));
        let opens = opened.clone();
        let factory: LiveSourceFactory = Arc::new(move |_| {
            opens.fetch_add(1, Ordering::SeqCst);
            async { Err("refused".to_owned()) }.boxed()
        });
        let mut leases: Vec<_> = (0..10)
            .map(|_| {
                let (admission, factory) = (admission(&request()), factory.clone());
                live.join(admission, request(), true, None, factory)
                    .unwrap()
            })
            .collect();
        for lease in &mut leases {
            let end = soon(lease.next()).await.unwrap_err();
            assert_eq!(end, LiveEnd::ResetRequired);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        assert_eq!(live.counts().groups, 0);
    }

    /// Opening it again would not help, so it is not tried for ever.
    #[tokio::test]
    async fn an_upstream_that_starts_with_a_difference_resets_its_consumers() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut consumer = origin.join(&live, true);
        origin.open().await.send(difference(2, 1)).unwrap();
        assert_eq!(
            consumer.lease.next().await.unwrap_err(),
            LiveEnd::ResetRequired
        );
        assert_eq!(live.counts().upstreams, 1);
    }

    /// An upstream that nobody reads any more did not fail, as when a consumer
    /// moved from its own to an older one. One with a frame that cannot be
    /// shared did, and the log says why.
    #[tokio::test]
    async fn only_an_upstream_that_failed_is_logged_as_failed() {
        let logs = common::logs::Logs::new();
        let _here = tracing::dispatcher::set_default(&logs.dispatch());
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut first = origin.join(&live, true);
        let upstream = origin.open().await;
        upstream.send(numbered(5, 1)).unwrap();
        first.next().await;
        let mut second = origin.join_with(&live, resume(4), true);
        let own = origin.open().await;
        own.send(numbered(5, 1)).unwrap();
        second.next().await;
        soon(own.closed()).await;
        assert_eq!((live.counts().groups, live.counts().handoffs), (1, 1));
        let failed = || logs.containing("shared live upstream failed");
        assert_eq!(failed().len(), 0, "{:?}", failed());

        let mut foreign = numbered(6, 2);
        foreign["extensions"]["distributed"]["cacheScope"] = "bob".into();
        upstream.send(foreign).unwrap();
        for consumer in [&mut first, &mut second] {
            let end = consumer.lease.next().await.unwrap_err();
            assert_eq!(end, LiveEnd::ResetRequired);
        }
        let [line] = &failed()[..] else {
            panic!("{:?}", failed());
        };
        let reason = "a frame cannot be shared: Ineligible";
        assert_eq!(line.field("reason"), Some(reason));
    }

    /// One commit is one encoded difference and one encoded complete frame,
    /// however many consumers read it. The rest is copied.
    #[tokio::test]
    async fn a_thousand_consumers_share_one_encoding() {
        let live = NativeLive::new(LiveLimits::default()).unwrap();
        let mut origin = Origin::new();
        let mut consumers: Vec<_> = (0..1000).map(|n| origin.join(&live, n % 2 == 0)).collect();
        let upstream = origin.open().await;
        for frame in [numbered(1, 1), difference(2, 2)] {
            upstream.send(frame).unwrap();
        }
        wait(|| live.counts().frames == 2).await;
        let mut shared = std::collections::HashSet::new();
        for consumer in &mut consumers {
            consumer.next().await;
            let frame = consumer.lease.next().await.unwrap().unwrap();
            shared.insert(Arc::as_ptr(&frame));
            let sent = consumer.lease.text(frame);
            let sent: serde_json::Value = serde_json::from_str(&sent).unwrap();
            let asked = consumer.lease.sent.is_some();
            assert_eq!(sent, if asked { difference(2, 2) } else { titled(2) });
        }
        assert_eq!(shared.len(), 1);
    }

    #[tokio::test]
    async fn a_reset_reaches_a_lease_blocked_on_its_queue() {
        let live = NativeLive::new(LiveLimits {
            queue_frames: 1,
            history_frames: 1,
            ..Default::default()
        })
        .unwrap();
        let factory: LiveSourceFactory = Arc::new(|_| {
            async { Ok(futures_util::stream::iter([Ok(frame(1)), Ok(frame(2))]).boxed()) }.boxed()
        });
        let request = request();
        let mut lease = live
            .join(admission(&request), request, false, None, factory)
            .unwrap();
        wait(|| live.counts().groups == 0).await;
        assert_eq!(lease.interrupted().await, LiveEnd::ResetRequired);
        assert_eq!(lease.next().await.unwrap_err(), LiveEnd::ResetRequired);
        assert_eq!(live.counts().resets, 1);
    }
}
