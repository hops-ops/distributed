//! e2e-ui projection mounts — product declaration only.
//!
//! Each projection is mounted from its `projection!` descriptor, which names
//! it and its model. Topology, catalog activation, and Surface
//! packaging come from [`distributed::projection::LocalProjectionMounts`].

use distributed::projection::LocalProjectionMounts;
use e2e_projections::{AUTH_USERS, AUTH_USER_GRANTS, BLOB_GAMES, CHAT_MESSAGES, TODOS};

/// Every projection of the application, mounted for one local process.
pub fn projections() -> LocalProjectionMounts {
    LocalProjectionMounts::builder("e2e-ui", "ordered-domain-events")
        .eventual(TODOS)
        .eventual(CHAT_MESSAGES)
        .direct(BLOB_GAMES)
        .eventual(AUTH_USERS)
        .eventual(AUTH_USER_GRANTS)
        .eventual(distributed_identity::projections::USER_ACCOUNTS)
        .eventual(distributed_identity::projections::ORGANIZATIONS)
        .eventual(distributed_toolkit::projections::FEATURE_FLAGS)
        .build()
        .expect("e2e-ui projection catalog")
}
