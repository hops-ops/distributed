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
    let response = serde_json::to_value(response).expect("a response");
    json!({ "data": response["data"], "errors": response["errors"] })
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
    assert!(followed.is_some(), "the server's own frame: {wire}");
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

    db.execute("UPDATE review_documents SET body = 'null'")
        .await;
    db.publish_read_model_change(ReadModelChange::new(["review_documents"]));
    let second = tokio::time::timeout(HUNG, stream.next()).await;
    let second = second.expect("a frame in time").expect("a frame");
    let second = serde_json::to_value(second).expect("a response");
    let query = asked(&engine, selection).await;
    println!("query: {query}\nframe: {second}");
    if query["errors"].is_null() {
        let followed = follow(Some(&first), second).expect("the next frame");
        assert_eq!(followed["data"], query["data"]);
    } else {
        assert!(
            !second["errors"].is_null(),
            "a query says {query}, the live query {second}"
        );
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

/// A query with two root fields is refused. A subscription is not when both
/// ask the same: each counts its own frames, so the second is another first.
pub async fn frames_of_two_root_fields_follow_each_other(db: Db) {
    let fixture = protocol_fixture_with_rows(db).await;
    let document =
        "subscription { a: causal_query_views { title } b: causal_query_views { title } }";
    let request = asking_for_differences(document);
    let mut stream = fixture.engine.execute_stream(&user_session(), request);
    let first = json!(stream.next().await.expect("a frame"));
    if first["errors"].is_array() {
        return; // Refused, as a query is.
    }
    let second = next_wire_frame(&mut stream).await;
    assert!(
        follow(Some(&first), second.clone()).is_some(),
        "{second} does not follow {first}"
    );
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
