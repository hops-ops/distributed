//! Safety domain aggregates and projections.

pub mod safety;
pub mod views;
use distributed_domain_support::{clock, roles, validation as error};
pub use safety as sanctions;
pub use safety::*;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "safety";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<views::PlayerReports>()
        .model::<views::Sanctions>()
}

/// Reference surface for checking the bundled documents as a moderator.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "moderator", &read_models())
}
