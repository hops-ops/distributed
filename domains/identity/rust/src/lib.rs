//! Identity, tenancy, and entitlements for [`distributed`].
//!
//! This crate is the shared auth surface for apps, `distributed_mcp`, and
//! automation workers. Webhooks, moderation, feature flags, notifications,
//! billing, search, community, courses, and the agenda scheduler live in
//! `distributed_toolkit`.

pub mod crypto;
pub mod entitlements;
pub mod error;
pub mod identity;
#[cfg(feature = "oidc")]
pub mod oidc;
pub mod principal;
pub mod projections;
pub mod rbac;
pub mod read_models;
pub mod social;
pub mod tenancy;
pub mod zitadel;

pub use entitlements::{Entitlement, EntitlementSubjectKind};
pub use error::IdentityError;
pub use identity::{ApiKey, ApiKeyIssue, ApiKeyPrincipalKind, MachineUser, UserAccount};
pub use principal::{authorize, Permission, Principal, PrincipalKind};
pub use rbac::OrgRole;
pub use read_models::AuthUsers;
pub use social::{account_id_for_game_ticket, Block, Friendship};
pub use tenancy::{accept_invitation_and_join, Invitation, Organization};
pub use zitadel::{IdentityUserProvisioned, ZitadelUserProfile};

/// Name of the reference catalog. Hosts may compose the models under their own name.
pub const APPLICATION: &str = "identity";

/// Register just this domain's rows and their existing role grants.
pub fn read_models() -> distributed::graphql::ReadModels {
    distributed::graphql::ReadModels::new(APPLICATION)
        .model::<read_models::AuthUsers>()
        .model::<read_models::IdentityUserAccounts>()
        .model::<read_models::IdentityMachineUsers>()
        .model::<read_models::IdentityApiKeys>()
        .model::<read_models::IdentityOrganizations>()
        .model::<read_models::IdentityInvitations>()
        .model::<read_models::IdentityEntitlements>()
}

/// Reference surface for checking the bundled documents as a user.
#[cfg(feature = "graphql")]
pub fn distributed_client_surface() -> distributed::graphql::DistributedClientSurfaceExport {
    distributed_domain_support::client_surface(APPLICATION, "user", &read_models())
}
