//! MCP JSON-RPC 2.0 request handling.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::catalog::RegisteredTool;
use crate::principal::SharedPrincipal;
use crate::server::McpServer;
use crate::McpError;

/// MCP protocol version this server speaks.
pub const PROTOCOL_VERSION: &str = "2025-03-26";

/// Handle one JSON-RPC message or batch. Notifications return `None`.
pub async fn handle_message(
    server: &McpServer,
    principal: SharedPrincipal,
    message: Value,
) -> Option<Value> {
    if let Some(batch) = message.as_array() {
        return handle_batch(server, principal, batch).await;
    }
    handle_single(server, principal, message).await
}

async fn handle_batch(
    server: &McpServer,
    principal: SharedPrincipal,
    batch: &[Value],
) -> Option<Value> {
    if batch.is_empty() {
        return Some(error_response(
            Value::Null,
            &McpError::InvalidRequest("JSON-RPC batch must not be empty".into()),
        ));
    }
    let mut responses = Vec::new();
    for item in batch {
        if let Some(response) = handle_single(server, Arc::clone(&principal), item.clone()).await {
            responses.push(response);
        }
    }
    if responses.is_empty() {
        None
    } else {
        Some(Value::Array(responses))
    }
}

async fn handle_single(
    server: &McpServer,
    principal: SharedPrincipal,
    message: Value,
) -> Option<Value> {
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
    if is_response_object(object) {
        return None;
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
    let id = match object.get("id") {
        None => {
            return None;
        }
        Some(id) if valid_request_id(id) => id.clone(),
        Some(_) => {
            return Some(error_response(
                Value::Null,
                &McpError::InvalidRequest("request id must be a string or number".into()),
            ));
        }
    };
    let params = object.get("params").cloned().unwrap_or(Value::Null);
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

/// True when the POST body is only JSON-RPC responses and/or notifications.
pub(crate) fn is_response_or_notification_only(bytes: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    match value {
        Value::Array(items) => {
            !items.is_empty() && items.iter().all(value_is_response_or_notification)
        }
        other => value_is_response_or_notification(&other),
    }
}

fn value_is_response_or_notification(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return false;
    }
    if is_response_object(object) {
        return true;
    }
    object
        .get("method")
        .and_then(Value::as_str)
        .is_some_and(|method| !method.is_empty())
        && !object.contains_key("id")
}

fn is_response_object(object: &serde_json::Map<String, Value>) -> bool {
    !object.contains_key("method")
        && (object.contains_key("result") || object.contains_key("error"))
}

fn valid_request_id(id: &Value) -> bool {
    id.is_string() || id.is_number()
}

fn command_id_from_params(params: &Value) -> Result<String, McpError> {
    match params.get("commandId") {
        None | Some(Value::Null) => Ok(uuid::Uuid::now_v7().to_string()),
        Some(Value::String(id)) if !id.trim().is_empty() => Ok(id.clone()),
        Some(_) => Err(McpError::InvalidParams(
            "tools/call commandId must be a non-empty string".into(),
        )),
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
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(value) if value.is_object() => value.clone(),
        Some(_) => {
            return Err(McpError::InvalidParams(
                "tools/call arguments must be a JSON object".into(),
            ));
        }
    };
    let tool = server
        .tools()
        .iter()
        .find(|tool| tool.name() == name)
        .ok_or_else(|| McpError::NotFound(format!("unknown tool `{name}`")))?;
    if !tool.visible_to(principal.as_ref()) {
        return Err(McpError::Forbidden);
    }
    tool.input_schema().validate(&arguments)?;
    let outcome = match tool {
        RegisteredTool::Command(command) => {
            let command_id = command_id_from_params(&params)?;
            server
                .dispatch_command(command, arguments, &command_id, principal)
                .await
        }
        RegisteredTool::Query(query) => query.handler.call(arguments, principal).await,
    };
    match outcome {
        Ok(payload) => Ok(tool_result(payload, false)),
        Err(
            error @ (McpError::Unauthorized
            | McpError::Forbidden
            | McpError::NotFound(_)
            | McpError::InvalidParams(_)
            | McpError::InvalidRequest(_)
            | McpError::MethodNotFound
            | McpError::Parse
            | McpError::Invalid(_)),
        ) => Err(error),
        Err(error) => Ok(tool_error_result(&error)),
    }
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
    let resource = select_resource(server, uri)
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

fn select_resource<'a>(
    server: &'a McpServer,
    uri: &str,
) -> Option<&'a crate::catalog::ReadModelResource> {
    if let Some(resource) = server
        .resources()
        .iter()
        .find(|resource| resource.uri_template == uri || resource.name == uri)
    {
        return Some(resource);
    }
    let mut matched = server
        .resources()
        .iter()
        .filter(|resource| uri_matches(&resource.uri_template, uri));
    let first = matched.next()?;
    if matched.next().is_some() {
        return None;
    }
    Some(first)
}

fn tool_result(payload: Value, is_error: bool) -> Value {
    let text = serde_json::to_string(&payload).unwrap_or_else(|_| "null".into());
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload,
        "isError": is_error
    })
}

fn tool_error_result(error: &McpError) -> Value {
    tool_result(json!({ "error": error.to_string() }), true)
}

pub(crate) fn uri_matches(template: &str, uri: &str) -> bool {
    if template == uri {
        return true;
    }
    let template_parts = template.split('/').collect::<Vec<_>>();
    let uri_parts = uri.split('/').collect::<Vec<_>>();
    if template_parts.len() != uri_parts.len() {
        return false;
    }
    template_parts
        .iter()
        .zip(uri_parts.iter())
        .all(|(expected, actual)| {
            (expected.starts_with('{') && expected.ends_with('}') && !actual.is_empty())
                || expected == actual
        })
}

pub(crate) fn templates_overlap(left: &str, right: &str) -> bool {
    if left == right {
        return true;
    }
    uri_matches(left, right) || uri_matches(right, left) || structural_overlap(left, right)
}

fn structural_overlap(left: &str, right: &str) -> bool {
    let left_parts = left.split('/').collect::<Vec<_>>();
    let right_parts = right.split('/').collect::<Vec<_>>();
    if left_parts.len() != right_parts.len() {
        return false;
    }
    left_parts
        .iter()
        .zip(right_parts.iter())
        .all(|(a, b)| is_template_var(a) || is_template_var(b) || a == b)
}

fn is_template_var(part: &str) -> bool {
    part.starts_with('{') && part.ends_with('}') && part.len() > 2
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

    #[test]
    fn overlapping_templates_are_detected() {
        assert!(templates_overlap(
            "distributed://notes/{id}",
            "distributed://notes/shared"
        ));
        assert!(!templates_overlap(
            "distributed://notes/{id}",
            "distributed://todos/{id}"
        ));
    }
}
