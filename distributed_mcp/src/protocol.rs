//! MCP JSON-RPC 2.0 request handling.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::catalog::RegisteredTool;
use crate::principal::SharedPrincipal;
use crate::server::McpServer;
use crate::McpError;

/// MCP protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-03-26";

/// Handle one JSON-RPC message. Notifications return `None`.
pub async fn handle_message(
    server: &McpServer,
    principal: SharedPrincipal,
    message: Value,
) -> Option<Value> {
    if message.is_array() {
        return Some(error_response(
            Value::Null,
            &McpError::InvalidRequest("JSON-RPC batches are not supported".into()),
        ));
    }
    let Some(object) = message.as_object() else {
        return Some(error_response(
            Value::Null,
            &McpError::InvalidRequest("JSON-RPC message must be an object".into()),
        ));
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error_response(
            object.get("id").cloned().unwrap_or(Value::Null),
            &McpError::InvalidRequest("jsonrpc must be \"2.0\"".into()),
        ));
    }
    let method = match object.get("method").and_then(Value::as_str) {
        Some(method) if !method.is_empty() => method,
        _ => {
            return Some(error_response(
                object.get("id").cloned().unwrap_or(Value::Null),
                &McpError::InvalidRequest("method is required".into()),
            ));
        }
    };
    let id = object.get("id").cloned();
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    let is_notification = id.is_none();

    if is_notification {
        if method == "notifications/initialized" || method.starts_with("notifications/") {
            return None;
        }
        return None;
    }

    let id = id.unwrap_or(Value::Null);
    match dispatch(server, principal, method, params).await {
        Ok(result) => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        })),
        Err(error) => Some(error_response(id, &error)),
    }
}

/// Parse a JSON-RPC payload and handle it.
pub async fn handle_bytes(
    server: &McpServer,
    principal: SharedPrincipal,
    bytes: &[u8],
) -> Option<Value> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(value) => handle_message(server, principal, value).await,
        Err(_) => Some(error_response(Value::Null, &McpError::Parse)),
    }
}

async fn dispatch(
    server: &McpServer,
    principal: SharedPrincipal,
    method: &str,
    params: Value,
) -> Result<Value, McpError> {
    match method {
        "initialize" => Ok(initialize_result(server, &params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(tools_list(server, principal.as_ref())),
        "tools/call" => tools_call(server, principal, params).await,
        "resources/list" => resources_list(server, principal).await,
        "resources/read" => resources_read(server, principal, params).await,
        _ => Err(McpError::MethodNotFound),
    }
}

fn initialize_result(server: &McpServer, params: &Value) -> Value {
    let requested = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(PROTOCOL_VERSION);
    let version = if requested == PROTOCOL_VERSION || requested == "2024-11-05" {
        requested
    } else {
        PROTOCOL_VERSION
    };
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": { "listChanged": false },
            "resources": { "listChanged": false }
        },
        "serverInfo": {
            "name": server.name(),
            "version": server.version()
        }
    })
}

fn tools_list(server: &McpServer, principal: &dyn crate::McpPrincipal) -> Value {
    let tools = server
        .tools()
        .iter()
        .filter(|tool| tool.visible_to(principal))
        .map(|tool| {
            json!({
                "name": tool.name(),
                "description": tool.description(),
                "inputSchema": tool.input_schema().as_value()
            })
        })
        .collect::<Vec<_>>();
    json!({ "tools": tools })
}

async fn tools_call(
    server: &McpServer,
    principal: SharedPrincipal,
    params: Value,
) -> Result<Value, McpError> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| McpError::InvalidParams("tools/call requires name".into()))?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let tool = server
        .tools()
        .iter()
        .find(|tool| tool.name() == name)
        .ok_or_else(|| McpError::NotFound(format!("unknown tool `{name}`")))?;
    if !tool.visible_to(principal.as_ref()) {
        return Err(McpError::Forbidden);
    }
    let payload = match tool {
        RegisteredTool::Command(command) => {
            server
                .dispatch_command(command, arguments, principal)
                .await?
        }
        RegisteredTool::Query(query) => query.handler.call(arguments, principal).await?,
    };
    Ok(tool_result(payload))
}

async fn resources_list(server: &McpServer, principal: SharedPrincipal) -> Result<Value, McpError> {
    let mut resources = Vec::new();
    for resource in server.resources() {
        if !principal.allows(&resource.permissions) {
            continue;
        }
        for item in resource.handler.list(Arc::clone(&principal)).await? {
            resources.push(json!({
                "uri": item.uri,
                "name": item.name,
                "description": item.description,
                "mimeType": item.mime_type
            }));
        }
    }
    Ok(json!({ "resources": resources }))
}

async fn resources_read(
    server: &McpServer,
    principal: SharedPrincipal,
    params: Value,
) -> Result<Value, McpError> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .ok_or_else(|| McpError::InvalidParams("resources/read requires uri".into()))?;
    let resource = server
        .resources()
        .iter()
        .find(|resource| uri_matches(&resource.uri_template, uri) || resource.name == uri)
        .ok_or_else(|| McpError::NotFound(format!("unknown resource `{uri}`")))?;
    if !principal.allows(&resource.permissions) {
        return Err(McpError::Forbidden);
    }
    let contents = resource.handler.read(uri, principal).await?;
    Ok(json!({
        "contents": [{
            "uri": contents.uri,
            "mimeType": contents.mime_type,
            "text": contents.text
        }]
    }))
}

fn tool_result(payload: Value) -> Value {
    let text = serde_json::to_string(&payload).unwrap_or_else(|_| "null".into());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload,
        "isError": false
    })
}

fn uri_matches(template: &str, uri: &str) -> bool {
    if template == uri {
        return true;
    }
    let template_parts = template.split('/').collect::<Vec<_>>();
    let uri_parts = uri.split('/').collect::<Vec<_>>();
    if template_parts.len() != uri_parts.len() {
        return template.ends_with('/') && uri.starts_with(template)
            || uri.starts_with(&format!("{}/", template.trim_end_matches('/')));
    }
    template_parts
        .iter()
        .zip(uri_parts.iter())
        .all(|(expected, actual)| {
            (expected.starts_with('{') && expected.ends_with('}') && !actual.is_empty())
                || expected == actual
        })
}

pub(crate) fn error_response(id: Value, error: &McpError) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": error.jsonrpc_code(),
            "message": error.to_string()
        }
    })
}

#[cfg(feature = "http")]
pub(crate) fn unauthorized_response(id: Value) -> Value {
    error_response(id, &McpError::Unauthorized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_template_matches_one_path_segment() {
        assert!(uri_matches(
            "distributed://todos/{todo_id}",
            "distributed://todos/t1"
        ));
        assert!(!uri_matches(
            "distributed://todos/{todo_id}",
            "distributed://todos/t1/extra"
        ));
        assert!(uri_matches("distributed://todos", "distributed://todos"));
    }
}
