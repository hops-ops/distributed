//! Curated MCP surface for the e2e-ui todos application.
//!
//! Commands dispatch through the same `CommandHost` as GraphQL. Todo reads
//! run through the GraphQL engine, so owner row policies stay identical.
//! The catalog is explicit: registering the service does not publish every
//! command.

use std::sync::Arc;

use async_trait::async_trait;
use distributed::graphql::OidcValidator;
use distributed::microsvc::Service;
use distributed_mcp::{
    graphql_query, FrameworkPrincipal, GraphqlResource, McpAuthError, McpAuthenticator,
    McpCredential, McpServer, QueryTool, ReadModelResource, SharedPrincipal,
};

/// MCP tool that creates a todo.
pub const TODO_CREATE_TOOL: &str = "todo_create";
/// MCP tool that force-archives a todo. Admin only.
pub const TODO_FORCE_ARCHIVE_TOOL: &str = "todo_force_archive";
/// MCP tool that lists todos visible to the caller.
pub const TODOS_LIST_TOOL: &str = "todos_list";

/// Build the application's MCP server from the bound GraphQL engine.
pub fn build_mcp_server(service: Arc<Service>, public_origin: &str) -> Result<McpServer, String> {
    let engine = service
        .graphql_engine()
        .ok_or_else(|| "application GraphQL engine missing".to_string())?;
    let identity = engine
        .identity_config()
        .oidc()
        .cloned()
        .ok_or_else(|| "MCP requires the application's OIDC bearer identity".to_string())?;
    let mut builder = McpServer::builder("e2e-ui")
        .authenticator(OidcMcpAuthenticator::new(identity))
        .shared_command_host(service.clone() as distributed::command_dispatch::SharedCommandHost)
        .graphql_commands(Arc::clone(&engine))
        .allowed_origins([public_origin.to_string()]);
    for (tool, command) in [
        (TODO_CREATE_TOOL, "todo.create"),
        (TODO_FORCE_ARCHIVE_TOOL, "todo.force_archive"),
    ] {
        builder = builder
            .command_from_service(service.as_ref(), tool, command)
            .map_err(|error| error.to_string())?;
    }
    let engine = engine;
    builder
        .query(
            QueryTool::new(
                TODOS_LIST_TOOL,
                graphql_query(
                    Arc::clone(&engine),
                    "{ todos { todo_id owner_id title status } }",
                ),
            )
            .description("List todos visible to the caller")
            .require(["user", "admin"]),
        )
        .resource(
            ReadModelResource::new(
                "todos",
                "distributed://todos/{todo_id}",
                GraphqlResource::new(
                    engine,
                    "todos",
                    "todo_id",
                    "distributed://todos/{todo_id}",
                    &["todo_id", "owner_id", "title", "status"],
                ),
            )
            .description("One todo row")
            .require(["user", "admin"]),
        )
        .build()
        .map_err(|error| error.to_string())
}

/// Validates the same OIDC bearer GraphQL accepts, then keeps the session claims.
struct OidcMcpAuthenticator {
    validator: OidcValidator,
}

impl OidcMcpAuthenticator {
    fn new(config: distributed::graphql::OidcConfig) -> Self {
        Self {
            validator: OidcValidator::new(config),
        }
    }
}

#[async_trait]
impl McpAuthenticator for OidcMcpAuthenticator {
    async fn authenticate(
        &self,
        credential: &McpCredential,
    ) -> Result<SharedPrincipal, McpAuthError> {
        let McpCredential::Bearer(token) = credential else {
            return Err(match credential {
                McpCredential::None => McpAuthError::Missing,
                _ => McpAuthError::Invalid,
            });
        };
        let (session, verified) = self
            .validator
            .validate_and_map_principal_async(token)
            .await
            .map_err(|_| McpAuthError::Invalid)?;
        let principal = FrameworkPrincipal::new(session, verified, std::iter::empty::<String>())
            .map_err(|error| McpAuthError::Principal(error.to_string()))?;
        Ok(Arc::new(principal))
    }
}
