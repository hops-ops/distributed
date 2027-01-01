use crate::gateway::delivery::*;
use futures_channel::{mpsc, oneshot};
use futures_util::future::{select, AbortHandle, Abortable, Either};
use futures_util::{future::LocalBoxFuture, stream::LocalBoxStream, StreamExt, TryFutureExt};
use std::{
    cell::RefCell,
    pin::pin,
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};

pub(super) type LiveSource = LocalBoxStream<'static, Result<serde_json::Value, String>>;
pub(super) type LiveSourceFactory =
    Rc<dyn Fn(serde_json::Value) -> LocalBoxFuture<'static, Result<LiveSource, String>>>;

/// Local channels and an abortable local task for the portable live state
/// machine.
pub(super) struct Worker;
pub(super) struct Outlet {
    frames: mpsc::Sender<Arc<LiveFrame>>,
    end: oneshot::Sender<LiveEnd>,
}
impl LiveOutlet for Outlet {
    fn offer(&mut self, frame: Arc<LiveFrame>) -> bool {
        self.frames.try_send(frame).is_ok()
    }
    fn close(self, end: LiveEnd) {
        let _ = self.end.send(end);
    }
}
pub(super) struct Driver(AbortHandle);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}
impl LiveRuntime for Worker {
    type Outlet = Outlet;
    type Source = LiveSourceFactory;
    type Driver = Driver;
}

/// Local stream drivers are owned by their groups; removing the last consumer
/// aborts the upstream and releases its socket/stream, including on disconnect.
pub(super) struct WorkerLive {
    state: RefCell<LiveCoordinator<Worker>>,
    limits: LiveLimits,
    started: u64,
}
pub(super) struct LiveLease {
    id: u64,
    owner: Rc<WorkerLive>,
    frames: mpsc::Receiver<Arc<LiveFrame>>,
    end: oneshot::Receiver<LiveEnd>,
    expiry: u64,
    terminal: Option<LiveEnd>,
    sent: LiveSent,
}
impl Drop for LiveLease {
    fn drop(&mut self) {
        if let Ok(mut state) = self.owner.state.try_borrow_mut() {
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
                let frame = self.frames.next().await;
                return self.unexpired(frame);
            }
            enum Event {
                End(LiveEnd),
                Frame(Option<Arc<LiveFrame>>),
            }
            let next = async {
                match select(Box::pin(&mut self.end), Box::pin(self.frames.next())).await {
                    Either::Left((end, _)) => Event::End(end.unwrap_or(LiveEnd::ResetRequired)),
                    Either::Right((frame, _)) => Event::Frame(frame),
                }
            };
            match super::timer::deadline(remaining, next).await {
                Err(_) => return Err(LiveEnd::AuthExpired),
                Ok(Event::End(end)) => self.terminal = Some(end),
                Ok(Event::Frame(frame)) => return self.unexpired(frame),
            }
        }
    }
    /// What the consumer is sent for `frame`, the next one.
    pub(super) fn text(&mut self, frame: Arc<LiveFrame>) -> String {
        self.sent.text(frame)
    }
    fn unexpired<T>(&self, frame: T) -> Result<T, LiveEnd> {
        if super::now() >= self.expiry {
            Err(LiveEnd::AuthExpired)
        } else {
            Ok(frame)
        }
    }
    // A reset/expiry interrupts a blocked delivery acknowledgement. Normal
    // completion preserves already-queued frames before the complete packet.
    pub(super) async fn interrupted(&mut self) -> LiveEnd {
        let remaining = Duration::from_secs(self.expiry.saturating_sub(super::now()));
        if remaining.is_zero() {
            return LiveEnd::AuthExpired;
        }
        let end = match self.terminal {
            Some(end) => end,
            None => match super::timer::deadline(remaining, &mut self.end).await {
                Ok(end) => *self.terminal.insert(end.unwrap_or(LiveEnd::ResetRequired)),
                Err(_) => return LiveEnd::AuthExpired,
            },
        };
        if end != LiveEnd::Complete {
            return end;
        }
        let _ = super::timer::Timer::new(remaining.as_millis() as u64).await;
        LiveEnd::AuthExpired
    }
}

impl WorkerLive {
    /// Its frames hold at most `bytes`.
    pub(super) fn new(
        limits: LiveLimits,
        bytes: usize,
    ) -> Result<Rc<Self>, crate::gateway::GatewayError> {
        let state = LiveCoordinator::new(limits, bytes)
            .map_err(|_| crate::gateway::GatewayError("invalid live limits"))?;
        Ok(Rc::new(Self {
            state: RefCell::new(state),
            limits,
            started: worker::Date::now().as_millis(),
        }))
    }
    fn now_ms(&self) -> u64 {
        worker::Date::now().as_millis().saturating_sub(self.started)
    }
    pub(super) fn counts(&self) -> LiveCounts {
        self.state
            .try_borrow()
            .map_or_else(|_| LiveCounts::default(), |state| state.counts())
    }
    /// Join the shared read that `request` asks for. Whether this consumer
    /// wants `differences` is its own business and not part of `request`.
    pub(super) fn join(
        self: &Rc<Self>,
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
            .try_borrow_mut()
            .map_err(|_| DeliveryError::Unavailable)?
            .join(input, Outlet { frames, end }, self.now_ms(), super::now())?;
        if joined.start {
            let weak = Rc::downgrade(self);
            let generation = joined.generation;
            let lifetime = Duration::from_millis(self.limits.lifetime_ms);
            let (handle, registration) = AbortHandle::new_pair();
            // The group owns the abort handle; the driver holds only Weak so
            // the coordinator can be dropped cleanly.
            worker::wasm_bindgen_futures::spawn_local(async move {
                let task = async move {
                    let _ = super::timer::deadline(lifetime, drive(&weak, generation)).await;
                    if let Some(owner) = weak.upgrade() {
                        if let Ok(mut state) = owner.state.try_borrow_mut() {
                            state.end(generation, LiveEnd::ResetRequired);
                        }
                    }
                };
                let _ = Abortable::new(task, registration).await;
            });
            let driver = Driver(handle);
            if let Ok(mut state) = self.state.try_borrow_mut() {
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
            sent: LiveSent::new(differences),
        })
    }
    fn upstream(&self, generation: u64) -> Option<LiveUpstream<LiveSourceFactory>> {
        let mut state = self.state.try_borrow_mut().ok()?;
        state.upstream(generation, super::now())
    }
    fn hear(&self, upstream: &mut LiveUpstream<LiveSourceFactory>, said: LiveSaid) -> bool {
        let state = self.state.try_borrow_mut();
        state.is_ok_and(|mut state| state.hear(upstream, said, self.now_ms(), super::now()))
    }
}
/// Read each upstream of a group for as long as the coordinator says so and its
/// credential lasts.
async fn drive(owner: &Weak<WorkerLive>, generation: u64) {
    let next = || owner.upgrade()?.upstream(generation);
    while let Some(mut upstream) = next() {
        let input = &upstream.input;
        let expiry = Duration::from_secs(input.admission.expires_at.saturating_sub(super::now()));
        let sent = (input.source)(input.request.clone()).try_flatten_stream();
        let read = async {
            let mut sent = pin!(sent);
            loop {
                let said = upstream.read(sent.next().await);
                let owner = owner.upgrade();
                if !owner.is_some_and(|owner| owner.hear(&mut upstream, said)) {
                    return;
                }
            }
        };
        let _ = super::timer::deadline(expiry, read).await;
    }
}
