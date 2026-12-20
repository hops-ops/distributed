//! Community aggregates and adapters for Distributed.

pub mod community;
pub use community::*;
pub use distributed_domain_moderation::ModerationReview;
use distributed_domain_support::error;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "community";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::ToolkitBoards>()
        .model::<read_models::ToolkitPosts>()
        .model::<read_models::ToolkitComments>()
        .model::<read_models::ToolkitReactions>()
        .model::<read_models::ToolkitCommunityEvents>()
}

/// Reference surface for checking the bundled documents as a user.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "user", &read_models())
}
