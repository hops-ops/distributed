//! Portable live sharing state machine. It owns groups, consumers, retained
//! history and safe handoff, and decides what becomes of an upstream; adapters
//! own the lock, clock, spawned upstream driver and consumer queues, all
//! reached through [`LiveRuntime`].
use super::{DeliveryError, FreshnessContext, LiveFrame, LiveKey, LiveLimits, LiveRegistry};
use super::{LiveTicket, OriginAdmission};
use crate::graphql::follow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{atomic::AtomicUsize, Arc};

/// Why a live consumer stopped receiving frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveEnd {
    /// The upstream completed; frames already queued are still delivered.
    Complete,
    /// The answer is too large to share, and the consumer was sent nothing yet:
    /// it goes on with an upstream of its own.
    Alone,
    /// The consumer released its own lease.
    ConsumerLeft,
    /// The consumer's origin identity expired.
    AuthExpired,
    /// A frame could not prove this consumer's retained freshness minima.
    FreshnessPending,
    /// Slow consumer, rejected frame, upstream failure or deadline.
    ResetRequired,
}
impl LiveEnd {
    /// Wire code sent to the client for a terminal end.
    pub fn code(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::ConsumerLeft => "consumer_left",
            Self::AuthExpired => "AUTH_EXPIRED",
            Self::FreshnessPending => "FRESHNESS_PENDING",
            Self::Alone | Self::ResetRequired => "LIVE_RESET_REQUIRED",
        }
    }
}

/// Runtime types an adapter supplies to [`LiveCoordinator`].
pub trait LiveRuntime {
    /// One consumer's bounded queue plus its terminal signal.
    type Outlet: LiveOutlet;
    /// Per-consumer upstream factory; it carries that consumer's credentials.
    type Source: Clone;
    /// Running upstream driver. Dropping it must cancel the upstream.
    type Driver;
}

/// A consumer's queue, written without waiting.
pub trait LiveOutlet {
    /// Queue one frame; false when the queue is full or closed.
    fn offer(&mut self, frame: Arc<LiveFrame>) -> bool;
    /// Signal the terminal end; the outlet is consumed.
    fn close(self, end: LiveEnd);
}

/// One consumer's admitted request and the factory that can open its upstream.
#[derive(Clone)]
pub struct LiveInput<S> {
    /// Fresh origin admission for this consumer.
    pub admission: OriginAdmission,
    /// The consumer's subscription request, after [`super::take_differences`].
    pub request: serde_json::Value,
    /// Retained client freshness minima, if any.
    pub freshness: Option<FreshnessContext>,
    /// Upstream factory under this consumer's credentials.
    pub source: S,
}

/// One opening of a group's upstream. Its driver opens `input.source` for
/// `input.request`, and reads that until `input.admission` expires or
/// [`LiveCoordinator::hear`] says not to.
pub struct LiveUpstream<S> {
    /// The consumer with whose credentials it is opened.
    pub input: LiveInput<S>,
    generation: u64,
    frame_bytes: usize,
    /// The last frame that it sent.
    last: Option<Arc<LiveFrame>>,
}

/// What an upstream said.
pub enum LiveSaid {
    /// A complete frame, and what the upstream says changed in it.
    Frame(LiveFrame, Option<String>),
    /// A frame that does not follow the one before it.
    Misfit,
    /// A frame above `frame_bytes`, or one more than there is room for.
    TooLarge,
    /// It failed, or sent what no consumer may have.
    Failed(String),
    /// It is complete.
    End,
}

impl<S> LiveUpstream<S> {
    /// Make a complete frame of what the upstream sent next, if it is for its
    /// consumers. For a large one this takes a while, and it needs no lock.
    pub fn read(&self, sent: Option<Result<serde_json::Value, String>>) -> LiveSaid {
        let frame = match sent {
            Some(Ok(frame)) => frame,
            Some(Err(reason)) => return LiveSaid::Failed(reason),
            None => return LiveSaid::End,
        };
        let changes = LiveFrame::changes(&frame);
        let last = self.last.as_ref().map(|last| last.payload());
        let Some(payload) = follow(last, frame) else {
            return LiveSaid::Misfit;
        };
        match LiveFrame::from_origin(&self.input.admission, payload, None, self.frame_bytes) {
            Ok(frame) => LiveSaid::Frame(frame, changes),
            Err(DeliveryError::Unavailable) => LiveSaid::TooLarge,
            Err(error) => LiveSaid::Failed(format!("a frame cannot be shared: {error}")),
        }
    }
}

/// Result of a join. `start` means the caller must spawn the group's driver
/// and [`LiveCoordinator::attach`] it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveJoin {
    /// Consumer id; pass to [`LiveCoordinator::leave`] when the lease ends.
    pub id: u64,
    /// Group generation the consumer joined.
    pub generation: u64,
    /// Whether this join created the group.
    pub start: bool,
}

/// Cumulative and current live sharing counters, without identifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveCounts {
    /// Active upstream groups.
    pub groups: usize,
    /// Active consumers.
    pub consumers: usize,
    /// Upstream source attempts.
    pub upstreams: u64,
    /// Consumers ended by anything but completion or their own leave.
    pub resets: u64,
    /// Accepted upstream frames.
    pub frames: u64,
    /// Exact duplicate frames suppressed.
    pub deduplicated: u64,
    /// Consumers moved from an independent replay onto an existing group.
    pub handoffs: u64,
}

struct Group<R: LiveRuntime> {
    key: LiveKey,
    initial: LiveKey,
    consumers: BTreeSet<u64>,
    history: VecDeque<Arc<LiveFrame>>,
    complete_history: bool,
    /// How many differences of its upstreams did not fit since the last one
    /// that did.
    misfits: u8,
    driver: Option<R::Driver>,
}
struct Consumer<R: LiveRuntime> {
    ticket: LiveTicket,
    input: LiveInput<R::Source>,
    outlet: R::Outlet,
}

/// Portable live group/consumer/history state machine. Every method is
/// synchronous and non-blocking; times are passed in by the adapter
/// (`now_ms` monotonic milliseconds, `now` Unix seconds).
pub struct LiveCoordinator<R: LiveRuntime> {
    limits: LiveLimits,
    /// The most bytes that its frames may hold, and those that they do.
    bytes: usize,
    held: Arc<AtomicUsize>,
    registry: LiveRegistry,
    groups: BTreeMap<u64, Group<R>>,
    consumers: BTreeMap<u64, Consumer<R>>,
    next: u64,
    counts: LiveCounts,
}

impl<R: LiveRuntime> LiveCoordinator<R> {
    /// Allocate empty state with validated limits, whose frames hold at most
    /// `bytes` ([`LiveFrame::bytes`]) together.
    pub fn new(limits: LiveLimits, bytes: usize) -> Result<Self, DeliveryError> {
        Ok(Self {
            limits,
            bytes,
            held: Arc::default(),
            registry: LiveRegistry::new(limits)?,
            groups: BTreeMap::new(),
            consumers: BTreeMap::new(),
            next: 0,
            counts: LiveCounts::default(),
        })
    }
    /// The validated limits.
    pub fn limits(&self) -> LiveLimits {
        self.limits
    }
    /// Current and cumulative counters.
    pub fn counts(&self) -> LiveCounts {
        LiveCounts {
            groups: self.groups.len(),
            consumers: self.consumers.len(),
            ..self.counts
        }
    }
    /// Admit a consumer: join an exact-initial group whose history is
    /// complete, or start an independent replay generation. Retained history
    /// is offered to the outlet first; a frame this consumer's minima reject
    /// fails the join with `Pending`.
    pub fn join(
        &mut self,
        input: LiveInput<R::Source>,
        mut outlet: R::Outlet,
        now_ms: u64,
        now: u64,
    ) -> Result<LiveJoin, DeliveryError> {
        let initial = LiveKey::admitted(
            &input.admission,
            &input.request,
            input.freshness.as_ref(),
            now,
        )?;
        self.expire(now_ms);
        let id = self.next.checked_add(1).ok_or(DeliveryError::Unavailable)?;
        self.next = id;
        let key = self
            .groups
            .values()
            .find(|group| {
                group.initial.same_initial(&initial)
                    && group.complete_history
                    && group.consumers.len() < self.limits.consumers
            })
            .map_or_else(|| initial.fork(id), |group| group.key.clone());
        let (ticket, start) = self.registry.join(key.clone(), now_ms)?;
        let generation = ticket.generation();
        if start {
            self.groups.insert(
                generation,
                Group {
                    key,
                    initial,
                    consumers: BTreeSet::new(),
                    history: VecDeque::new(),
                    complete_history: true,
                    misfits: 0,
                    driver: None,
                },
            );
        }
        let Some(group) = self.groups.get_mut(&generation) else {
            self.registry.leave(ticket);
            return Err(DeliveryError::Unavailable);
        };
        for frame in &group.history {
            let error = if !frame.satisfies(&input.admission, input.freshness.as_ref()) {
                DeliveryError::Pending
            } else if !outlet.offer(frame.clone()) {
                DeliveryError::Unavailable
            } else {
                continue;
            };
            // A joiner of an existing group: others keep it alive.
            self.registry.leave(ticket);
            return Err(error);
        }
        group.consumers.insert(id);
        self.consumers.insert(
            id,
            Consumer {
                ticket,
                input,
                outlet,
            },
        );
        Ok(LiveJoin {
            id,
            generation,
            start,
        })
    }
    /// Hand the group its running driver. A group that already ended drops
    /// it at once, which cancels the upstream.
    pub fn attach(&mut self, generation: u64, driver: R::Driver) {
        if let Some(group) = self.groups.get_mut(&generation) {
            group.driver = Some(driver);
        }
    }
    /// The consumer released its lease.
    pub fn leave(&mut self, id: u64) {
        self.remove(id, LiveEnd::ConsumerLeft);
    }
    /// The next upstream to open for a group: with the credentials of the
    /// remaining unexpired consumer with the latest expiry, resuming at the
    /// last retained cursor. `None` when there is none to open: the group ended,
    /// or ends now because nobody in it is admitted any more.
    ///
    /// It asks for differences, whoever of its consumers did: complete frames
    /// are handed on either way, as a consumer joins at any one of them, and
    /// each has to prove its own freshness. An upstream that is opened again
    /// starts with a complete frame, so a second misfit is no accident and would
    /// come again. As any reader of differences, a group then reads on without.
    pub fn upstream(&mut self, generation: u64, now: u64) -> Option<LiveUpstream<R::Source>> {
        let group = self.groups.get(&generation)?;
        let consumers = group.consumers.iter();
        let input = consumers
            .filter_map(|id| Some(&self.consumers.get(id)?.input))
            .filter(|input| input.admission.expires_at > now)
            .max_by_key(|input| input.admission.expires_at);
        let Some(mut input) = input.cloned() else {
            self.end(generation, LiveEnd::AuthExpired);
            return None;
        };
        if group.misfits < 2 {
            ask(&mut input.request, "differences", true.into());
        }
        if let Some(frame) = group.history.back() {
            let cursors = &frame.payload()["extensions"]["distributed"]["live"]["cursors"];
            let resume = serde_json::json!({ "cursors": cursors });
            ask(&mut input.request, "resume", resume);
        }
        self.counts.upstreams = self.counts.upstreams.saturating_add(1);
        Some(LiveUpstream {
            input,
            generation,
            frame_bytes: self.limits.frame_bytes,
            last: None,
        })
    }
    /// Act on what an upstream said: hand a frame on, or end the group. False
    /// when it is to be read no more, and [`Self::upstream`] says whether there
    /// is another one to open.
    pub fn hear(
        &mut self,
        upstream: &mut LiveUpstream<R::Source>,
        said: LiveSaid,
        now_ms: u64,
        now: u64,
    ) -> bool {
        let generation = upstream.generation;
        let Some(group) = self.groups.get_mut(&generation) else {
            return false;
        };
        let reason = match said {
            LiveSaid::Frame(frame, changes) => {
                // What the upstream sent last, and so what the changes are to, is
                // what the group has last: one that was no news to it has the
                // same content.
                let frame = match (group.history.back(), changes) {
                    (Some(last), Some(changes)) => {
                        group.misfits = 0;
                        frame.follows(last, changes)
                    }
                    _ => frame,
                };
                let Ok(frame) = frame.charge(&self.held, self.bytes) else {
                    return self.hear(upstream, LiveSaid::TooLarge, now_ms, now);
                };
                let frame = Arc::new(frame);
                upstream.last = Some(frame.clone());
                return self.emit(generation, frame, now_ms, now);
            }
            LiveSaid::Misfit if upstream.last.is_some() && group.misfits < 2 => {
                group.misfits += 1;
                let misfits = group.misfits;
                tracing::warn!(misfits, "a difference of a live upstream does not fit");
                return false;
            }
            // Opening it again would not repair this: there was nothing that the
            // frame could have followed, or it was to be complete.
            LiveSaid::Misfit => "its frames do not follow each other".to_owned(),
            LiveSaid::TooLarge if group.history.is_empty() => {
                tracing::warn!("a live read is too large to be shared");
                self.end(generation, LiveEnd::Alone);
                return false;
            }
            LiveSaid::TooLarge => "a frame is too large to be shared".to_owned(),
            LiveSaid::Failed(reason) => reason,
            LiveSaid::End => {
                self.end(generation, LiveEnd::Complete);
                return false;
            }
        };
        // It may have failed because its credential expired, which the origin may
        // notice first: then it is opened again with another one.
        if now < upstream.input.admission.expires_at {
            tracing::warn!(reason, "shared live upstream failed");
            self.end(generation, LiveEnd::ResetRequired);
        }
        false
    }
    /// Fan out one upstream frame. False means that nobody of the group is left
    /// to read the next one.
    fn emit(&mut self, generation: u64, frame: Arc<LiveFrame>, now_ms: u64, now: u64) -> bool {
        self.counts.frames = self.counts.frames.saturating_add(1);
        let Some(group) = self.groups.get_mut(&generation) else {
            return false;
        };
        if group
            .history
            .back()
            .is_some_and(|last| last.same_frame(&frame))
        {
            self.counts.deduplicated = self.counts.deduplicated.saturating_add(1);
            return true;
        }
        group.history.push_back(frame.clone());
        // Only a complete history is replayed. Of any other, the last frame is
        // all that is needed.
        group.complete_history &= group.history.len() <= self.limits.history_frames;
        if !group.complete_history {
            group.history.drain(..group.history.len() - 1);
        }
        for id in group.consumers.iter().copied().collect::<Vec<_>>() {
            let Some(consumer) = self.consumers.get_mut(&id) else {
                continue;
            };
            let end = if consumer.input.admission.expires_at <= now {
                LiveEnd::AuthExpired
            } else if !frame.satisfies(&consumer.input.admission, consumer.input.freshness.as_ref())
            {
                LiveEnd::FreshnessPending
            } else if !consumer.outlet.offer(frame.clone()) {
                LiveEnd::ResetRequired
            } else {
                continue;
            };
            self.remove(id, end);
        }
        self.hand_off(generation, &frame, now_ms)
    }
    // Each replay's own frame is queued first. At an equal proven cursor and
    // data, future frames can come from an older group of the same operation
    // without a gap, so the replay's consumers move there.
    fn hand_off(&mut self, generation: u64, frame: &LiveFrame, now_ms: u64) -> bool {
        let Some(group) = self.groups.get(&generation) else {
            return false;
        };
        let Some((target, key)) = self
            .groups
            .range(..generation)
            .find(|(_, target)| {
                target.key.same_operation(&group.key)
                    && target
                        .history
                        .back()
                        .is_some_and(|head| head.same_cursor(frame))
            })
            .map(|(id, target)| (*id, target.key.clone()))
        else {
            return true;
        };
        for id in group.consumers.iter().copied().collect::<Vec<_>>() {
            let Ok((ticket, created)) = self.registry.join(key.clone(), now_ms) else {
                break;
            };
            if created {
                // The target expired meanwhile; nothing to move onto.
                self.registry.leave(ticket);
                break;
            }
            let Some(consumer) = self.consumers.get_mut(&id) else {
                self.registry.leave(ticket);
                continue;
            };
            let old = std::mem::replace(&mut consumer.ticket, ticket);
            self.registry.leave(old);
            if let Some(group) = self.groups.get_mut(&generation) {
                group.consumers.remove(&id);
            }
            if let Some(group) = self.groups.get_mut(&target) {
                group.consumers.insert(id);
            }
            self.counts.handoffs = self.counts.handoffs.saturating_add(1);
        }
        if self
            .groups
            .get(&generation)
            .is_some_and(|group| group.consumers.is_empty())
        {
            self.groups.remove(&generation);
            return false;
        }
        true
    }
    /// End every consumer of a group and drop it (cancelling its driver).
    pub fn end(&mut self, generation: u64, end: LiveEnd) {
        let ids = self
            .groups
            .get(&generation)
            .map(|group| group.consumers.iter().copied().collect::<Vec<_>>())
            .unwrap_or_default();
        for id in ids {
            self.remove(id, end);
        }
        self.groups.remove(&generation);
    }
    // Registry deadlines are the group lifetime; an expired group resets.
    fn expire(&mut self, now_ms: u64) {
        self.registry.expire(now_ms);
        let expired = self
            .groups
            .keys()
            .filter(|generation| !self.registry.contains_generation(**generation))
            .copied()
            .collect::<Vec<_>>();
        for generation in expired {
            self.end(generation, LiveEnd::ResetRequired);
        }
    }
    fn remove(&mut self, id: u64, end: LiveEnd) {
        let Some(consumer) = self.consumers.remove(&id) else {
            return;
        };
        let generation = consumer.ticket.generation();
        if !matches!(
            end,
            LiveEnd::ConsumerLeft | LiveEnd::Complete | LiveEnd::Alone
        ) {
            self.counts.resets = self.counts.resets.saturating_add(1);
        }
        consumer.outlet.close(end);
        let last = self.registry.leave(consumer.ticket);
        if let Some(group) = self.groups.get_mut(&generation) {
            group.consumers.remove(&id);
        }
        if last {
            self.groups.remove(&generation);
        }
    }
}

/// Set `member` of a request's protocol extension.
fn ask(request: &mut serde_json::Value, member: &str, value: serde_json::Value) {
    let mut object = request;
    for key in ["extensions", "distributed"] {
        if !object[key].is_object() {
            object[key] = serde_json::json!({});
        }
        object = &mut object[key];
    }
    object[member] = value;
}

#[cfg(test)]
mod tests {
    use super::super::{LiveSent, OperationKey, OriginIdentity, SnapshotPolicy};
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        rc::Rc,
    };

    const NOW: u64 = 1_000_000;

    /// Everything the state machine did, observed through its runtime seam.
    #[derive(Default)]
    struct Effects {
        queued: BTreeMap<&'static str, Vec<serde_json::Value>>,
        ended: BTreeMap<&'static str, LiveEnd>,
        cancelled: usize,
    }
    type Log = Rc<RefCell<Effects>>;
    struct Test;
    struct Outlet {
        name: &'static str,
        capacity: usize,
        log: Log,
    }
    impl LiveOutlet for Outlet {
        fn offer(&mut self, frame: Arc<LiveFrame>) -> bool {
            let mut log = self.log.borrow_mut();
            let queue = log.queued.entry(self.name).or_default();
            if queue.len() >= self.capacity {
                return false;
            }
            queue.push(frame.payload().clone());
            true
        }
        fn close(self, end: LiveEnd) {
            self.log.borrow_mut().ended.insert(self.name, end);
        }
    }
    struct Driver(Log);
    impl Drop for Driver {
        fn drop(&mut self) {
            self.0.borrow_mut().cancelled += 1;
        }
    }
    impl LiveRuntime for Test {
        type Outlet = Outlet;
        type Source = &'static str;
        type Driver = Driver;
    }

    fn request() -> serde_json::Value {
        serde_json::json!({"query":"subscription Watch { rows { title } }"})
    }
    fn resume(position: u64) -> serde_json::Value {
        let mut request = request();
        request["extensions"] = serde_json::json!({"distributed":{"resume":{"cursors":[
            {"projection":"rows","position":position.to_string(),"token":"old"}]}}});
        request
    }
    fn admission(request: &serde_json::Value, expires_at: u64) -> OriginAdmission {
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
            validated_at: NOW,
            expires_at,
            policy: SnapshotPolicy::Current,
        }
    }
    fn payload(position: u64, proof: &str) -> serde_json::Value {
        serde_json::json!({"data":{"rows":[{"title":"unchanged"}]},"extensions":{"distributed":{
            "protocolVersion":1,"schemaHash":"schema","authorizationGeneration":"policy","cacheScope":"alice","operation":"operation",
            "snapshot":{"recordsComplete":true,"indexesComparable":true,"records":[],"indexes":[{"projection":"rows","scopeToken":"scope","position":position.to_string()}],"observations":[proof]},
            "live":{"mode":"resumable","reset":false,"cursors":[{"projection":"rows","position":position.to_string(),"token":format!("token-{position}")}]}
        }}})
    }
    fn shared(payload: serde_json::Value) -> Arc<LiveFrame> {
        let admission = admission(&request(), NOW + 30);
        Arc::new(LiveFrame::from_origin(&admission, payload, None, 1 << 20).unwrap())
    }
    fn frame(position: u64, proof: &str) -> Arc<LiveFrame> {
        shared(payload(position, proof))
    }
    /// The answer at `position`, each of which has another title, as the
    /// `number`th frame of an upstream that counts them.
    fn numbered(position: u64, number: u64) -> serde_json::Value {
        let index = index(position);
        let mut frame = payload(position, "");
        frame["data"]["rows"][0]["title"] = format!("title {position}").into();
        let protocol = &mut frame["extensions"]["distributed"];
        protocol["snapshot"]["scopeToken"] = "scope".into();
        protocol["snapshot"]["observations"] = serde_json::json!([]);
        protocol["live"]["frame"] = number.into();
        protocol["live"]["cursors"] = serde_json::json!([index["resume"]]);
        protocol["snapshot"]["indexes"] = serde_json::json!([index]);
        frame
    }
    /// What changed from the answer before `position`.
    fn difference(position: u64, number: u64) -> serde_json::Value {
        let title = format!("title {position}");
        let change = serde_json::json!({"items":[[0,{"fields":{"title":{"value":title}}}]]});
        serde_json::json!({"data":null,"extensions":{"distributed":{"protocolVersion":1,"difference":{
            "frame":number,"change":change,"indexes":[index(position)]}}}})
    }
    fn index(position: u64) -> serde_json::Value {
        let position = position.to_string();
        serde_json::json!({"projection":"rows","scopeToken":"scope","position":position,
            "resume":{"projection":"rows","position":position,"token":format!("token-{position}")}})
    }

    struct Harness {
        live: LiveCoordinator<Test>,
        log: Log,
        now_ms: Cell<u64>,
    }
    impl Harness {
        fn new(limits: LiveLimits) -> Self {
            Self::holding(limits, usize::MAX)
        }
        fn holding(limits: LiveLimits, bytes: usize) -> Self {
            Self {
                live: LiveCoordinator::new(limits, bytes).unwrap(),
                log: Log::default(),
                now_ms: Cell::new(0),
            }
        }
        fn join_as(
            &mut self,
            name: &'static str,
            request: serde_json::Value,
            expires_at: u64,
            capacity: usize,
        ) -> Result<LiveJoin, DeliveryError> {
            let input = LiveInput {
                admission: admission(&request, expires_at),
                request,
                freshness: None,
                source: name,
            };
            let outlet = Outlet {
                name,
                capacity,
                log: self.log.clone(),
            };
            let joined = self.live.join(input, outlet, self.now_ms.get(), NOW)?;
            if joined.start {
                self.live
                    .attach(joined.generation, Driver(self.log.clone()));
            }
            Ok(joined)
        }
        fn join(&mut self, name: &'static str) -> LiveJoin {
            self.join_as(name, request(), NOW + 30, 16).unwrap()
        }
        fn emit(&mut self, generation: u64, frame: Arc<LiveFrame>) -> bool {
            self.live.emit(generation, frame, self.now_ms.get(), NOW)
        }
        fn open(&mut self, generation: u64) -> Option<LiveUpstream<&'static str>> {
            self.live.upstream(generation, NOW)
        }
        /// As a driver does with what its upstream sent.
        fn hear(
            &mut self,
            upstream: &mut LiveUpstream<&'static str>,
            sent: Option<Result<serde_json::Value, String>>,
        ) -> bool {
            let said = upstream.read(sent);
            self.live.hear(upstream, said, self.now_ms.get(), NOW)
        }
        fn queued(&self, name: &str) -> Vec<serde_json::Value> {
            self.log
                .borrow()
                .queued
                .get(name)
                .cloned()
                .unwrap_or_default()
        }
        fn ended(&self, name: &str) -> Option<LiveEnd> {
            self.log.borrow().ended.get(name).copied()
        }
        fn cancelled(&self) -> usize {
            self.log.borrow().cancelled
        }
    }

    #[test]
    fn many_consumers_share_one_upstream_and_only_exact_duplicates_are_suppressed() {
        let mut h = Harness::new(LiveLimits::default());
        let names: Vec<&'static str> = (0..100).map(|i| &*format!("c{i}").leak()).collect();
        let joins: Vec<_> = names.iter().map(|name| h.join(name)).collect();
        assert!(joins[0].start);
        assert!(joins[1..]
            .iter()
            .all(|j| !j.start && j.generation == joins[0].generation));
        assert_eq!(
            (h.live.counts().groups, h.live.counts().consumers),
            (1, 100)
        );
        let generation = joins[0].generation;
        assert!(h.emit(generation, frame(1, "first-proof")));
        assert!(h.emit(generation, frame(1, "first-proof")));
        assert!(h.emit(generation, frame(1, "new-confirmation")));
        for name in &names {
            assert_eq!(
                h.queued(name),
                vec![payload(1, "first-proof"), payload(1, "new-confirmation")]
            );
        }
        assert_eq!(
            h.live.counts().deduplicated,
            1,
            "a new proof is a new frame"
        );
        for join in &joins[1..] {
            h.live.leave(join.id);
        }
        assert_eq!((h.live.counts().groups, h.live.counts().consumers), (1, 1));
        assert_eq!(h.cancelled(), 0);
        h.live.leave(joins[0].id);
        assert_eq!((h.live.counts().groups, h.live.counts().consumers), (0, 0));
        assert_eq!(h.cancelled(), 1, "the last leave cancels the upstream");
        assert_eq!(h.live.counts().resets, 0);
    }

    #[test]
    fn a_late_joiner_replays_retained_history_until_it_is_incomplete() {
        let mut h = Harness::new(LiveLimits {
            history_frames: 2,
            ..Default::default()
        });
        let first = h.join("first");
        h.emit(first.generation, frame(1, "a"));
        h.emit(first.generation, frame(2, "b"));
        let late = h.join("late");
        assert_eq!(late.generation, first.generation);
        assert_eq!(h.queued("late"), vec![payload(1, "a"), payload(2, "b")]);
        h.emit(first.generation, frame(3, "c"));
        // History lost frame 1, so an exact initial join can no longer share it,
        // and the rest of it is of no use. Nor is what comes after that.
        for (position, proof) in [(4, "d"), (5, "e")] {
            assert_eq!(h.live.groups[&first.generation].history.len(), 1);
            h.emit(first.generation, frame(position, proof));
        }
        let fresh = h.join("fresh");
        assert!(fresh.start);
        assert_ne!(fresh.generation, first.generation);
        assert!(h.queued("fresh").is_empty());
    }

    #[test]
    fn a_joiner_whose_queue_cannot_take_history_is_refused_without_a_leaked_slot() {
        let mut h = Harness::new(LiveLimits::default());
        let first = h.join("first");
        h.emit(first.generation, frame(1, "a"));
        h.emit(first.generation, frame(2, "b"));
        assert_eq!(
            h.join_as("tiny", request(), NOW + 30, 1),
            Err(DeliveryError::Unavailable)
        );
        assert_eq!(h.live.counts().consumers, 1);
        h.live.leave(first.id);
        assert_eq!(
            h.live.counts().groups,
            0,
            "the refused joiner held no ticket"
        );
        assert_eq!(h.cancelled(), 1);
    }

    #[test]
    fn an_independent_replay_hands_off_at_an_equal_cursor() {
        let mut h = Harness::new(LiveLimits::default());
        let existing = h.join("existing");
        h.emit(existing.generation, frame(1, "existing"));
        let replay = h.join_as("replay", resume(0), NOW + 30, 16).unwrap();
        assert!(
            replay.start,
            "a different resume cursor replays independently"
        );
        assert_eq!(h.live.counts().groups, 2);
        // The replay's own confirmation reaches it before the handoff.
        assert!(!h.emit(replay.generation, frame(1, "replayed-confirmation")));
        assert_eq!(
            h.queued("replay"),
            vec![payload(1, "replayed-confirmation")]
        );
        assert_eq!(h.live.counts().groups, 1);
        assert_eq!(h.live.counts().handoffs, 1);
        assert_eq!(h.cancelled(), 1, "the emptied replay's driver is cancelled");
        assert!(h.emit(existing.generation, frame(2, "next")));
        assert_eq!(h.queued("existing").last(), Some(&payload(2, "next")));
        assert_eq!(h.queued("replay").last(), Some(&payload(2, "next")));
        h.live.leave(existing.id);
        assert_eq!(
            h.cancelled(),
            1,
            "the moved consumer keeps the target alive"
        );
        h.live.leave(replay.id);
        assert_eq!(h.cancelled(), 2);
    }

    #[test]
    fn another_operation_at_the_same_cursor_does_not_hand_off() {
        let mut h = Harness::new(LiveLimits::default());
        let existing = h.join("existing");
        h.emit(existing.generation, frame(1, "existing"));
        let mut other = request();
        other["query"] = "subscription Other { rows { title } }".into();
        let other = h.join_as("other", other, NOW + 30, 16).unwrap();
        assert!(h.emit(other.generation, frame(1, "other")));
        assert_eq!((h.live.counts().groups, h.live.counts().handoffs), (2, 0));
    }

    /// A field may fail only once. Who was told so is told when it is over, though
    /// the data is what it was.
    #[test]
    fn an_answer_without_the_errors_of_the_one_before_is_no_duplicate() {
        let mut h = Harness::new(LiveLimits::default());
        let group = h.join("a").generation;
        let whole = payload(1, "x");
        let mut failed = whole.clone();
        failed["errors"] = serde_json::json!([{"message":"failed"}]);
        for answer in [&whole, &failed, &failed, &whole] {
            assert!(h.emit(group, shared(answer.clone())));
        }
        assert_eq!(h.queued("a"), [whole.clone(), failed, whole]);
        assert_eq!(h.live.counts().deduplicated, 1);
    }

    /// Who is one too many has an upstream of another group, and stays there.
    #[test]
    fn a_group_has_no_more_consumers_than_it_may() {
        let mut h = Harness::new(LiveLimits {
            consumers: 2,
            ..Default::default()
        });
        let full = h.join("a").generation;
        assert_eq!(h.join("b").generation, full);
        let other = h.join("c");
        assert!(other.start);
        for generation in [full, other.generation] {
            assert!(h.emit(generation, frame(1, "x")));
        }
        let counts = h.live.counts();
        assert_eq!(
            (counts.groups, counts.consumers, counts.handoffs),
            (2, 3, 0)
        );
    }

    /// Who moved would go on showing its own answer until the next one. Errors
    /// are part of that: the same read may have failed only once.
    #[test]
    fn another_answer_at_the_same_cursor_does_not_hand_off() {
        for (member, value) in [
            ("data", serde_json::json!({"rows":[{"title":"changed"}]})),
            ("errors", serde_json::json!([{"message":"failed"}])),
        ] {
            let mut h = Harness::new(LiveLimits::default());
            let existing = h.join("existing");
            h.emit(existing.generation, frame(1, "existing"));
            let replay = h.join_as("replay", resume(0), NOW + 30, 16).unwrap();
            let mut other = payload(1, "x");
            other[member] = value;
            assert!(h.emit(replay.generation, shared(other)));
            assert_eq!((h.live.counts().groups, h.live.counts().handoffs), (2, 0));
        }
    }

    #[test]
    fn a_slow_consumer_is_reset_and_its_upstream_released() {
        let mut h = Harness::new(LiveLimits {
            queue_frames: 1,
            history_frames: 1,
            ..Default::default()
        });
        let slow = h.join_as("slow", request(), NOW + 30, 1).unwrap();
        assert!(h.emit(slow.generation, frame(1, "one")));
        assert!(!h.emit(slow.generation, frame(2, "two")));
        assert_eq!(h.ended("slow"), Some(LiveEnd::ResetRequired));
        assert_eq!((h.live.counts().groups, h.live.counts().resets), (0, 1));
        assert_eq!(h.cancelled(), 1);
    }

    /// The join key has the scope, and the driver checks each frame against the
    /// one its upstream was opened for. Were both wrong, nobody would be sent
    /// a frame of another scope either: not when it comes, nor by joining later.
    #[test]
    fn nobody_is_sent_a_frame_of_another_scope() {
        let request = request();
        let mut bob = admission(&request, NOW + 30);
        bob.identity.cache_scope = "bob".into();
        let mut payload = payload(2, "bob's");
        payload["extensions"]["distributed"]["cacheScope"] = "bob".into();
        let foreign = LiveFrame::from_origin(&bob, payload, None, 1 << 20);
        let foreign = Arc::new(foreign.unwrap());

        let mut h = Harness::new(LiveLimits::default());
        let alice = h.join("alice");
        assert!(!h.emit(alice.generation, foreign.clone()));
        assert!(h.queued("alice").is_empty());
        assert_eq!(h.ended("alice"), Some(LiveEnd::FreshnessPending));

        let first = h.join("first");
        let group = h.live.groups.get_mut(&first.generation).unwrap();
        group.history.push_back(foreign);
        let late = h.join_as("late", request, NOW + 30, 16);
        assert_eq!(late, Err(DeliveryError::Pending));
        assert!(h.queued("late").is_empty());
    }

    #[test]
    fn a_shared_upstream_asks_for_differences() {
        let mut h = Harness::new(LiveLimits::default());
        let group = h.join("a").generation;
        let mut asked = request();
        asked["extensions"]["distributed"]["differences"] = true.into();
        assert_eq!(h.open(group).unwrap().input.request, asked);
    }

    #[test]
    fn a_difference_is_followed_and_handed_on_as_the_origin_found_it() {
        let mut h = Harness::new(LiveLimits::default());
        let group = h.join("a").generation;
        let mut upstream = h.open(group).unwrap();
        assert!(h.hear(&mut upstream, Some(Ok(numbered(1, 1)))));
        assert!(h.hear(&mut upstream, Some(Ok(difference(2, 2)))));
        assert_eq!(h.queued("a"), vec![numbered(1, 1), numbered(2, 2)]);
        let history = &h.live.groups[&group].history;
        let (first, second) = (history[0].clone(), history[1].clone());
        let mut sent = LiveSent::new(true);
        sent.text(first.clone());
        let text: serde_json::Value = serde_json::from_str(&sent.text(second.clone())).unwrap();
        assert_eq!(text, difference(2, 2));

        // Who does not ask, or was not sent the first one, gets all of it.
        let mut plain = LiveSent::new(false);
        plain.text(first);
        let mut late = LiveSent::new(true);
        for (sent, number) in [(&mut plain, None), (&mut late, Some(1))] {
            let text: serde_json::Value = serde_json::from_str(&sent.text(second.clone())).unwrap();
            assert_eq!(text["data"], numbered(2, 2)["data"]);
            let frame = &text["extensions"]["distributed"]["live"]["frame"];
            assert_eq!(frame.as_u64(), number);
        }
    }

    /// A difference cannot say what became of errors, so the origin sends the
    /// answer after them complete too. Were one to come, it would not fit.
    #[test]
    fn an_answer_with_errors_is_handed_on_complete_and_so_is_the_next() {
        let errors = serde_json::json!([{"message":"a field has no value"}]);
        let mut failed = numbered(2, 2);
        failed["errors"] = errors.clone();
        let frames = [numbered(1, 1), failed, numbered(3, 3), difference(4, 4)];
        let mut h = Harness::new(LiveLimits::default());
        let group = h.join("a").generation;
        let mut upstream = h.open(group).unwrap();
        for frame in &frames {
            assert!(h.hear(&mut upstream, Some(Ok(frame.clone()))));
        }
        for differences in [false, true] {
            let mut sent = LiveSent::new(differences);
            let history = h.live.groups[&group].history.iter();
            let sent = history.map(|frame| sent.text(frame.clone()));
            for (at, sent) in sent.enumerate() {
                let sent: serde_json::Value = serde_json::from_str(&sent).unwrap();
                let mut whole = numbered(at as u64 + 1, at as u64 + 1);
                if !differences {
                    let live = &mut whole["extensions"]["distributed"]["live"];
                    live.as_object_mut().unwrap().remove("frame");
                }
                if at == 1 {
                    whole["errors"] = errors.clone();
                }
                let changed = differences && at == 3;
                assert_eq!(sent, if changed { difference(4, 4) } else { whole });
            }
        }

        for last in [difference(3, 3), {
            let mut nothing = numbered(3, 3);
            nothing["data"].take();
            nothing["errors"] = errors.clone();
            nothing
        }] {
            let mut h = Harness::new(LiveLimits::default());
            let group = h.join("a").generation;
            let mut upstream = h.open(group).unwrap();
            for frame in &frames[..2] {
                assert!(h.hear(&mut upstream, Some(Ok(frame.clone()))));
            }
            let nothing = last.get("errors").is_some();
            assert!(!h.hear(&mut upstream, Some(Ok(last))));
            assert_eq!(h.queued("a").len(), 2);
            let end = nothing.then_some(LiveEnd::ResetRequired);
            assert_eq!(h.ended("a"), end, "a misfit opens another upstream");
        }
    }

    #[test]
    fn after_two_misfits_an_upstream_is_asked_for_complete_frames() {
        let asks = |upstream: &LiveUpstream<&str>| {
            upstream.input.request["extensions"]["distributed"]["differences"] == true
        };
        let mut h = Harness::new(LiveLimits::default());
        let group = h.join("a").generation;
        let mut position = 0;
        // One that fits in between makes a misfit an accident again.
        for fits in [true, true, false] {
            let mut upstream = h.open(group).unwrap();
            assert!(asks(&upstream));
            position += 1;
            assert!(h.hear(&mut upstream, Some(Ok(numbered(position, 1)))));
            if fits {
                position += 1;
                assert!(h.hear(&mut upstream, Some(Ok(difference(position, 2)))));
            }
            // Nobody hears of it: the group opens another upstream.
            assert!(!h.hear(&mut upstream, Some(Ok(difference(9, 9)))));
            assert_eq!(h.ended("a"), None);
        }
        let mut plain = h.open(group).unwrap();
        assert!(!asks(&plain));
        assert!(h.hear(&mut plain, Some(Ok(numbered(6, 1)))));
        // One that did not ask gets none, so this would only come again.
        assert!(!h.hear(&mut plain, Some(Ok(difference(9, 9)))));
        assert_eq!(h.ended("a"), Some(LiveEnd::ResetRequired));
        let titles = h.queued("a").into_iter();
        let titles: Vec<_> = titles
            .map(|frame| frame["data"]["rows"][0]["title"].clone())
            .collect();
        let expected: Vec<_> = (1..=6).map(|n| format!("title {n}")).collect();
        assert_eq!(titles, expected);
    }

    #[test]
    fn an_upstream_that_starts_with_a_difference_resets_its_consumers() {
        let mut h = Harness::new(LiveLimits::default());
        let group = h.join("a").generation;
        let mut upstream = h.open(group).unwrap();
        assert!(!h.hear(&mut upstream, Some(Ok(difference(1, 1)))));
        assert_eq!(h.ended("a"), Some(LiveEnd::ResetRequired));
    }

    /// What no consumer could be sent is read by each for itself. Who was sent
    /// something holds a result that another reader does not continue.
    #[test]
    fn a_frame_above_the_limit_is_a_reset_only_for_who_was_sent_something() {
        let limits = LiveLimits {
            frame_bytes: 2048,
            ..Default::default()
        };
        let mut large = numbered(2, 2);
        large["data"]["rows"][0]["title"] = "x".repeat(2048).into();
        for (sent, end) in [(0, LiveEnd::Alone), (1, LiveEnd::ResetRequired)] {
            let mut h = Harness::new(limits);
            let group = h.join("a").generation;
            let mut upstream = h.open(group).unwrap();
            if sent == 1 {
                assert!(h.hear(&mut upstream, Some(Ok(numbered(1, 1)))));
            } else {
                large["extensions"]["distributed"]["live"]["frame"] = 1.into();
            }
            assert!(!h.hear(&mut upstream, Some(Ok(large.clone()))));
            large["extensions"]["distributed"]["live"]["frame"] = 2.into();
            assert_eq!(h.ended("a"), Some(end));
            assert_eq!(h.queued("a").len(), sent);
        }
    }

    /// A frame is there as its payload, as text once somebody is sent all of
    /// it, and as what changed. Its bytes are free when nobody has it.
    #[test]
    fn frames_hold_no_more_bytes_than_there_is_room_for() {
        let length = |value: &serde_json::Value| value.to_string().len();
        let changes = LiveFrame::changes(&difference(2, 2)).unwrap().len();
        let room = 2 * (length(&numbered(1, 1)) + length(&numbered(2, 2))) + changes;
        for (room, end) in [(room, None), (room - 1, Some(LiveEnd::ResetRequired))] {
            let mut h = Harness::holding(LiveLimits::default(), room);
            let group = h.join("a").generation;
            let mut upstream = h.open(group).unwrap();
            assert!(h.hear(&mut upstream, Some(Ok(numbered(1, 1)))));
            assert_eq!(
                h.hear(&mut upstream, Some(Ok(difference(2, 2)))),
                end.is_none()
            );
            assert_eq!(h.ended("a"), end);
            let held = |h: &Harness| h.live.held.load(std::sync::atomic::Ordering::Relaxed);
            assert_eq!(end.is_none(), held(&h) == room);
            h.live.end(group, LiveEnd::Complete);
            drop(upstream);
            assert_eq!(held(&h), 0);
        }
        // With no room for a first frame its consumer reads alone.
        let mut h = Harness::holding(LiveLimits::default(), 2 * length(&numbered(1, 1)) - 1);
        let group = h.join("a").generation;
        let mut upstream = h.open(group).unwrap();
        assert!(!h.hear(&mut upstream, Some(Ok(numbered(1, 1)))));
        assert_eq!(h.ended("a"), Some(LiveEnd::Alone));
    }

    /// An origin ends a subscription when its credential expires, which it may
    /// notice before this side does not wait for it any more.
    #[test]
    fn an_upstream_that_fails_with_its_credential_is_opened_with_another() {
        for (now, ended) in [(NOW, Some(LiveEnd::ResetRequired)), (NOW + 1, None)] {
            let mut h = Harness::new(LiveLimits::default());
            let group = h.join_as("early", request(), NOW + 1, 16).unwrap();
            let group = group.generation;
            let mut upstream = h.open(group).unwrap();
            h.join("later");
            let said = upstream.read(Some(Err("token expired".into())));
            assert!(!h.live.hear(&mut upstream, said, 0, now));
            assert_eq!(h.ended("later"), ended);
            let next = h.live.upstream(group, now);
            assert_eq!(
                next.map(|next| next.input.source),
                ended.is_none().then_some("later")
            );
        }
    }

    #[test]
    fn expired_consumers_end_and_never_authorize_the_upstream() {
        let mut h = Harness::new(LiveLimits::default());
        let early = h.join_as("early", request(), NOW + 1, 16).unwrap();
        let later = h.join_as("later", request(), NOW + 30, 16).unwrap();
        // At expiry the upstream reconnects under the remaining consumer.
        for now in [NOW, NOW + 1] {
            let upstream = h.live.upstream(early.generation, now).unwrap();
            assert_eq!(upstream.input.source, "later");
        }
        h.emit(early.generation, frame(1, "before"));
        assert!(h.live.emit(early.generation, frame(2, "after"), 0, NOW + 1));
        assert_eq!(h.ended("early"), Some(LiveEnd::AuthExpired));
        let both = vec![payload(1, "before"), payload(2, "after")];
        assert_eq!(h.queued("later"), both);
        let resumed = h.live.upstream(later.generation, NOW + 1).unwrap();
        assert_eq!(
            resumed.input.request["extensions"]["distributed"]["resume"]["cursors"],
            payload(2, "after")["extensions"]["distributed"]["live"]["cursors"],
            "a reconnect resumes at the newest cursor, not at the first one"
        );
        assert!(h.live.upstream(later.generation, NOW + 30).is_none());
        assert_eq!(h.ended("later"), Some(LiveEnd::AuthExpired));
        assert_eq!(h.live.counts().upstreams, 3);
    }

    #[test]
    fn a_frame_that_no_consumer_may_have_resets_the_whole_group() {
        let mut h = Harness::new(LiveLimits::default());
        let a = h.join("a");
        h.join("b");
        let mut upstream = h.open(a.generation).unwrap();
        let mut foreign = payload(1, "bob's");
        foreign["extensions"]["distributed"]["cacheScope"] = "bob".into();
        assert!(!h.hear(&mut upstream, Some(Ok(foreign))));
        assert_eq!(h.ended("a"), Some(LiveEnd::ResetRequired));
        assert_eq!(h.ended("b"), Some(LiveEnd::ResetRequired));
        assert_eq!((h.live.counts().groups, h.live.counts().resets), (0, 2));
        assert_eq!(h.cancelled(), 1);
    }

    #[test]
    fn completion_ends_consumers_without_counting_a_reset() {
        let mut h = Harness::new(LiveLimits::default());
        let a = h.join("a");
        let mut upstream = h.open(a.generation).unwrap();
        assert!(!h.hear(&mut upstream, None));
        assert_eq!(h.ended("a"), Some(LiveEnd::Complete));
        assert_eq!(h.live.counts().resets, 0);
        assert_eq!(h.cancelled(), 1);
    }

    #[test]
    fn the_group_lifetime_resets_its_consumers_on_the_next_join() {
        let mut h = Harness::new(LiveLimits {
            lifetime_ms: 1000,
            ..Default::default()
        });
        let old = h.join("old");
        h.now_ms.set(1000);
        let new = h.join("new");
        assert_eq!(h.ended("old"), Some(LiveEnd::ResetRequired));
        assert!(new.start);
        assert_ne!(new.generation, old.generation);
        assert_eq!(h.cancelled(), 1);
    }

    #[test]
    fn a_full_registry_refuses_to_share() {
        let mut h = Harness::new(LiveLimits {
            groups: 1,
            ..Default::default()
        });
        h.join("shared");
        assert_eq!(
            h.join_as("replay", resume(0), NOW + 30, 16),
            Err(DeliveryError::Unavailable)
        );
        assert_eq!(h.live.counts().consumers, 1);
    }

    #[test]
    fn a_group_that_ended_before_its_driver_attached_cancels_it() {
        let mut h = Harness::new(LiveLimits::default());
        let a = h.join("a");
        h.live.end(a.generation, LiveEnd::ResetRequired);
        assert_eq!(h.cancelled(), 1);
        h.live.attach(a.generation, Driver(h.log.clone()));
        assert_eq!(h.cancelled(), 2);
    }
}
