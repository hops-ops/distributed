//! MCP server for `distributed` commands, queries and read models.
//!
//! Applications register the tools and resources they want MCP clients to
//! see. Discovery and execution are permission-scoped: a machine user only
//! lists and runs what its roles or entitlements allow.
//!
//! # Pieces
//!
//! - [`McpServer`] / [`McpServerBuilder`] — curated registration of
//!   [`CommandTool`], [`QueryTool`] and [`ReadModelResource`].
//! - [`McpPrincipal`] / [`McpAuthenticator`] — caller identity. Built-in
//!   adapters: [`RbacPrincipal`] (distributed RBAC roles),
//!   [`FrameworkPrincipal`] (a verified session, claims preserved),
//!   [`MachineUserPrincipal`] (entitlements / scopes for the upcoming
//!   `distributed_identity` crate), [`BearerApiKeyAuthenticator`].
//! - JSON-RPC methods: `initialize`, `notifications/initialized`, `ping`,
//!   `tools/list`, `tools/call`, `resources/list`, `resources/read`.
//! - [`mcp_router`] (feature `http`) — Streamable HTTP `POST /mcp` with
//!   `Authorization` / `X-Api-Key` extraction.
//! - [`McpServer::serve_stdio`] — local CLI / agent transport with a
//!   configured principal.

#![deny(missing_docs)]

mod auth;
mod catalog;
mod error;
#[cfg(feature = "graphql")]
mod graphql;
#[cfg(feature = "http")]
mod http;
mod principal;
mod protocol;
mod schema;
mod server;
mod stdio;

pub use auth::{BearerApiKeyAuthenticator, McpAuthenticator, McpCredential, StaticAuthenticator};
pub use catalog::{
    CommandTool, QueryFn, QueryHandler, QueryTool, ReadModelResource, ResourceContents,
    ResourceDescriptor, ResourceFn, ResourceHandler,
};
pub use error::{McpAuthError, McpError};
#[cfg(feature = "graphql")]
pub use graphql::{graphql_query, GraphqlQuery, GraphqlResource};
#[cfg(feature = "http")]
pub use http::{mcp_router, MAX_MCP_BODY_BYTES, MCP_PATH};
pub use principal::{
    session_for, FrameworkPrincipal, MachineUserPrincipal, McpPrincipal, RbacPrincipal,
    SharedPrincipal,
};
pub use protocol::PROTOCOL_VERSION;
pub use schema::InputSchema;
pub use server::{McpServer, McpServerBuilder};
