//! Review of pull request 647: what people who share a live read can do to each
//! other.
use std::collections::BTreeSet;
use std::time::Instant;

use super::shared_reads::tokens;
use super::*;
use common::with_repository;
use distributed::command_dispatch::VerifiedPrincipal;
use distributed::graphql::claim;
use distributed::read_model::ReadModelWritePlanBuilder;

type Stream = BoxStream<'static, async_graphql::Response>;

const ROOT: &str = "causal_query_views";

fn live(engine: &GraphqlEngine, session: &Session, who: &str, request: Request) -> Stream {
    let who = VerifiedPrincipal::internal(who).unwrap();
    engine.execute_stream(session, request.data(who))
}

fn resume(engine: &GraphqlEngine, who: &str, cursors: &Value) -> Stream {
    let request = request_with_resume(LIVE_SUBSCRIPTION, cursors.clone());
    live(engine, &user_session(), who, request)
}

fn cursors(frame: &Value) -> Value {
    distributed_envelope(frame)["live"]["cursors"].clone()
}

/// The commands a frame says it replays, and whether it starts over.
fn replayed(frame: &Value) -> (Vec<String>, bool) {
    let protocol = distributed_envelope(frame);
    let observations = protocol["snapshot"]["observations"].as_array().unwrap();
    let cause = |change: &Value| change["causationId"].as_str().unwrap().to_owned();
    let reset = protocol["live"]["reset"].as_bool().unwrap();
    (observations.iter().map(cause).collect(), reset)
}

fn title(frame: &Value) -> &Value {
    &frame["data"][ROOT][0]["title"]
}

async fn next(stream: &mut Stream) -> Option<async_graphql::Response> {
    tokio::time::timeout(HUNG, stream.next())
        .await
        .expect("a frame, or the end")
}

/// Alice left at position 1, and one entry of the change log after it cannot be
/// read. That is a matter between her cursor and the store: the read itself is
/// fine. Bob opens the same read while her first execution is under way.
pub async fn the_history_one_person_resumes_from_ends_nobody_else(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = protocol_fixture_with_retention(db, 10).await;
    let request = || Request::new(LIVE_SUBSCRIPTION);
    let mut alice = live(&engine, &user_session(), "alice", request());
    let left = cursors(&next_wire_frame(&mut alice).await);
    drop(alice);
    reaches("nobody reads", || engine.live_producer_count(), 0).await;
    project_item(&repository, &bus, 2, "row 2").await;
    project_item(&repository, &bus, 3, "row 3").await;
    let damaged = match repository.is_postgres() {
        true => "decode(repeat('00', 32), 'hex')",
        false => "zeroblob(32)",
    };
    repository
        .execute(format!(
            "UPDATE projection_changes SET canonical_key_hash = {damaged} WHERE change_position = 2"
        ))
        .await;

    let mut alice = resume(&engine, "alice", &left);
    let mut bob = live(&engine, &user_session(), "bob", request());
    // Both are polled before anything executes, so Bob joins the read that
    // Alice has just started.
    let (of_alice, of_bob) = tokio::join!(next(&mut alice), next(&mut bob));
    assert!(of_alice.unwrap().is_err(), "her history cannot be replayed");
    assert_eq!(title(&wire_response(of_bob.unwrap())), "row 3");

    project_item(&repository, &bus, 4, "row 4").await;
    let then = next(&mut bob).await.expect("his live query goes on");
    assert!(
        !then.is_err(),
        "Bob's live query was ended by the failure of Alice's resume: {:?}",
        then.errors
    );
    assert_eq!(title(&wire_response(then)), "row 4");
}

/// The database is out of reach for one and a half statement timeouts, once,
/// while many people watch the same row.
pub async fn one_timeout_does_not_end_everyone_who_watches(db: Db) {
    const PEOPLE: usize = 32;
    const TIMEOUT: Duration = Duration::from_secs(4);
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 10).await;
    let (changes, feed) = tokio::sync::broadcast::channel(16);
    let changed = || changes.send(ReadModelChange::new([ROOT])).unwrap();
    let engine = GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector()])
        .change_stream(feed)
        .statement_timeout(TIMEOUT)
        .build()
        .unwrap();
    let mut streams = Vec::new();
    for person in 0..PEOPLE {
        let who = format!("person-{person}");
        let request = Request::new(LIVE_SUBSCRIPTION);
        let mut stream = live(&engine, &user_session(), &who, request);
        next_wire_frame(&mut stream).await;
        streams.push(stream);
    }
    project_item(&repository, &bus, 2, "row 2").await;
    changed();
    for frame in join_all(streams.iter_mut().map(next_wire_frame)).await {
        assert_eq!(title(&frame), "row 2");
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let producers = engine.live_producer_count();

    let out_of_reach = async {
        with_repository!(&repository, repository => {
            let pool = repository.pool();
            // Every connection the reads could have.
            let mut held = Vec::new();
            while held.len() < pool.options().get_max_connections() as usize {
                held.push(pool.acquire().await.unwrap());
            }
            changed();
            tokio::time::sleep(TIMEOUT + TIMEOUT / 2).await;
            drop(held);
        });
        tokio::time::sleep(TIMEOUT).await;
        project_item(&repository, &bus, 3, "row 3").await;
        // Nobody listens any more once every live query has ended.
        changed();
    };
    let frames = join_all(streams.iter_mut().map(next));
    let ((), frames) = tokio::join!(out_of_reach, frames);
    let failure = |frame: &Option<async_graphql::Response>| match frame {
        Some(frame) if !frame.is_err() => None,
        Some(frame) => Some(frame.errors[0].message.clone()),
        None => Some("no error".into()),
    };
    let ended: Vec<_> = frames.iter().filter_map(failure).collect();
    println!(
        "{} of {PEOPLE} people ended, who had {producers} producers: {:?}",
        ended.len(),
        ended.first()
    );
    assert!(
        ended.len() < PEOPLE,
        "one statement timed out, and all {PEOPLE} live queries ended"
    );
}

/// What was issued to one is refused from everybody who differs in any part of
/// their scope: who they are, their role, or the read itself. They are told to
/// start over, whether they start the read, join it, or join it so late that the
/// frame they opened with is gone.
pub async fn cursors_of_somebody_else_are_refused_however_one_comes(db: Db) {
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 50).await;
    let engine = engine_that_reads_together(&repository, projector());
    let guest_session = || {
        let mut session = Session::new();
        session.set(ROLE_KEY, "guest");
        session
    };
    let mut sequence = 1;
    // For each way to come: the cursors of position 1 of each person.
    let mut left = Vec::new();
    for (who, session, document) in [
        ("bob", user_session(), LIVE_SUBSCRIPTION),
        ("alice", guest_session(), LIVE_SUBSCRIPTION),
        ("alice", user_session(), FILTERED_LIVE_SUBSCRIPTION),
    ] {
        let mut stream = live(&engine, &session, who, Request::new(document));
        left.push(cursors(&next_wire_frame(&mut stream).await));
    }
    let mut own = live(
        &engine,
        &user_session(),
        "alice",
        Request::new(LIVE_SUBSCRIPTION),
    );
    let own_cursors = cursors(&next_wire_frame(&mut own).await);
    drop(own);
    // A cursor that names more, and one whose number was changed.
    let mut twice = own_cursors.clone();
    twice.as_array_mut().unwrap().push(own_cursors[0].clone());
    left.push(twice);
    for position in ["0", "2", "01", "+1", "18446744073709551616", ""] {
        let mut moved = own_cursors.clone();
        moved[0]["position"] = json!(position);
        left.push(moved);
    }
    left.push(json!([]));

    for stolen in &left {
        for way in ["starts", "joins", "starts late", "joins late"] {
            reaches("nobody reads", || engine.live_producer_count(), 0).await;
            let mut watching = None;
            if way.starts_with("joins") {
                let request = Request::new(LIVE_SUBSCRIPTION);
                let mut stream = live(&engine, &user_session(), "carol", request);
                next_wire_frame(&mut stream).await;
                watching = Some(stream);
            }
            let mut thief = resume(&engine, "alice", stolen);
            if way.ends_with("late") {
                // She subscribes, and looks only after others had two frames.
                assert!(futures_util::FutureExt::now_or_never(thief.next()).is_none());
                for _ in 0..2 {
                    sequence += 1;
                    let row = format!("row {sequence}");
                    project_item(&repository, &bus, sequence, &row).await;
                    match &mut watching {
                        Some(stream) => assert_eq!(title(&next_wire_frame(stream).await), &row),
                        None => tokio::time::sleep(Duration::from_millis(400)).await,
                    }
                }
            }
            let frame = next_wire_frame(&mut thief).await;
            assert_eq!(replayed(&frame), (vec![], true), "{way}: {stolen}");
            // One who joined late still gets what she opened with, and then
            // what she missed.
            let position = |frame: &Value| -> u64 {
                let position = cursors(frame)[0]["position"].clone();
                position.as_str().unwrap().parse().unwrap()
            };
            let mut at = position(&frame);
            while at < sequence {
                let frame = next_wire_frame(&mut thief).await;
                let missed = at + 1..=position(&frame);
                let missed = missed.map(|at| format!("query-protocol-command-{at}"));
                assert_eq!(replayed(&frame), (missed.collect(), false), "{way}");
                at = position(&frame);
            }
            // From there she is like everybody else, and nobody was moved.
            sequence += 1;
            let row = format!("row {sequence}");
            project_item(&repository, &bus, sequence, &row).await;
            let cause = format!("query-protocol-command-{sequence}");
            for stream in [Some(&mut thief), watching.as_mut()].into_iter().flatten() {
                let frame = next_wire_frame(stream).await;
                assert_eq!(title(&frame), &row);
                assert_eq!(replayed(&frame), (vec![cause.clone()], false), "{way}");
            }
        }
    }
}

/// Of one read: one person in two tabs, another person, and nobody in
/// particular, twice. Those who are the same get the same tokens, as before the
/// read was shared, and no two others have one in common. They come for a frame
/// in turn, so that what one of them was issued is still there for the next.
pub async fn tokens_are_equal_for_the_same_person_only(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = protocol_fixture_with_retention(db, 10).await;
    let who = [Some("alice"), None, Some("bob"), Some("alice"), None];
    let open = |who: Option<&str>| match who {
        Some(who) => live(
            &engine,
            &user_session(),
            who,
            Request::new(LIVE_SUBSCRIPTION),
        ),
        None => engine.execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION)),
    };
    let mut streams = Vec::new();
    for who in who {
        // In turn: one who opens while the read executes catches up alone, and
        // this is about a frame that all of them take.
        let mut stream = open(who);
        next_wire_frame(&mut stream).await;
        streams.push(stream);
    }
    assert_eq!(engine.live_producer_count(), 1);
    project_item(&repository, &bus, 2, "row 2").await;
    let frames = join_all(streams.iter_mut().map(next_wire_frame)).await;
    for (one, of_one) in who.iter().zip(&frames) {
        for (other, of_other) in who.iter().zip(&frames) {
            let [mine, theirs] = [of_one, of_other].map(|frame| {
                let tokens: BTreeSet<_> = tokens(frame).into_iter().collect();
                assert!(tokens.len() > 4, "{frame}");
                tokens
            });
            match one == other {
                true => assert_eq!(of_one, of_other),
                false => assert!(mine.is_disjoint(&theirs), "{one:?} {other:?}"),
            }
        }
    }
}

/// The partition was made anew, as a restored or rebuilt one is, and its
/// positions count from another start. Nobody who shares the read is told that
/// they missed what comes after a number of the old one: all start over, once.
pub async fn everyone_starts_over_in_another_epoch(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = protocol_fixture_with_retention(db, 10).await;
    let mut streams = Vec::new();
    for who in ["alice", "bob"] {
        let request = Request::new(LIVE_SUBSCRIPTION);
        let mut stream = live(&engine, &user_session(), who, request);
        next_wire_frame(&mut stream).await;
        streams.push(stream);
    }
    project_item(&repository, &bus, 2, "row 2").await;
    for frame in join_all(streams.iter_mut().map(next_wire_frame)).await {
        let told = vec!["query-protocol-command-2".to_string()];
        assert_eq!(replayed(&frame), (told, false));
    }
    for table in ["partitions", "changes", "records", "observations"] {
        let anew = format!("UPDATE projection_{table} SET change_epoch = 'another'");
        repository.execute(anew).await;
    }
    repository.publish_read_model_change(ReadModelChange::new([ROOT]));
    for frame in join_all(streams.iter_mut().map(next_wire_frame)).await {
        assert_eq!(replayed(&frame), (vec![], true), "{frame}");
    }
}

/// Who has no position, because a policy restricts the rows, is still told that
/// a row was written again as it was: clients order what they have by it.
pub async fn everyone_is_told_of_a_new_revision_alone(db: Db) {
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 10).await;
    let engine = GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<CausalQueryView>(
            ModelPermissions::new().grant("user", read().all_columns().rows(col("id").eq(ROW_ID))),
        )
        .client_projectors([projector()])
        .change_stream(repository.read_model_changes())
        .build()
        .unwrap();
    let mut streams = Vec::new();
    for who in ["alice", "bob"] {
        let request = Request::new(LIVE_SUBSCRIPTION);
        let mut stream = live(&engine, &user_session(), who, request);
        let frame = next_wire_frame(&mut stream).await;
        assert_eq!(cursors(&frame), json!([]));
        streams.push(stream);
    }
    for sequence in 2..4 {
        project_item(&repository, &bus, sequence, "causal row").await;
        for frame in join_all(streams.iter_mut().map(next_wire_frame)).await {
            assert_eq!(title(&frame), "causal row");
            let record = &distributed_envelope(&frame)["snapshot"]["records"][0];
            assert_eq!(record["revision"], sequence.to_string(), "{frame}");
        }
    }
}

fn projector_of_both() -> SurfaceProjector {
    projector().models(["CausalQueryView", "LegacyQueryView"])
}

/// Have one projector commit a row that everybody may see, or, `hidden`, one
/// that only users may.
async fn project_either(repository: &Db, sequence: u64, hidden: bool) {
    let service = with_repository!(repository, repository => {
        let routes = Routes::new()
            .with_read_model_store(repository.clone())
            .causal_projector::<ItemChanged>(projector_of_both())
            .model::<CausalQueryView>()
            .model::<LegacyQueryView>()
            .handle(|context: CausalProjectorContext, fact: ItemChanged| async move {
                let ItemChanged { id, title, .. } = fact;
                match id == ROW_ID {
                    true => context.project(&CausalQueryView { id, title }).await?,
                    false => context.project(&LegacyQueryView { id, title }).await?,
                };
                Ok::<(), HandlerError>(())
            });
        Service::new().named(SERVICE_ID).routes(routes)
    });
    let fact = ItemChanged {
        id: if hidden { "hidden" } else { ROW_ID }.into(),
        title: format!("row {sequence}"),
        ..ItemChanged::default()
    };
    let cause = format!("query-protocol-command-{sequence}");
    let bus = InMemoryBus::new();
    bus.publish_message(fact_message("query-protocol", sequence, cause, &fact))
        .await
        .unwrap();
    let run = service.with_bus(bus).run(RunOptions::until_idle());
    run.await.unwrap();
}

/// One person in every guise that reads with the same SQL: two roles, of which
/// one may not see every model of the projector, two application surfaces, and
/// nobody in particular. Each gets what their own query says, whoever started
/// the read, and nobody can go on from where another guise was. Who may not see
/// a model is not told when it is written.
pub async fn everyone_is_told_what_their_own_surface_shows(db: Db) {
    let ProtocolFixture { repository, .. } = protocol_fixture_before_the_first_write(db, 100).await;
    // Its rows are the projector's alone.
    repository.execute("DELETE FROM legacy_query_views").await;
    let engine = GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user", "guest"])
        .model::<CausalQueryView>(
            ModelPermissions::new()
                .grant("user", read().all_columns())
                .grant("guest", read().all_columns()),
        )
        .model::<LegacyQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_application_surface("console", ["guest", "user"], ["user"])
        .client_application_surface("portal", ["guest", "user"], ["guest", "user"])
        .client_projectors([projector_of_both()])
        .change_stream(repository.read_model_changes())
        .build()
        .unwrap();
    let application = |name: &str, schema: &[&str]| {
        let eligible = ["guest", "user"];
        let manifest = engine
            .client_manifest_for_application(name, &eligible, schema)
            .unwrap();
        json!({
            "surface": {
                "kind": "application", "name": name,
                "eligible_roles": eligible, "schema_roles": schema,
            },
            "schemaHash": manifest.schema_fingerprint,
        })
    };
    // Asserted roles, surface, person, and whether the surface has a position.
    let guises = [
        ("user", None, Some("alice"), true),
        ("guest", None, Some("alice"), false),
        (
            "guest,user",
            Some(application("console", &["user"])),
            Some("alice"),
            true,
        ),
        (
            "guest",
            Some(application("portal", &["guest", "user"])),
            Some("alice"),
            false,
        ),
        ("user", None, None, true),
        ("guest", None, None, false),
    ];
    let ask = |guise: usize, kind: &str, cursors: Option<&Value>| {
        let (roles, surface, who, _) = &guises[guise];
        let mut distributed = json!({});
        if let Some(client) = surface {
            distributed["client"] = client.clone();
        }
        if let Some(cursors) = cursors {
            distributed["resume"] = json!({ "cursors": cursors });
        }
        let request = json!({
            "query": format!("{kind} {{ causal_query_views {{ title }} }}"),
            "extensions": { "distributed": distributed },
        });
        let mut request: Request = serde_json::from_value(request).unwrap();
        if let Some(who) = who {
            request = request.data(VerifiedPrincipal::internal(who).unwrap());
        }
        let mut session = Session::new();
        session.set("x-roles", *roles);
        (session, request)
    };
    let mut sequence = 0;
    for start in 0..guises.len() {
        let order: Vec<_> = (0..guises.len())
            .map(|turn| (start + turn) % guises.len())
            .collect();
        let mut streams = Vec::new();
        for guise in &order {
            let (session, request) = ask(*guise, "subscription", None);
            let mut stream = engine.execute_stream(&session, request);
            next_wire_frame(&mut stream).await;
            streams.push(stream);
        }
        assert_eq!(engine.live_producer_count(), 3, "one for each privilege");
        // The first is to a table that nobody reads. Who has a position hears of
        // it at the latest with the second, and once; nobody else ever does.
        for hidden in [true, false] {
            sequence += 1;
            project_either(&repository, sequence, hidden).await;
        }
        let mut kept = Vec::new();
        let mut seen = BTreeSet::new();
        for (guise, stream) in order.iter().zip(&mut streams) {
            let newest = json!(format!("row {sequence}"));
            let mut frame = next_wire_frame(stream).await;
            let mut told = replayed(&frame).0;
            while title(&frame) != &newest {
                assert!(guises[*guise].3, "{guise}: {frame}");
                frame = next_wire_frame(stream).await;
                told.append(&mut replayed(&frame).0);
            }
            let has_position = guises[*guise].3;
            let commits = if has_position { 2 } else { 0 };
            let causes = sequence + 1 - commits..=sequence;
            let causes = causes.map(|at| format!("query-protocol-command-{at}"));
            assert_eq!(told, causes.collect::<Vec<_>>(), "{guise}");
            let at = cursors(&frame);
            assert_eq!(at.as_array().unwrap().len(), usize::from(has_position));
            let mine: BTreeSet<_> = tokens(&frame).into_iter().collect();
            assert!(mine.is_disjoint(&seen), "{guise}: {frame}");
            seen.extend(mine);
            kept.push(at);

            let (session, request) = ask(*guise, "query", None);
            let mut query = wire_response(engine.execute(&session, request).await);
            for answer in [&mut frame, &mut query] {
                let protocol = &mut answer["extensions"]["distributed"];
                protocol["snapshot"]["observations"].take();
                protocol["operation"].take();
                protocol["live"].take();
                // A replay also has the rows that it wrote elsewhere.
                let records = protocol["snapshot"]["records"].as_array_mut();
                records
                    .unwrap()
                    .retain(|record| record.get("path").is_some());
            }
            assert_eq!(frame, query, "{guise}");
        }
        drop(streams);
        sequence += 1;
        project_either(&repository, sequence, true).await;
        let places = order.iter().zip(&kept);
        for (whose, at) in places.filter(|(whose, _)| guises[**whose].3) {
            for guise in &order {
                let (session, request) = ask(*guise, "subscription", Some(at));
                let mut stream = engine.execute_stream(&session, request);
                let frame = next_wire_frame(&mut stream).await;
                let (told, reset) = replayed(&frame);
                let own = whose == guise;
                assert_eq!((told.len(), reset), (usize::from(own), !own), "{guise}");
                let nowhere = !guises[*guise].3;
                assert_eq!(cursors(&frame) == json!([]), nowhere, "{guise}: {frame}");
            }
        }
        reaches("nobody reads", || engine.live_producer_count(), 0).await;
    }
}

/// Documents can differ in what no SQL has: what they call the root, a type
/// name, a condition and the fragments they are written with.
/// Every frame is what a query with the same document says, whoever's read
/// made it and in whatever order they came.
pub async fn everyone_is_answered_by_their_own_document(db: Db) {
    let ProtocolFixture {
        repository,
        bus,
        engine,
    } = protocol_fixture_with_retention(db, 100).await;
    let documents = [
        "{ causal_query_views { title } }",
        "{ causal_query_views { __typename title } }",
        "{ causal_query_views { title __typename kind: __typename } }",
        "{ other: causal_query_views { title } }",
        "{ causal_query_views { title @include(if: true) __typename @skip(if: true) } }",
        "{ causal_query_views { title __typename @include(if: true) } }",
        "{ causal_query_views { ...shown } } fragment shown on CausalQueryView { title }",
        "{ causal_query_views { ... on CausalQueryView { title title } } }",
        "{ causal_query_views { name: title } }",
        "{ causal_query_views { title name: title } }",
    ];
    let request = |kind: &str, document: &str| Request::new(format!("{kind} asked {document}"));
    let mut sequence = 1;
    let mut fewest = documents.len();
    for start in 0..documents.len() {
        let mut streams = Vec::new();
        for turn in 0..documents.len() {
            let document = documents[(start + turn) % documents.len()];
            let who = format!("person-{turn}");
            let asked = request("subscription", document);
            let mut stream = live(&engine, &user_session(), &who, asked);
            next_wire_frame(&mut stream).await;
            streams.push((document, who, stream));
        }
        fewest = fewest.min(engine.live_producer_count());
        sequence += 1;
        project_item(&repository, &bus, sequence, &format!("row {sequence}")).await;
        for (document, who, stream) in &mut streams {
            let mut frame = next_wire_frame(stream).await;
            let who = VerifiedPrincipal::internal(who).unwrap();
            let asked = request("query", document).data(who);
            let query = engine.execute(&user_session(), asked).await;
            let mut query = wire_response(query);
            assert_eq!(frame["data"], query["data"], "{document}");
            // The query has no last frame to replay from, and is no stream.
            for answer in [&mut frame, &mut query] {
                let protocol = &mut answer["extensions"]["distributed"];
                assert_ne!(protocol["snapshot"]["records"], json!([]));
                protocol["snapshot"]["observations"].take();
                protocol["operation"].take();
                protocol["live"].take();
            }
            assert_eq!(frame, query, "{document}");
        }
        drop(streams);
        reaches("nobody reads", || engine.live_producer_count(), 0).await;
    }
    assert!(fewest < documents.len(), "some of these are one read");
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "spelled_rows", primary_key = ["id"])]
struct SpelledRow {
    id: String,
    team: f64,
    title: String,
}

/// A number is compared by its value, so two people who spell one value in two
/// ways have the same binds and now share a read. Whoever starts it, both are
/// told of every commit that is theirs, and of no other.
pub async fn a_claim_spelled_in_another_way_is_the_same_read(db: Db) {
    let write = |id: &str, team, title: &str| {
        let row = SpelledRow {
            id: id.into(),
            team,
            title: title.into(),
        };
        let mut plan = ReadModelWritePlanBuilder::new();
        plan.upsert(&row).unwrap();
        let db = &db;
        async move { with_repository!(db, repository => { plan.commit(repository).await.unwrap(); }) }
    };
    db.seed([SpelledRow {
        id: "first".into(),
        team: 7.0,
        title: "0".into(),
    }])
    .await;
    let engine = GraphqlEngine::builder(db.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<SpelledRow>(ModelPermissions::new().grant(
            "user",
            read().all_columns().rows(col("team").eq(claim("x-team"))),
        ))
        .change_stream(db.read_model_changes())
        .build()
        .unwrap();
    let spellings = ["7", "7.0", "+0.7e1"];
    for start in 0..spellings.len() {
        let mut streams = Vec::new();
        for team in spellings.iter().cycle().skip(start).take(spellings.len()) {
            let mut session = user_session();
            session.set("x-team", *team);
            let request =
                Request::new("subscription { spelled_rows(order_by: [{id: asc}]) { id title } }");
            let mut stream = live(&engine, &session, "the same", request);
            next_wire_frame(&mut stream).await;
            streams.push(stream);
        }
        assert_eq!(engine.live_producer_count(), 1, "one read");
        tokio::time::sleep(Duration::from_millis(200)).await;
        write("other", 8.0, "of another team").await;
        write("first", 7.0, &format!("change {start}")).await;
        let frames = join_all(streams.iter_mut().map(next_wire_frame)).await;
        let mut seen = BTreeSet::new();
        for frame in &frames {
            let rows = json!([{ "id": "first", "title": format!("change {start}") }]);
            assert_eq!(frame["data"]["spelled_rows"], rows);
            // Their claims are other text, so their scopes stay apart.
            assert!(tokens(frame).into_iter().all(|token| seen.insert(token)));
        }
        drop(streams);
        reaches("nobody reads", || engine.live_producer_count(), 0).await;
    }
}

/// How long `PEOPLE` take to be told of a commit to a list of `ROWS` rows that
/// all of them watch, and the processor time that costs.
pub async fn what_a_frame_costs_a_crowd(db: Db) {
    let number = |name: &str, or: usize| {
        std::env::var(name).map_or(or, |value| value.parse().expect("a number"))
    };
    let (people, rows) = (number("PEOPLE", 500), number("ROWS", 50));
    let anonymous = std::env::var_os("ANONYMOUS").is_some();
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 10_000).await;
    let engine = GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<CausalQueryView>(ModelPermissions::new().grant("user", read().all_columns()))
        .client_projectors([projector()])
        .change_stream(repository.read_model_changes())
        .max_limit(5_000)
        .max_rows(10_000)
        .statement_timeout(HUNG)
        .build()
        .unwrap();
    for sequence in 2..=rows as u64 {
        let changed = ItemChanged {
            id: format!("row-{sequence:05}"),
            title: format!("title {sequence}"),
            ..ItemChanged::default()
        };
        let cause = format!("bulk-{sequence}");
        let message = fact_message("bulk", sequence, cause, &changed);
        bus.publish_message(message).await.unwrap();
    }
    projection_service(&repository, &bus)
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    let document = format!("subscription {{ {ROOT}(limit: {rows}) {{ title }} }}");
    let mut streams = Vec::new();
    for person in 0..people {
        let request = Request::new(document.clone());
        let mut stream = match anonymous {
            true => engine.execute_stream(&user_session(), request),
            false => live(
                &engine,
                &user_session(),
                &format!("person-{person}"),
                request,
            ),
        };
        next_wire_frame(&mut stream).await;
        streams.push(stream);
    }
    // Of this process, as `ps` has it: `[hours:]minutes:seconds`.
    let processor = || {
        let id = std::process::id().to_string();
        let ps = std::process::Command::new("ps")
            .args(["-o", "cputime=", "-p", &id])
            .output()
            .unwrap();
        let time = String::from_utf8(ps.stdout).unwrap();
        time.trim().split(':').fold(0.0, |total, part| {
            total * 60.0 + part.parse::<f64>().unwrap()
        })
    };
    for round in 0..3 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let (started, used) = (Instant::now(), processor());
        project_item(
            &repository,
            &bus,
            1_000_000 + round,
            &format!("again {round}"),
        )
        .await;
        for stream in &mut streams {
            let response = stream.next().await.unwrap();
            assert!(!response.is_err());
        }
        println!(
            "{people} people (anonymous: {anonymous}), {rows} rows, {} producers: \
             {:?} until all had it, {:.2}s of processor time",
            engine.live_producer_count(),
            started.elapsed(),
            processor() - used
        );
    }
}
