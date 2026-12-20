//! Relationships domain aggregates and projections.

pub mod communication;
pub mod sagas;
pub mod social;
pub mod views;
use distributed_domain_support::{clock, roles, validation as error};
pub use social::*;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "relationships";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<views::CommunicationPreferences>()
        .model::<views::Relationships>()
        .model::<views::PlayerMail>()
}

/// Reference surface for checking the bundled documents as a player.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "player", &read_models())
}
