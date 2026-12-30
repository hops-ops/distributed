//! How often a live read executes when a change wakes every read of its table,
//! under paused time.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::graphql::compile::ExtractedQueryEvidence;
use crate::graphql::live_engine::RowRead;

/// An empty page of `live_notes` under a policy; it counts its executions.
struct Page {
    read: RowRead,
    executions: Arc<AtomicUsize>,
    takes: Duration,
}

fn nothing() -> ExtractedQueryEvidence {
    ExtractedQueryEvidence {
        records: Vec::new(),
        complete: true,
    }
}

impl LiveRead for Page {
    type Meta = ();
    type Held = HeldRows;

    async fn execute(&self, _: RequestedLiveResume) -> LiveResult<(LiveFrame<()>, HeldRows)> {
        let execution = self.executions.fetch_add(1, Ordering::SeqCst) as u64;
        tokio::time::sleep(self.takes).await;
        let frame = LiveFrame {
            value: Value::from(execution),
            hash: execution,
            next: RequestedLiveResume::Absent,
            meta: (),
        };
        Ok((frame, self.read.hold(&nothing()).unwrap()))
    }

    fn touched_by(&self, held: &HeldRows, change: &ReadModelChange) -> bool {
        self.read.touched_by(held, change)
    }

    fn interest(&self, held: &HeldRows) -> Interest {
        self.read.interest(held)
    }
}

/// How often 50 reads of `live_notes`, each under `policy` with an `x-org` of
/// its own, execute while a `change` is published every 10ms for a second.
async fn executions(policy: Option<FilterExpr>, change: ReadModelChange) -> usize {
    const READS: usize = 50;
    let hub = ChangeHub::new();
    let registry = LiveRegistry::<usize, Page>::new(Arc::new(Semaphore::new(8)));
    let executions = Arc::new(AtomicUsize::new(0));
    let mut streams = Vec::new();
    for org in 1..=READS {
        let shape = hub.shape(LiveNotes::schema(), policy.as_ref());
        let claims = shape.claims().iter().map(|_| org.to_string()).collect();
        let page = Page {
            read: RowRead::new(shape, claims),
            executions: Arc::clone(&executions),
            takes: Duration::ZERO,
        };
        let resume = RequestedLiveResume::Absent;
        let mut stream = registry.subscribe(&hub, org, resume, || page, Box::new(|_| Ok(())));
        stream.next().await.unwrap().unwrap();
        streams.push(stream);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let opened = executions.swap(0, Ordering::SeqCst);
    assert_eq!(opened, READS);
    for _ in 0..100 {
        hub.publish(change.clone());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    executions.load(Ordering::SeqCst)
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
    assert_eq!([no_policy, threshold], [debounced; 2]);
}

/// Every read of the table waits to execute again, one at a time, when a
/// commit writes a row that one of them holds.
#[tokio::test(start_paused = true)]
async fn a_read_that_waits_with_all_the_others_goes_first_once_a_change_singles_it_out() {
    const READS: usize = 200;
    const EXECUTION: Duration = Duration::from_millis(10);
    let hub = ChangeHub::new();
    let registry = LiveRegistry::<usize, Page>::new(Arc::new(Semaphore::new(1)));
    let policy = col("org").eq(claim("x-org"));
    let mut streams = Vec::new();
    for org in 0..READS {
        let shape = hub.shape(LiveNotes::schema(), Some(&policy));
        let page = Page {
            read: RowRead::new(shape, vec![org.to_string()]),
            executions: Arc::default(),
            takes: EXECUTION,
        };
        let resume = RequestedLiveResume::Absent;
        let mut stream = registry.subscribe(&hub, org, resume, || page, Box::new(|_| Ok(())));
        stream.next().await.unwrap().unwrap();
        streams.push(stream);
    }
    tokio::time::sleep(Duration::from_secs(1)).await;

    hub.publish(ReadModelChange::default());
    tokio::time::sleep(DEBOUNCE + EXECUTION * 10).await;
    let last = READS - 1;
    hub.publish(written(write("n", None, last as i64, true, "body")));
    let committed = Instant::now();
    streams[last].next().await.unwrap().unwrap();
    // The execution in its way, its own, and perhaps the others' turn.
    assert!(committed.elapsed() <= EXECUTION * 3);

    // The others are not forgotten, and none executes twice.
    for stream in &mut streams[..last] {
        assert_eq!(stream.next().await.unwrap().unwrap(), Value::from(1));
    }
    assert!(committed.elapsed() <= EXECUTION * READS as u32);
}

/// More live reads than execute between two lags of the receiver. Each lag may
/// have hidden a row of the last one, which must therefore execute some time.
#[tokio::test(start_paused = true)]
#[ignore = "review finding 1: under repeated lag the newest reads never execute"]
async fn a_receiver_that_keeps_lagging_leaves_no_read_stale() {
    const READS: usize = 3 * 4_096;
    const EXECUTION: Duration = Duration::from_millis(10);
    const CONCURRENCY: usize = 8;
    // One execution of every read, without company.
    let round = EXECUTION * (READS / CONCURRENCY) as u32;
    let hub = ChangeHub::new();
    let registry = LiveRegistry::<usize, Page>::new(Arc::new(Semaphore::new(CONCURRENCY)));
    let policy = col("org").eq(claim("x-org"));
    let mut streams = Vec::new();
    for org in 0..READS {
        let shape = hub.shape(LiveNotes::schema(), Some(&policy));
        let page = Page {
            read: RowRead::new(shape, vec![org.to_string()]),
            executions: Arc::default(),
            takes: EXECUTION,
        };
        let resume = RequestedLiveResume::Absent;
        let mut stream = registry.subscribe(&hub, org, resume, || page, Box::new(|_| Ok(())));
        stream.next().await.unwrap().unwrap();
        streams.push(stream);
    }

    let lags = tokio::spawn(async move {
        loop {
            hub.publish(ReadModelChange::default());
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

/// A crowd of first reads waits when a commit writes a row that somebody has
/// followed for long. Its frame comes within a few executions, whether or not
/// a second subscriber of the same read waits for a first frame as well.
#[tokio::test(start_paused = true)]
#[ignore = "review finding 6: a second subscriber's first read holds the refresh back"]
async fn a_refresh_does_not_wait_for_the_first_read_of_a_second_subscriber() {
    const CROWD: usize = 200;
    const EXECUTION: Duration = Duration::from_millis(10);
    let mut waited = Vec::new();
    for second in [false, true] {
        let hub = ChangeHub::new();
        let registry = LiveRegistry::<usize, Page>::new(Arc::new(Semaphore::new(1)));
        let policy = col("org").eq(claim("x-org"));
        let follow = |org: usize| {
            let shape = hub.shape(LiveNotes::schema(), Some(&policy));
            let page = Page {
                read: RowRead::new(shape, vec![org.to_string()]),
                executions: Arc::default(),
                takes: EXECUTION,
            };
            let resume = RequestedLiveResume::Absent;
            registry.subscribe(&hub, org, resume, || page, Box::new(|_| Ok(())))
        };
        let mut follower = follow(0);
        follower.next().await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;

        let _crowd: Vec<_> = (1..=CROWD).map(follow).collect();
        tokio::time::sleep(EXECUTION).await;
        let joined = second.then(|| {
            let mut joined = follow(0);
            tokio::spawn(async move { joined.next().await })
        });
        tokio::time::sleep(EXECUTION).await;
        hub.publish(written(write("n", None, 0, true, "body")));
        let committed = Instant::now();
        follower.next().await.unwrap().unwrap();
        waited.push(committed.elapsed().as_millis() / EXECUTION.as_millis());
        drop(joined);
    }
    let [alone, joined] = waited[..] else {
        unreachable!("two rounds");
    };
    assert!(alone <= 3, "{alone} executions");
    assert!(
        joined <= 5,
        "{joined} executions, and {alone} without the second subscriber"
    );
}
