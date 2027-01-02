//! How often a live read executes when a change wakes every read of its table,
//! under paused time.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::graphql::compile::Scanned;
use crate::graphql::live_engine::{all_rows, Condition, RowRead, Scan};

/// An empty page of `live_notes` under a policy; it counts its executions.
struct Page {
    read: RowRead,
    executions: Arc<AtomicUsize>,
    takes: Duration,
}

impl LiveRead for Page {
    type Meta = ();
    type Issued = ();
    type Held = HeldRows;

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<(LiveFrame<()>, HeldRows)>, Duration)> {
        let [(page, _)] = reads else {
            unreachable!("it has no statement in common with others");
        };
        let execution = page.executions.fetch_add(1, Ordering::SeqCst) as u64;
        tokio::time::sleep(page.takes).await;
        let frame = LiveFrame {
            value: Value::from(execution),
            hash: execution,
            next: RequestedLiveResume::Absent,
            meta: (),
        };
        let held = page.read.hold(&Scanned::default());
        Ok((vec![(frame, held)], page.takes))
    }

    fn touched_by(&self, held: &HeldRows, offer: &Offer) -> bool {
        self.read.touched_by(held, offer)
    }

    fn interest(&self, held: &HeldRows) -> Interest {
        self.read.interest(held)
    }

    fn at_once(&self, held: &HeldRows, interest: &Interest, offer: &Offer) -> bool {
        self.read.shows(held, interest, offer)
    }
}

/// Pages under one policy, each with an `x-org` of its own.
struct Pages {
    hub: ChangeHub,
    registry: LiveRegistry<usize, Page>,
    permits: Arc<Semaphore>,
    policy: Option<FilterExpr>,
    executions: Arc<AtomicUsize>,
    takes: Duration,
}

impl Pages {
    fn new(policy: Option<FilterExpr>, concurrency: usize, takes: Duration) -> Self {
        let permits = Arc::new(Semaphore::new(concurrency));
        Self {
            hub: ChangeHub::new(),
            registry: LiveRegistry::new(Arc::clone(&permits)),
            permits,
            policy,
            executions: Arc::default(),
            takes,
        }
    }

    fn follow(&self, org: usize) -> LiveQueryStream {
        let scan = Scan {
            id: 0,
            schema: Arc::new(LiveNotes::schema().clone()),
            condition: Condition {
                policy: self.policy.clone().unwrap_or_else(all_rows),
                ..Condition::default()
            },
            claims: vec![("x-org".into(), org.to_string())],
            within: None,
            related: Vec::new(),
            near: Vec::new(),
            only_tells: false,
            found_by: Vec::new(),
        };
        let mut read = RowRead {
            scans: vec![scan],
            ..RowRead::default()
        };
        let ways = read.scans.iter().map(|scan| scan.ways(&|_| None));
        let ways = ways.collect();
        self.hub.watch(&mut read, ways);
        let page = Page {
            read,
            executions: Arc::clone(&self.executions),
            takes: self.takes,
        };
        let resume = RequestedLiveResume::Absent;
        let record = Box::new(|_: &(), _| Ok(()));
        self.registry
            .subscribe(&self.hub, org, None, resume, || page, record)
    }

    /// Follow the pages of `orgs`, each of which has its first frame.
    async fn open(&self, orgs: std::ops::Range<usize>) -> Vec<LiveQueryStream> {
        let mut streams: Vec<_> = orgs.map(|org| self.follow(org)).collect();
        for stream in &mut streams {
            stream.next().await.unwrap().unwrap();
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        streams
    }
}

const READS: usize = 50;

/// How often [`READS`] reads of `live_notes`, each under `policy` with an
/// `x-org` of its own, execute while a `change` is published every 10ms for a
/// second.
async fn executions(policy: Option<FilterExpr>, change: ReadModelChange) -> usize {
    let pages = Pages::new(policy, 8, Duration::ZERO);
    let _streams = pages.open(1..READS + 1).await;
    assert_eq!(pages.executions.swap(0, Ordering::SeqCst), READS);
    for _ in 0..100 {
        pages.hub.publish(change.clone());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    pages.executions.load(Ordering::SeqCst)
}

fn written(mutation: TableMutation) -> ReadModelChange {
    let TableMutation::UpsertRow(write) = mutation else {
        unreachable!("a row is written");
    };
    let row = RowChange {
        key: write.key,
        row: Some(write.values),
    };
    ReadModelChange {
        rows: [(TABLE.to_string(), vec![row])].into(),
        ..ReadModelChange::new([TABLE])
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_that_wakes_every_read_of_a_table_is_debounced() {
    // What the table costs when the change does not name its rows, which is
    // also what every change cost before reads were routed.
    let debounced = executions(None, ReadModelChange::new([TABLE])).await;
    let row = || written(write("n", None, 0, true, "body"));
    let no_policy = executions(None, row()).await;
    let threshold = executions(Some(col("org").lt(claim("x-org"))), row()).await;
    // One may come after the last change.
    for executions in [no_policy, threshold, debounced] {
        let ticks = executions / READS;
        assert!((9..=11).contains(&ticks), "{ticks}");
    }
}

/// The engine is busy, so an execution begins some time after its tick. It is
/// from then that the next one keeps its distance.
#[tokio::test(start_paused = true)]
async fn the_execution_after_a_late_one_is_a_debounce_later_or_more() {
    let pages = Pages::new(None, 1, Duration::ZERO);
    let mut page = pages.open(0..1).await.remove(0);
    for late in (0..100).step_by(5) {
        let busy = pages.permits.acquire().await.unwrap();
        pages.hub.publish(ReadModelChange::new([TABLE]));
        tokio::time::sleep(TICK_INTERVAL + Duration::from_millis(late)).await;
        drop(busy);
        let began = Instant::now();
        page.next().await.unwrap().unwrap();
        pages.hub.publish(ReadModelChange::new([TABLE]));
        page.next().await.unwrap().unwrap();
        assert!(began.elapsed() >= DEBOUNCE, "{:?}", began.elapsed());
    }
}

const EXECUTION: Duration = Duration::from_millis(10);

/// Pages that each hold the notes of one `org`, one execution at a time.
fn pages_by_org() -> Pages {
    Pages::new(Some(col("org").eq(claim("x-org"))), 1, EXECUTION)
}

/// A commit that only the read of `org` can see.
fn note_of(org: usize) -> ReadModelChange {
    written(write("n", None, org as i64, true, "body"))
}

/// Every read of the table waits to execute again, one at a time, when a
/// commit writes a row that one of them holds.
#[tokio::test(start_paused = true)]
async fn a_read_that_waits_with_all_the_others_goes_first_once_a_change_singles_it_out() {
    const READS: usize = 200;
    let pages = pages_by_org();
    let mut streams = pages.open(0..READS).await;

    pages.hub.publish(ReadModelChange::default());
    tokio::time::sleep(TICK_INTERVAL + EXECUTION * 10).await;
    let last = READS - 1;
    pages.hub.publish(note_of(last));
    let committed = Instant::now();
    streams[last].next().await.unwrap().unwrap();
    // The execution in its way, its own, and perhaps the others' turn.
    assert!(committed.elapsed() <= EXECUTION * 3);

    // The others are not forgotten, and none executes twice.
    for stream in &mut streams[..last] {
        stream.next().await.unwrap().unwrap();
    }
    assert!(committed.elapsed() <= EXECUTION * READS as u32);
    assert_eq!(pages.executions.load(Ordering::SeqCst), 2 * READS);
}

/// The same, but the row does not tell whether its reader sees it. If their read
/// went first, they would know that somebody wrote it.
#[tokio::test(start_paused = true)]
async fn a_read_that_waits_with_all_the_others_keeps_its_place_when_a_row_may_be_denied() {
    const READS: usize = 200;
    let policy = col("org").eq(claim("x-org")).and(col("body").like("b%"));
    let pages = Pages::new(Some(policy), 1, EXECUTION);
    let mut streams = pages.open(0..READS).await;

    pages.hub.publish(ReadModelChange::default());
    tokio::time::sleep(TICK_INTERVAL + EXECUTION * 10).await;
    let last = READS - 1;
    pages.hub.publish(note_of(last));
    let committed = Instant::now();
    streams[last].next().await.unwrap().unwrap();
    assert!(committed.elapsed() > EXECUTION * (READS - 50) as u32);
}

/// A crowd waits for first frames, and among them somebody who opens a read
/// that another has followed for long. That one's own row changes.
#[tokio::test(start_paused = true)]
async fn a_refresh_does_not_wait_for_somebody_who_joins_its_read() {
    let pages = pages_by_org();
    let mut follows = pages.open(0..1).await;

    let _crowd: Vec<_> = (1..=200).map(|org| pages.follow(org)).collect();
    let mut joins = pages.follow(0);
    let joins = tokio::spawn(async move { joins.next().await });
    tokio::time::sleep(EXECUTION).await;
    pages.hub.publish(note_of(0));
    let committed = Instant::now();
    follows[0].next().await.unwrap().unwrap();
    // The execution in its way, its own, and perhaps the others' turn.
    assert!(committed.elapsed() <= EXECUTION * 3);
    assert!(!joins.is_finished(), "who joins waits with the crowd");
}

/// Anything may have changed for more reads than are awake at a time. One
/// that waits to execute keeps its turn, or all would queue at once.
#[tokio::test(start_paused = true)]
async fn a_crowd_does_not_queue_all_at_once() {
    const READS: usize = 6_000;
    let pages = pages_by_org();
    let _streams = pages.open(0..READS).await;

    pages.hub.publish(ReadModelChange::default());
    let mut most = 0;
    while pages.executions.load(Ordering::SeqCst) < 2 * READS {
        tokio::time::sleep(EXECUTION).await;
        most = most.max(pages.registry.queue.len());
    }
    assert!((4_000..=4_096).contains(&most), "{most} at once");
}

/// More live reads than execute between two lags of the receiver. Each lag may
/// have hidden a row of the last one, which must therefore execute some time.
#[tokio::test(start_paused = true)]
async fn a_receiver_that_keeps_lagging_leaves_no_read_stale() {
    const READS: usize = 3 * 4_096;
    const CONCURRENCY: usize = 8;
    // One execution of every read, without company.
    let round = EXECUTION * (READS / CONCURRENCY) as u32;
    let pages = Pages::new(Some(col("org").eq(claim("x-org"))), CONCURRENCY, EXECUTION);
    let mut streams = pages.open(0..READS).await;
    // As a follower of the change feed says it, too, when it starts over.
    let (feed, changes) = broadcast::channel(16);
    pages.hub.spawn_forward_from(changes);

    let lags = tokio::spawn(async move {
        loop {
            feed.send(ReadModelChange::default()).unwrap();
            tokio::time::sleep(round / 3).await;
        }
    });
    let mut last = streams.pop().unwrap();
    let executed = tokio::time::timeout(round * 10, last.next()).await;
    lags.abort();
    assert!(
        executed.is_ok(),
        "the last read did not execute in the time that all need ten times over"
    );
}
