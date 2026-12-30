//! How often a live read executes when a change wakes every read of its table,
//! under paused time.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::graphql::live_engine::{RowRead, Scan};

/// An empty page of `live_notes` under a policy; it counts its executions.
struct Page {
    read: RowRead,
    executions: Arc<AtomicUsize>,
}

impl LiveRead for Page {
    type Meta = ();
    type Held = HeldRows;

    async fn execute(&self, _: RequestedLiveResume) -> LiveResult<(LiveFrame<()>, HeldRows)> {
        let execution = self.executions.fetch_add(1, Ordering::SeqCst) as u64;
        let frame = LiveFrame {
            value: Value::from(execution),
            hash: execution,
            next: RequestedLiveResume::Absent,
            meta: (),
        };
        Ok((frame, self.read.hold(&[]).unwrap()))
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
        let condition = policy.clone().unwrap_or(FilterExpr::And(Vec::new()));
        let shape = hub.shape(LiveNotes::schema(), condition, Vec::new());
        let shape = shape.unwrap();
        let scan = Scan {
            id: 0,
            claims: shape.claims().iter().map(|_| org.to_string()).collect(),
            shape,
            links: Vec::new(),
        };
        let page = Page {
            read: RowRead {
                scans: vec![scan],
                ..RowRead::default()
            },
            executions: Arc::clone(&executions),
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
