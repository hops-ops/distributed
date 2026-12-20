//! Campaigns, consent, referrals and waitlists.

pub mod nurture;
pub mod projections;
pub mod read_models;
use distributed_domain_notifications::notifications;
use distributed_domain_support::{error, time};
use distributed_identity::rbac;
pub use nurture::*;

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "nurture";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::ToolkitContacts>()
        .model::<read_models::ToolkitSegments>()
        .model::<read_models::ToolkitDripCampaigns>()
        .model::<read_models::ToolkitDripEnrollments>()
        .model::<read_models::ToolkitReferrals>()
        .model::<read_models::ToolkitWaitlists>()
}

/// Reference surface for checking the bundled documents as a admin.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "admin", &read_models())
}
