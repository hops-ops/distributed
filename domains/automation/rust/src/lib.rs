//! Automation aggregates and adapters for Distributed.

pub mod agenda;
pub mod automation;
pub mod webhooks;
pub use automation::*;
use distributed_domain_support::{error, time};
use distributed_identity::rbac;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "automation";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::ToolkitWebhookEndpoints>()
        .model::<read_models::ToolkitAgendaJobs>()
}

/// Reference surface for checking the bundled documents as a admin.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "admin", &read_models())
}
