//! Economy domain aggregates and projections.

pub mod economy;
pub mod views;
use distributed_domain_support::{clock, roles, validation as error};
pub use economy::*;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "economy";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<views::Inventories>()
        .model::<views::Wallets>()
        .model::<views::TradeSessions>()
        .model::<views::AuctionListings>()
        .model::<views::ItemCatalogs>()
        .model::<views::StoreOffers>()
        .model::<views::RedemptionCodes>()
        .model::<views::LootRolls>()
}

/// Reference surface for checking the bundled documents as a player.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "player", &read_models())
}
