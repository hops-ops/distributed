//! Points, streaks, achievements and leaderboard projections.

pub mod engagement;
pub mod gamification;
use distributed_domain_support::error;
pub use engagement::*;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "engagement";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::ToolkitPointsLedgers>()
        .model::<read_models::ToolkitAchievements>()
        .model::<read_models::ToolkitStreaks>()
        .model::<read_models::ToolkitCommunityLeaderboards>()
}

/// Reference surface for checking the bundled documents as a user.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "user", &read_models())
}
