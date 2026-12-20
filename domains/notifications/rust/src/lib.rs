//! Notifications aggregates and adapters for Distributed.

pub mod messaging;
pub mod notifications;
use distributed_domain_support::{error, time};
pub use messaging::*;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "notifications";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::ToolkitNotifications>()
        .model::<read_models::ToolkitNotificationPreferences>()
}

/// Reference surface for checking the bundled documents as a user.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "user", &read_models())
}
