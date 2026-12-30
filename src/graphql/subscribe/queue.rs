//! Which live executions run next, and how many at once.
//!
//! A read that a change singled out has somebody waiting for a row of its own,
//! so it goes first. Everything else waits behind it, however much there is:
//! first reads after every client connected again, and the reads that run
//! again because anything may have changed.
//!
//! Workers execute what waits. Reads that differ only in their binds execute
//! together, as many as wait up to a limit, so a crowd costs a fraction of
//! its number and a read alone runs alone and at once. An idle engine has no
//! worker.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;

use super::*;

/// Every so many executions the longest waiting of the others goes first, so
/// that refreshes never lock out a first read.
const OTHERS_TURN: u64 = 8;

/// How far into the queue a worker looks for reads to execute together.
const LOOKAHEAD: usize = 256;

/// Why a read executes, in the order they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reason {
    /// A change singled it out.
    Refresh,
    /// It is new, or anything may have changed.
    Other,
}

/// The reads of one registry that wait to execute.
pub(super) struct Queue<R: LiveRead> {
    waiting: Mutex<Waiting<R>>,
    /// Shared by every queue of the engine.
    permits: Arc<Semaphore>,
    most_workers: usize,
}

struct Waiting<R: LiveRead> {
    jobs: BTreeMap<(Reason, u64), Job<R>>,
    /// How many jobs were ever queued, and how many batches taken.
    queued: u64,
    taken: u64,
    workers: usize,
}

struct Job<R: LiveRead> {
    shared: Arc<Shared<R>>,
    resume: RequestedLiveResume,
    /// A producer's place among the changes: its execution sees every change
    /// published until it starts.
    changes: Option<Arc<Changes>>,
    done: oneshot::Sender<Execution<R>>,
}

pub(super) struct Execution<R: LiveRead> {
    pub(super) started: Instant,
    pub(super) result: LiveResult<(LiveFrame<R::Meta>, R::Held)>,
}

impl<R: LiveRead> Queue<R> {
    pub(super) fn new(permits: Arc<Semaphore>) -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                jobs: BTreeMap::new(),
                queued: 0,
                taken: 0,
                workers: 0,
            }),
            most_workers: permits.available_permits(),
            permits,
        }
    }

    /// Queue one execution of `shared`'s read, replaying from `resume`.
    pub(super) fn execute(
        self: &Arc<Self>,
        reason: Reason,
        shared: &Arc<Shared<R>>,
        resume: RequestedLiveResume,
        changes: Option<&Arc<Changes>>,
    ) -> Queued<R> {
        let (done, execution) = oneshot::channel();
        let job = Job {
            shared: Arc::clone(shared),
            resume,
            changes: changes.cloned(),
            done,
        };
        let mut waiting = lock(&self.waiting);
        let key = (reason, waiting.queued);
        waiting.queued += 1;
        waiting.jobs.insert(key, job);
        if waiting.workers < self.most_workers {
            waiting.workers += 1;
            tokio::spawn(Arc::clone(self).work());
        }
        Queued {
            shared: Arc::clone(shared),
            key,
            execution,
        }
    }

    /// `check`, unless a read waits to execute.
    #[cfg(test)]
    pub(super) fn when_empty<T>(&self, check: impl FnOnce() -> Option<T>) -> Option<T> {
        let waiting = lock(&self.waiting);
        check().filter(|_| waiting.jobs.is_empty())
    }

    async fn work(self: Arc<Self>) {
        loop {
            let Ok(_permit) = self.permits.acquire().await else {
                return;
            };
            let jobs = {
                let mut waiting = lock(&self.waiting);
                let jobs = waiting.take();
                if jobs.is_empty() {
                    // Under the lock: whoever queues next starts a worker.
                    waiting.workers -= 1;
                    return;
                }
                for changes in jobs.iter().filter_map(|job| job.changes.as_ref()) {
                    changes.skip();
                }
                jobs
            };
            let started = Instant::now();
            let reads = jobs
                .iter()
                .map(|job| (&job.shared.read, job.resume.clone()))
                .collect();
            // A panic ends the reads of the batch, not the worker.
            let results = AssertUnwindSafe(execute(reads)).catch_unwind().await;
            for (job, result) in jobs.into_iter().zip(results.unwrap_or_default()) {
                // Nobody waits for it when its subscribers left meanwhile.
                let _ = job.done.send(Execution { started, result });
            }
        }
    }
}

/// Execute `reads` at once, or else one after the other, so that a failure
/// ends only the read that causes it. One result for each, in order.
async fn execute<R: LiveRead>(
    reads: Vec<(&R, RequestedLiveResume)>,
) -> Vec<LiveResult<(LiveFrame<R::Meta>, R::Held)>> {
    if reads.len() > 1 {
        if let Some(executed) = R::execute_together(&reads).await {
            return executed.into_iter().map(Ok).collect();
        }
    }
    let mut executed = Vec::with_capacity(reads.len());
    for (read, resume) in reads {
        executed.push(read.execute(resume).await);
    }
    executed
}

impl<R: LiveRead> Waiting<R> {
    /// The read whose turn it is and those that execute with it.
    fn take(&mut self) -> Vec<Job<R>> {
        self.taken += 1;
        let others = match self.taken.is_multiple_of(OTHERS_TURN) {
            true => self.jobs.range((Reason::Other, 0)..).next(),
            false => None,
        };
        let Some((first, job)) = others.or_else(|| self.jobs.first_key_value()) else {
            return Vec::new();
        };
        let (statement, most) = job.shared.read.statement();
        let mut keys = vec![*first];
        if most > 1 {
            keys.extend(
                self.jobs
                    .range(*first..)
                    .skip(1)
                    .take(LOOKAHEAD)
                    // A refresh does not wait for the rows of others.
                    .filter(|(key, job)| {
                        key.0 == first.0 && job.shared.read.statement().0 == statement
                    })
                    .map(|(key, _)| *key)
                    .take(most - 1),
            );
            // Few sizes, so that the database prepares few statements.
            keys.truncate(1 << keys.len().ilog2());
        }
        keys.iter()
            .filter_map(|key| self.jobs.remove(key))
            .collect()
    }
}

/// A read that waits to execute, then executes. Dropping it leaves the queue.
pub(super) struct Queued<R: LiveRead> {
    shared: Arc<Shared<R>>,
    key: (Reason, u64),
    execution: oneshot::Receiver<Execution<R>>,
}

impl<R: LiveRead> Queued<R> {
    /// The execution of a read whose last frame held `held`. While it waits
    /// behind the refreshes, a change that singles it out moves it among them.
    pub(super) async fn unless_singled_out(
        mut self,
        changes: &Changes,
        interest: &Interest,
        held: &R::Held,
    ) -> LiveResult<Execution<R>> {
        while self.key.0 == Reason::Other {
            let next = {
                let waiting = lock(&self.shared.queue.waiting);
                if !waiting.jobs.contains_key(&self.key) {
                    break;
                }
                // Under the lock, so before a worker takes the read and skips
                // what was published until then: a later change is not taken
                // here, where it would be lost.
                changes.poll(interest)
            };
            match next {
                None => break,
                Some(Ok(offer)) => {
                    if offer.singles_out(interest)
                        && self.shared.read.touched_by(held, &offer.change)
                    {
                        self.hurry();
                    }
                }
                Some(Err(woken)) => tokio::select! {
                    _ = woken => {}
                    execution = &mut self.execution => return ended(execution),
                },
            }
        }
        self.finish().await
    }

    pub(super) async fn finish(mut self) -> LiveResult<Execution<R>> {
        ended((&mut self.execution).await)
    }

    fn hurry(&mut self) {
        let mut waiting = lock(&self.shared.queue.waiting);
        if let Some(job) = waiting.jobs.remove(&self.key) {
            self.key.0 = Reason::Refresh;
            waiting.jobs.insert(self.key, job);
        }
    }
}

impl<R: LiveRead> Drop for Queued<R> {
    fn drop(&mut self) {
        lock(&self.shared.queue.waiting).jobs.remove(&self.key);
    }
}

fn ended<R: LiveRead>(
    execution: Result<Execution<R>, oneshot::error::RecvError>,
) -> LiveResult<Execution<R>> {
    execution.map_err(|_| client_error("INTERNAL", "internal error"))
}

#[cfg(test)]
mod tests;
