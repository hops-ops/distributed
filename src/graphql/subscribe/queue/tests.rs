//! The order and the company in which queued reads execute. One worker, held
//! at a gate, takes what the test queued before it opened.

use futures_util::future::join_all;

use super::*;
use crate::graphql::subscribe::tests::cursor;

type Batches = Arc<Mutex<Vec<Vec<u32>>>>;

struct Numbered {
    number: u32,
    statement: &'static str,
    batches: Batches,
    gate: Arc<Semaphore>,
}

/// These always fail, panic, take long or never end, and so does every
/// execution they are part of.
const BROKEN: u32 = 13;
const PANICS: u32 = 14;
const TAKES_LONG: u32 = 15;
const HANGS: u32 = 16;

impl LiveRead for Numbered {
    type Meta = ();
    type Held = ();

    /// Each answers its number and, as where to go on from, where it began.
    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<Vec<(LiveFrame<()>, ())>> {
        let numbers: Vec<_> = reads.iter().map(|(read, _)| read.number).collect();
        reads[0].0.gate.acquire().await.unwrap().forget();
        lock(&reads[0].0.batches).push(numbers.clone());
        assert!(!numbers.contains(&PANICS), "read {PANICS} panics");
        if numbers.contains(&BROKEN) {
            return Err(client_error("INTERNAL", "broken"));
        }
        if numbers.contains(&TAKES_LONG) {
            tokio::time::sleep(SLOW * 2).await;
        }
        if numbers.contains(&HANGS) {
            std::future::pending::<()>().await;
        }
        let answer = |(read, resume): &(&Self, RequestedLiveResume)| {
            let frame = LiveFrame {
                value: Value::from(read.number),
                hash: read.number.into(),
                next: resume.clone(),
                meta: (),
            };
            (frame, ())
        };
        Ok(reads.iter().map(answer).collect())
    }

    fn statement(&self, resume: &RequestedLiveResume) -> (&str, usize) {
        match resume {
            RequestedLiveResume::Positions(_) => (self.statement, 8),
            _ => ("from the start", 8),
        }
    }

    fn touched_by(&self, (): &(), _: &ReadModelChange) -> bool {
        true
    }
}

struct Setup {
    queue: Arc<Queue<Numbered>>,
    batches: Batches,
    gate: Arc<Semaphore>,
}

impl Setup {
    fn with_workers(most: usize) -> Self {
        Self {
            queue: Arc::new(Queue::new(Arc::new(Semaphore::new(most)))),
            batches: Batches::default(),
            gate: Arc::new(Semaphore::new(0)),
        }
    }

    /// A queue whose one worker already executes read 0.
    async fn new() -> (Self, Queued<Numbered>) {
        let setup = Self::with_workers(1);
        let first = setup.queue(Reason::Other, 0, "first");
        setup.taken().await;
        (setup, first)
    }

    /// Until a worker has taken everything that waits.
    async fn taken(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.queue.len() > 0 {
            assert!(std::time::Instant::now() < deadline, "no worker is free");
            tokio::task::yield_now().await;
        }
    }

    fn queue(&self, reason: Reason, number: u32, statement: &'static str) -> Queued<Numbered> {
        self.again(reason, &self.read(number, statement))
    }

    fn read(&self, number: u32, statement: &'static str) -> Arc<Shared<Numbered>> {
        Arc::new(Shared {
            read: Numbered {
                number,
                statement,
                batches: Arc::clone(&self.batches),
                gate: Arc::clone(&self.gate),
            },
            alone: AtomicBool::new(false),
            queue: Arc::clone(&self.queue),
        })
    }

    /// Queue `read`, which goes on from its own number.
    fn again(&self, reason: Reason, read: &Arc<Shared<Numbered>>) -> Queued<Numbered> {
        let resume = cursor(read.read.number.into());
        self.queue.execute(reason, read, resume, None)
    }

    /// Let everything execute: what each read answered, and the batches after
    /// the one that held the worker.
    async fn finish(self, queued: Vec<Queued<Numbered>>) -> (Vec<Option<Value>>, Vec<Vec<u32>>) {
        self.gate.add_permits(1_000);
        let answers = join_all(queued.into_iter().map(|queued| queued.finish(None))).await;
        let answers = answers.into_iter().map(|execution| {
            let (frame, ()) = execution.result.ok()?;
            let Value::Number(number) = &frame.value else {
                unreachable!("a read answers its number");
            };
            assert_eq!(frame.next, cursor(number.as_u64().unwrap()));
            Some(frame.value)
        });
        while lock(&self.queue.waiting).workers > 0 {
            tokio::task::yield_now().await;
        }
        (answers.collect(), lock(&self.batches).split_off(1))
    }
}

#[tokio::test]
async fn refreshes_go_first_and_the_others_still_get_their_turn() {
    let (setup, first) = Setup::new().await;
    // Every statement differs, so each executes alone.
    const STATEMENTS: [&str; 20] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t",
    ];
    let mut queued = vec![first];
    for number in 0..4 {
        queued.push(setup.queue(Reason::Other, 100 + number, STATEMENTS[number as usize]));
    }
    for number in 0..16 {
        queued.push(setup.queue(Reason::Refresh, 200 + number, STATEMENTS[number as usize]));
    }
    let (_, batches) = setup.finish(queued).await;
    let order: Vec<u32> = batches.concat();
    let expected: Vec<u32> = (200..206)
        .chain([100])
        .chain(206..213)
        .chain([101])
        .chain(213..216)
        .chain([102, 103])
        .collect();
    assert_eq!(order, expected);
}

#[tokio::test]
async fn reads_of_one_statement_execute_together() {
    let (setup, first) = Setup::new().await;
    let mut queued = vec![first];
    for (number, statement) in (1..).zip(["a", "b", "a", "a", "b", "a", "a"]) {
        queued.push(setup.queue(Reason::Other, number, statement));
    }
    queued.push(setup.queue(Reason::Refresh, 8, "a"));
    let (answers, batches) = setup.finish(queued).await;
    // A refresh alone, then as many as a power of two allows.
    assert_eq!(batches, [vec![8], vec![1, 3, 4, 6], vec![2, 5], vec![7]]);
    let own: Vec<_> = (0..9_u32).map(|number| Some(Value::from(number))).collect();
    assert_eq!(answers, own, "each read has its own answer");
}

#[tokio::test]
async fn a_read_that_resumes_may_have_another_statement() {
    let (setup, first) = Setup::new().await;
    let queue = Arc::clone(&setup.queue);
    let from_the_start = |number| {
        let read = setup.read(number, "a");
        let queued = queue.execute(Reason::Other, &read, RequestedLiveResume::Absent, None);
        tokio::spawn(queued.finish(None))
    };
    let mut starting = vec![from_the_start(1)];
    let resuming = [2, 3].map(|number| setup.queue(Reason::Other, number, "a"));
    starting.push(from_the_start(4));
    let (_, batches) = setup
        .finish([first].into_iter().chain(resuming).collect())
        .await;
    assert_eq!(batches, [[1, 4], [2, 3]]);
    assert!(join_all(starting).await.iter().all(Result::is_ok));
}

#[tokio::test]
async fn a_read_that_nobody_waits_for_does_not_execute() {
    let (setup, first) = Setup::new().await;
    let left = setup.queue(Reason::Other, 1, "a");
    let stays = setup.queue(Reason::Other, 2, "b");
    drop(left);
    let (_, batches) = setup.finish(vec![first, stays]).await;
    assert_eq!(batches, [[2]]);
}

#[tokio::test]
async fn a_read_that_fails_or_panics_does_so_alone() {
    for culprit in [BROKEN, PANICS] {
        let (setup, first) = Setup::new().await;
        let mut queued = vec![first];
        for number in [1, 2, culprit, 4] {
            queued.push(setup.queue(Reason::Other, number, "a"));
        }
        queued.push(setup.queue(Reason::Other, 5, "b"));
        let (answers, mut batches) = setup.finish(queued).await;
        let expected = [Some(0_u32), Some(1), Some(2), None, Some(4), Some(5)];
        assert_eq!(answers, expected.map(|answer| answer.map(Value::from)));
        assert_eq!(batches.remove(0), [1, 2, culprit, 4]);
        // Back in their places, so in order; "b" need not wait for them.
        batches.retain(|batch| *batch != [5]);
        assert_eq!(batches, [[1], [2], [culprit], [4]]);
    }
}

/// Six reads of one statement, one of which takes long. The others wait for
/// it once.
#[tokio::test(start_paused = true)]
async fn a_read_that_was_slow_executes_alone_from_then_on() {
    let (setup, first) = Setup::new().await;
    let numbers = [1, 2, TAKES_LONG, 4, 5, 6];
    let reads = numbers.map(|number| setup.read(number, "a"));
    let gate = Arc::clone(&setup.gate);
    gate.add_permits(1_000);
    let _ = first.finish(None).await;
    for _ in 0..3 {
        let queued = reads.iter().map(|read| setup.again(Reason::Refresh, read));
        join_all(queued.map(|queued| queued.finish(None))).await;
    }
    let batches = lock(&setup.batches).split_off(1);
    // Which of the first four it was shows when each executed alone.
    assert_eq!(batches[..2], [vec![1, 2, TAKES_LONG, 4], vec![5, 6]]);
    let alone = [1, 2, TAKES_LONG, 4].map(|number| vec![number]);
    assert_eq!(batches[2..6], alone);
    assert_eq!(batches[6], [5, 6]);
    assert_eq!(batches[7..], [vec![1, 2, 4, 5], vec![TAKES_LONG], vec![6]]);
}

/// Read 0 hangs and everybody leaves it, one after the other.
#[tokio::test]
async fn an_execution_ends_when_nobody_waits_for_it() {
    let (setup, first) = Setup::new().await;
    let next = setup.queue(Reason::Other, 1, "a");
    let company = setup.queue(Reason::Other, 2, "a");
    drop(first);
    setup.taken().await;
    drop(next);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    // Each batch needs a permit of the gate, and there is one.
    setup.gate.add_permits(1);
    let execution = company.finish(None).await;
    assert!(execution.result.is_ok(), "somebody still waited for it");
    assert_eq!(*lock(&setup.batches), [[1, 2]]);
}

/// One runtime holds the only worker and goes away, and whoever waited for
/// what it executed too. A read that waits on another runtime is not forgotten.
#[test]
fn a_read_outlives_the_runtime_of_the_worker() {
    let runtime = || {
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_time().build().unwrap()
    };
    let (gone, stays) = (runtime(), runtime());
    let (setup, first) = gone.block_on(Setup::new());
    let waits = stays.block_on(async { setup.queue(Reason::Other, 1, "a") });
    assert_eq!(lock(&setup.queue.waiting).workers, 1, "on the first one");
    drop(first);
    drop(gone);
    setup.gate.add_permits(1_000);
    let execution = stays.block_on(async {
        let limit = Duration::from_secs(10);
        tokio::time::timeout(limit, waits.finish(None)).await
    });
    assert!(execution.is_ok_and(|execution| execution.result.is_ok()));
}

/// One of two workers never ends. The other ends whenever nothing waits, and
/// a read that comes at that moment does not wait for the busy one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_that_ends_leaves_no_read_behind() {
    const TIMES: usize = 20_000;
    let setup = Setup::with_workers(2);
    setup.gate.add_permits(TIMES + 1);
    let _busy = setup.queue(Reason::Other, HANGS, "busy");
    let read = setup.read(1, "a");
    for _ in 0..TIMES {
        let quick = setup.again(Reason::Other, &read).finish(None);
        let quick = tokio::time::timeout(Duration::from_secs(20), quick).await;
        assert!(quick.is_ok(), "it waits for the busy worker");
    }
}
