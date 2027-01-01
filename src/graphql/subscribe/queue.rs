//! Which live executions run next, and how many at once.
//!
//! A read that a change singled out has somebody waiting for a row of its own,
//! so it goes first. Everything else waits behind it, however much there is:
//! first reads after every client connected again, and the reads that execute
//! at their ticks because anything may have changed. These two take turns, so
//! neither waits for all of the other. Among equals, whoever has waited longest
//! is next.
//!
//! Workers execute what waits. Reads that differ only in their binds execute
//! together, as many as wait up to a limit, so a crowd costs a fraction of
//! its number and a read alone runs alone and at once. An idle engine has no
//! worker.
//!
//! What a read costs and how it fails is its own. An execution ends when
//! nobody waits for it any more. One that several reads share takes no longer
//! than one of them may. If it was slow and others are not, one of its reads
//! is: the next time half of them execute together, until that one is alone.
//!
//! An execution that fails is made once more: its reads, one or many, go back to
//! where they stood and each executes alone. The first failure may be that of
//! another read or of a busy moment; the second is the read's own, and its
//! answer.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::hash::{BuildHasher, RandomState};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::FutureExt;

use super::*;

/// Every so many executions the others go first, so that refreshes never lock
/// them out.
const OTHERS_TURN: u64 = 8;

/// How far into the queue a worker looks for reads to execute together.
const LOOKAHEAD: usize = 256;

/// An execution that the database takes longer for is slow.
const SLOW: Duration = Duration::from_millis(500);

/// Why a read executes, in the order they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reason {
    /// A change singled it out.
    Refresh,
    /// It waited for its tick.
    Tick,
    /// It is new.
    Other,
}

/// A read's place: why it executes, since when it is due, counted from
/// [`Queue::opened`], and how many were queued before it. Before that, which read
/// it is, if a tick is due: reads that share one so have an order that no change
/// decides, and tell nothing by it.
type Place = (Reason, Duration, Option<ReadId>, u64);

/// The reads of one registry that wait to execute.
pub(super) struct Queue<R: LiveRead> {
    waiting: Mutex<Waiting<R>>,
    queued: AtomicU64,
    /// Shared by every queue of the engine.
    permits: Arc<Semaphore>,
    most_workers: usize,
    /// Where the [`tick`](Self::tick)s are counted from.
    pub(super) opened: Instant,
    /// What decides when each of them comes.
    pub(super) ticks: RandomState,
}

struct Waiting<R: LiveRead> {
    jobs: BTreeMap<Place, Job<R>>,
    /// How many executions began.
    begun: u64,
    /// Which of the last executions were slow, a bit for each.
    slow: u8,
    workers: usize,
}

struct Job<R: LiveRead> {
    shared: Arc<Shared<R>>,
    resume: RequestedLiveResume,
    /// A producer's place among the changes: its execution sees every change
    /// published until it starts.
    changes: Option<Arc<Changes>>,
    /// It failed: it executes once more, with no other.
    again: bool,
    /// Dropped without an answer, it sends the read back to its place.
    done: oneshot::Sender<Execution<R>>,
}

pub(super) struct Execution<R: LiveRead> {
    pub(super) started: Instant,
    pub(super) span: Span,
    pub(super) result: LiveResult<Answer<R>>,
}

/// When an execution ran, counted in executions that began: its own, and the
/// last one before it ended.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Span {
    began: u64,
    ended: u64,
}

impl Span {
    /// Whether this execution ended before `other` began, so that `other` saw
    /// everything that this one did.
    pub(super) fn before(self, other: Self) -> bool {
        self.ended < other.began
    }
}

impl<R: LiveRead> Queue<R> {
    pub(super) fn new(permits: Arc<Semaphore>) -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                jobs: BTreeMap::new(),
                begun: 0,
                slow: 0,
                workers: 0,
            }),
            queued: AtomicU64::new(0),
            most_workers: permits.available_permits(),
            permits,
            opened: Instant::now(),
            ticks: RandomState::new(),
        }
    }

    /// When `read` executes next, after `from`, for a change that it does not
    /// answer at once: at instants that no change moves, one in each
    /// `DEBOUNCE + SPREAD`. Nobody can foretell when in the first [`SPREAD`] of
    /// it, but for the [`SLACK`]. Reads of one statement have the same ones, to
    /// execute together, and others have others.
    pub(super) fn tick(&self, read: &R, from: Instant) -> Instant {
        let (statement, _) = read.statement(&RequestedLiveResume::Absent);
        let (every, latest) = (DEBOUNCE + SPREAD, SPREAD - SLACK);
        let tick = |number: u32| {
            let late = self.ticks.hash_one((number, statement)) % latest.as_nanos() as u64;
            self.opened + every * number + Duration::from_nanos(late)
        };
        let number = ((from - self.opened).as_nanos() / every.as_nanos()) as u32;
        let next = tick(number);
        if next > from {
            next
        } else {
            tick(number + 1)
        }
    }

    /// Queue one execution of `shared`'s read, which is due since `due`,
    /// replaying from `resume`.
    pub(super) fn execute(
        &self,
        reason: Reason,
        due: Instant,
        shared: &Arc<Shared<R>>,
        resume: RequestedLiveResume,
        changes: Option<&Arc<Changes>>,
    ) -> Queued<R> {
        let at_a_tick = changes.filter(|_| reason == Reason::Tick);
        let mut queued = Queued {
            shared: Arc::clone(shared),
            resume,
            changes: changes.cloned(),
            place: (
                reason,
                due - self.opened,
                at_a_tick.map(|changes| changes.read),
                self.queued.fetch_add(1, Ordering::Relaxed),
            ),
            again: false,
            execution: oneshot::channel().1,
        };
        queued.enter();
        queued
    }

    /// How many reads wait to execute.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        lock(&self.waiting).jobs.len()
    }

    /// `check`, unless a read waits to execute.
    #[cfg(test)]
    pub(super) fn when_empty<T>(&self, check: impl FnOnce() -> Option<T>) -> Option<T> {
        let waiting = lock(&self.waiting);
        check().filter(|_| waiting.jobs.is_empty())
    }
}

/// Counted until it finds nothing that waits, or its runtime drops it.
struct Worker<R: LiveRead> {
    queue: Arc<Queue<R>>,
    counted: bool,
}

impl<R: LiveRead> Worker<R> {
    async fn work(mut self) {
        let queue = Arc::clone(&self.queue);
        while let Ok(_permit) = queue.permits.acquire().await {
            let (began, jobs) = {
                let mut waiting = lock(&queue.waiting);
                let taken = waiting.take();
                if taken.1.is_empty() {
                    // Before the lock goes: a read that enters next must not
                    // count on this worker.
                    waiting.workers -= 1;
                    self.counted = false;
                    return;
                }
                taken
            };
            let (again, (_, most)) = (jobs[0].again, jobs[0].statement());
            let mut reads = Vec::with_capacity(jobs.len());
            let mut done = Vec::with_capacity(jobs.len());
            for job in jobs {
                if let Some(changes) = job.changes {
                    changes.skip();
                }
                reads.push((job.shared, job.resume));
                done.push(job.done);
            }
            let started = Instant::now();
            let execution = async {
                let reads = reads.iter();
                let reads = reads.map(|(shared, resume)| (&shared.read, resume.clone()));
                R::execute(&reads.collect::<Vec<_>>()).await
            };
            let executed = tokio::select! {
                executed = AssertUnwindSafe(execution).catch_unwind() => executed
                    .unwrap_or_else(|_| Err(client_error("INTERNAL", "internal error"))),
                () = all_left(&mut done) => continue,
            };
            let (span, one_is_slow) = {
                let mut waiting = lock(&queue.waiting);
                let span = Span {
                    began,
                    ended: waiting.begun,
                };
                let one_is_slow = matches!(&executed, Ok((_, took)) if waiting.blames(*took, most));
                (span, one_is_slow)
            };
            // Half of them execute together next, which shows in which half the
            // slow one is. A read that had no company may only have been
            // unlucky, so it is not alone next, but with others like it.
            let suspects = if reads.len() > 1 { reads.len() } else { most };
            // A read is here once for each subscriber that it executes for. It
            // may still have only twice the company, however many these are.
            let had = reads.iter();
            let had = had.map(|(shared, _)| shared.company.load(Ordering::Relaxed));
            let had: Vec<_> = had.collect();
            for ((shared, _), had) in reads.iter().zip(had) {
                let company = match &executed {
                    Err(_) => 1,
                    Ok(_) if one_is_slow => (suspects / 2).max(1),
                    Ok(_) => had.saturating_mul(2),
                };
                shared.company.store(company, Ordering::Relaxed);
            }
            let results: Vec<_> = match executed {
                Ok((answers, _)) => answers.into_iter().map(Ok).collect(),
                Err(error) if again || done.len() == 1 && refused(&error) => vec![Err(error)],
                // Whether it is one of them, and which, shows when each
                // executes alone.
                Err(_) => continue,
            };
            for (done, result) in done.into_iter().zip(results) {
                let _ = done.send(Execution {
                    started,
                    span,
                    result,
                });
            }
        }
    }
}

impl<R: LiveRead> Drop for Worker<R> {
    fn drop(&mut self) {
        if !self.counted {
            return;
        }
        let mut waiting = lock(&self.queue.waiting);
        waiting.workers -= 1;
        if waiting.workers == 0 {
            // Reads that wait with no worker left enter again, and start one.
            let jobs = std::mem::take(&mut waiting.jobs);
            drop(waiting);
            drop(jobs);
        }
    }
}

/// Whether the read may not have what it asks for, as an external one is told
/// by its executor. It asks the same each time, so it is told the same.
fn refused(error: &async_graphql::Error) -> bool {
    let code = error.extensions.as_ref();
    let code = code.and_then(|extensions| extensions.get("code"));
    matches!(code, Some(Value::String(code)) if code == "BAD_REQUEST" || code == "FORBIDDEN")
}

/// Until nobody waits for any of `done`.
async fn all_left<T>(done: &mut [oneshot::Sender<T>]) {
    poll_fn(|context| {
        let left = |done: &mut oneshot::Sender<T>| done.poll_closed(context).is_ready();
        match done.iter_mut().all(left) {
            true => Poll::Ready(()),
            false => Poll::Pending,
        }
    })
    .await
}

impl<R: LiveRead> Waiting<R> {
    /// The read whose turn it is and those that execute with it, and which
    /// execution this is.
    fn take(&mut self) -> (u64, Vec<Job<R>>) {
        self.begun += 1;
        let longest = |reason| {
            let mut jobs = self.jobs.range((reason, Duration::ZERO, None, 0)..);
            jobs.next().filter(|((of, ..), _)| *of == reason)
        };
        let mut others = [Reason::Tick, Reason::Other];
        // So that which of them is first when refreshes wait changes, too.
        if (self.begun + self.begun / OTHERS_TURN).is_multiple_of(2) {
            others.reverse();
        }
        let others = || others.into_iter().find_map(longest);
        let next = match self.begun.is_multiple_of(OTHERS_TURN) {
            true => others().or_else(|| longest(Reason::Refresh)),
            false => longest(Reason::Refresh).or_else(others),
        };
        let Some((first, job)) = next else {
            return (self.begun, Vec::new());
        };
        let (statement, most) = job.statement();
        let mut places = vec![*first];
        if most > 1 {
            places.extend(
                self.jobs
                    .range(*first..)
                    .skip(1)
                    .take(LOOKAHEAD)
                    // A refresh does not wait for the rows of others, nor a
                    // read for those that may be slow.
                    .filter(|(place, job)| {
                        place.0 == first.0 && job.statement() == (statement, most)
                    })
                    .map(|(place, _)| *place)
                    .take(most - 1),
            );
            // Few sizes, so that the database prepares few statements.
            places.truncate(1 << places.len().ilog2());
        }
        let jobs = places.iter().filter_map(|place| self.jobs.remove(place));
        (self.begun, jobs.collect())
    }

    /// Whether one of its reads is to blame for the time an execution `took`,
    /// which might have had `most`: it was slow, and most of the last ones
    /// were not. If they were, so is the server.
    fn blames(&mut self, took: Duration, most: usize) -> bool {
        let slow = took > SLOW;
        // One that is alone for being slow says nothing about the server.
        if most > 1 {
            self.slow = self.slow << 1 | u8::from(slow);
        }
        slow && self.slow.count_ones() <= u8::BITS / 2
    }
}

impl<R: LiveRead> Job<R> {
    /// [`LiveRead::statement`], with no more company than the read may have.
    fn statement(&self) -> (&str, usize) {
        let (statement, most) = self.shared.read.statement(&self.resume);
        let company = match self.again {
            true => 1,
            false => self.shared.company.load(Ordering::Relaxed),
        };
        (statement, most.min(company))
    }
}

/// A read that waits to execute, then executes. Dropping it ends either.
pub(super) struct Queued<R: LiveRead> {
    shared: Arc<Shared<R>>,
    resume: RequestedLiveResume,
    changes: Option<Arc<Changes>>,
    again: bool,
    place: Place,
    execution: oneshot::Receiver<Execution<R>>,
}

impl<R: LiveRead> Queued<R> {
    fn enter(&mut self) {
        let (done, execution) = oneshot::channel();
        self.execution = execution;
        let job = Job {
            shared: Arc::clone(&self.shared),
            resume: self.resume.clone(),
            changes: self.changes.clone(),
            again: self.again,
            done,
        };
        let queue = &self.shared.queue;
        let mut waiting = lock(&queue.waiting);
        waiting.jobs.insert(self.place, job);
        if waiting.workers < queue.most_workers {
            waiting.workers += 1;
            // A runtime that shuts down drops the worker here.
            drop(waiting);
            let worker = Worker {
                queue: Arc::clone(queue),
                counted: true,
            };
            tokio::spawn(worker.work());
        }
    }

    pub(super) async fn finish(mut self) -> Execution<R> {
        loop {
            match (&mut self.execution).await {
                Ok(execution) => return execution,
                // It failed, or its worker went away with a runtime.
                Err(_) => {
                    self.again = true;
                    self.enter();
                }
            }
        }
    }
}

impl<R: LiveRead> Drop for Queued<R> {
    fn drop(&mut self) {
        let job = lock(&self.shared.queue.waiting).jobs.remove(&self.place);
        drop(job);
    }
}

#[cfg(test)]
mod tests;
