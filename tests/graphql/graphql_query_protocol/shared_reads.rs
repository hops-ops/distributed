//! People whose live queries differ only in who asks share one read. What the
//! server sends each of them is good for them alone.
use super::*;
use distributed::command_dispatch::VerifiedPrincipal;

/// Every token in `frame`, wherever it is.
pub(super) fn tokens(frame: &Value) -> Vec<String> {
    let text = frame.to_string();
    let strings = text.split('"').filter(|text| text.starts_with("v1."));
    strings.map(str::to_owned).collect()
}

fn live(engine: &GraphqlEngine, who: &str, request: Request) -> Stream {
    let who = VerifiedPrincipal::internal(who).unwrap();
    engine.execute_stream(&user_session(), request.data(who))
}

type Stream = BoxStream<'static, async_graphql::Response>;

/// The commits that a frame replays, and whether it starts over.
fn replayed(frame: &Value) -> (usize, bool) {
    let protocol = distributed_envelope(frame);
    let observations = protocol["snapshot"]["observations"].as_array().unwrap();
    let reset = protocol["live"]["reset"].as_bool().unwrap();
    (observations.len(), reset)
}

fn cursors(frame: &Value) -> Value {
    distributed_envelope(frame)["live"]["cursors"].clone()
}

pub async fn a_shared_read_gives_everyone_tokens_of_their_own(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = &fixture;
    let people = ["alice", "bob"];
    let resume =
        |who, cursors: Value| live(engine, who, request_with_resume(LIVE_SUBSCRIPTION, cursors));

    let (mut streams, mut first) = (Vec::new(), Vec::new());
    for who in people {
        // In turn: one who opens while the read executes catches up alone.
        let mut stream = live(engine, who, Request::new(LIVE_SUBSCRIPTION));
        first.push(next_wire_frame(&mut stream).await);
        streams.push(stream);
    }
    assert_eq!(engine.live_producer_count(), 1, "one read for both");
    project_item(repository, bus, 2, "causal row 2").await;
    let second = join_all(streams.iter_mut().map(next_wire_frame)).await;

    for frames in [&first, &second] {
        let [alices, bobs] = [&frames[0], &frames[1]];
        assert_eq!(alices["data"], bobs["data"]);
        let bobs = tokens(bobs);
        assert!(!bobs.is_empty());
        for token in tokens(alices) {
            assert!(!bobs.contains(&token), "both were sent {token}");
        }
    }
    // Each says what the same person is told who reads alone: a shared frame,
    // its replay included, is as good as one of their own.
    for (who, (first, second)) in people.iter().zip(first.iter().zip(&second)) {
        assert_eq!(replayed(second), (1, false), "{second}");
        let mut again = resume(who, cursors(first));
        assert_eq!(&next_wire_frame(&mut again).await, second, "{who}");
    }

    // Alice presents what Bob was sent, first as one who joins the read, then
    // as the one who starts it. She is told to start over, and not what Bob
    // missed; her own cursor is good at the same time.
    for already_open in [true, false] {
        if !already_open {
            streams.clear();
            reaches("nobody reads", || engine.live_producer_count(), 0).await;
        }
        let mut stolen = resume("alice", cursors(&first[1]));
        let stolen = next_wire_frame(&mut stolen).await;
        assert_eq!(replayed(&stolen), (0, true), "{stolen}");
        assert_eq!(cursors(&stolen), cursors(&second[0]), "in her own tokens");
        let mut own = resume("alice", cursors(&first[0]));
        assert_eq!(replayed(&next_wire_frame(&mut own).await), (1, false));
    }
}

/// A client that keeps rows (`js/src/offline`) stores them for the user whom the
/// answer names, so a shared one names to each subscriber nobody but themselves.
pub async fn a_shared_read_names_to_everyone_only_themselves(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = &protocol_fixture_with_retention(db, 10).await;
    let mut streams = Vec::new();
    for user in [Some("ada"), None, Some("bob"), Some("ada")] {
        let mut session = user_session();
        if let Some(user) = user {
            session.set("x-user-id", user);
        }
        let mut stream = engine.execute_stream(&session, Request::new(LIVE_SUBSCRIPTION));
        let frame = next_wire_frame(&mut stream).await;
        assert_eq!(named(&frame), user, "{frame}");
        streams.push((user, stream));
    }
    assert_eq!(engine.live_producer_count(), 1, "one read for all");
    project_item(repository, bus, 2, "causal row 2").await;
    for (user, stream) in &mut streams {
        let frame = next_wire_frame(stream).await;
        assert_live_frame(&frame, "causal_query_views", "causal row 2", "2", false);
        assert_eq!(named(&frame), *user, "{frame}");
    }
}

fn named(frame: &Value) -> Option<&str> {
    distributed_envelope(frame).get("user")?.as_str()
}

/// Where one resumes from moves nobody else, and from then on they share.
pub async fn everyone_resumes_a_shared_read_from_their_own_cursors(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = &fixture;
    let resume =
        |who, cursors: Value| live(engine, who, request_with_resume(LIVE_SUBSCRIPTION, cursors));
    let mut left = Vec::new();
    for (position, who) in (1..).zip(["alice", "bob", "carol"]) {
        if position > 1 {
            project_item(repository, bus, position, &format!("row {position}")).await;
        }
        let mut stream = live(engine, who, Request::new(LIVE_SUBSCRIPTION));
        left.push((who, cursors(&next_wire_frame(&mut stream).await)));
    }
    let mut streams: Vec<_> = left
        .into_iter()
        .map(|(who, cursors)| resume(who, cursors))
        .collect();
    let back = join_all(streams.iter_mut().map(next_wire_frame)).await;
    let missed: Vec<_> = back.iter().map(replayed).collect();
    assert_eq!(missed, [(2, false), (1, false), (0, false)]);

    assert_eq!(engine.live_producer_count(), 1);
    project_item(repository, bus, 4, "row 4").await;
    for frame in join_all(streams.iter_mut().map(next_wire_frame)).await {
        assert_live_frame(&frame, "causal_query_views", "row 4", "4", false);
        assert_eq!(replayed(&frame), (1, false), "{frame}");
    }
}
