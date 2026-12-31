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

/// A selection may turn out empty, and then a row is `{}`.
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
