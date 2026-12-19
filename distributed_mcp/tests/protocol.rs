//! JSON-RPC handler: permission-scoped discovery, enforcement, command + query.

mod support;

use std::sync::Arc;

use distributed_mcp::{McpCredential, RbacPrincipal};
use serde_json::{json, Value};
use support::{created_count, notes_store, rpc, server, NoteRow};

async fn as_token(server: &distributed_mcp::McpServer, token: &str, message: Value) -> Value {
    let principal = server
        .authenticator()
        .authenticate(&McpCredential::Bearer(token.into()))
        .await
        .expect("token");
    server
        .handle_message(principal, message)
        .await
        .expect("response")
}

fn tool_names(response: &Value) -> Vec<String> {
    response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn initialize_ping_and_initialized_notification() {
    let server = server(notes_store());
    let init = as_token(
        &server,
        "writer-token",
        rpc(1, "initialize", json!({ "protocolVersion": "2025-03-26" })),
    )
    .await;
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "notes");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["capabilities"]["resources"].is_object());

    let ping = as_token(&server, "writer-token", rpc(2, "ping", json!({}))).await;
    assert_eq!(ping["result"], json!({}));

    let principal = server
        .authenticator()
        .authenticate(&McpCredential::Bearer("writer-token".into()))
        .await
        .unwrap();
    let notification = server
        .handle_message(
            principal,
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .await;
    assert!(notification.is_none());
}

#[tokio::test]
async fn tools_list_hides_unpermitted_tools() {
    let server = server(notes_store());
    let writer = as_token(&server, "writer-token", rpc(1, "tools/list", json!({}))).await;
    let reader = as_token(&server, "reader-token", rpc(2, "tools/list", json!({}))).await;
    assert_eq!(tool_names(&writer), vec!["note_create", "notes_list"]);
    assert_eq!(tool_names(&reader), vec!["notes_list"]);
}

#[tokio::test]
async fn resources_list_hides_unpermitted_resources() {
    let notes = notes_store();
    notes.lock().unwrap().push(NoteRow {
        id: "n1".into(),
        title: "Hello".into(),
    });
    let server = server(notes);
    let reader = as_token(&server, "reader-token", rpc(1, "resources/list", json!({}))).await;
    assert_eq!(
        reader["result"]["resources"][0]["uri"],
        "distributed://notes/n1"
    );

    let stranger = RbacPrincipal::new("eve", ["guest"]).unwrap();
    let hidden = server
        .handle_message(Arc::new(stranger), rpc(2, "resources/list", json!({})))
        .await
        .unwrap();
    assert_eq!(hidden["result"]["resources"], json!([]));
}

#[tokio::test]
async fn tools_call_rechecks_permission_before_dispatch() {
    let server = server(notes_store());
    let denied = as_token(
        &server,
        "reader-token",
        rpc(
            1,
            "tools/call",
            json!({ "name": "note_create", "arguments": { "id": "n1", "title": "Nope" } }),
        ),
    )
    .await;
    assert_eq!(denied["error"]["code"], -32003);
    assert_eq!(denied["error"]["message"], "forbidden");

    let allowed = as_token(
        &server,
        "writer-token",
        rpc(
            2,
            "tools/call",
            json!({ "name": "note_create", "arguments": { "id": "n1", "title": "Hello" } }),
        ),
    )
    .await;
    assert_eq!(allowed["result"]["isError"], false);
    assert_eq!(allowed["result"]["structuredContent"]["id"], "n1");
    assert_eq!(allowed["result"]["structuredContent"]["title"], "Hello");
}

#[tokio::test]
async fn command_retry_with_the_same_command_id_replays_the_ledger() {
    let server = server(notes_store());
    let command_id = uuid::Uuid::now_v7().to_string();
    let params = json!({
        "name": "note_create",
        "commandId": command_id,
        "arguments": { "id": "n-retry", "title": "Retry" }
    });
    let first = as_token(
        &server,
        "writer-token",
        rpc(1, "tools/call", params.clone()),
    )
    .await;
    let second = as_token(&server, "writer-token", rpc(2, "tools/call", params)).await;
    assert_eq!(first["result"]["structuredContent"]["title"], "Retry");
    assert_eq!(
        second["result"]["structuredContent"],
        first["result"]["structuredContent"]
    );
    assert_eq!(created_count("n-retry"), 1);
}

#[tokio::test]
async fn tools_call_rejects_arguments_that_violate_the_schema() {
    let server = server(notes_store());
    let response = as_token(
        &server,
        "writer-token",
        rpc(
            1,
            "tools/call",
            json!({ "name": "note_create", "arguments": { "id": "n1" } }),
        ),
    )
    .await;
    assert_eq!(response["error"]["code"], -32602);

    let query = as_token(
        &server,
        "reader-token",
        rpc(
            2,
            "tools/call",
            json!({ "name": "notes_list", "arguments": { "owner_id": 1 } }),
        ),
    )
    .await;
    assert_eq!(query["error"]["code"], -32602);
}

#[tokio::test]
async fn resources_read_rechecks_permission() {
    let notes = notes_store();
    notes.lock().unwrap().push(NoteRow {
        id: "n1".into(),
        title: "Hello".into(),
    });
    let server = server(notes);

    let allowed = as_token(
        &server,
        "reader-token",
        rpc(
            1,
            "resources/read",
            json!({ "uri": "distributed://notes/n1" }),
        ),
    )
    .await;
    assert!(allowed["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Hello"));

    let stranger = RbacPrincipal::new("eve", ["guest"]).unwrap();
    let denied = server
        .handle_message(
            Arc::new(stranger),
            rpc(
                2,
                "resources/read",
                json!({ "uri": "distributed://notes/n1" }),
            ),
        )
        .await
        .unwrap();
    assert_eq!(denied["error"]["code"], -32003);
}

#[tokio::test]
async fn query_tool_reads_the_projection() {
    let notes = notes_store();
    notes.lock().unwrap().push(NoteRow {
        id: "n1".into(),
        title: "Hello".into(),
    });
    let server = server(notes);
    let listed = as_token(
        &server,
        "reader-token",
        rpc(
            1,
            "tools/call",
            json!({ "name": "notes_list", "arguments": {} }),
        ),
    )
    .await;
    assert_eq!(
        listed["result"]["structuredContent"]["notes"][0]["title"],
        "Hello"
    );
}

#[tokio::test]
async fn machine_user_sees_only_entitled_tools() {
    let server = server(notes_store());
    let principal = server
        .authenticator()
        .authenticate(&McpCredential::ApiKey("machine-key".into()))
        .await
        .unwrap();
    assert!(principal.has_permission("notes:read"));
    assert!(!principal.has_permission("writer"));
    let listed = server
        .handle_message(principal, rpc(1, "tools/list", json!({})))
        .await
        .unwrap();
    assert_eq!(tool_names(&listed), vec!["notes_list"]);
}

#[tokio::test]
async fn unknown_method_is_method_not_found() {
    let server = server(notes_store());
    let response = as_token(&server, "writer-token", rpc(1, "prompts/list", json!({}))).await;
    assert_eq!(response["error"]["code"], -32601);
}

#[tokio::test]
async fn jsonrpc_batch_returns_one_response_per_request() {
    let server = server(notes_store());
    let principal = server
        .authenticator()
        .authenticate(&McpCredential::Bearer("writer-token".into()))
        .await
        .unwrap();
    let response = server
        .handle_message(
            principal,
            json!([
                { "jsonrpc": "2.0", "id": 1, "method": "ping" },
                { "jsonrpc": "2.0", "method": "notifications/initialized" }
            ]),
        )
        .await
        .unwrap();
    assert_eq!(response.as_array().unwrap().len(), 1);
    assert_eq!(response[0]["id"], 1);
}

#[tokio::test]
async fn invalid_request_id_is_rejected_before_dispatch() {
    let server = server(notes_store());
    let response = as_token(
        &server,
        "writer-token",
        json!({ "jsonrpc": "2.0", "id": {}, "method": "ping" }),
    )
    .await;
    assert_eq!(response["error"]["code"], -32600);
    assert_eq!(response["id"], Value::Null);
}

#[tokio::test]
async fn command_from_service_uses_the_typed_contract_schema() {
    let server = distributed_mcp::McpServer::builder("notes")
        .authenticator(support::authenticator())
        .command_host(support::service())
        .command_from_service(&support::service(), "note_create", "note.create")
        .unwrap()
        .build()
        .unwrap();
    let listed = as_token(&server, "writer-token", rpc(1, "tools/list", json!({}))).await;
    let schema = &listed["result"]["tools"][0]["inputSchema"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["required"], json!(["id", "title"]));
    assert_eq!(schema["properties"]["id"]["type"], "string");
    let rejected = as_token(
        &server,
        "writer-token",
        rpc(
            2,
            "tools/call",
            json!({ "name": "note_create", "arguments": { "id": "n1" } }),
        ),
    )
    .await;
    assert_eq!(rejected["error"]["code"], -32602);

    let mismatch = distributed_mcp::McpServer::builder("notes")
        .authenticator(support::authenticator())
        .command_host(support::service())
        .command_matching_service(
            &support::service(),
            distributed_mcp::CommandTool::new("note_create", "note.create").input_schema(
                distributed_mcp::InputSchema::from_value(json!({
                    "type": "object",
                    "properties": { "id": { "type": "string" } }
                }))
                .unwrap(),
            ),
        );
    assert!(mismatch.is_err());
}

#[tokio::test]
async fn tools_call_rejects_non_object_arguments() {
    let server = server(notes_store());
    let response = as_token(
        &server,
        "reader-token",
        rpc(
            1,
            "tools/call",
            json!({ "name": "notes_list", "arguments": "" }),
        ),
    )
    .await;
    assert_eq!(response["error"]["code"], -32602);
}
