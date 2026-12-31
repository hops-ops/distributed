//! An independent review of difference frames: what a subscriber holds after
//! applying one, next to what the same document answers as a query.

use super::*;
use distributed::graphql::follow;

/// A document of any JSON, and `null` is one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "review_documents", primary_key = ["id"])]
struct ReviewDocument {
    id: String,
    #[readmodel(jsonb)]
    body: Value,
}

fn document_engine(db: &Db) -> GraphqlEngine {
    GraphqlEngine::builder(db.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<ReviewDocument>(ModelPermissions::new().grant("user", read().all_columns()))
        .change_stream(db.read_model_changes())
        .build()
        .expect("an engine over documents")
}

/// The answer to `selection` as a query, errors and all.
async fn asked(engine: &GraphqlEngine, selection: &str) -> Value {
    let request = Request::new(format!("query {{ {selection} }}"));
    let response = engine.execute(&user_session(), request).await;
    answer(&serde_json::to_value(response).expect("a response"))
}

/// What a response says, but for where in its document a field failed.
fn answer(response: &Value) -> Value {
    let mut errors = response["errors"].clone();
    for error in errors.as_array_mut().into_iter().flatten() {
        error["locations"].take();
    }
    json!({ "data": response["data"], "errors": errors })
}

fn paths(frame: &Value) -> Vec<String> {
    let records = &distributed_envelope(frame)["snapshot"]["records"];
    let records = records.as_array().expect("records").iter();
    records
        .filter_map(|record| record["path"][0].as_str())
        .map(str::to_string)
        .collect()
}

/// Two live queries that differ only in the name they give their root field.
/// The evidence of each has to lead to its own data.
pub async fn a_root_alias_keeps_its_own_record_paths(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let open = |alias: &str| {
        let document = format!("subscription {{ {alias}: causal_query_views {{ title }} }}");
        fixture
            .engine
            .execute_stream(&user_session(), Request::new(document))
    };
    let mut streams = [("first", open("first")), ("second", open("second"))];
    for (alias, stream) in &mut streams {
        let frame = next_wire_frame(stream).await;
        assert_eq!(frame["data"][&*alias][0]["title"], "causal row", "{frame}");
        assert_eq!(paths(&frame), [*alias], "{frame}");
    }
}

/// A selection may turn out empty, and then the answer to a row is `null`.
pub async fn a_row_without_selected_fields_stays_empty(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let selection = "causal_query_views { title @skip(if: true) }";
    let request = asking_for_differences(&format!("subscription {{ {selection} }}"));
    let mut stream = fixture.engine.execute_stream(&user_session(), request);
    let first = next_wire_frame(&mut stream).await;
    assert_eq!(
        first["data"],
        asked(&fixture.engine, selection).await["data"],
        "the first frame is what the query says"
    );
    project_item_with_id(&fixture.repository, &fixture.bus, 2, "another", "secret").await;
    let second = next_wire_frame(&mut stream).await;
    assert!(
        !second.to_string().contains("secret"),
        "a column nobody selected is on the wire: {second}"
    );
    let second = follow(Some(&first), second).expect("the next frame");
    assert_eq!(
        second["data"],
        asked(&fixture.engine, selection).await["data"]
    );
}

/// The same with a change of a row the reader has.
pub async fn a_changed_row_without_selected_fields_is_followed(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let selection = "causal_query_views { title @skip(if: true) }";
    let request = asking_for_differences(&format!("subscription {{ {selection} }}"));
    let mut stream = fixture.engine.execute_stream(&user_session(), request);
    let first = next_wire_frame(&mut stream).await;
    project_item(&fixture.repository, &fixture.bus, 2, "secret").await;
    let second = next_wire_frame(&mut stream).await;
    let wire = second.to_string();
    let followed = follow(Some(&first), second);
    let followed = followed.unwrap_or_else(|| panic!("the server's own frame: {wire}"));
    assert!(!wire.contains("secret"), "{wire}");
    assert_eq!(
        followed["data"],
        asked(&fixture.engine, selection).await["data"]
    );
}

/// JSON `null` in a column that is never NULL: a query answers an error. The
/// framework's own writes refuse it, so this takes another writer.
pub async fn a_json_null_is_the_error_it_is_in_a_query(db: Db) {
    db.seed([ReviewDocument {
        id: "a".into(),
        body: json!(1),
    }])
    .await;
    let engine = document_engine(&db);
    let selection = "review_documents { id body }";
    let request = asking_for_differences(&format!("subscription {{ {selection} }}"));
    let mut stream = engine.execute_stream(&user_session(), request);
    let first = next_wire_frame(&mut stream).await;
    assert_eq!(first["data"], asked(&engine, selection).await["data"]);

    // Its errors, and its data without them: neither is a difference, and the
    // live query goes on.
    let mut shown = first;
    for (body, failed, is_difference) in [
        ("null", true, false),
        ("2", false, false),
        ("3", false, true),
    ] {
        db.execute(format!("UPDATE review_documents SET body = '{body}'"))
            .await;
        db.publish_read_model_change(ReadModelChange::new(["review_documents"]));
        let frame = tokio::time::timeout(HUNG, stream.next()).await;
        let frame = json!(frame.expect("a frame in time").expect("a frame"));
        let query = asked(&engine, selection).await;
        assert_eq!(query["errors"].is_array(), failed, "{query}");
        let difference = &distributed_envelope(&frame)["difference"];
        assert_eq!(difference.is_object(), is_difference, "{frame}");
        shown = follow(Some(&shown), frame).expect("the next frame");
        assert_eq!(answer(&shown), query);
    }
}

/// Rows without evidence of their own, under a policy on a column that the
/// role may not read: the engine needs the column, and a difference has it not.
pub async fn a_policy_column_of_an_embedded_model_stays_hidden(db: Db) {
    db.seed::<EmbeddedQueryView>([]).await;
    let bus = InMemoryBus::new();
    let service = embedded_projection_service(&db, &bus);
    let project = |position: u64, key: i64| {
        let fact = EmbeddedItemChanged {
            key,
            title: "secret".into(),
        };
        let cause = format!("embedded-command-{position}");
        fact_message("embedded-query-protocol", position, cause, &fact)
    };
    bus.publish_message(project(1, 1)).await.expect("a fact");
    service
        .run(RunOptions::until_idle())
        .await
        .expect("a projection");
    let engine = GraphqlEngine::builder(db.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(EMBEDDED_SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&["user"])
        .model::<EmbeddedQueryView>(
            ModelPermissions::new().grant(
                "user",
                read()
                    .columns(["id"])
                    .rows(distributed::graphql::col("title").eq("secret")),
            ),
        )
        .client_projectors([embedded_projector()])
        .change_stream(db.read_model_changes())
        .build()
        .expect("an engine over an embedded model");
    let selection = "embedded_query_views { id }";
    let request = asking_for_differences(&format!("subscription {{ {selection} }}"));
    let mut stream = engine.execute_stream(&user_session(), request);
    let first = next_wire_frame(&mut stream).await;
    bus.publish_message(project(2, 2)).await.expect("a fact");
    embedded_projection_service(&db, &bus)
        .run(RunOptions::until_idle())
        .await
        .expect("a projection");
    let second = next_wire_frame(&mut stream).await;
    let change = &distributed_envelope(&second)["difference"]["change"];
    assert_eq!(
        change,
        &json!({ "items": [[0, 1], { "value": { "id": "embedded-2" } }] })
    );
    let second = follow(Some(&first), second).expect("the next frame");
    assert_eq!(second["data"], asked(&engine, selection).await["data"]);
}

/// Deleted and written again between two results: the same row and values, at
/// the revision it had, but another incarnation of it.
pub async fn a_recreated_row_brings_its_new_incarnation(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let (tell, changes) = tokio::sync::broadcast::channel(4);
    let engine = protocol_engine(fixture.repository.graphql_pool().into(), changes);
    let mut stream =
        engine.execute_stream(&user_session(), asking_for_differences(LIVE_SUBSCRIPTION));
    let first = next_wire_frame(&mut stream).await;
    delete_item(&fixture.repository, &fixture.bus, 2).await;
    recreate_item(&fixture.repository, &fixture.bus, 3, "causal row").await;
    // More than the engine's channel holds, so it has to wake every read.
    for _ in 0..300 {
        tell.send(ReadModelChange::new(["causal_query_views"]))
            .expect("the engine listens");
    }
    let second = next_wire_frame(&mut stream).await;
    let change = &distributed_envelope(&second)["difference"]["change"];
    assert_eq!(
        change,
        &json!({ "items": [[0, { "fields": {}, "revision": ["2", "1"] }]] }),
        "{second}"
    );
    let second = follow(Some(&first), second).expect("the next frame");
    let row = &distributed_envelope(&second)["snapshot"]["records"][0];
    assert_eq!(row["incarnation"], "2");
}

/// Its frames would be of two results, and none says of which it is. GraphQL
/// has one root field in a subscription, by whatever name.
pub async fn a_subscription_with_two_root_fields_is_refused(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let one = "causal_query_views { title }";
    let two = [
        format!("subscription {{ a: {one} b: {one} }}"),
        format!("subscription {{ {one} {one} }}"),
        format!("subscription {{ {one} ...on subscription_root {{ b: {one} }} }}"),
        format!("query q {{ {one} }} subscription s {{ a: {one} b: {one} }}"),
    ];
    for document in two {
        let mut request = asking_for_differences(&document);
        if document.contains("query q") {
            request = request.operation_name("s");
        }
        let stream = fixture.engine.execute_stream(&user_session(), request);
        let frames: Vec<_> = stream.collect().await;
        let [refused] = frames.as_slice() else {
            panic!("{document}: {frames:?}");
        };
        assert_eq!(
            refused.errors[0].message, "a subscription has exactly one root field",
            "{document}"
        );
        assert_eq!(refused.data, async_graphql::Value::Null);
    }
}

/// What a commit did to rows the read does not show comes with a difference
/// as it does with a complete frame.
pub async fn a_difference_brings_the_records_that_are_nowhere_shown(db: Db) {
    let fixture = protocol_fixture_with_retention(db, 10).await;
    let (repository, bus) = (&fixture.repository, &fixture.bus);
    project_item_with_id(repository, bus, 2, "another", "another row").await;
    let mut asking = fixture
        .engine
        .execute_stream(&user_session(), asking_for_differences(LIVE_SUBSCRIPTION));
    let mut plain = fixture
        .engine
        .execute_stream(&user_session(), Request::new(LIVE_SUBSCRIPTION));
    let first = next_wire_frame(&mut asking).await;
    next_wire_frame(&mut plain).await;
    delete_item_with_id(repository, bus, 3, "another").await;
    let difference = next_wire_frame(&mut asking).await;
    assert_eq!(
        distributed_envelope(&difference)["difference"]["frame"],
        2,
        "{difference}"
    );
    let whole = next_wire_frame(&mut plain).await;
    let pathless = |frame: &Value| -> Vec<Value> {
        let records = &distributed_envelope(frame)["snapshot"]["records"];
        let records = records.as_array().expect("records").iter();
        let nowhere = records.filter(|record| record.get("path").is_none());
        nowhere.cloned().collect()
    };
    let shown = follow(Some(&first), difference).expect("the next frame");
    assert_eq!(pathless(&whole).len(), 1, "{whole}");
    assert_eq!(pathless(&whole)[0]["tombstone"], true);
    assert_eq!(pathless(&shown), pathless(&whole));
}
