//! The order and the company in which queued reads execute. One worker, held
//! at a gate, takes what the test queued before it opened.

use futures_util::future::join_all;

use super::*;

type Batches = Arc<Mutex<Vec<Vec<u32>>>>;

struct Numbered {
    number: u32,
    statement: &'static str,
    batches: Batches,
    gate: Arc<Semaphore>,
}

/// This read always fails, and every execution it is part of.
const BROKEN: u32 = 13;

/// This read always panics, and every execution it is part of.
const PANICS: u32 = 14;

impl Numbered {
    /// Wait at the gate, then note that `reads` execute as one.
    async fn note(reads: &[&Self]) {
        reads[0].gate.acquire().await.unwrap().forget();
        lock(&reads[0].batches).push(reads.iter().map(|read| read.number).collect());
        assert!(reads.iter().all(|read| read.number != PANICS), "panics");
    }

    fn answer(&self) -> (LiveFrame<()>, ()) {
        let frame = LiveFrame {
            value: Value::from(self.number),
            hash: self.number.into(),
            next: RequestedLiveResume::Absent,
            meta: (),
        };
        (frame, ())
    }
}

impl LiveRead for Numbered {
    type Meta = ();
    type Held = ();

    async fn execute(&self, _: RequestedLiveResume) -> LiveResult<(LiveFrame<()>, ())> {
        Self::note(&[self]).await;
        assert_ne!(self.statement, "panics");
        if self.number == BROKEN {
            return Err(client_error("INTERNAL", "broken"));
        }
        Ok(self.answer())
    }

    fn statement(&self) -> (&str, usize) {
        (self.statement, 8)
    }

    async fn execute_together(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> Option<Vec<(LiveFrame<()>, ())>> {
        let reads: Vec<_> = reads.iter().map(|(read, _)| *read).collect();
        Self::note(&reads).await;
        let broken = reads.iter().any(|read| read.number == BROKEN);
        (!broken).then(|| reads.iter().map(|read| read.answer()).collect())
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
    /// A queue whose one worker already executes read 0.
    async fn new() -> (Self, Queued<Numbered>) {
        let setup = Self {
            queue: Arc::new(Queue::new(Arc::new(Semaphore::new(1)))),
            batches: Batches::default(),
            gate: Arc::new(Semaphore::new(0)),
        };
        let first = setup.queue(Reason::Other, 0, "first");
        while !lock(&setup.queue.waiting).jobs.is_empty() {
            tokio::task::yield_now().await;
        }
        (setup, first)
    }

    fn queue(&self, reason: Reason, number: u32, statement: &'static str) -> Queued<Numbered> {
        let shared = Arc::new(Shared {
            read: Numbered {
                number,
                statement,
                batches: Arc::clone(&self.batches),
                gate: Arc::clone(&self.gate),
            },
            order: RwLock::new(()),
            queue: Arc::clone(&self.queue),
        });
        let resume = RequestedLiveResume::Absent;
        self.queue.execute(reason, &shared, resume, None)
    }

    /// Let everything execute: what each read answered, and the batches after
    /// the one that held the worker.
    async fn finish(self, queued: Vec<Queued<Numbered>>) -> (Vec<Option<Value>>, Vec<Vec<u32>>) {
        self.gate.add_permits(1_000);
        let answers = join_all(queued.into_iter().map(Queued::finish)).await;
        let answers = answers
            .into_iter()
            .map(|execution| Some(execution.ok()?.result.ok()?.0.value));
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
async fn a_read_that_nobody_waits_for_does_not_execute() {
    let (setup, first) = Setup::new().await;
    let left = setup.queue(Reason::Other, 1, "a");
    let stays = setup.queue(Reason::Other, 2, "b");
    drop(left);
    let (_, batches) = setup.finish(vec![first, stays]).await;
    assert_eq!(batches, [[2]]);
}

#[tokio::test]
async fn a_read_that_fails_fails_alone() {
    let (setup, first) = Setup::new().await;
    let mut queued = vec![first];
    for number in [1, 2, BROKEN, 4] {
        queued.push(setup.queue(Reason::Other, number, "a"));
    }
    let (answers, batches) = setup.finish(queued).await;
    let expected = [Some(0_u32), Some(1), Some(2), None, Some(4)];
    assert_eq!(answers, expected.map(|answer| answer.map(Value::from)));
    let each = [vec![1], vec![2], vec![BROKEN], vec![4]];
    assert_eq!(batches[0], [1, 2, BROKEN, 4]);
    assert_eq!(batches[1..], each);
}

#[tokio::test]
async fn an_execution_that_panics_does_not_stop_the_others() {
    let (setup, first) = Setup::new().await;
    let panics = setup.queue(Reason::Other, 1, "panics");
    let next = setup.queue(Reason::Other, 2, "a");
    let (answers, _) = setup.finish(vec![first, panics, next]).await;
    let expected = [Some(0_u32), None, Some(2)];
    assert_eq!(answers, expected.map(|answer| answer.map(Value::from)));
}

#[tokio::test]
#[ignore = "review finding 5: a read that panics ends every read that executes with it"]
async fn a_read_that_panics_fails_alone() {
    let (setup, first) = Setup::new().await;
    let mut queued = vec![first];
    for number in [1, 2, PANICS, 4] {
        queued.push(setup.queue(Reason::Other, number, "a"));
    }
    let (answers, _) = setup.finish(queued).await;
    let expected = [Some(0_u32), Some(1), Some(2), None, Some(4)];
    assert_eq!(answers, expected.map(|answer| answer.map(Value::from)));
}
