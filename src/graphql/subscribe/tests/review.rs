//! Second review of pull request 647: what a first subscriber with cursors
//! costs, and what is kept for whom.

use super::*;

/// `count` people come back, each with a cursor and each to a read of their own.
/// What `commits` says is committed after each has its opening frame.
async fn return_to_reads_of_their_own(count: usize, commits: bool) -> (usize, usize) {
    let (hub, registry, store) = (ChangeHub::new(), registry(1), Store::default());
    let keys: Vec<&'static str> = (0..count)
        .map(|read| &*Box::leak(format!("read {read}").into_boxed_str()))
        .collect();
    store.set(1);
    let mut streams = Vec::new();
    for key in keys {
        let read = Counted {
            store: store.clone(),
            gate: None,
            resumable: true,
        };
        streams.push(follow_from(&registry, &hub, key, read, cursor(0)));
    }
    for (turn, stream) in streams.iter_mut().enumerate() {
        let shows = next_value(stream).await;
        assert!(shows > 0);
        if commits && turn % 2 == 0 {
            store.set(2 + turn as u64);
            touch(&hub);
        }
    }
    let newest = store.data.load(Ordering::SeqCst);
    // Until all of them show what is there.
    let mut waits = streams.into_iter().map(|mut stream| async move {
        let mut shows = Vec::new();
        while let Ok(value) =
            tokio::time::timeout(Duration::from_secs(60), next_value(&mut stream)).await
        {
            shows.push(value);
        }
        shows
    });
    let shown = futures_util::future::join_all(&mut waits).await;
    for shows in &shown {
        assert!(shows.is_sorted(), "nobody goes back: {shows:?}");
        assert!(shows.last().is_none_or(|last| *last == newest));
    }
    (store.executions(), newest as usize)
}

/// N reads that come back cost 2N when nothing is committed meanwhile.
#[tokio::test(start_paused = true)]
async fn returning_to_a_read_of_ones_own_costs_two_executions() {
    let (executions, _) = return_to_reads_of_their_own(100, false).await;
    assert_eq!(executions, 200);
}

/// One commit between the opening execution of somebody who comes back and the
/// first of the producer costs a third: neither can replay from where the
/// other's ended.
#[tokio::test(start_paused = true)]
async fn a_commit_between_the_two_first_executions_costs_a_third() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let gate = Arc::new(Semaphore::new(0));
    let read = Counted {
        store: store.clone(),
        gate: Some(Arc::clone(&gate)),
        resumable: true,
    };
    store.set(1);
    let mut stream = follow_from(&registry, &hub, "q", read, cursor(0));
    // Its own begins first: the producer's task has not run yet.
    assert!(stream.next().now_or_never().is_none());
    while store.executions() == 0 {
        tokio::task::yield_now().await;
    }
    println!("{} executions began before the commit", store.executions());
    store.set(2);
    touch(&hub);
    gate.add_permits(100);
    let mut shows = Vec::new();
    while let Ok(value) =
        tokio::time::timeout(Duration::from_secs(60), next_value(&mut stream)).await
    {
        shows.push(value);
    }
    assert_eq!(shows.last(), Some(&2));
    assert!(shows.is_sorted());
    println!("{} executions, {shows:?}", store.executions());
    assert!(store.executions() <= 4);
}

/// The most that one subscription to a read that always fails makes the store
/// execute.
#[tokio::test(start_paused = true)]
async fn a_read_that_always_fails_executes_so_many_times() {
    for (from, most) in [(RequestedLiveResume::Absent, 2), (cursor(0), 4)] {
        let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
        store.fail.store(true, Ordering::SeqCst);
        let read = Counted {
            store: store.clone(),
            gate: None,
            resumable: true,
        };
        let mut stream = follow_from(&registry, &hub, "q", read, from);
        assert!(stream.next().await.unwrap().is_err());
        settle().await;
        assert_eq!(store.executions(), most);
        assert!(stream.next().await.is_none());
        settle().await;
        assert_eq!((registry.len(), store.executions()), (0, most));
    }
}

/// Whoever is counted among those of a scope and does not take a frame: one who
/// left, one who joined after it, one who shows what it shows already. The frame
/// goes when the last who can take it has, whatever the count says.
#[tokio::test(start_paused = true)]
async fn an_idle_read_keeps_no_frame_whoever_was_counted() {
    let (hub, registry, store) = (ChangeHub::new(), registry(8), Store::default());
    let open = || {
        let read = Counted {
            store: store.clone(),
            gate: None,
            resumable: true,
        };
        let record = Box::new(|_: &Payload, _| Ok(()));
        let from = RequestedLiveResume::Absent;
        registry.subscribe(&hub, "q", Some(scope(1)), from, || read, record)
    };
    let mut streams: Vec<_> = (0..6).map(|_| open()).collect();
    for stream in &mut streams {
        next_value(stream).await;
    }
    for data in 1..20 {
        store.set(data);
        touch(&hub);
        assert_eq!(next_value(&mut streams[0]).await, data);
        // One leaves without the frame, and one comes who sees it already.
        drop(streams.pop());
        streams.push(open());
        for stream in &mut streams[1..] {
            assert_eq!(next_value(stream).await, data);
        }
        settle().await;
        for stream in &mut streams {
            assert!(stream.next().now_or_never().is_none());
        }
        assert_eq!(store.frames_held(), 0);
        let shared = lock(&registry.entries)[&"q"].shared.upgrade().unwrap();
        let scopes = lock(&shared.scopes);
        assert_eq!((scopes.subscribers(), scopes.kept()), (6, 0));
    }
}
