//! Curated MCP surface for Mob Pit's read-model service.
//!
//! The catalog opts in one viewer-scoped read. Administrative HTTP operations
//! stay off this adapter.

use std::sync::Arc;

use async_trait::async_trait;
use distributed::graphql::{GraphqlEngine, OidcValidator};
use distributed_mcp::{
    graphql_query, FrameworkPrincipal, McpAuthError, McpAuthenticator, McpCredential, McpServer,
    QueryTool, SharedPrincipal,
};

/// Viewer-scoped XP rank. The member is the session user, never an argument.
pub const MY_XP_RANK_TOOL: &str = "my_xp_rank";

/// Build the Mob Pit MCP server from the bound GraphQL engine.
pub fn build_mcp_server(
    engine: Arc<GraphqlEngine>,
    allowed_origins: &[String],
) -> Result<McpServer, String> {
    let identity = engine
        .identity_config()
        .oidc()
        .cloned()
        .ok_or_else(|| "MCP requires the service's OIDC bearer identity".to_string())?;
    McpServer::builder("mobpit")
        .authenticator(OidcMcpAuthenticator::new(identity))
        .allowed_origins(allowed_origins.iter().cloned())
        .query(
            QueryTool::new(
                MY_XP_RANK_TOOL,
                graphql_query(engine, "{ xpMyRank { rank member score } }"),
            )
            .description("The caller's XP rank")
            .require(["user"]),
        )
        .build()
        .map_err(|error| error.to_string())
}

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
