//! Second review of pull request 647: what is kept of a frame that one of its
//! subscribers does not take.

use super::*;

/// Everybody has two tabs, and closes one of them after a commit without having
/// taken its frame. One more person's connection has stalled. [`ProtocolEvidence`]
/// says that "a frame that one of many has not taken must not hold what each of
/// them was issued".
async fn a_frame_nobody_comes_for_keeps_no_tokens(
    store: &impl ProjectionProtocolInspect,
    builder: GraphqlEngineBuilder,
) {
    const PEOPLE: usize = 50;
    let engine = causal_engine(store, builder).await;
    let note = |body: &str| write("n", Some("user-1"), 1, true, body);
    project(store, &engine, note("first")).await;
    let stalled = SignedIn::open(&engine, session("admin", "stalled", 5)).await;
    let mut first_tabs = SignedIn::open_all(&engine, "admin", PEOPLE).await;
    let second_tabs = SignedIn::open_all(&engine, "admin", PEOPLE).await;
    let mut frames = {
        let entries = lock(&engine.inner.live.plans.entries);
        assert_eq!(entries.len(), 1, "one read");
        let frames = entries.values().next().unwrap().frames.upgrade();
        frames.unwrap().subscribe()
    };
    project(store, &engine, note("second")).await;
    let published = tokio::time::timeout(PATIENCE, frames.recv()).await;
    let published = Arc::downgrade(&published.unwrap().unwrap());
    drop(frames);
    let mut each = 0;
    for tab in &mut first_tabs {
        tab.frame = wire(tab.stream.next().await.unwrap());
        let snapshot = &tab.frame["extensions"]["distributed"]["snapshot"];
        each = snapshot.to_string().len();
    }
    drop(second_tabs);
    let held = published.upgrade().expect("one has not taken it");
    let evidence = held.result.as_ref().ok().unwrap().meta.as_ref();
    let kept = evidence.unwrap().scopes_kept();
    println!("the tokens of {kept} people are kept, of one row each: {each} bytes as text");
    drop(held);
    drop(stalled);
    while engine.live_producer_count() > 1 {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(published.upgrade().is_none(), "nobody can take it any more");
    assert_eq!(kept, 0, "nobody comes for these");
}

#[cfg(feature = "sqlite")]
mod sqlite {
    use super::super::sqlite::store;
    use super::*;
    use crate::sqlx_repo::statement_count_tests::counted_sqlite_pool;

    #[tokio::test]
    #[ignore = "PR 647 review 2: a frame that one has not taken keeps the tokens of those who left"]
    async fn a_frame_nobody_comes_for_keeps_no_tokens() {
        let counting = COUNTING.lock().await;
        let pool = counted_sqlite_pool(&counting).await;
        let (store, builder) = store(&pool).await;
        super::a_frame_nobody_comes_for_keeps_no_tokens(&store, builder).await;
    }
}
