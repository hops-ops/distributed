//! Moderation aggregates and adapters for Distributed.

pub mod moderation;
pub mod projections;
pub mod read_models;
use distributed_domain_support::error;
use distributed_identity::rbac;
pub use moderation::ModerationReview;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "moderation";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::ToolkitModerationReviews>()
}

/// Reference surface for checking the bundled documents as a moderator.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "moderator", &read_models())
}
