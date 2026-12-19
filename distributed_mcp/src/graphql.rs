//! Authorized GraphQL read adapter for MCP query tools.

use std::sync::Arc;

use async_trait::async_trait;
use distributed::graphql::GraphqlEngine;
use serde_json::Value;

use crate::catalog::QueryHandler;
use crate::principal::SharedPrincipal;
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
