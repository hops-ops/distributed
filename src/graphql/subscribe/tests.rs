//! The shared producer loop, driven by a counting read under paused time:
//! every assertion counts executions or entries, none waits on a clock.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use futures_util::{FutureExt, StreamExt};

use super::*;
use crate::graphql::protocol::{ProtocolTokenCodec, ProtocolTokenPurpose};

/// Carried by every frame, so its count is the number of frames in memory.
type Payload = Arc<()>;

/// The data a read sees, and what its executions did.
#[derive(Clone, Default)]
struct Store {
    payload: Arc<Payload>,
    data: Arc<AtomicU64>,
    fail: Arc<AtomicBool>,
    /// Reads that go on from here fail.
    unreadable: Arc<Mutex<Option<RequestedLiveResume>>>,
    executions: Arc<AtomicUsize>,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
}

impl Store {
    fn executions(&self) -> usize {
        self.executions.load(Ordering::SeqCst)
    }

    fn frames_held(&self) -> usize {
        Payload::strong_count(&self.payload) - 1
    }

    fn set(&self, data: u64) {
        self.data.store(data, Ordering::SeqCst);
    }
}

struct Counted {
    store: Store,
    /// Holds every execution until a permit is added.
    gate: Option<Arc<Semaphore>>,
    /// Frames resume from a cursor at the data they read.
    resumable: bool,
}

pub(super) fn cursor(data: u64) -> RequestedLiveResume {
    RequestedLiveResume::Positions([(None, data)].into())
}

impl LiveRead for Counted {
    type Meta = Payload;
    type Issued = ();
    type Held = ();

    async fn execute(
        reads: &[(&Self, RequestedLiveResume)],
    ) -> LiveResult<(Vec<(LiveFrame<Payload>, ())>, Duration)> {
        let [(read, resume)] = reads else {
            unreachable!("it has no statement in common with others");
        };
        let store = &read.store;
        let executed = store.executions.fetch_add(1, Ordering::SeqCst);
        let now = store.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        store.max_in_flight.fetch_max(now, Ordering::SeqCst);
        // An execution sees what was committed when it started.
        let data = store.data.load(Ordering::SeqCst);
        if let Some(gate) = &read.gate {
            gate.acquire().await.unwrap().forget();
        }
        store.in_flight.fetch_sub(1, Ordering::SeqCst);
        let fails =
            store.fail.load(Ordering::SeqCst) || lock(&store.unreadable).as_ref() == Some(resume);
        // It does well in the end, so that a read that is executed until it
        // does fails its test and does not go on for ever.
        if fails && executed < 1_000 {
            return Err(async_graphql::Error::new("boom"));
        }
        let frame = LiveFrame {
            value: Value::from(data),
            hash: data,
            next: if read.resumable {
                cursor(data)
            } else {
                RequestedLiveResume::Absent
            },
            meta: Payload::clone(&store.payload),
        };
        Ok((vec![(frame, ())], Duration::ZERO))
    }

    fn touched_by(&self, _held: &(), change: &ReadModelChange) -> bool {
        change.tables.is_empty() || change.tables.contains("t")
    }
}

fn registry(concurrency: usize) -> LiveRegistry<&'static str, Counted> {
    LiveRegistry::new(Arc::new(Semaphore::new(concurrency)))
}

fn follow(
    registry: &LiveRegistry<&'static str, Counted>,
    hub: &ChangeHub,
    key: &'static str,
    store: &Store,
) -> LiveQueryStream {
    follow_read(
        registry,
        hub,
        key,
        Counted {
            store: store.clone(),
            gate: None,
            resumable: false,
        },
    )
}

fn follow_read(
    registry: &LiveRegistry<&'static str, Counted>,
    hub: &ChangeHub,
    key: &'static str,
    read: Counted,
) -> LiveQueryStream {
    follow_from(registry, hub, key, read, RequestedLiveResume::Absent)
}

fn follow_from(
    registry: &LiveRegistry<&'static str, Counted>,
    hub: &ChangeHub,
    key: &'static str,
    read: Counted,
    resume: RequestedLiveResume,
) -> LiveQueryStream {
    let record = Box::new(|_: &Payload, _| Ok(()));
    let everyone = Some(scope("everyone"));
    registry.subscribe(hub, key, everyone, resume, || read, record)
}

fn touch(hub: &ChangeHub) {
    hub.publish(ReadModelChange::new(["t"]));
}

/// With the clock paused, this returns only once every task is idle.
async fn settle() {
    tokio::time::sleep(Duration::from_secs(1)).await;
}

async fn next_value(stream: &mut LiveQueryStream) -> u64 {
    let value = stream.next().await.expect("frame").expect("value");
    match value {
        Value::Number(number) => number.as_u64().unwrap(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn subscribers_to_one_read_share_one_execution_per_change() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let mut streams = (0..10)
        .map(|_| follow(&registry, &hub, "q", &store))
        .collect::<Vec<_>>();
    for stream in &mut streams {
        assert_eq!(next_value(stream).await, 0);
    }
    // The producer's first read, then each later subscriber's own.
    assert_eq!(store.executions(), 10);
    assert_eq!((registry.len(), hub.subscriber_count()), (1, 1));

    for data in 1..=3 {
        store.set(data);
        touch(&hub);
        for stream in &mut streams {
            assert_eq!(next_value(stream).await, data);
        }
        assert_eq!(store.executions(), 10 + data as usize);
    }

    // An unrelated change and a redundant one cost nothing / push nothing.
    hub.publish(ReadModelChange::new(["other"]));
    touch(&hub);
    settle().await;
    assert_eq!(store.executions(), 14);
    for stream in &mut streams {
        assert!(stream.next().now_or_never().is_none(), "hash-gated");
    }
}

/// The producer runs on another thread and may publish its first frame before
/// `subscribe` returns. That is a race no fake can hold open, so open many.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_subscriber_gets_a_frame_published_before_it_listens() {
    for open in 0..20_000 {
        let (hub, registry, store) = (ChangeHub::new(), registry(1), Store::default());
        let mut stream = follow(&registry, &hub, "q", &store);
        let first = tokio::time::timeout(Duration::from_secs(20), next_value(&mut stream));
        assert_eq!(first.await, Ok(0), "read {open} never opened");
    }
}

#[tokio::test(start_paused = true)]
async fn different_keys_never_share() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let mut a = follow(&registry, &hub, "a", &store);
    let mut b = follow(&registry, &hub, "b", &store);
    assert_eq!((next_value(&mut a).await, next_value(&mut b).await), (0, 0));
    assert_eq!((registry.len(), hub.subscriber_count()), (2, 2));
    store.set(1);
    touch(&hub);
    assert_eq!((next_value(&mut a).await, next_value(&mut b).await), (1, 1));
    assert_eq!(store.executions(), 4);
}

#[tokio::test(start_paused = true)]
async fn live_executions_never_exceed_the_engine_bound() {
    let (hub, registry, store) = (ChangeHub::new(), registry(2), Store::default());
    let gate = Arc::new(Semaphore::new(0));
    let readers = ["a", "b", "c", "d", "e"].map(|key| {
        let mut stream = follow_read(
            &registry,
            &hub,
            key,
            Counted {
                store: store.clone(),
                gate: Some(Arc::clone(&gate)),
                resumable: false,
            },
        );
        tokio::spawn(async move { next_value(&mut stream).await })
    });
    settle().await;
    assert_eq!(
        store.in_flight.load(Ordering::SeqCst),
        2,
        "two run, three wait"
    );
    assert_eq!(store.executions(), 2);
    for released in 1..=5 {
        gate.add_permits(1);
        settle().await;
        assert!(store.in_flight.load(Ordering::SeqCst) <= 2);
        assert_eq!(store.executions(), (released + 2).min(5));
    }
    for reader in readers {
        assert_eq!(reader.await.unwrap(), 0);
    }
    assert_eq!(store.max_in_flight.load(Ordering::SeqCst), 2);
}

/// A database that stalls makes frames late and loses none: what is committed
/// while an execution runs is not in its snapshot, so another one follows.
#[tokio::test(start_paused = true)]
async fn commits_during_a_stalled_execution_are_delivered_after_it() {
    let (hub, registry, store) = (ChangeHub::new(), registry(1), Store::default());
    let gate = Arc::new(Semaphore::new(1));
    let read = Counted {
        store: store.clone(),
        gate: Some(Arc::clone(&gate)),
        resumable: false,
    };
    let mut stream = follow_read(&registry, &hub, "q", read);
    assert_eq!(next_value(&mut stream).await, 0);
    for data in 1..=3 {
        store.set(data);
        touch(&hub);
        settle().await;
        assert_eq!(store.executions(), 2, "the one that read 1 still runs");
    }
    assert!(stream.next().now_or_never().is_none());

    gate.add_permits(2);
    for data in [1, 3] {
        let late = tokio::time::timeout(Duration::from_secs(60), next_value(&mut stream));
        assert_eq!(late.await, Ok(data));
    }
    settle().await;
    assert_eq!(store.executions(), 3);
}

#[tokio::test(start_paused = true)]
async fn the_last_subscriber_leaving_tears_the_entry_down() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let mut first = follow(&registry, &hub, "q", &store);
    let mut second = follow(&registry, &hub, "q", &store);
    assert_eq!(
        (next_value(&mut first).await, next_value(&mut second).await),
        (0, 0)
    );

    drop(first);
    settle().await;
    assert_eq!((registry.len(), hub.subscriber_count()), (1, 1));

    drop(second);
    settle().await;
    assert_eq!((registry.len(), hub.subscriber_count()), (0, 0));
    let executions = store.executions();
    touch(&hub);
    settle().await;
    assert_eq!(store.executions(), executions, "no work after teardown");

    // The key is free again: a new subscriber creates a fresh entry.
    let mut again = follow(&registry, &hub, "q", &store);
    assert_eq!(next_value(&mut again).await, 0);
    assert_eq!(registry.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_slow_subscriber_skips_to_the_latest_frame_without_stalling_others() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let mut fast = follow(&registry, &hub, "q", &store);
    let mut slow = follow(&registry, &hub, "q", &store);
    assert_eq!(
        (next_value(&mut fast).await, next_value(&mut slow).await),
        (0, 0)
    );
    for data in 1..=3 {
        store.set(data);
        touch(&hub);
        assert_eq!(next_value(&mut fast).await, data);
    }
    assert_eq!(store.executions(), 2 + 3);
    // Snapshot frames need no replay: the slow subscriber takes the latest.
    assert_eq!(next_value(&mut slow).await, 3);
    assert_eq!(store.executions(), 5);
    assert!(slow.next().now_or_never().is_none());
}

/// An idle subscriber pays for its frame for as long as it stays connected,
/// so nothing may keep one that everybody has taken.
#[tokio::test(start_paused = true)]
async fn a_frame_is_dropped_once_every_subscriber_took_it() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let mut first = follow(&registry, &hub, "q", &store);
    assert_eq!(next_value(&mut first).await, 0);
    settle().await;
    assert_eq!(store.frames_held(), 0, "the only subscriber took it");

    let mut second = follow(&registry, &hub, "q", &store);
    assert_eq!(next_value(&mut second).await, 0);
    store.set(1);
    touch(&hub);
    assert_eq!(next_value(&mut first).await, 1);
    settle().await;
    assert_eq!(store.frames_held(), 1, "the second has not taken it yet");
    assert_eq!(next_value(&mut second).await, 1);
    settle().await;
    assert_eq!(store.frames_held(), 0);

    // One that leaves without taking its frame does not keep it either.
    store.set(2);
    touch(&hub);
    assert_eq!(next_value(&mut first).await, 2);
    drop(second);
    settle().await;
    assert_eq!(store.frames_held(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_subscriber_that_skipped_a_resumable_frame_catches_up_from_its_own_cursor() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let read = || Counted {
        store: store.clone(),
        gate: None,
        resumable: true,
    };
    let mut fast = follow_read(&registry, &hub, "q", read());
    let mut slow = follow_read(&registry, &hub, "q", read());
    assert_eq!(
        (next_value(&mut fast).await, next_value(&mut slow).await),
        (0, 0)
    );
    for data in 1..=2 {
        store.set(data);
        touch(&hub);
        assert_eq!(next_value(&mut fast).await, data);
    }
    assert_eq!(store.executions(), 4);
    // The latest frame replays from 1; the slow subscriber stands at 0.
    assert_eq!(next_value(&mut slow).await, 2);
    assert_eq!(store.executions(), 5, "one catch-up execution");

    // Both now stand where the producer does: the next frame is shared.
    store.set(3);
    touch(&hub);
    assert_eq!(
        (next_value(&mut fast).await, next_value(&mut slow).await),
        (3, 3)
    );
    assert_eq!(store.executions(), 6);
}

/// A subscriber that skipped a frame has been waiting for what changed, so it
/// goes before first reads.
#[tokio::test(start_paused = true)]
async fn a_subscriber_that_catches_up_goes_before_the_first_reads() {
    let (hub, registry, store) = (ChangeHub::new(), registry(1), Store::default());
    let read = |gate| Counted {
        store: store.clone(),
        gate,
        resumable: true,
    };
    let mut fast = follow_read(&registry, &hub, "q", read(None));
    let mut slow = follow_read(&registry, &hub, "q", read(None));
    assert_eq!(
        (next_value(&mut fast).await, next_value(&mut slow).await),
        (0, 0)
    );
    for data in 1..=2 {
        store.set(data);
        touch(&hub);
        assert_eq!(next_value(&mut fast).await, data);
    }

    let gate = Arc::new(Semaphore::new(0));
    let _crowd = ["a", "b", "c"].map(|key| {
        let mut stream = follow_read(&registry, &hub, key, read(Some(Arc::clone(&gate))));
        tokio::spawn(async move { next_value(&mut stream).await })
    });
    settle().await;
    let slow = tokio::spawn(async move { next_value(&mut slow).await });
    settle().await;
    assert!(!slow.is_finished(), "one of the crowd executes");
    gate.add_permits(1);
    settle().await;
    assert!(slow.is_finished(), "the others of the crowd still wait");
    assert_eq!(slow.await.unwrap(), 2);
}

/// Two executions of one read overlap: the producer's, and that of somebody
/// who joins. The one that began later saw more, whichever ends first.
#[tokio::test(start_paused = true)]
async fn a_subscriber_never_goes_back_to_a_frame_older_than_its_own() {
    let (hub, registry, store) = (ChangeHub::new(), registry(2), Store::default());
    let gate = Arc::new(Semaphore::new(1));
    let read = || Counted {
        store: store.clone(),
        gate: Some(Arc::clone(&gate)),
        resumable: false,
    };
    let mut first = follow_read(&registry, &hub, "q", read());
    assert_eq!(next_value(&mut first).await, 0);
    store.set(1);
    touch(&hub);
    settle().await;
    store.set(2);
    let mut second = follow_read(&registry, &hub, "q", read());
    let second = tokio::spawn(async move { (next_value(&mut second).await, second) });
    settle().await;
    assert_eq!(store.executions(), 3, "one read 1 and one read 2");

    // The producer's ends first.
    gate.add_permits(1);
    assert_eq!(next_value(&mut first).await, 1);
    gate.add_permits(10);
    let (shows, mut second) = second.await.unwrap();
    assert_eq!(shows, 2);
    settle().await;
    let next = tokio::time::timeout(Duration::from_secs(1), second.next()).await;
    assert!(next.is_err(), "it shows the newest already: {next:?}");
    assert_eq!(store.executions(), 4, "there was no telling, so it looked");
}

/// The producer's frame is from before the execution of somebody who joined.
#[tokio::test(start_paused = true)]
async fn a_frame_from_before_a_subscribers_own_costs_nothing() {
    let (hub, registry, store) = (ChangeHub::new(), registry(1), Store::default());
    let gate = Arc::new(Semaphore::new(1));
    let read = || Counted {
        store: store.clone(),
        gate: Some(Arc::clone(&gate)),
        resumable: false,
    };
    let mut first = follow_read(&registry, &hub, "q", read());
    assert_eq!(next_value(&mut first).await, 0);
    store.set(1);
    touch(&hub);
    settle().await;
    let mut second = follow_read(&registry, &hub, "q", read());
    let second = tokio::spawn(async move { (next_value(&mut second).await, second) });
    settle().await;
    gate.add_permits(10);
    assert_eq!(next_value(&mut first).await, 1);
    let (shows, mut second) = second.await.unwrap();
    assert_eq!(shows, 1);
    let next = tokio::time::timeout(Duration::from_secs(1), second.next()).await;
    assert!(next.is_err(), "{next:?}");
    assert_eq!(store.executions(), 3);
}

/// Nothing limits how long an external read takes. One that hangs must not
/// keep its place when the clients that asked for it are gone.
#[tokio::test(start_paused = true)]
async fn a_read_that_hangs_makes_room_once_its_subscribers_left() {
    let (hub, registry, store) = (ChangeHub::new(), registry(1), Store::default());
    let hangs = || Counted {
        store: store.clone(),
        gate: Some(Arc::new(Semaphore::new(0))),
        resumable: false,
    };
    let streams = [(); 2].map(|()| {
        let mut stream = follow_read(&registry, &hub, "hangs", hangs());
        tokio::spawn(async move { stream.next().await })
    });
    let mut other = follow(&registry, &hub, "other", &store);
    let mut first = std::pin::pin!(next_value(&mut other));
    for stream in streams {
        let waits = tokio::time::timeout(Duration::from_secs(60), &mut first).await;
        assert!(
            waits.is_err(),
            "somebody still waits for the one that hangs"
        );
        stream.abort();
    }
    let after = tokio::time::timeout(Duration::from_secs(60), first).await;
    assert_eq!(after, Ok(0));
}

#[tokio::test(start_paused = true)]
async fn a_failed_shared_execution_ends_every_subscriber_and_the_entry() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let mut first = follow(&registry, &hub, "q", &store);
    let mut second = follow(&registry, &hub, "q", &store);
    assert_eq!(
        (next_value(&mut first).await, next_value(&mut second).await),
        (0, 0)
    );

    store.fail.store(true, Ordering::SeqCst);
    touch(&hub);
    for stream in [&mut first, &mut second] {
        let failure = tokio::time::timeout(Duration::from_secs(60), stream.next()).await;
        assert!(failure.expect("an end").expect("failure frame").is_err());
        assert!(stream.next().await.is_none(), "a failure is terminal");
    }
    assert_eq!((registry.len(), hub.subscriber_count()), (0, 0));

    store.fail.store(false, Ordering::SeqCst);
    let mut fresh = follow(&registry, &hub, "q", &store);
    assert_eq!(next_value(&mut fresh).await, 0);
}

/// Whoever opens a read with cursors executes it from there alone, the first
/// one too. The producer starts from the beginning, and nobody else notices
/// that one of them cannot go on from where they were.
#[tokio::test(start_paused = true)]
async fn a_resume_that_fails_ends_nobody_else() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let open = |resume| {
        let read = Counted {
            store: store.clone(),
            gate: None,
            resumable: true,
        };
        follow_from(&registry, &hub, "q", read, resume)
    };
    store.set(3);
    *lock(&store.unreadable) = Some(cursor(1));
    let mut fails = open(cursor(1));
    let (mut joins, mut resumes) = (open(RequestedLiveResume::Absent), open(cursor(2)));
    assert!(fails.next().await.expect("failure frame").is_err());
    assert!(fails.next().await.is_none(), "a failure is terminal");
    let first = (next_value(&mut joins).await, next_value(&mut resumes).await);
    assert_eq!(first, (3, 3));
    settle().await;
    assert_eq!(store.executions(), 5, "two that failed, and one for each");

    store.set(4);
    touch(&hub);
    let next = (next_value(&mut joins).await, next_value(&mut resumes).await);
    assert_eq!(next, (4, 4));
    assert_eq!(store.executions(), 6, "they share the producer's");
}

/// The producer's first execution overlaps that of whoever joins. If both saw
/// the same there is nothing to catch up on, and who passes the frame over does
/// not have it kept for them.
#[tokio::test(start_paused = true)]
async fn a_frame_that_shows_what_a_subscriber_shows_costs_nothing() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let gate = Arc::new(Semaphore::new(0));
    let mut streams = [RequestedLiveResume::Absent, cursor(0), cursor(0)].map(|resume| {
        let read = Counted {
            store: store.clone(),
            gate: Some(Arc::clone(&gate)),
            resumable: true,
        };
        follow_from(&registry, &hub, "q", read, resume)
    });
    let polled = streams
        .each_mut()
        .map(|stream| stream.next().now_or_never());
    assert!(polled.iter().all(Option::is_none), "all execute at once");
    settle().await;
    gate.add_permits(100);
    for stream in &mut streams {
        assert_eq!(next_value(stream).await, 0);
        let more = tokio::time::timeout(Duration::from_secs(1), stream.next()).await;
        assert!(more.is_err(), "{more:?}");
    }
    assert_eq!(store.executions(), 3);
    let shared = lock(&registry.entries)[&"q"].shared.upgrade().unwrap();
    assert_eq!(lock(&shared.scopes).kept(), 0);
    store.set(1);
    touch(&hub);
    for stream in &mut streams {
        assert_eq!(next_value(stream).await, 1);
    }
    assert_eq!(store.executions(), 4, "and the next frame is everybody's");
}

pub(super) fn scope(of: impl serde::Serialize) -> Arc<OpaqueProtocolToken> {
    let codec = ProtocolTokenCodec::new([7; 32]);
    let token = codec.issue(ProtocolTokenPurpose::QuerySnapshot, &of);
    Arc::new(token.unwrap())
}

/// A frame that all take is issued once to each scope, and a frame of its own to
/// each. People come and go between the frames.
#[tokio::test(start_paused = true)]
async fn a_frame_is_issued_once_to_each_scope() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let issued = Arc::new(Mutex::new(Vec::new()));
    let open = |of: Option<u64>| {
        let read = Counted {
            store: store.clone(),
            gate: None,
            resumable: false,
        };
        let issues = Arc::clone(&issued);
        let record = move |_: &Payload, issued: Arc<OnceLock<()>>| {
            issued.get_or_init(|| lock(&issues).push(of));
            Ok(())
        };
        let from = RequestedLiveResume::Absent;
        registry.subscribe(&hub, "q", of.map(scope), from, || read, Box::new(record))
    };
    let (one, two) = (Some(1), Some(2));
    let mut streams: Vec<_> = [one, one, two, None, None, one].map(open).into();
    for stream in &mut streams {
        next_value(stream).await;
    }
    let of = std::mem::take(&mut *lock(&issued));
    assert_eq!(of, [one, one, two, None, None, one]);
    let mut round = async |streams: &mut Vec<LiveQueryStream>, data| {
        store.set(data);
        touch(&hub);
        for stream in streams {
            assert_eq!(next_value(stream).await, data);
        }
        std::mem::take(&mut *lock(&issued))
    };
    assert_eq!(round(&mut streams, 1).await, [one, two, None, None]);
    drop(streams.remove(0));
    drop(streams.remove(1));
    assert_eq!(round(&mut streams, 2).await, [one, None, None]);
    let shared = lock(&registry.entries)[&"q"].shared.upgrade().unwrap();
    let scopes = lock(&shared.scopes);
    assert_eq!((scopes.subscribers(), scopes.kept()), (2, 0));
}

#[tokio::test(start_paused = true)]
async fn an_envelope_that_cannot_be_issued_ends_its_subscriber_alone() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let subscribe = |frames: usize| {
        let mut left = frames;
        let read = Counted {
            store: store.clone(),
            gate: None,
            resumable: false,
        };
        let record = move |_: &Payload, _| {
            left = left.checked_sub(1).ok_or_else(evidence_failed)?;
            Ok(())
        };
        let from = RequestedLiveResume::Absent;
        registry.subscribe(&hub, "q", None, from, || read, Box::new(record))
    };
    // The one who started the read is the one whose envelope fails.
    let (mut one, mut other) = (subscribe(1), subscribe(9));
    assert_eq!(
        (next_value(&mut one).await, next_value(&mut other).await),
        (0, 0)
    );
    store.set(1);
    touch(&hub);
    assert!(one.next().await.expect("failure frame").is_err());
    assert!(one.next().await.is_none(), "a failure is terminal");
    assert_eq!(next_value(&mut other).await, 1);
    store.set(2);
    touch(&hub);
    assert_eq!(next_value(&mut other).await, 2);
    drop(one);
    assert_eq!((registry.len(), registry.subscriber_count()), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_closed_hub_ends_every_subscriber() {
    let (registry, store) = (registry(8), Store::default());
    let hub = ChangeHub::new();
    let mut stream = follow(&registry, &hub, "q", &store);
    assert_eq!(next_value(&mut stream).await, 0);
    drop(hub);
    assert!(stream.next().await.is_none());
    assert_eq!(registry.len(), 0);
}

/// SQLite takes 32,766 binds and PostgreSQL 65,535. The random reads of
/// `routing_tests::review` show how often SQLite reads from something.
#[test]
fn one_statement_holds_as_many_plans_as_the_database_takes() {
    assert_eq!(most_together(2_000, 4, 2), 32);
    assert_eq!(most_together(2_000, 1_000, 2), 16);
    assert_eq!(most_together(100_000, 4, 2), 2);
    assert_eq!(most_together(2_000, 4, 100), 9);
    assert_eq!(most_together(2_000, 20_000, 2), 0);
}

/// The push gate's hash: equal payloads hash equal, a changed one does not.
#[test]
fn response_hash_stable() {
    let a = Value::from(1);
    let b = Value::from(1);
    let c = Value::from(2);
    assert_eq!(response_hash(&a), response_hash(&b));
    assert_ne!(response_hash(&a), response_hash(&c));
}

mod review;
