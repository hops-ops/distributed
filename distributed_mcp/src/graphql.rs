//! Authorized GraphQL read adapters for MCP query tools and resources.

use std::sync::Arc;

use async_trait::async_trait;
use distributed::graphql::GraphqlEngine;
use serde_json::{json, Value};

use crate::catalog::{QueryHandler, ResourceContents, ResourceDescriptor, ResourceHandler};
use crate::principal::SharedPrincipal;
use crate::protocol::uri_matches;
use crate::McpError;

/// Query handler that runs one GraphQL document through [`GraphqlEngine`].
///
/// The engine applies the same role grants and row policies as the GraphQL
/// HTTP edge. `tools/call` arguments become GraphQL variables.
pub struct GraphqlQuery {
    engine: Arc<GraphqlEngine>,
    query: String,
}

impl GraphqlQuery {
    /// Run `query` for every call of this tool.
    pub fn new(engine: Arc<GraphqlEngine>, query: impl Into<String>) -> Self {
        Self {
            engine,
            query: query.into(),
        }
    }
}

#[async_trait]
impl QueryHandler for GraphqlQuery {
    async fn call(&self, arguments: Value, principal: SharedPrincipal) -> Result<Value, McpError> {
        let request = async_graphql::Request::new(self.query.clone())
            .variables(async_graphql::Variables::from_json(arguments));
        let response = self.engine.execute(&principal.session(), request).await;
        if !response.errors.is_empty() {
            let message = response
                .errors
                .first()
                .map(|error| error.message.clone())
                .unwrap_or_else(|| "GraphQL query failed".into());
            return Err(McpError::Failed(message));
        }
        serde_json::to_value(&response.data).map_err(|error| McpError::Failed(error.to_string()))
    }
}

/// Convenience wrapper so a GraphQL document can be registered as a query tool.
pub fn graphql_query(engine: Arc<GraphqlEngine>, query: impl Into<String>) -> GraphqlQuery {
    GraphqlQuery::new(engine, query)
}

/// Run one curated command through the GraphQL mutation surface.
///
/// The request carries the verified principal and command host, so the engine
/// attaches protocol authority and modeled projection metadata.
pub(crate) async fn dispatch_command(
    engine: &GraphqlEngine,
    host: distributed::command_dispatch::SharedCommandHost,
    tool: &crate::catalog::CommandTool,
    arguments: Value,
    command_id: &str,
    principal: SharedPrincipal,
) -> Result<Value, McpError> {
    let field = tool.graphql_field.as_deref().ok_or_else(|| {
        McpError::Failed(format!(
            "command tool `{}` has no GraphQL mutation field",
            tool.name
        ))
    })?;
    let input_type = tool.graphql_input_type.as_deref().ok_or_else(|| {
        McpError::Failed(format!(
            "command tool `{}` has no GraphQL input type",
            tool.name
        ))
    })?;
    let selection = if tool.graphql_selection.is_empty() {
        "__typename"
    } else {
        tool.graphql_selection.as_str()
    };
    let document = format!(
        "mutation($commandId: String!, $input: {input_type}!) {{ {field}(commandId: $commandId, input: $input) {{ {selection} }} }}"
    );
    let verified = principal
        .verified_principal()
        .map_err(|_| McpError::Unauthorized)?;
    let mut request = async_graphql::Request::new(document)
        .variables(async_graphql::Variables::from_json(json!({
            "commandId": command_id,
            "input": arguments,
        })))
        .data(verified)
        .data(host);
    if let Some(contract) = engine.client_contract() {
        request.extensions.insert(
            "distributedContract".to_string(),
            async_graphql::Value::String(contract.to_string()),
        );
    }
    let response = engine.execute(&principal.session(), request).await;
    if !response.errors.is_empty() {
        let message = response
            .errors
            .first()
            .map(|error| error.message.clone())
            .unwrap_or_else(|| "GraphQL command failed".into());
        return Err(McpError::Failed(message));
    }
    let data = serde_json::to_value(&response.data)
        .map_err(|error| McpError::Failed(error.to_string()))?;
    Ok(data.get(field).cloned().unwrap_or(data))
}

/// Resource handler that lists and reads rows through [`GraphqlEngine`].
///
/// List and by-primary-key queries run with the caller's session, so role
/// grants and row policies match a GraphQL query by the same principal.
pub struct GraphqlResource {
    engine: Arc<GraphqlEngine>,
    uri_template: String,
    list_field: String,
    id_argument: String,
    list_query: String,
    read_query: String,
}

impl GraphqlResource {
    /// Read `list_field` rows and `{list_field}_by_pk` with `id_argument`.
    pub fn new(
        engine: Arc<GraphqlEngine>,
        list_field: impl Into<String>,
        id_argument: impl Into<String>,
        uri_template: impl Into<String>,
        columns: &[&str],
    ) -> Self {
        let list_field = list_field.into();
        let id_argument = id_argument.into();
        let selection = columns.join(" ");
        let list_query = format!("{{ {list_field} {{ {selection} }} }}");
        let read_query = format!(
            "query($id: String!) {{ {list_field}_by_pk({id_argument}: $id) {{ {selection} }} }}"
        );
        Self {
            engine,
            uri_template: uri_template.into(),
            list_field,
            id_argument,
            list_query,
            read_query,
        }
    }

    async fn execute(
        &self,
        query: &str,
        variables: Value,
        principal: &SharedPrincipal,
    ) -> Result<Value, McpError> {
        let request = async_graphql::Request::new(query)
            .variables(async_graphql::Variables::from_json(variables));
        let response = self.engine.execute(&principal.session(), request).await;
        if !response.errors.is_empty() {
            let message = response
                .errors
                .first()
                .map(|error| error.message.clone())
                .unwrap_or_else(|| "GraphQL query failed".into());
            return Err(McpError::Failed(message));
        }
        serde_json::to_value(&response.data).map_err(|error| McpError::Failed(error.to_string()))
    }

    fn capture_id(&self, uri: &str) -> Option<String> {
        if !uri_matches(&self.uri_template, uri) {
            return None;
        }
        let template_parts = self.uri_template.split('/').collect::<Vec<_>>();
        let uri_parts = uri.split('/').collect::<Vec<_>>();
        template_parts
            .iter()
            .zip(uri_parts.iter())
            .find(|(expected, _)| expected.starts_with('{') && expected.ends_with('}'))
            .map(|(_, actual)| (*actual).to_string())
    }
}

#[async_trait]
impl ResourceHandler for GraphqlResource {
    async fn list(&self, principal: SharedPrincipal) -> Result<Vec<ResourceDescriptor>, McpError> {
        let data = self
            .execute(&self.list_query, json!({}), &principal)
            .await?;
        let rows = data
            .get(&self.list_field)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut resources = Vec::new();
        for row in rows {
            let Some(id) = row.get(&self.id_argument).and_then(Value::as_str) else {
                continue;
            };
            let uri = fill_template(&self.uri_template, id);
            resources.push(ResourceDescriptor {
                uri,
                name: id.to_string(),
                description: None,
                mime_type: Some("application/json".into()),
            });
        }
        Ok(resources)
    }

    async fn read(
        &self,
        uri: &str,
        principal: SharedPrincipal,
    ) -> Result<ResourceContents, McpError> {
        let id = self
            .capture_id(uri)
            .ok_or_else(|| McpError::NotFound(format!("unknown resource `{uri}`")))?;
        let data = self
            .execute(&self.read_query, json!({ "id": id }), &principal)
            .await?;
        let row = data
            .get(format!("{}_by_pk", self.list_field))
            .cloned()
            .unwrap_or(Value::Null);
        if row.is_null() {
            return Err(McpError::NotFound(format!("unknown resource `{uri}`")));
        }
        Ok(ResourceContents {
            uri: uri.to_string(),
            mime_type: Some("application/json".into()),
            text: serde_json::to_string(&row)
                .map_err(|error| McpError::Failed(error.to_string()))?,
        })
    }
}

fn fill_template(template: &str, id: &str) -> String {
    template
        .split('/')
        .map(|part| {
            if part.starts_with('{') && part.ends_with('}') {
                id
            } else {
                part
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}
