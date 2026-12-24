//! e2e-ui service library — application modules + host.
//!
//! # Authoring story
//!
//! - [`application`] — application name and client surfaces
//! - [`modules`] — todo / chat / blob / identity / workspace mounts + compose + GraphQL
//! - [`host`] — one-screen process bootstrap (`run`): SQL stores, their bus,
//!   the local command host. Another host (`tests/e2e-celld`: celld cells
//!   over NATS) mounts the same modules through `build_service`.
//! - [`handlers`] — command bodies of the Zitadel ingress (domain-adjacent)
//!
//! Domain crates stay pure aggregates; read models live in `e2e-readmodels`;
//! portable projections in `e2e-projections`.

pub mod analytics;
mod application;
pub mod broadcast;
pub mod handlers;
mod host;
mod http;
pub mod modules;
mod runtime;

pub use application::{
    ClientSurface, ADMIN_CLIENT_SURFACE, CLIENT_SURFACE, CLIENT_SURFACES, E2E_UI_APPLICATION,
    PUBLIC_CLIENT_SURFACE,
};
pub use broadcast::{hub as broadcast_hub, spawn_subscriber as spawn_broadcast_subscriber};
pub use e2e_readmodels::read_models;
pub use handlers::ingestors::zitadel::spawn_scrape_from_env;
pub use host::{run, HostOptions};
pub use http::{gateway_router, serve, serve_offline};
pub use modules::compose::build_service;
pub use modules::graphql::{
    application, application_manifest, build_graphql_engine, dev_identity,
    distributed_admin_client_surface, distributed_client_surface,
    distributed_public_client_surface, identity_from_env, oidc_bearer_config,
};
pub use modules::mcp::{
    build_mcp_server, TODOS_LIST_TOOL, TODO_CREATE_TOOL, TODO_FORCE_ARCHIVE_TOOL,
};
pub use runtime::{
    command_rate_limiter, rate_limit_enabled, read_model_cache_enabled,
    spawn_read_model_cache_invalidation, with_cached_read_models,
};
