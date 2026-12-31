//! Live queries: one shared producer per distinct read, fanned out.
//!
//! Every live root — a catalog plan or an external read — is a `LiveRead`.
//! Subscribers whose reads have the same key share one entry of a
//! `LiveRegistry` and its one producer loop:
//!
//! 1. The first subscriber creates the entry; the producer's first execution
//!    is that subscriber's first frame. A later subscriber opens with its own
//!    execution (it may resume from its own cursors), then follows the entry.
//! 2. The producer waits in the [`ChangeHub`], which wakes it only for a
//!    change that can alter its last result (`super::live_engine`). It then
//!    executes once and publishes the frame to every subscriber.
//! 3. Each subscriber keeps its own hash gate and protocol envelope. A frame
//!    whose replay starts where the subscriber's last frame ended is taken as
//!    is; otherwise (the subscriber joined between frames, or skipped one
//!    while it was slow) the subscriber executes once from its own cursors.
//! 4. A subscriber that asked for differences is sent what changed, when its
//!    last frame is the one the producer compared with, and the complete frame
//!    otherwise. The difference is found once for all; each subscriber numbers
//!    its own frames.
//!
//! Publishing never waits on a subscriber: the entry holds only the latest
//! frame, so a slow subscriber skips frames instead of stalling the others.
//! Once every subscriber has taken it the entry holds no frame at all: an idle
//! read keeps which changes alter its result, not the result. If a subscriber
//! asked for differences, it also keeps an outline of the result: its hashes.
//! The producer's executions are exclusive on the entry and a subscriber's own
//! are shared, so a published frame is always newer than any own execution a
//! subscriber delivered before it. At most `live_concurrency` live executions
//! (first reads, refreshes and catch-ups) run at once per engine.
//!
//! A failed execution is terminal (`docs/live-query-delivery.md`): a failed
//! shared execution ends every subscriber of the entry with that one error,
//! and the entry is gone before anyone else can join it. Protocol frame
//! metadata is a FIFO consumed by each emitted response, so it is recorded
//! only at the moment its value is yielded. When the last subscriber leaves,
//! the producer stops and the entry is removed.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use async_graphql::Value;
use futures_util::stream::BoxStream;
use futures_util::Stream;
use tokio::sync::{broadcast, oneshot, RwLock, Semaphore};
use tokio::time::Instant;

use crate::read_model::ReadModelChange;

use super::compile::{BindValue, QueryPlan, SqlPlan};
use super::difference::{difference, Change, Outline};
use super::engine::EngineInner;
use super::execute::{execute_plan, ProtocolEvidence, ProtocolRead};
use super::external_roots::{ExternalKey, ExternalRead};
use super::live_engine::{HeldRows, Interest, LiveEngine, Offer, ReadId, RowRead, Scan};
use super::protocol::{
    DistributedDifference, DistributedLiveMode, ProtocolResponseAccumulator, RequestedLiveResume,
    TokenScope,
};
use super::schema::client_error;
use super::surface::Surface;

/// Live executions (first reads, refreshes, catch-ups) one engine runs at
/// once unless [`GraphqlEngineBuilder::live_concurrency`] says otherwise.
///
/// [`GraphqlEngineBuilder::live_concurrency`]: super::GraphqlEngineBuilder::live_concurrency
pub const DEFAULT_LIVE_CONCURRENCY: usize = 8;

/// How long a read waits for more changes to coalesce when every read of its
/// table or its row policy wakes with it.
const DEBOUNCE: Duration = Duration::from_millis(100);

/// The least time between two executions of a read that is woken for its own
/// rows. The first change after a quiet spell executes at once; a burst
/// costs one execution per interval and no frame waits longer than it.
const ROUTED_INTERVAL: Duration = Duration::from_millis(25);

/// Fan-out hub for read-model change notifications: it wakes the live reads a
/// change can alter and no others.
#[derive(Clone, Debug, Default)]
pub struct ChangeHub {
    engine: Arc<Mutex<LiveEngine<oneshot::Sender<()>>>>,
}

impl ChangeHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Active live producers (one per shared live read).
    pub fn subscriber_count(&self) -> usize {
        lock(&self.engine).len()
    }

    /// Publish a change. An empty table set means "everything changed" (the
    /// lag signal the forwarder sends).
    pub fn publish(&self, change: ReadModelChange) {
        let woken = lock(&self.engine).publish(change);
        for wake in woken {
            // A producer that stopped meanwhile needs no waking.
            let _ = wake.send(());
        }
    }

    /// Forward an external receiver into this hub until the source closes.
    pub fn spawn_forward_from(&self, mut rx: broadcast::Receiver<ReadModelChange>) {
        let hub = self.clone();
        tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(change) => hub.publish(change),
                    // Empty tables = all-dirty for subscribers.
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        hub.publish(ReadModelChange::default());
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Look rows up for the scans of `read` until it is dropped.
    pub(crate) fn watch(&self, read: &mut RowRead) {
        // A client's filter is taken apart before anyone waits for the lock.
        let ways = read.scans.iter().map(Scan::ways).collect();
        lock(&self.engine).watch(read, ways);
    }

    fn changes(&self) -> Changes {
        Changes {
            engine: Arc::downgrade(&self.engine),
            read: lock(&self.engine).open(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The hub's changes as one producer sees them, from when it was opened. It
/// does not keep the hub alive.
struct Changes {
    engine: Weak<Mutex<LiveEngine<oneshot::Sender<()>>>>,
    read: ReadId,
}

impl Changes {
    /// The next change the read has not seen, waiting for one that offers
    /// what `interest` asks for. `None` once the hub is gone.
    async fn next(&self, interest: &Interest) -> Option<Arc<Offer>> {
        loop {
            let woken = {
                let engine = self.engine.upgrade()?;
                let mut engine = lock(&engine);
                if let Some(offer) = engine.next(self.read) {
                    return Some(offer);
                }
                let (wake, woken) = oneshot::channel();
                engine.wait(self.read, interest, wake);
                woken
            };
            woken.await.ok()?;
        }
    }

    /// An execution that starts now sees every change published so far.
    fn skip(&self) {
        if let Some(engine) = self.engine.upgrade() {
            lock(&engine).skip(self.read);
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.upgrade() {
            lock(&engine).close(self.read);
        }
    }
}

// Yield `Value` (not FieldValue<'static>) so HRTB `Into<FieldValue<'a>>` holds for any 'a.
type LiveItem = Result<Value, async_graphql::Error>;

/// Stream of GraphQL field values for one live subscription.
pub struct LiveQueryStream {
    inner: BoxStream<'static, LiveItem>,
}

impl Stream for LiveQueryStream {
    type Item = LiveItem;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.inner.as_mut().poll_next(cx)
    }
}

/// One live execution's result, as every subscriber of its read sees it.
pub(crate) struct LiveFrame<M> {
    pub(crate) value: Value,
    /// The hash gate's key: a frame equal to the last one is not pushed.
    pub(crate) hash: u64,
    /// Where the next execution resumes from.
    pub(crate) next: RequestedLiveResume,
    /// What each subscriber records with the value (protocol evidence).
    pub(crate) meta: M,
}

pub(crate) type LiveResult<T> = Result<T, async_graphql::Error>;

/// A read a live producer re-executes, independent of who subscribed to it.
pub(crate) trait LiveRead: Send + Sync + 'static {
    /// What each subscriber records with a frame.
    type Meta: Send + Sync + 'static;
    /// What decides which changes alter a frame: all that a producer keeps of
    /// it while it waits.
    type Held: Send + Sync + 'static;

    /// Execute once, replaying from `resume`.
    fn execute(
        &self,
        resume: RequestedLiveResume,
    ) -> impl Future<Output = LiveResult<(LiveFrame<Self::Meta>, Self::Held)>> + Send + '_;

    /// Whether `change` can alter the read whose last frame held `held`.
    fn touched_by(&self, held: &Self::Held, change: &ReadModelChange) -> bool;

    /// Which changes to offer to [`touched_by`](Self::touched_by) while the
    /// read waits: at least every one it accepts.
    fn interest(&self, _held: &Self::Held) -> Interest {
        Interest::any_change()
    }

    /// What tells the rows of a frame apart, so that the next one can say what
    /// changed. A read without it sends complete frames only.
    fn evidence(_meta: &Self::Meta) -> Option<&ProtocolEvidence> {
        None
    }
}

/// Records a frame's metadata into one subscriber's response envelope, and
/// returns the value of the response. With a difference from the subscriber's
/// last frame, it may record that instead of the frame.
pub(crate) type Record<M> =
    Box<dyn FnMut(&LiveFrame<M>, Option<&Difference>) -> LiveResult<Value> + Send>;

/// What a published frame shows that the one before it did not.
pub(crate) struct Difference {
    /// The hash of the frame before it.
    base: u64,
    change: Option<Change>,
}

/// The live registries of one engine, sharing one execution bound.
pub(crate) struct LiveRegistries {
    pub(crate) plans: LiveRegistry<PlanKey, PlanRead>,
    pub(crate) external: LiveRegistry<ExternalKey, ExternalRead>,
}

impl LiveRegistries {
    pub(crate) fn new(concurrency: usize) -> Self {
        let permits = Arc::new(Semaphore::new(concurrency));
        Self {
            plans: LiveRegistry::new(Arc::clone(&permits)),
            external: LiveRegistry::new(permits),
        }
    }

    /// Live subscription streams across every shared read.
    pub(crate) fn subscriber_count(&self) -> usize {
        self.plans.subscriber_count() + self.external.subscriber_count()
    }
}

/// Shared live reads by key.
pub(crate) struct LiveRegistry<K, R: LiveRead> {
    entries: Arc<Entries<K, R>>,
    permits: Arc<Semaphore>,
}

type Entries<K, R> = Mutex<HashMap<Arc<K>, Entry<R>>>;

struct Entry<R: LiveRead> {
    frames: broadcast::WeakSender<Arc<Published<R::Meta>>>,
    shared: Weak<Shared<R>>,
}

struct Published<M> {
    /// Where this execution replayed from.
    resumed: RequestedLiveResume,
    result: LiveResult<LiveFrame<M>>,
    /// For the subscribers that asked, when the two frames can be compared.
    difference: Option<Difference>,
}

/// What a producer and its subscribers share.
struct Shared<R> {
    read: R,
    /// The producer's executions take it exclusively, a subscriber's own
    /// executions shared, so a frame published after a subscriber's own
    /// execution was read from a newer snapshot.
    order: RwLock<()>,
    permits: Arc<Semaphore>,
    /// A subscriber has asked for differences.
    differences: AtomicBool,
}

impl<K, R> LiveRegistry<K, R>
where
    K: Eq + Hash + Send + Sync + 'static,
    R: LiveRead,
{
    fn new(permits: Arc<Semaphore>) -> Self {
        Self {
            entries: Arc::default(),
            permits,
        }
    }

    /// Follow the live read `key`, creating it from `read` when nobody does
    /// yet. `resume` is where this subscriber's first frame replays from, and
    /// `differences` whether `record` can use one.
    pub(crate) fn subscribe(
        &self,
        hub: &ChangeHub,
        key: K,
        resume: RequestedLiveResume,
        differences: bool,
        read: impl FnOnce() -> R,
        record: Record<R::Meta>,
    ) -> LiveQueryStream {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let existing = entries
            .get(&key)
            .and_then(|entry| Some((entry.frames.upgrade()?, entry.shared.upgrade()?)));
        let (frames, shared, joined) = match existing {
            Some((sender, shared)) => (sender.subscribe(), shared, true),
            None => {
                // Room for the latest frame only, dropped once taken by all.
                let (sender, frames) = broadcast::channel(1);
                let key = Arc::new(key);
                let shared = Arc::new(Shared {
                    read: read(),
                    order: RwLock::new(()),
                    permits: Arc::clone(&self.permits),
                    differences: AtomicBool::new(differences),
                });
                entries.insert(
                    Arc::clone(&key),
                    Entry {
                        frames: sender.downgrade(),
                        shared: Arc::downgrade(&shared),
                    },
                );
                let producer = Producer {
                    key,
                    entries: Arc::clone(&self.entries),
                    frames: sender,
                    shared: Arc::clone(&shared),
                };
                // Listen before the first read so no change slips between.
                tokio::spawn(producer.run(hub.changes(), resume.clone()));
                (frames, shared, false)
            }
        };
        drop(entries);
        if differences {
            shared.differences.store(true, Ordering::Relaxed);
        }
        let subscriber = Subscriber {
            shared,
            frames,
            resume,
            own_first: joined,
            last_hash: None,
            record,
            done: false,
        };
        LiveQueryStream {
            inner: Box::pin(futures_util::stream::unfold(
                subscriber,
                |mut subscriber| async move {
                    let item = subscriber.next().await?;
                    Some((item, subscriber))
                },
            )),
        }
    }

    /// Subscription streams following this registry's reads (each holds one
    /// receiver of its read's frame channel).
    fn subscriber_count(&self) -> usize {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries
            .values()
            .filter_map(|entry| entry.frames.upgrade())
            .map(|frames| frames.receiver_count())
            .sum()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.lock().unwrap().len()
    }
}

struct Producer<K, R: LiveRead> {
    key: Arc<K>,
    entries: Arc<Entries<K, R>>,
    frames: broadcast::Sender<Arc<Published<R::Meta>>>,
    shared: Arc<Shared<R>>,
}

impl<K, R> Producer<K, R>
where
    K: Eq + Hash + Send + Sync + 'static,
    R: LiveRead,
{
    async fn run(self, changes: Changes, first: RequestedLiveResume) {
        let shared = Arc::clone(&self.shared);
        let mut resume = first;
        let mut started = Instant::now();
        let mut last: Option<R::Held> = None;
        // The last frame's hash and outline.
        let mut outline: Option<(u64, Outline)> = None;
        loop {
            if let Some(held) = &last {
                // Wait for a change to what the last frame read.
                let interest = shared.read.interest(held);
                let offer = loop {
                    let Some(offer) = self.while_watched(changes.next(&interest)).await else {
                        return;
                    };
                    match offer {
                        Some(offer) if shared.read.touched_by(held, &offer.change) => break offer,
                        Some(_) => continue,
                        None => return self.retire(None),
                    }
                };
                let settled = if offer.singles_out(&interest) {
                    started + ROUTED_INTERVAL
                } else {
                    Instant::now() + DEBOUNCE
                };
                if self
                    .while_watched(tokio::time::sleep_until(settled))
                    .await
                    .is_none()
                {
                    return;
                }
            }
            // Lock, then permit: whoever holds a permit is executing, never
            // waiting, so the two cannot deadlock.
            let Some(_order) = self.while_watched(shared.order.write()).await else {
                return;
            };
            let Some(Ok(_permit)) = self.while_watched(shared.permits.acquire()).await else {
                return;
            };
            changes.skip();
            started = Instant::now();
            // Boxed so that a waiting producer does not carry the space its
            // execution needs.
            let execution = Box::pin(shared.read.execute(resume.clone()));
            let Some(result) = self.while_watched(execution).await else {
                return;
            };
            let (frame, held) = match result {
                Ok(result) => result,
                Err(error) => return self.retire(Some(error)),
            };
            let resumed = std::mem::replace(&mut resume, frame.next.clone());
            let difference = self.compare(&mut outline, &frame);
            // Published while the order lock is held.
            self.publish(resumed, Ok(frame), difference);
            last = Some(held);
        }
    }

    /// What `frame` shows that the last one did not, for the subscribers that
    /// asked. `None` when there is nothing to compare it with, or it has
    /// nothing in common with it.
    fn compare(
        &self,
        last: &mut Option<(u64, Outline)>,
        frame: &LiveFrame<R::Meta>,
    ) -> Option<Difference> {
        let same = last.as_ref().is_some_and(|(hash, _)| *hash == frame.hash);
        if same || !self.shared.differences.load(Ordering::Relaxed) {
            return None;
        }
        let evidence = R::evidence(&frame.meta)?;
        let outlined = last.as_ref().map(|(_, outline)| outline);
        let (change, outline) = difference(outlined, &frame.value, &evidence.snapshot);
        let (base, _) = last.replace((frame.hash, outline))?;
        let whole = matches!(change, Some(Change::Whole { .. }));
        (!whole).then_some(Difference { base, change })
    }

    /// Run `work` unless every subscriber leaves first (`None`: stop).
    async fn while_watched<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                output = &mut work => return Some(output),
                _ = self.frames.closed() => {
                    let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                    // A subscriber may have joined since: joining holds this lock.
                    if self.frames.receiver_count() == 0 {
                        self.remove(&mut entries);
                        return None;
                    }
                }
            }
        }
    }

    fn publish(
        &self,
        resumed: RequestedLiveResume,
        result: LiveResult<LiveFrame<R::Meta>>,
        difference: Option<Difference>,
    ) {
        // Fails only when nobody is left to see it.
        let _ = self.frames.send(Arc::new(Published {
            resumed,
            result,
            difference,
        }));
    }

    /// Stop for good, publishing a `failure` to every subscriber first.
    /// Nobody can join between the two: joining holds the registry lock.
    fn retire(self, failure: Option<async_graphql::Error>) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(error) = failure {
            self.publish(RequestedLiveResume::Absent, Err(error), None);
        }
        self.remove(&mut entries);
        // Dropping the sender ends every subscriber that has nothing left.
    }

    fn remove(&self, entries: &mut HashMap<Arc<K>, Entry<R>>) {
        let ours = entries
            .get(&self.key)
            .and_then(|entry| entry.frames.upgrade())
            .is_some_and(|frames| frames.same_channel(&self.frames));
        if ours {
            entries.remove(&self.key);
        }
    }
}

struct Subscriber<R: LiveRead> {
    shared: Arc<Shared<R>>,
    frames: broadcast::Receiver<Arc<Published<R::Meta>>>,
    /// Where this subscriber's next frame must replay from.
    resume: RequestedLiveResume,
    /// Joined an existing entry: the first frame is its own execution.
    own_first: bool,
    last_hash: Option<u64>,
    record: Record<R::Meta>,
    done: bool,
}

impl<R: LiveRead> Subscriber<R> {
    async fn next(&mut self) -> Option<LiveItem> {
        if self.done {
            return None;
        }
        loop {
            let own;
            let published;
            let mut difference = None;
            let result = if std::mem::take(&mut self.own_first) {
                own = self.execute_own().await;
                &own
            } else {
                published = match self.frames.recv().await {
                    Ok(latest) => latest,
                    // Skipped frames: the latest one is next.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    // The producer is gone with nothing new: the stream ends.
                    Err(broadcast::error::RecvError::Closed) => return None,
                };
                if published.result.is_ok() && published.resumed != self.resume {
                    // Joined between frames or skipped one: catch up exactly.
                    own = self.execute_own().await;
                    &own
                } else {
                    difference = published.difference.as_ref();
                    &published.result
                }
            };
            let frame = match result {
                Ok(frame) => frame,
                Err(error) => {
                    self.done = true;
                    return Some(Err(error.clone()));
                }
            };
            // Advance the replay cursor even when the frame is hash-gated.
            self.resume = frame.next.clone();
            if self.last_hash == Some(frame.hash) {
                continue;
            }
            // Only of use to a subscriber that has the frame it starts from.
            let difference = difference.filter(|from| self.last_hash == Some(from.base));
            self.last_hash = Some(frame.hash);
            let value = (self.record)(frame, difference);
            self.done = value.is_err();
            return Some(value);
        }
    }

    /// Execute from this subscriber's own cursors, ordered against the
    /// producer: every frame it publishes afterwards is newer.
    async fn execute_own(&mut self) -> LiveResult<LiveFrame<R::Meta>> {
        let shared = Arc::clone(&self.shared);
        let _order = shared.order.read().await;
        let _permit = shared.permits.acquire().await;
        // This execution outruns every frame published so far.
        self.frames = self.frames.resubscribe();
        // Boxed for the same reason as the producer's.
        let (frame, _held) = Box::pin(shared.read.execute(self.resume.clone())).await?;
        Ok(frame)
    }
}

/// What makes two catalog live subscriptions one read.
///
/// The plan's SQL and binds carry every row policy and claim value; the
/// role selects the surface its evidence is read under; protocol tokens are
/// MACs over the cache scope (privilege, asserted roles, principal partition
/// and every claim a policy reads) and schema hash. Live subscriptions never
/// carry a gateway capture (`enable_delivery_capture` admits queries only).
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct PlanKey {
    role: String,
    sql: Arc<str>,
    binds: Vec<BindValue>,
    tables: Vec<String>,
    bytes_hex_paths: Vec<String>,
    protocol: Option<Arc<TokenScope>>,
}

/// A compiled catalog plan, re-executed live.
pub(crate) struct PlanRead {
    inner: Arc<EngineInner>,
    plan: Arc<SqlPlan>,
    /// The rows of the last result do not decide which commits alter it: every
    /// change to its tables wakes the read, and it executes its query alone.
    by_table: AtomicBool,
    /// The role surface and what its tokens are bound to, under the causal
    /// protocol.
    protocol: Option<(Arc<Surface>, Arc<TokenScope>)>,
}

impl LiveRead for PlanRead {
    type Meta = Option<ProtocolEvidence>;
    /// The rows the frame was made from, when they decide which commits alter
    /// it.
    type Held = Option<HeldRows>;

    async fn execute(
        &self,
        resume: RequestedLiveResume,
    ) -> LiveResult<(LiveFrame<Self::Meta>, Self::Held)> {
        let execute = |plan| {
            let protocol = self.protocol.as_ref().zip(self.inner.protocol.as_ref());
            let read = protocol.map(|((role_surface, scope), runtime)| ProtocolRead {
                role_surface: Arc::clone(role_surface),
                accumulator: ProtocolResponseAccumulator::issuer(scope, runtime.codec.clone()),
                live_resume: Some(resume.clone()),
            });
            execute_plan(&self.inner, &self.inner.pool, true, plan, read)
        };
        let query = self.plan.query();
        let by_table = self.by_table.load(Ordering::Relaxed);
        let statement = if by_table { query } else { &self.plan };
        let mut executed = execute(statement).await;
        if let (Err(error), false) = (&executed, std::ptr::eq(statement, query)) {
            // The rows are asked for on top of the query. If the database
            // answers the query without them, so does the read, and any change
            // to its tables wakes it. It then asks for them again: it may only
            // have been out of time, or of connections.
            tracing::debug!(%error, "live read failed with the rows it is routed by; executing its query alone");
            executed = execute(query).await;
        }
        let executed = executed.map_err(|error| error.client_error())?;
        // A resumable frame also carries its projections' positions, which
        // every commit to them moves.
        let resumable = |evidence: &ProtocolEvidence| {
            let live = evidence.live.as_ref();
            live.is_some_and(|live| live.mode == DistributedLiveMode::Resumable)
        };
        let by_table = executed.protocol.as_ref().is_some_and(resumable);
        self.by_table.store(by_table, Ordering::Relaxed);
        let held = executed.held.filter(|_| !by_table);
        let Some(evidence) = executed.protocol else {
            let frame = LiveFrame {
                hash: response_hash(&executed.value),
                value: executed.value,
                next: RequestedLiveResume::Absent,
                meta: None,
            };
            return Ok((frame, held));
        };
        // A frame is news when what it shows is: the answer, the revisions of
        // its rows or the positions of its projections. What it replays, and
        // whether it could, says how the subscriber got there from its last
        // frame. The next read at those positions replays nothing, and the
        // subscriber has been told everything it says.
        let snapshot = &evidence.snapshot;
        let rows = snapshot.records.iter().filter(|row| row.path.is_some());
        let hash = hash_json(&(
            &executed.value,
            snapshot.records_complete,
            rows.collect::<Vec<_>>(),
            evidence.live.as_ref().map(|live| &live.cursors),
        ));
        let next = evidence
            .live
            .as_ref()
            .filter(|_| resumable(&evidence))
            .map(|live| RequestedLiveResume::Cursors(live.cursors.clone()))
            .unwrap_or(RequestedLiveResume::Absent);
        let frame = LiveFrame {
            value: executed.value,
            hash,
            next,
            meta: Some(evidence),
        };
        Ok((frame, held))
    }

    fn interest(&self, held: &Self::Held) -> Interest {
        match (&self.plan.routed, held) {
            (Some(routed), Some(held)) => routed.rows.interest(held),
            _ => Interest::tables(&self.plan.tables_touched),
        }
    }

    fn touched_by(&self, held: &Self::Held, change: &ReadModelChange) -> bool {
        match (&self.plan.routed, held) {
            (Some(routed), Some(held)) => routed.rows.touched_by(held, change),
            _ => names_a_table(change, &self.plan.tables_touched),
        }
    }

    fn evidence(meta: &Self::Meta) -> Option<&ProtocolEvidence> {
        meta.as_ref()
    }
}

/// Build a live-query stream for a subscription root field's compiled plan.
pub(crate) fn live_query_stream(
    inner: &Arc<EngineInner>,
    role: String,
    plan: QueryPlan,
    protocol: Option<ProtocolResponseAccumulator>,
) -> Result<LiveQueryStream, async_graphql::Error> {
    let plan: Arc<SqlPlan> = match plan {
        QueryPlan::Sql(plan) => plan,
        QueryPlan::CellByKey { .. } => {
            return Err(client_error("BAD_REQUEST", "unsupported on cell store"));
        }
    };
    let resume = protocol
        .as_ref()
        .map(ProtocolResponseAccumulator::requested_live_resume)
        .transpose()
        .map_err(|_| client_error("BAD_REQUEST", "invalid live resume"))?
        .unwrap_or(RequestedLiveResume::Absent);
    let shared_protocol = match &protocol {
        None => None,
        Some(accumulator) => {
            // Matching compiler plans share one comparable snapshot scope, so
            // a lagging refresh is never authoritative over a newer frame.
            accumulator
                .bind_query_snapshot_scope(&plan.snapshot_scope())
                .map_err(|_| evidence_failed())?;
            let role_surface = inner.role_surfaces.get(&role).cloned().ok_or_else(|| {
                client_error("INTERNAL", "authorized GraphQL role surface is unavailable")
            })?;
            let scope = accumulator.token_scope().map_err(|_| evidence_failed())?;
            Some((role_surface, Arc::new(scope)))
        }
    };
    let key = PlanKey {
        role,
        sql: Arc::clone(&plan.sql),
        binds: plan.binds.clone(),
        tables: plan.tables_touched.clone(),
        bytes_hex_paths: plan.bytes_hex_paths.clone(),
        protocol: shared_protocol.as_ref().map(|(_, scope)| Arc::clone(scope)),
    };
    let differences = protocol
        .as_ref()
        .is_some_and(ProtocolResponseAccumulator::wants_differences);
    // The frames sent to this subscriber, when it asked for differences.
    let mut sent = 0;
    let record: Record<Option<ProtocolEvidence>> = Box::new(move |frame, difference| {
        let Some(protocol) = &protocol else {
            return Ok(frame.value.clone());
        };
        let ProtocolEvidence { snapshot, live } =
            frame.meta.as_ref().ok_or_else(evidence_failed)?;
        let mut live = live.clone();
        if let (true, Some(live)) = (differences, &mut live) {
            sent += 1;
            live.frame = Some(sent);
            // A resumable frame that is a reset does not follow another one.
            let follows = !live.reset || live.mode == DistributedLiveMode::Snapshot;
            if let Some(difference) = difference.filter(|_| follows) {
                let records = snapshot.records.iter().filter(|row| row.path.is_none());
                protocol
                    .record_difference(DistributedDifference {
                        frame: sent,
                        change: difference.change.clone(),
                        records: records.cloned().collect(),
                        indexes: snapshot.indexes.clone(),
                        observations: snapshot.observations.clone(),
                    })
                    .map_err(|_| evidence_failed())?;
                // The value of a list that is not sent.
                return Ok(Value::List(Vec::new()));
            }
        }
        protocol
            .record_query_metadata(snapshot.clone(), live)
            .map_err(|_| evidence_failed())?;
        Ok(frame.value.clone())
    });
    let read = || PlanRead {
        inner: Arc::clone(inner),
        plan: Arc::clone(&plan),
        by_table: AtomicBool::new(false),
        protocol: shared_protocol,
    };
    Ok(inner
        .live
        .plans
        .subscribe(&inner.change_hub, key, resume, differences, read, record))
}

fn evidence_failed() -> async_graphql::Error {
    client_error("INTERNAL", "query evidence encoding failed")
}

/// Whether `change` names one of `tables`. Naming none means "everything
/// changed" (the forwarder's lag signal).
pub(crate) fn names_a_table(change: &ReadModelChange, tables: &[String]) -> bool {
    change.tables.is_empty() || tables.iter().any(|table| change.tables.contains(table))
}

/// Hash a GraphQL JSON payload for hash-gated push (no push on no-change).
pub fn response_hash(value: &Value) -> u64 {
    hash_json(value)
}

/// The keys of every hash that stands for a frame or a part of one. They are
/// this process's own: whoever could make two values with one hash could hide
/// a change from the others who see it.
pub(super) static KEYS: LazyLock<RandomState> = LazyLock::new(RandomState::new);

/// Hash the JSON encoding of `value` as it is produced, without building the
/// string.
pub(super) fn hash_json(value: &impl serde::Serialize) -> u64 {
    use std::hash::{BuildHasher, Hasher};

    struct HashWriter(std::collections::hash_map::DefaultHasher);
    impl std::io::Write for HashWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.write(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut writer = HashWriter(KEYS.build_hasher());
    // Encoding a GraphQL value cannot fail; if it ever did, the partial
    // encoding still hashes deterministically.
    let _ = serde_json::to_writer(&mut writer, value);
    writer.0.finish()
}

/// Forward an external change receiver into the engine hub.
pub fn spawn_change_forwarder(hub: ChangeHub, rx: broadcast::Receiver<ReadModelChange>) {
    hub.spawn_forward_from(rx);
}

#[cfg(all(test, any(feature = "sqlite", feature = "postgres")))]
mod routing_tests;
#[cfg(test)]
mod tests;
