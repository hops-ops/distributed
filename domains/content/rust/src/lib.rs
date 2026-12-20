//! Content domain aggregates and projections.

pub mod content;
pub mod views;
pub use content::*;
pub use content::{generation as pipelines, release as content_release, review as content_review};
use distributed_domain_support::{clock, roles, validation as error};

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "content";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<views::ContentReviews>()
        .model::<views::GenerationJobs>()
        .model::<views::ContentReleases>()
}

/// Reference surface for checking the bundled documents as a moderator.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "moderator", &read_models())
}
