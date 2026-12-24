//! GraphQL read-model registration for the commerce domain.

use distributed::graphql::ReadModels;

use crate::read_models::{
    CommerceBillingAccounts, CommerceBillingWebhookReceipts, CommerceEntitlements, CommercePlans,
    CommerceSubscriptions,
};

/// Application name used by commerce GraphQL catalogs.
pub const APPLICATION: &str = "commerce";

/// Read models served by the commerce domain.
pub fn read_models() -> ReadModels {
    ReadModels::new(APPLICATION)
        .model::<CommercePlans>()
        .model::<CommerceBillingAccounts>()
        .model::<CommerceSubscriptions>()
        .model::<CommerceEntitlements>()
        .model::<CommerceBillingWebhookReceipts>()
}

/// Pool-free reference surface for validating the bundled user operations.
/// Hosts compose the models and permissions into their own application surface.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    use distributed::graphql::{
        build_surface, surface_for_application, DistributedClientSurfaceExport, SurfaceOptions,
    };
    let models = read_models();
    let roles = ["user".to_string()];
    let surface = build_surface(&models.catalog().tables, &SurfaceOptions::sqlite())
        .expect("valid commerce catalog");
    let selected = surface_for_application(&surface, APPLICATION, &roles, &roles, &models.grants())
        .expect("valid commerce user permissions");
    DistributedClientSurfaceExport::from_selected(APPLICATION, selected)
        .expect("valid commerce client surface")
}
