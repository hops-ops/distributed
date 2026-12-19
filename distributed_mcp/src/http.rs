//! Streamable HTTP transport (`POST /mcp`) on axum.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::Value;

use crate::auth::McpCredential;
use crate::protocol::{is_response_or_notification_only, unauthorized_response};
use crate::server::McpServer;

/// Default MCP HTTP path.
pub const MCP_PATH: &str = "/mcp";

/// Maximum JSON-RPC body (1 MiB, matching `distributed` HTTP command routes).
pub const MAX_MCP_BODY_BYTES: usize = 1024 * 1024;

/// Axum router serving `POST /mcp`. `GET /mcp` is 405: this server does not
/// offer a standalone SSE stream.
pub fn mcp_router(server: McpServer) -> Router {
    Router::new()
        .route(MCP_PATH, post(handle_mcp).get(handle_mcp_get))
        .layer(DefaultBodyLimit::max(MAX_MCP_BODY_BYTES))
        .with_state(Arc::new(server))
}

async fn handle_mcp_get() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

async fn handle_mcp(
    State(server): State<Arc<McpServer>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !origin_allowed(server.allowed_origins(), &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let credential = credential_from_headers(&headers);
    let principal = match server.authenticator().authenticate(&credential).await {
        Ok(principal) => principal,
        Err(_) => {
            let id = request_id(&body);
            return (StatusCode::UNAUTHORIZED, Json(unauthorized_response(id))).into_response();
        }
    };

    if is_response_or_notification_only(&body) {
        return StatusCode::ACCEPTED.into_response();
    }

    match server.handle_bytes(principal, &body).await {
        Some(response) => Json(response).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

fn origin_allowed(allowed: &[String], headers: &HeaderMap) -> bool {
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return true;
    };
    allowed.iter().any(|allowed| allowed == origin)
}

fn credential_from_headers(headers: &HeaderMap) -> McpCredential {
    let authorization = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let api_key = headers
        .get("x-api-key")
        .and_then(|value| value.to_str().ok());
    McpCredential::from_headers(authorization, api_key)
}

fn request_id(body: &[u8]) -> Value {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| value.get("id").cloned())
        .unwrap_or(Value::Null)
}
