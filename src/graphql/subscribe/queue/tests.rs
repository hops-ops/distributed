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
    takes: Arc<Mutex<Takes>>,
}

/// How long an execution takes.
#[derive(Default)]
struct Takes {
    /// Until there is a connection.
    connection: Duration,
    /// Whatever it reads.
    statement: Duration,
    /// For each of these that it reads.
    reads: BTreeMap<u32, Duration>,
    /// It fails when that comes to more.
    timeout: Option<Duration>,
    /// So many of the next executions fail, whatever they read.
    failing: usize,
}

/// These always fail, are refused, panic or never end, and so does every
/// execution they are part of.
const BROKEN: u32 = 1_013;
const PANICS: u32 = 1_014;
const REFUSED: u32 = 1_015;
const HANGS: u32 = 1_016;

impl LiveRead for Numbered {
    type Meta = ();
    type Issued = ();
    type Held = ();

    /// Each answers its number and, as where to go on from, where it began.
    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<(LiveFrame<()>, ())>, Duration)> {
        let numbers: Vec<_> = reads.iter().map(|(read, _)| read.number).collect();
        reads[0].0.gate.acquire().await.unwrap().forget();
        lock(&reads[0].0.batches).push(numbers.clone());
        assert!(!numbers.contains(&PANICS), "read {PANICS} panics");
        if numbers.contains(&BROKEN) {
            return Err(client_error("INTERNAL", "broken"));
        }
        if numbers.contains(&REFUSED) {
            return Err(client_error("FORBIDDEN", "not yours"));
        }
        let (connection, took, timeout) = {
            let mut takes = lock(&reads[0].0.takes);
            if takes.failing > 0 {
                takes.failing -= 1;
                return Err(client_error("TIMEOUT", "statement timeout"));
            }
            let reads = numbers.iter().filter_map(|read| takes.reads.get(read));
            let took = takes.statement + reads.sum::<Duration>();
            (takes.connection, took, takes.timeout.unwrap_or(took))
        };
        if connection + took > Duration::ZERO {
            tokio::time::sleep(connection + took.min(timeout)).await;
        }
        if took > timeout {
            return Err(client_error("TIMEOUT", "statement timeout"));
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
        Ok((reads.iter().map(answer).collect(), took))
    }

    fn statement(&self, resume: &RequestedLiveResume) -> (&str, usize) {
        match resume {
            RequestedLiveResume::Positions(_) => (self.statement, MOST_TOGETHER),
            _ => ("from the start", MOST_TOGETHER),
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
    takes: Arc<Mutex<Takes>>,
}

impl Setup {
    fn with_workers(most: usize) -> Self {
        Self {
            queue: Arc::new(Queue::new(Arc::new(Semaphore::new(most)))),
            batches: Batches::default(),
            gate: Arc::new(Semaphore::new(0)),
            takes: Arc::default(),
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
        self.taken_but(0).await;
    }

    /// Until no more than `left` reads wait.
    async fn taken_but(&self, left: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.queue.len() > left {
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
                takes: Arc::clone(&self.takes),
            },
            company: AtomicUsize::new(usize::MAX),
            scopes: Mutex::default(),
            queue: Arc::clone(&self.queue),
        })
    }

    /// Queue `read`, which goes on from its own number.
    fn again(&self, reason: Reason, read: &Arc<Shared<Numbered>>) -> Queued<Numbered> {
        let resume = cursor(read.read.number.into());
        self.queue
            .execute(reason, Instant::now(), read, resume, None)
    }

    /// Let everything execute: what each read answered, and the batches after
    /// the one that held the worker.
    async fn finish(self, queued: Vec<Queued<Numbered>>) -> (Vec<Option<Value>>, Vec<Vec<u32>>) {
        self.gate.add_permits(1_000);
        let answers = join_all(queued.into_iter().map(|queued| queued.finish()));
        // A read that executes for ever is stopped by the gate, and by this.
        let answers = tokio::time::timeout(Duration::from_secs(10), answers).await;
        let answers = answers.expect("every read has an answer");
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

/// Reads that differ in these execute alone.
const STATEMENTS: [&str; 20] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t",
];

#[tokio::test]
async fn refreshes_go_first_and_the_others_still_get_their_turn() {
    let (setup, first) = Setup::new().await;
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

/// However many clients open their first reads, those that are open go on, and
/// the other way round. Refreshes lock out neither.
#[tokio::test]
async fn first_reads_and_reads_at_their_ticks_take_turns() {
    for refreshes in [0, 16] {
        let (setup, first) = Setup::new().await;
        let mut queued = vec![first];
        for (number, statement) in (0..).zip(STATEMENTS) {
            let (reason, from) = match number < 10 {
                true => (Reason::Other, 100),
                false => (Reason::Tick, 200),
            };
            queued.push(setup.queue(reason, from + number, statement));
        }
        for (number, statement) in (300..).zip(STATEMENTS).take(refreshes) {
            queued.push(setup.queue(Reason::Refresh, number, statement));
        }
        let (_, batches) = setup.finish(queued).await;
        let others = batches.iter().map(|batch| batch[0]);
        let others: Vec<_> = others.filter(|read| *read < 300).collect();
        if refreshes > 0 {
            // While the refreshes go on, one of each.
            assert!(batches[..16].iter().filter(|batch| batch[0] < 300).count() == 2);
            assert_ne!(others[0] / 100, others[1] / 100, "{batches:?}");
            continue;
        }
        for turns in 1..=10 {
            let begun = &others[..turns * 2];
            let first_reads = begun.iter().filter(|read| **read < 200).count();
            assert!(first_reads.abs_diff(turns) <= 1, "{batches:?}");
        }
    }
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
        let queued = queue.execute(
            Reason::Other,
            Instant::now(),
            &read,
            RequestedLiveResume::Absent,
            None,
        );
        tokio::spawn(queued.finish())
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

/// A read that fails without others gets the one further attempt that a read
/// of a crowd gets, and no more.
#[tokio::test]
async fn an_execution_that_fails_is_made_once_more() {
    for (failing, executions) in [(0, 1), (1, 2), (2, 2)] {
        let (setup, first) = Setup::new().await;
        setup.gate.add_permits(1);
        assert!(first.finish().await.result.is_ok());
        lock(&setup.takes).failing = failing;
        let read = setup.queue(Reason::Other, 1, "a");
        let (answers, batches) = setup.finish(vec![read]).await;
        assert_eq!(batches, vec![[1]; executions]);
        assert_eq!(
            answers[0].is_some(),
            failing < 2,
            "after {failing} failures"
        );
    }
}

/// Who may not have what they ask for may not have it a moment later either.
#[tokio::test]
async fn a_read_that_is_refused_is_not_executed_again() {
    let (setup, first) = Setup::new().await;
    let refused = setup.queue(Reason::Other, REFUSED, "a");
    let (answers, batches) = setup.finish(vec![first, refused]).await;
    assert_eq!(batches, [[REFUSED]]);
    assert_eq!(answers, [Some(Value::from(0_u32)), None]);
}

/// Two reads fail together. Before each executes once more, others of the same
/// two do well, which gives both company. It is not for that attempt: a second
/// failure must be the read's own.
#[tokio::test]
async fn the_further_attempt_is_made_alone() {
    let (setup, first) = Setup::new().await;
    let reads = [1, 2].map(|number| setup.read(number, "a"));
    let together = reads
        .each_ref()
        .map(|read| setup.again(Reason::Other, read));
    setup.gate.add_permits(1);
    assert!(first.finish().await.result.is_ok());
    setup.taken().await;
    lock(&setup.takes).failing = 1;
    let others = reads.map(|read| {
        let start = RequestedLiveResume::Absent;
        let other = setup
            .queue
            .execute(Reason::Refresh, Instant::now(), &read, start, None);
        tokio::spawn(other.finish())
    });
    let (answers, batches) = setup.finish(together.into()).await;
    assert_eq!(batches, [vec![1, 2], vec![1], vec![2], vec![1], vec![2]]);
    assert!(answers.iter().all(Option::is_some));
    assert!(join_all(others).await.iter().all(Result::is_ok));
}

/// The reads of an execution that failed, one or two, stand where they stood:
/// before all that came after them and still wait. Only what the worker took at
/// once, while they went back, is before them.
#[tokio::test(start_paused = true)]
async fn the_further_attempt_has_the_place_of_the_first() {
    for reason in [Reason::Refresh, Reason::Other] {
        for (statements, order) in [
            (
                ["a", "b", "c", "d"],
                [vec![1], vec![2], vec![1], vec![3], vec![4]],
            ),
            (
                ["a", "a", "b", "c"],
                [vec![1, 2], vec![3], vec![1], vec![2], vec![4]],
            ),
        ] {
            let (setup, first) = Setup::new().await;
            let reads = (1..).zip(statements);
            let reads = reads.map(|(number, statement)| setup.queue(reason, number, statement));
            let reads = reads.collect();
            setup.gate.add_permits(1);
            assert!(first.finish().await.result.is_ok());
            setup.taken_but(4 - order[0].len()).await;
            {
                let mut takes = lock(&setup.takes);
                takes.failing = 1;
                takes.statement = Duration::from_millis(1);
            }
            let (answers, batches) = setup.finish(reads).await;
            assert_eq!(batches, order, "{reason:?}");
            assert!(answers.iter().all(Option::is_some));
        }
    }
}

/// Reads of one statement that all execute again in each round. Paused time.
struct Rounds {
    setup: Setup,
    reads: Vec<Arc<Shared<Numbered>>>,
}

impl Rounds {
    fn new(workers: usize, reads: u32) -> Self {
        let setup = Setup::with_workers(workers);
        setup.gate.add_permits(1_000_000);
        let reads = (0..reads).map(|number| setup.read(number, "a")).collect();
        Self { setup, reads }
    }

    /// How long an execution takes from now on.
    fn take(&self, change: impl FnOnce(&mut Takes)) {
        change(&mut lock(&self.setup.takes));
    }

    /// Execute `reads` once: in which company.
    async fn of(&self, reads: &[Arc<Shared<Numbered>>]) -> Vec<Vec<u32>> {
        let queued = reads.iter();
        let queued = queued.map(|read| self.setup.again(Reason::Refresh, read).finish());
        for execution in join_all(queued).await {
            assert!(execution.result.is_ok());
        }
        std::mem::take(&mut *lock(&self.setup.batches))
    }

    async fn next(&self) -> Vec<Vec<u32>> {
        self.of(&self.reads).await
    }
}

/// How many executed with `read`, itself included.
fn company(round: &[Vec<u32>], read: u32) -> usize {
    let batch = round.iter().find(|batch| batch.contains(&read));
    batch.unwrap().len()
}

/// Six reads of one statement, one of which takes long. Those it executes with
/// wait for it until halving them has left it alone.
#[tokio::test(start_paused = true)]
async fn a_read_that_was_slow_executes_alone_from_then_on() {
    let rounds = Rounds::new(1, 6);
    rounds.take(|takes| takes.reads = [(2, SLOW * 2)].into());
    assert_eq!(rounds.next().await, [vec![0, 1, 2, 3], vec![4, 5]]);
    // Which half of the four it was in shows when each executes by itself.
    assert_eq!(rounds.next().await, [[0, 1], [2, 3], [4, 5]]);
    // Read 3 was in it too. The company it may have doubles each time.
    for _ in 0..5 {
        let round = rounds.next().await;
        assert_eq!(company(&round, 2), 1);
    }
    let round = rounds.next().await;
    assert_eq!(round, [vec![0, 1, 3, 4], vec![2], vec![5]]);
}

const READS: u32 = 500;
/// As few executions as 500 reads take, 32 to each.
const FEWEST: usize = 17;

/// The one slow read of 500 has company five times, half as much each time.
#[tokio::test(start_paused = true)]
async fn one_slow_read_is_alone_after_five_executions() {
    const CULPRIT: u32 = 77;
    for workers in [1, 8] {
        let rounds = Rounds::new(workers, READS);
        rounds.take(|takes| takes.reads = [(CULPRIT, SLOW + Duration::from_millis(1))].into());
        let mut had = Vec::new();
        for _ in 0..12 {
            let round = rounds.next().await;
            had.push(company(&round, CULPRIT));
            assert!(round.len() <= FEWEST + 4, "{} executions", round.len());
        }
        assert_eq!(had, [32, 16, 8, 4, 2, 1, 1, 1, 1, 1, 1, 1]);
        // The others share as if it were not there: 499 reads, and it.
        let last = rounds.next().await;
        assert!(last.len() <= FEWEST + 3, "{} executions", last.len());
    }
}

/// Whatever an execution reads, it is slow. No read is to blame for that.
#[tokio::test(start_paused = true)]
async fn reads_share_executions_while_all_are_slow() {
    for workers in [1, 8] {
        let rounds = Rounds::new(workers, READS);
        rounds.take(|takes| takes.statement = SLOW * 2);
        let mut executions = Vec::new();
        for _ in 0..10 {
            executions.push(rounds.next().await.len());
        }
        // The first four may each have a slow read; then most of the last
        // eight were slow.
        assert_eq!(executions[..2], [FEWEST, FEWEST + 4], "{workers} workers");
        assert_eq!(executions[2..], [FEWEST; 8], "{workers} workers");
    }
}

/// A busy server makes any execution slow, now this one and now that.
#[tokio::test(start_paused = true)]
async fn reads_share_executions_while_any_may_be_slow() {
    for percent in [10, 30, 50, 70, 90] {
        let rounds = Rounds::new(1, READS);
        let mut dice = 0x9e37_79b9_7f4a_7c15_u64;
        let mut executions = 0;
        for _ in 0..40 {
            // One read of each 32, so about this share of the executions.
            let slow = (0..READS).step_by(MOST_TOGETHER).filter(|_| {
                dice ^= dice << 13;
                dice ^= dice >> 7;
                dice ^= dice << 17;
                dice % 100 < percent
            });
            let slow = slow.map(|read| (read, SLOW * 2)).collect();
            rounds.take(|takes| takes.reads = slow);
            executions += rounds.next().await.len();
        }
        let average = executions / 40;
        println!("{percent}% slow: {average} executions a round");
        assert!(
            average <= 3 * FEWEST,
            "{average} executions a round when {percent}% of them are slow"
        );
    }
}

/// While most executions are slow, those of reads that failed or were slow
/// before are no reason to keep these alone.
#[tokio::test(start_paused = true)]
async fn reads_that_were_alone_share_again_while_all_are_slow() {
    let rounds = Rounds::new(1, READS);
    for read in &rounds.reads[..64] {
        read.company.store(1, Ordering::Relaxed);
    }
    rounds.take(|takes| takes.statement = SLOW * 2);
    let mut last = usize::MAX;
    for _ in 0..8 {
        last = rounds.next().await.len();
    }
    assert_eq!(last, FEWEST);
}

/// Every tenth read was slow when it executed without company, as any may be
/// on a busy machine. They do not cost an execution each.
#[tokio::test(start_paused = true)]
async fn reads_that_were_slow_without_company_share_with_each_other() {
    let rounds = Rounds::new(1, READS);
    for (index, read) in rounds.reads.iter().enumerate() {
        let slow = if index % 10 == 0 { SLOW * 2 } else { SLOW };
        rounds.take(|takes| takes.statement = slow);
        rounds.of(std::slice::from_ref(read)).await;
    }
    rounds.take(|takes| takes.statement = Duration::ZERO);
    let round = rounds.next().await;
    for slow in (0..READS).step_by(10) {
        let batch = round.iter().find(|batch| batch.contains(&slow)).unwrap();
        assert!(batch.iter().all(|read| read % 10 == 0), "{batch:?}");
    }
    assert!(round.len() <= FEWEST + 6, "{} executions", round.len());
}

/// More slow reads than executions are looked back on, and each executes right
/// before one that has a slow read among others.
#[tokio::test(start_paused = true)]
async fn slow_reads_that_are_alone_do_not_hide_another() {
    const ALONE: u32 = 10;
    const CULPRIT: u32 = 40;
    let rounds = Rounds::new(1, 80);
    for read in &rounds.reads[..ALONE as usize] {
        read.company.store(1, Ordering::Relaxed);
    }
    let slow = (0..ALONE).chain([CULPRIT]);
    rounds.take(|takes| takes.reads = slow.map(|read| (read, SLOW * 2)).collect());
    let mut had = Vec::new();
    for _ in 0..7 {
        let round = rounds.next().await;
        assert!((0..ALONE).all(|read| company(&round, read) == 1));
        had.push(company(&round, CULPRIT));
    }
    assert_eq!(had, [32, 16, 8, 4, 2, 1, 1]);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_is_quick_again_has_company_again() {
    const CULPRIT: u32 = 5;
    let rounds = Rounds::new(1, 64);
    rounds.take(|takes| takes.reads = [(CULPRIT, SLOW * 2)].into());
    for _ in 0..8 {
        rounds.next().await;
    }
    assert_eq!(company(&rounds.next().await, CULPRIT), 1);
    rounds.take(|takes| takes.reads.clear());
    let mut had = Vec::new();
    for _ in 0..7 {
        had.push(company(&rounds.next().await, CULPRIT));
    }
    // It may have twice as much each time. Until that is as much as the others
    // may have, nobody has as much as it.
    assert_eq!(had, [1, 1, 1, 1, 1, 32, 32]);
}

/// A read executes for each subscriber that joins it, and these executions make
/// one statement as those of different reads do. How many join says nothing
/// about how slow the read is.
#[tokio::test(start_paused = true)]
async fn many_subscribers_give_a_read_no_more_company() {
    let rounds = Rounds::new(1, 1);
    let read = &rounds.reads[0];
    let joining = vec![Arc::clone(read); 4];
    let company = || read.company.load(Ordering::Relaxed);
    read.company.store(4, Ordering::Relaxed);
    for then in [8, 16] {
        assert_eq!(rounds.of(&joining).await, [[0; 4]]);
        assert_eq!(company(), then);
    }
    rounds.take(|takes| takes.reads = [(0, SLOW)].into());
    assert_eq!(rounds.of(&joining).await, [[0; 4]]);
    assert_eq!(company(), 2);
}

/// Each read is quick alone, and 32 together take longer than an execution
/// may. They fail once, and not again each time that all of them execute.
#[tokio::test(start_paused = true)]
async fn reads_that_fail_only_together_are_not_put_together_each_time() {
    const ROUNDS: usize = 12;
    let rounds = Rounds::new(1, 64);
    rounds.take(|takes| {
        takes.reads = (0..64).map(|read| (read, SLOW * 2 / 5)).collect();
        takes.timeout = Some(SLOW * 10);
    });
    let mut failed = 0;
    for _ in 0..ROUNDS {
        let round = rounds.next().await;
        failed += round.iter().filter(|batch| batch.len() > 25).count();
    }
    println!("{failed} failed");
    assert!(failed <= ROUNDS / 2, "{failed} failed in {ROUNDS} rounds");
}

/// Every execution waits longer for its connection than a slow one takes.
#[tokio::test(start_paused = true)]
async fn the_wait_for_a_connection_makes_no_read_slow() {
    let rounds = Rounds::new(8, READS);
    rounds.take(|takes| takes.connection = SLOW * 2);
    for _ in 0..5 {
        assert_eq!(rounds.next().await.len(), FEWEST);
    }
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
    let execution = company.finish().await;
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
        tokio::time::timeout(limit, waits.finish()).await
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
        let quick = setup.again(Reason::Other, &read).finish();
        let quick = tokio::time::timeout(Duration::from_secs(20), quick).await;
        assert!(quick.is_ok(), "it waits for the busy worker");
    }
}

mod review;
