//! Live queries: one shared producer per distinct read, fanned out.
//!
//! Every live root — a catalog plan or an external read — is a `LiveRead`.
//! Subscribers whose reads have the same key share one entry of a
//! `LiveRegistry` and its one producer loop:
//!
//! 1. The first subscriber creates the entry, and the producer's first
//!    execution is that subscriber's first frame. A later subscriber opens with
//!    its own execution, then follows the entry. So does whoever presents
//!    cursors, the first one too: an execution made with anything of one
//!    subscriber is that subscriber's own and ends nobody else when it fails.
//! 2. The producer waits in the [`ChangeHub`], which wakes it only for a
//!    change that can alter its last result (`super::live_engine`). Whom a change
//!    concerns that does not tell, the hub asks the [`Database`]. The producer then
//!    executes once, at once for a row that its reader certainly sees and else
//!    at its next [tick](Queue::tick), and publishes the frame to every
//!    subscriber.
//! 3. Each subscriber keeps its own hash gate and protocol envelope. A frame
//!    says nothing of who asked, and each subscriber records its evidence in
//!    the tokens of its scope ([`ProtocolEvidence::record`]), issued once for
//!    all who have the same. A frame whose replay
//!    starts where the subscriber's last frame ended, and whose execution began
//!    after the subscriber's own last one, is taken as is, and one that is
//!    older or shows what the subscriber shows is passed over; otherwise (the
//!    subscriber joined between frames, or skipped one while it was slow) the
//!    subscriber executes once from where its last frame ended.
//!
//! Neither executing nor publishing waits on a subscriber: the entry holds
//! only the latest frame, so a slow subscriber skips frames instead of
//! stalling the others. Once every subscriber has taken it the entry holds no
//! frame at all: an idle read keeps which changes alter its result, not the
//! result. At most `live_concurrency` live executions (first reads, refreshes
//! and catch-ups) run at once per engine, those of reads that a change singled
//! out first, and reads of one statement together ([`queue`]).
//!
//! An execution that fails is made once more ([`queue`]), and the second failure
//! is terminal (`docs/live-query-delivery.md`). That of a subscriber's own
//! execution ends that subscriber; that of the producer ends every subscriber of
//! the entry with one error, and the entry is gone before anyone else can join
//! it. The producer executes from the start and then from where its last frame
//! ended, never from what a client presented. Protocol frame
//! metadata is a FIFO consumed by each emitted response, so it is recorded
//! only at the moment its value is yielded. When the last subscriber leaves,
//! the producer stops and the entry is removed.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::pin::Pin;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use async_graphql::Value;
use futures_util::stream::BoxStream;
use futures_util::Stream;
use serde_json::Value as JsonValue;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, oneshot, watch, Semaphore};
use tokio::time::{sleep_until, Instant};

use crate::read_model::ReadModelChange;

use super::compile::{ask, BindValue, QueryPlan, SelectionNode, SqlDialect, SqlPlan};
use super::engine::{EngineInner, GraphqlPool};
use super::execute::{execute_plans, select, ExecuteError, Executed, ProtocolRead};
use super::external_roots::{ExternalKey, ExternalRead};
use super::live_engine::{Ask, HeldRows, Interest, LiveEngine, Offer, ReadId, RowRead, Way};
use super::protocol::{
    DistributedLiveMode, OpaqueProtocolToken, ProtocolResponseAccumulator, RequestedLiveResume,
};
use super::query_protocol::{IssuedEvidence, ProtocolEvidence};
use super::schema::client_error;
use super::surface::Surface;

mod queue;
mod scopes;
use queue::{Queue, Reason, Span};
use scopes::Scopes;

/// Live executions (first reads, refreshes, catch-ups) one engine runs at
/// once unless [`GraphqlEngineBuilder::live_concurrency`] says otherwise.
///
/// [`GraphqlEngineBuilder::live_concurrency`]: super::GraphqlEngineBuilder::live_concurrency
pub const DEFAULT_LIVE_CONCURRENCY: usize = 8;

/// The least time between two executions of a read for changes that it does not
/// answer at once: those that wake every read of its table or its row policy,
/// and those to rows that its reader may not see. They come at
/// [ticks](Queue::tick). Did the read wait this long from the first change, the
/// next one would be answered early after one that its reader may not know of.
const DEBOUNCE: Duration = Duration::from_millis(100);

/// The time from one tick to the next: [`DEBOUNCE`], and how late after its tick
/// an execution may begin and leave the next one where it is. A timer is late by a
/// millisecond. Did each push the next, the time of an answer would tell of the
/// executions before it.
const TICK_INTERVAL: Duration = Duration::from_millis(102);

/// The least time between two executions of a read that is woken for its own
/// rows. The first change after a quiet spell executes at once; a burst
/// costs one execution per interval and no frame waits longer than it.
const ROUTED_INTERVAL: Duration = Duration::from_millis(25);

/// The most plans one statement executes, and the most binds, bytes of SQL and
/// [`SqlPlan::reads_from`] it may come to. SQLite refuses 32,767 binds, and a
/// `WITH` after 1,000 of what it reads from; PostgreSQL 65,536 binds.
const MOST_TOGETHER: usize = 32;
const MOST_BINDS_TOGETHER: usize = 16_384;
const MOST_SQL_TOGETHER: usize = 256 << 10;
const MOST_READ_TOGETHER: usize = 900;

/// Wakes a producer that waits for a change.
type Wake = oneshot::Sender<()>;

/// Fan-out hub for read-model change notifications: it wakes the live reads a
/// change can alter and no others.
#[derive(Clone, Debug, Default)]
pub struct ChangeHub {
    engine: Arc<Mutex<LiveEngine<Wake>>>,
    /// Who tells whom a change concerns, if the change does not. Without, it
    /// wakes all whom it may concern.
    database: Option<Arc<Database>>,
    /// Closed when the last clone of the hub is gone.
    open: watch::Sender<()>,
}

/// The database of an engine, for what its change hub asks ([`Ask`]).
pub(crate) struct Database {
    pub(crate) pool: GraphqlPool,
    pub(crate) dialect: SqlDialect,
    /// A question that takes longer is not answered.
    pub(crate) timeout: Duration,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

impl Database {
    /// What it says to each of `questions`, as far as it does.
    async fn answer(&self, questions: &[Ask]) -> Vec<JsonValue> {
        let Some(plan) = ask(questions, self.dialect) else {
            return Vec::new();
        };
        let answers = match select(&self.pool, self.timeout, &plan).await {
            Ok(JsonValue::Array(answers)) => answers,
            Ok(_) => Vec::new(),
            Err(error) => {
                tracing::warn!(%error, "the database does not tell whom a change concerns; waking all whom it may");
                Vec::new()
            }
        };
        let lists = answers.into_iter().filter_map(|list| match list {
            JsonValue::Array(answers) => Some(answers),
            _ => None,
        });
        lists.flatten().collect()
    }
}

impl ChangeHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// One that asks `database` whom a change concerns.
    pub(crate) fn of(database: Database) -> Self {
        Self {
            database: Some(Arc::new(database)),
            ..Self::default()
        }
    }

    /// Active live producers (one per shared live read).
    pub fn subscriber_count(&self) -> usize {
        lock(&self.engine).len()
    }

    /// Publish a change. An empty table set means "everything changed" (the
    /// lag signal the forwarder sends).
    pub fn publish(&self, change: ReadModelChange) {
        publish(&self.engine, self.database.as_ref(), change);
    }

    /// Forward an external receiver into this hub until the source closes or
    /// the hub is gone. A source may do work for as long as it is listened to.
    pub fn spawn_forward_from(&self, mut rx: broadcast::Receiver<ReadModelChange>) {
        let mut open = self.open.subscribe();
        let engine = Arc::downgrade(&self.engine);
        let database = self.database.clone();
        tokio::spawn(async move {
            loop {
                let change = tokio::select! {
                    change = rx.recv() => change,
                    _ = open.changed() => break,
                };
                let change = match change {
                    Ok(change) => change,
                    // Empty tables = all-dirty for subscribers.
                    Err(broadcast::error::RecvError::Lagged(_)) => ReadModelChange::default(),
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                let Some(engine) = engine.upgrade() else {
                    break;
                };
                publish(&engine, database.as_ref(), change);
            }
        });
    }

    /// Look rows up for the scans of `read` until it is dropped, each by its
    /// ways.
    pub(crate) fn watch(&self, read: &mut RowRead, ways: Vec<Vec<Way>>) {
        lock(&self.engine).watch(read, ways);
    }

    fn changes(&self) -> Changes {
        Changes {
            engine: Arc::downgrade(&self.engine),
            read: lock(&self.engine).open(),
        }
    }
}

fn wake(waiting: Vec<Wake>) {
    for wake in waiting {
        // A producer that stopped meanwhile needs no waking.
        let _ = wake.send(());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn publish(
    engine: &Arc<Mutex<LiveEngine<Wake>>>,
    database: Option<&Arc<Database>>,
    change: ReadModelChange,
) {
    let (woken, questions) = {
        let mut engine = lock(engine);
        (engine.publish(change), engine.to_ask())
    };
    wake(woken);
    let Some(questions) = questions else {
        return;
    };
    let asked = Asked {
        engine: Arc::downgrade(engine),
        questions,
    };
    if let (Some(database), Ok(runtime)) = (database, Handle::try_current()) {
        runtime.spawn(asked.by(Arc::clone(database)));
    }
}

/// What the database is asked now. If that comes to nothing, whoever it may
/// concern wakes: no change may be missed.
struct Asked {
    engine: Weak<Mutex<LiveEngine<Wake>>>,
    questions: Vec<Ask>,
}

impl Asked {
    /// Ask `database` until there is nothing left to ask.
    async fn by(mut self, database: Arc<Database>) {
        while !self.questions.is_empty() {
            let answers = database.answer(&self.questions).await;
            self.publish(&answers);
        }
    }

    /// Publish the answers to the questions. The next ones take their place.
    fn publish(&mut self, answers: &[JsonValue]) {
        let questions = std::mem::take(&mut self.questions);
        let Some(engine) = self.engine.upgrade() else {
            return;
        };
        let woken = {
            let mut engine = lock(&engine);
            let woken = engine.answer(&questions, answers);
            self.questions = engine.ask_on().unwrap_or_default();
            woken
        };
        wake(woken);
    }
}

impl Drop for Asked {
    fn drop(&mut self) {
        while !self.questions.is_empty() {
            self.publish(&[]);
        }
    }
}

/// The hub's changes as one producer sees them, from when it was opened. It
/// does not keep the hub alive.
struct Changes {
    engine: Weak<Mutex<LiveEngine<Wake>>>,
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
                let (handle, woken) = oneshot::channel();
                let others = engine.wait(self.read, interest, handle);
                drop(engine);
                wake(others);
                woken
            };
            woken.await.ok()?;
        }
    }

    /// The same from `looked` on, for a read that is about to execute or does
    /// ([`LiveEngine::ahead`]). Waits for a change to a row that is sure.
    async fn ahead(&self, interest: &Interest, looked: &mut u64) -> Option<Arc<Offer>> {
        loop {
            let woken = {
                let engine = self.engine.upgrade()?;
                let mut engine = lock(&engine);
                if let Some(offer) = engine.ahead(self.read, looked) {
                    return Some(offer);
                }
                let (handle, woken) = oneshot::channel();
                engine.listen(self.read, interest, handle);
                woken
            };
            woken.await.ok()?;
        }
    }

    /// An execution that starts now sees every change published so far.
    fn skip(&self) {
        if let Some(engine) = self.engine.upgrade() {
            let woken = lock(&engine).skip(self.read);
            wake(woken);
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.upgrade() {
            let woken = lock(&engine).close(self.read);
            wake(woken);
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

/// What one execution of a live read gives: its frame, and what decides which
/// changes alter it.
type Answer<R> = (LiveFrame<<R as LiveRead>::Meta>, <R as LiveRead>::Held);

/// A read a live producer re-executes, independent of who subscribed to it.
pub(crate) trait LiveRead: Send + Sync + 'static {
    /// What each subscriber records with a frame.
    type Meta: Send + Sync + 'static;
    /// That in the tokens of one scope.
    type Issued: Send + Sync + 'static;
    /// What decides which changes alter a frame: all that a producer keeps of
    /// it while it waits.
    type Held: Send + Sync + 'static;

    /// Execute `reads`, which have one [`statement`](Self::statement) for the
    /// resume with each, at once, each replaying from there: an answer for
    /// each, in order, and how long that took once there was a connection, or
    /// one failure for all.
    fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> impl Future<Output = LiveResult<(Vec<Answer<Self>>, Duration)>> + Send;

    /// What the read, replaying from `resume`, has in common with those it can
    /// execute together with, and how many they may be. Without such a thing
    /// it executes alone.
    fn statement(&self, _resume: &RequestedLiveResume) -> (&str, usize) {
        ("", 1)
    }

    /// Whether `offer` can alter the read whose last frame held `held`.
    fn touched_by(&self, held: &Self::Held, offer: &Offer) -> bool;

    /// Which changes to offer to [`touched_by`](Self::touched_by) while the
    /// read waits: at least every one it accepts.
    fn interest(&self, _held: &Self::Held) -> Interest {
        Interest::any_change()
    }

    /// Whether the read executes at once for `offer`, and not at its next
    /// [`tick`](Queue::tick). Only for a row that its reader certainly sees.
    fn at_once(&self, _held: &Self::Held, _interest: &Interest, _offer: &Offer) -> bool {
        false
    }
}

/// Records a frame's metadata into one subscriber's response envelope, issued
/// where all who have its token scope find it.
pub(crate) type Record<R> = Box<
    dyn FnMut(
            &<R as LiveRead>::Meta,
            Arc<OnceLock<<R as LiveRead>::Issued>>,
        ) -> Result<(), async_graphql::Error>
        + Send,
>;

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
    queue: Arc<Queue<R>>,
}

type Entries<K, R> = Mutex<HashMap<Arc<K>, Entry<R>>>;

struct Entry<R: LiveRead> {
    frames: broadcast::WeakSender<Arc<Published<R::Meta>>>,
    shared: Weak<Shared<R>>,
}

struct Published<M> {
    number: u64,
    /// Where and when this execution ran.
    resumed: RequestedLiveResume,
    span: Span,
    result: LiveResult<LiveFrame<M>>,
}

/// What a producer and its subscribers share.
struct Shared<R: LiveRead> {
    read: R,
    /// How many reads the next execution may be of, this one included: one
    /// after a failure, half after one of them was slow, else twice as many.
    company: AtomicUsize,
    scopes: Mutex<Scopes<R::Issued>>,
    queue: Arc<Queue<R>>,
}

impl<K, R> LiveRegistry<K, R>
where
    K: Eq + Hash + Send + Sync + 'static,
    R: LiveRead,
{
    fn new(permits: Arc<Semaphore>) -> Self {
        Self {
            entries: Arc::default(),
            queue: Arc::new(Queue::new(permits)),
        }
    }

    /// Follow the live read `key`, creating it from `read` when nobody does
    /// yet. `resume` is where this subscriber's first frame replays from, and
    /// `scope` what the tokens it is issued are bound to, if they are worth
    /// issuing once for all who have the same.
    pub(crate) fn subscribe(
        &self,
        hub: &ChangeHub,
        key: K,
        scope: Option<Arc<OpaqueProtocolToken>>,
        resume: RequestedLiveResume,
        read: impl FnOnce() -> R,
        record: Record<R>,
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
                    company: AtomicUsize::new(usize::MAX),
                    scopes: Mutex::default(),
                    queue: Arc::clone(&self.queue),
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
                tokio::spawn(producer.run(Arc::new(hub.changes())));
                (frames, shared, false)
            }
        };
        drop(entries);
        let join = |scope| lock(&shared.scopes).join(scope);
        let seen = scope.as_ref().map(join).unwrap_or_default();
        let subscriber = Subscriber {
            shared,
            frames,
            own_first: joined || resume != RequestedLiveResume::Absent,
            resume,
            own: Span::default(),
            last_hash: None,
            scope,
            seen,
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
    async fn run(self, changes: Arc<Changes>) {
        let shared = Arc::clone(&self.shared);
        let mut resume = RequestedLiveResume::Absent;
        // When the last execution for a change that is answered at once began,
        // and from when on one for a tick may. That may have been for a row that
        // the reader may not see, so it delays no other kind.
        let mut refreshed = Instant::now();
        let mut rested = refreshed;
        let mut last: Option<R::Held> = None;
        loop {
            let execute = |reason, due| {
                let (resume, changes) = (resume.clone(), Some(&changes));
                let queued = shared.queue.execute(reason, due, &shared, resume, changes);
                queued.finish()
            };
            let execution = if let Some(held) = &last {
                // Wait for a change to what the last frame read.
                let mut interest = shared.read.interest(held);
                let offer = loop {
                    let Some(offer) = self.while_watched(changes.next(&interest)).await else {
                        return;
                    };
                    match offer {
                        Some(offer) if shared.read.touched_by(held, &offer) => break offer,
                        Some(_) => continue,
                        None => return self.retire(None),
                    }
                };
                // Until it has executed, for this change or a later one that it
                // answers at once.
                let sure = async {
                    let (mut offer, mut looked) = (Some(offer), 0);
                    while let Some(next) = offer {
                        if shared.read.at_once(held, &interest, &next) {
                            return;
                        }
                        interest.wait_with(&next);
                        if interest.is_stale() {
                            break;
                        }
                        offer = changes.ahead(&interest, &mut looked).await;
                    }
                    std::future::pending().await
                };
                let tick = async {
                    let tick = shared.queue.tick(&shared.read, Instant::now());
                    // One that began late may not have the next follow too soon.
                    let tick = tick.max(rested);
                    sleep_until(tick).await;
                    execute(Reason::Tick, tick).await
                };
                let answer = async {
                    tokio::select! {
                        biased;
                        () = sure => {}
                        execution = tick => return (Reason::Tick, execution),
                    }
                    // An execution for its tick has ended unfinished, so it
                    // delays this one by nothing.
                    sleep_until(refreshed + ROUTED_INTERVAL).await;
                    (
                        Reason::Refresh,
                        execute(Reason::Refresh, Instant::now()).await,
                    )
                };
                // Boxed so that a producer that waits for a change does not
                // carry the space that answering it needs.
                let answer = self.while_watched(Box::pin(answer)).await;
                let Some((reason, execution)) = answer else {
                    return;
                };
                match reason {
                    Reason::Refresh => refreshed = execution.started,
                    _ => rested = execution.started + DEBOUNCE,
                }
                execution
            } else {
                let first = Box::pin(execute(Reason::Other, Instant::now()));
                let Some(execution) = self.while_watched(first).await else {
                    return;
                };
                execution
            };
            let (frame, held) = match execution.result {
                Ok(answer) => answer,
                Err(error) => return self.retire(Some(error)),
            };
            let resumed = std::mem::replace(&mut resume, frame.next.clone());
            self.publish(resumed, execution.span, Ok(frame));
            last = Some(held);
        }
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
        span: Span,
        result: LiveResult<LiveFrame<R::Meta>>,
    ) {
        // Before anyone has it, and before anyone joins who does not get it.
        let number = lock(&self.shared.scopes).publish();
        // Fails only when nobody is left to see it.
        let _ = self.frames.send(Arc::new(Published {
            number,
            resumed,
            span,
            result,
        }));
    }

    /// Stop for good, publishing a `failure` to every subscriber first.
    /// Nobody can join between the two: joining holds the registry lock.
    fn retire(self, failure: Option<async_graphql::Error>) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(error) = failure {
            self.publish(RequestedLiveResume::Absent, Span::default(), Err(error));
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
    /// The first frame is its own execution: it joined an existing entry, or
    /// presented cursors.
    own_first: bool,
    /// When its last own execution ran.
    own: Span,
    last_hash: Option<u64>,
    scope: Option<Arc<OpaqueProtocolToken>>,
    /// The last published frame that it does not come for any more.
    seen: u64,
    record: Record<R>,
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
            let (result, issued) = if std::mem::take(&mut self.own_first) {
                own = self.execute_own(Reason::Other).await;
                // Nobody else records it.
                (&own, Arc::default())
            } else {
                published = match self.frames.recv().await {
                    Ok(latest) => latest,
                    // Skipped frames: the latest one is next.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    // The producer is gone with nothing new: the stream ends.
                    Err(broadcast::error::RecvError::Closed) => return None,
                };
                let issued = self.come_for(published.number);
                let newer = self.own.before(published.span);
                if published.result.is_err() || newer && published.resumed == self.resume {
                    (&published.result, issued)
                } else if published.span.before(self.own) || self.shows(&published.result) {
                    continue;
                } else {
                    // Joined between frames or skipped one, or there is no
                    // telling which of two executions is newer: catch up.
                    drop(issued);
                    own = self.execute_own(Reason::Refresh).await;
                    (&own, Arc::default())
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
            if self.shows(result) {
                continue;
            }
            if let Err(error) = (self.record)(&frame.meta, issued) {
                self.done = true;
                return Some(Err(error));
            }
            self.last_hash = Some(frame.hash);
            return Some(Ok(frame.value.clone()));
        }
    }

    /// It has published frame `number`: where that is issued to its token scope.
    fn come_for(&mut self, number: u64) -> Arc<OnceLock<R::Issued>> {
        let seen = std::mem::replace(&mut self.seen, number);
        let come = |scope| lock(&self.shared.scopes).come(scope, seen, number);
        self.scope.as_ref().map(come).unwrap_or_default()
    }

    /// Whether the last frame it was given shows the same as this one.
    fn shows(&self, result: &LiveResult<LiveFrame<R::Meta>>) -> bool {
        matches!(result, Ok(frame) if self.last_hash == Some(frame.hash))
    }

    /// Execute from this subscriber's own cursors.
    async fn execute_own(&mut self, reason: Reason) -> LiveResult<LiveFrame<R::Meta>> {
        let shared = &self.shared;
        let queued =
            shared
                .queue
                .execute(reason, Instant::now(), shared, self.resume.clone(), None);
        // Boxed for the same reason as the producer's.
        let execution = Box::pin(queued.finish()).await;
        self.own = execution.span;
        let (frame, _held) = execution.result?;
        Ok(frame)
    }
}

impl<R: LiveRead> Drop for Subscriber<R> {
    fn drop(&mut self) {
        if let Some(scope) = &self.scope {
            lock(&self.shared.scopes).leave(scope, self.seen);
        }
    }
}

/// What makes two catalog live subscriptions one read, whoever asks.
///
/// The plan's SQL and binds carry every row policy and claim value; the
/// role selects the surface its evidence is read under. Nothing else of a
/// session reaches an execution, and nothing an execution gives is bound to
/// one: protocol tokens, which are MACs over the cache scope (privilege,
/// asserted roles, principal partition and every claim a policy reads) and
/// schema hash, are issued as each subscriber records a frame. Live
/// subscriptions never carry a gateway capture (`enable_delivery_capture`
/// admits queries only).
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct PlanKey {
    role: String,
    /// What the document calls the root field: the evidence of a row starts
    /// with it, and the SQL has nothing of it.
    root: String,
    sql: Arc<str>,
    binds: Vec<BindValue>,
    tables: Vec<String>,
    bytes_hex_paths: Vec<String>,
}

/// A compiled catalog plan, re-executed live.
pub(crate) struct PlanRead {
    inner: Arc<EngineInner>,
    plan: Arc<SqlPlan>,
    /// Under the causal protocol, what the role may see.
    role_surface: Option<Arc<Surface>>,
}

impl LiveRead for PlanRead {
    type Meta = Option<ProtocolEvidence>;
    type Issued = IssuedEvidence;
    /// The rows the frame was made from, when they decide which commits alter
    /// it.
    type Held = Option<HeldRows>;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<Answer<Self>>, Duration)> {
        let started = Instant::now();
        let plans = reads.iter().map(|(read, resume)| read.form(resume));
        let mut executed = Self::execute_as(reads, plans.collect()).await;
        if let (Err(error), [(read, resume)]) = (&executed, reads) {
            let query = read.plan.query();
            if !std::ptr::eq(read.form(resume), query) {
                // The rows are asked for on top of the query. If the database
                // answers the query without them, so does the read, and any
                // change to its tables wakes it. It then asks for them again:
                // it may only have been out of time, or of connections.
                tracing::debug!(%error, "live read failed with the rows it is routed by; executing its query alone");
                executed = Self::execute_as(reads, vec![query]).await;
                // The next execution begins with what failed.
                executed = executed.map(|(executed, _)| (executed, started.elapsed()));
            }
        }
        executed
            .map(|(executed, took)| (executed.into_iter().map(frame).collect(), took))
            .map_err(|error| error.client_error())
    }

    fn statement(&self, resume: &RequestedLiveResume) -> (&str, usize) {
        let plan = self.form(resume);
        let most = most_together(plan.sql.len(), plan.binds.len(), plan.reads_from);
        (&plan.sql, most)
    }

    fn interest(&self, held: &Self::Held) -> Interest {
        match (&self.plan.routed, held) {
            (Some(routed), Some(held)) => routed.rows.interest(held),
            _ => Interest::tables(&self.plan.tables_touched),
        }
    }

    fn touched_by(&self, held: &Self::Held, offer: &Offer) -> bool {
        match (&self.plan.routed, held) {
            (Some(routed), Some(held)) => routed.rows.touched_by(held, offer),
            _ => offer.names(&self.plan.tables_touched),
        }
    }

    fn at_once(&self, held: &Self::Held, interest: &Interest, offer: &Offer) -> bool {
        match (&self.plan.routed, held) {
            (Some(routed), Some(held)) => routed.rows.shows(held, interest, offer),
            _ => false,
        }
    }
}

/// How many plans one statement holds, each of `sql` bytes and `binds` binds,
/// that reads from `from` things.
fn most_together(sql: usize, binds: usize, from: usize) -> usize {
    MOST_TOGETHER
        .min(MOST_SQL_TOGETHER / sql.max(1))
        .min(MOST_BINDS_TOGETHER / binds.max(1))
        .min(MOST_READ_TOGETHER / from.max(1))
}

impl PlanRead {
    /// The statement that replays from `resume`. A resumable frame carries the
    /// positions of its projections, which every commit to them moves. So its
    /// rows do not decide which commits alter it, and the next execution does
    /// not ask for them.
    fn form(&self, resume: &RequestedLiveResume) -> &SqlPlan {
        match resume {
            RequestedLiveResume::Cursors(..) | RequestedLiveResume::Positions(_) => {
                self.plan.query()
            }
            RequestedLiveResume::Absent | RequestedLiveResume::Invalid => &self.plan,
        }
    }

    /// Execute `reads`, each by its one of `plans`, which have the same SQL.
    async fn execute_as(
        reads: &[(&Self, RequestedLiveResume)],
        plans: Vec<&SqlPlan>,
    ) -> Result<(Vec<Executed>, Duration), ExecuteError> {
        // Every read of a registry is its engine's.
        let Some((Self { inner, .. }, _)) = reads.first() else {
            return Ok(Default::default());
        };
        let protocol = reads
            .iter()
            .map(|(read, resume)| read.protocol_read(resume.clone()))
            .collect();
        execute_plans(inner, &inner.pool, true, &plans, protocol).await
    }

    fn protocol_read(&self, resume: RequestedLiveResume) -> Option<ProtocolRead> {
        let runtime = self.inner.protocol.as_ref()?;
        let accumulator = match &resume {
            RequestedLiveResume::Cursors(_, scope) => Some(ProtocolResponseAccumulator::issuer(
                scope,
                runtime.codec.clone(),
            )),
            _ => None,
        };
        Some(ProtocolRead {
            role_surface: Arc::clone(self.role_surface.as_ref()?),
            accumulator,
            live_resume: Some(resume),
        })
    }
}

/// An execution's frame, and what decides which changes alter it.
fn frame(executed: Executed) -> (LiveFrame<Option<ProtocolEvidence>>, Option<HeldRows>) {
    let Some(evidence) = executed.protocol else {
        let frame = LiveFrame {
            hash: response_hash(&executed.value),
            value: executed.value,
            next: RequestedLiveResume::Absent,
            meta: None,
        };
        return (frame, executed.held);
    };
    // A frame is news when what it shows is: the answer, the revisions of its
    // rows or the positions of its projections. What it replays, and whether it
    // could, says how the subscriber got there from its last frame. The next
    // read at those positions replays nothing, and the subscriber has been told
    // everything it says.
    let shown = evidence.records.iter().filter(|row| !row.paths.is_empty());
    let shown = shown.map(|row| {
        let (scope, tombstone) = (row.revision.scope(), row.tombstone);
        let clock = (row.revision.incarnation(), row.revision.revision());
        (&row.paths, scope, clock, tombstone)
    });
    let hash = hash_json(&(
        &executed.value,
        evidence.records_complete,
        shown.collect::<Vec<_>>(),
        &*evidence.positions,
    ));
    let next = match evidence.live {
        Some((DistributedLiveMode::Resumable, _)) => {
            RequestedLiveResume::Positions(Arc::clone(&evidence.positions))
        }
        _ => RequestedLiveResume::Absent,
    };
    // See [`PlanRead::form`].
    let held = executed
        .held
        .filter(|_| matches!(next, RequestedLiveResume::Absent));
    let frame = LiveFrame {
        value: executed.value,
        hash,
        next,
        meta: Some(evidence),
    };
    (frame, held)
}

/// Build a live-query stream for a subscription root field's compiled plan.
pub(crate) fn live_query_stream(
    inner: &Arc<EngineInner>,
    role: String,
    plan: QueryPlan,
    selection: &SelectionNode,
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
    let (role_surface, scope) = match &protocol {
        None => (None, None),
        Some(accumulator) => {
            // Matching compiler plans share one comparable snapshot scope, so
            // a lagging refresh is never authoritative over a newer frame.
            let scope = accumulator
                .bind_query_snapshot_scope(&plan.snapshot_scope())
                .map_err(|_| evidence_failed())?;
            accumulator.show(selection).map_err(|_| evidence_failed())?;
            let role_surface = inner.role_surfaces.get(&role).cloned().ok_or_else(|| {
                client_error("INTERNAL", "authorized GraphQL role surface is unavailable")
            })?;
            (Some(role_surface), Some(Arc::new(scope)))
        }
    };
    let key = PlanKey {
        role,
        root: selection.response_key.clone(),
        sql: Arc::clone(&plan.sql),
        binds: plan.binds.clone(),
        tables: plan.tables_touched.clone(),
        bytes_hex_paths: plan.bytes_hex_paths.clone(),
    };
    let record: Record<PlanRead> = Box::new(move |evidence, issued| {
        let Some(protocol) = &protocol else {
            return Ok(());
        };
        let evidence = evidence.as_ref().ok_or_else(evidence_failed)?;
        let recorded = evidence.record(protocol, issued);
        recorded.map_err(|_| evidence_failed())
    });
    let read = || PlanRead {
        inner: Arc::clone(inner),
        plan: Arc::clone(&plan),
        role_surface,
    };
    Ok(inner
        .live
        .plans
        .subscribe(&inner.change_hub, key, scope, resume, read, record))
}

pub(super) fn evidence_failed() -> async_graphql::Error {
    client_error("INTERNAL", "query evidence encoding failed")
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
