//! Streamable HTTP route: Authorization extraction, permission gating, dispatch.

#![cfg(feature = "http")]

mod support;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use distributed_mcp::mcp_router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use support::{notes_store, rpc, server, NoteRow};
use tower::util::ServiceExt;

async fn post(app: axum::Router, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/mcp")
        .header("content-type", "application/json");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

#[tokio::test]
async fn missing_authorization_is_unauthorized() {
    let app = mcp_router(server(notes_store()));
    let (status, body) = post(app, None, rpc(1, "tools/list", json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"]["code"], -32001);
}

#[tokio::test]
async fn http_tools_list_is_permission_scoped() {
    let app = mcp_router(server(notes_store()));
    let (status, writer) = post(
        app.clone(),
        Some("writer-token"),
        rpc(1, "tools/list", json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<_> = writer["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["note_create", "notes_list"]);

    let (_, reader) = post(app, Some("reader-token"), rpc(2, "tools/list", json!({}))).await;
    let names: Vec<_> = reader["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["notes_list"]);
}

#[tokio::test]
async fn http_command_dispatch_and_query_round_trip() {
    let notes = notes_store();
    let app = mcp_router(server(notes.clone()));

    let (status, created) = post(
        app.clone(),
        Some("writer-token"),
        rpc(
            1,
            "tools/call",
            json!({ "name": "note_create", "arguments": { "id": "n1", "title": "Hello" } }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["result"]["structuredContent"]["title"], "Hello");

    notes.lock().unwrap().push(NoteRow {
        id: "n1".into(),
        title: "Hello".into(),
    });

    let (_, listed) = post(
        app.clone(),
        Some("reader-token"),
        rpc(
            2,
            "tools/call",
            json!({ "name": "notes_list", "arguments": {} }),
        ),
    )
    .await;
    assert_eq!(
        listed["result"]["structuredContent"]["notes"][0]["id"],
        "n1"
    );

    let (_, denied) = post(
        app.clone(),
        Some("reader-token"),
        rpc(
            3,
            "tools/call",
            json!({ "name": "note_create", "arguments": { "id": "n2", "title": "Nope" } }),
        ),
    )
    .await;
    assert_eq!(denied["error"]["code"], -32003);

    let (_, resource) = post(
        app,
        Some("reader-token"),
        rpc(
            4,
            "resources/read",
            json!({ "uri": "distributed://notes/n1" }),
        ),
    )
    .await;
    assert!(resource["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Hello"));
}

#[tokio::test]
async fn api_key_header_authenticates_a_machine_user() {
    let app = mcp_router(server(notes_store()));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .header("x-api-key", "machine-key")
                .body(Body::from(rpc(1, "tools/list", json!({})).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    let names: Vec<_> = body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["notes_list"]);
}

#[tokio::test]
async fn browser_origin_is_rejected_unless_allowlisted() {
    let app = mcp_router(server(notes_store()));
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .header("authorization", "Bearer writer-token")
                .header("origin", "https://evil.example")
                .body(Body::from(rpc(1, "ping", json!({})).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn jsonrpc_response_only_post_is_accepted() {
    let app = mcp_router(server(notes_store()));
    let (status, body) = post(
        app,
        Some("writer-token"),
        json!({ "jsonrpc": "2.0", "id": 1, "result": {} }),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(body, Value::Null);
}
