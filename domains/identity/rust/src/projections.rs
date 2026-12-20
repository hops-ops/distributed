//! Domain-event projections into identity read models.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

use crate::entitlements::{
    EntitlementGrantedDomainEvent, EntitlementRenewedDomainEvent, EntitlementRevokedDomainEvent,
    EntitlementState,
};
use crate::identity::{
    ApiKeyIssuedDomainEvent, ApiKeyRevokedDomainEvent, ApiKeyRotatedDomainEvent, ApiKeyState,
    MachineUserCreatedDomainEvent, MachineUserDisabledDomainEvent, MachineUserEnabledDomainEvent,
    MachineUserPermissionGrantedDomainEvent, MachineUserPermissionRevokedDomainEvent,
    MachineUserState, UserAccountActivatedDomainEvent, UserAccountProfileUpdatedDomainEvent,
    UserAccountProvisionedDomainEvent, UserAccountState, UserAccountSuspendedDomainEvent,
};
use crate::read_models::{
    AuthUsers, IdentityApiKeys, IdentityEntitlements, IdentityInvitations, IdentityMachineUsers,
    IdentityOrganizations, IdentityUserAccounts,
};
use crate::tenancy::{
    InvitationAcceptedDomainEvent, InvitationCreatedDomainEvent, InvitationRevokedDomainEvent,
    InvitationState, OrganizationCreatedDomainEvent, OrganizationMemberAddedDomainEvent,
    OrganizationMemberRemovedDomainEvent, OrganizationRoleChangedDomainEvent, OrganizationState,
};
use crate::zitadel::ZitadelUserProfile;

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

save_mutation!(
    SaveAuthUser,
    "src/mutations/save_auth_user.mutation.graphql"
);
save_mutation!(
    SaveUserAccount,
    "src/mutations/save_user_account.mutation.graphql"
);
save_mutation!(
    SaveMachineUser,
    "src/mutations/save_machine_user.mutation.graphql"
);
save_mutation!(SaveApiKey, "src/mutations/save_api_key.mutation.graphql");
save_mutation!(
    SaveOrganization,
    "src/mutations/save_organization.mutation.graphql"
);
save_mutation!(
    SaveInvitation,
    "src/mutations/save_invitation.mutation.graphql"
);
save_mutation!(
    SaveEntitlement,
    "src/mutations/save_entitlement.mutation.graphql"
);

distributed::projection! {
    pub const AUTH_USERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_auth_users",
        version: 1,
        model: AuthUsers,
        source: external_snapshot,
        on {
            events: [ZitadelUserProfile],
            mutation: SaveAuthUser,
            input: { user: body },
        },
    };
}

distributed::projection! {
    pub const USER_ACCOUNTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_identity_user_accounts",
        version: 1,
        model: IdentityUserAccounts,
        source: aggregate_snapshot,
        on {
            events: [
                UserAccountProvisionedDomainEvent,
                UserAccountProfileUpdatedDomainEvent,
                UserAccountSuspendedDomainEvent,
                UserAccountActivatedDomainEvent,
            ],
            mutation: SaveUserAccount,
            input: { user: body },
        },
    };
}

distributed::projection! {
    pub const MACHINE_USERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_identity_machine_users",
        version: 1,
        model: IdentityMachineUsers,
        source: aggregate_snapshot,
        on {
            events: [
                MachineUserCreatedDomainEvent,
                MachineUserPermissionGrantedDomainEvent,
                MachineUserPermissionRevokedDomainEvent,
                MachineUserDisabledDomainEvent,
                MachineUserEnabledDomainEvent,
            ],
            mutation: SaveMachineUser,
            input: { machine: body },
        },
    };
}

distributed::projection! {
    pub const API_KEYS: ProjectionDescriptor<EventualOnly> = {
        name: "project_identity_api_keys",
        version: 1,
        model: IdentityApiKeys,
        source: aggregate_snapshot,
        on {
            events: [
                ApiKeyIssuedDomainEvent,
                ApiKeyRotatedDomainEvent,
                ApiKeyRevokedDomainEvent,
            ],
            mutation: SaveApiKey,
            input: { key: body },
        },
    };
}

distributed::projection! {
    pub const ORGANIZATIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_identity_organizations",
        version: 1,
        model: IdentityOrganizations,
        source: aggregate_snapshot,
        on {
            events: [
                OrganizationCreatedDomainEvent,
                OrganizationMemberAddedDomainEvent,
                OrganizationRoleChangedDomainEvent,
                OrganizationMemberRemovedDomainEvent,
            ],
            mutation: SaveOrganization,
            input: { org: body },
        },
    };
}

distributed::projection! {
    pub const INVITATIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_identity_invitations",
        version: 1,
        model: IdentityInvitations,
        source: aggregate_snapshot,
        on {
            events: [
                InvitationCreatedDomainEvent,
                InvitationAcceptedDomainEvent,
                InvitationRevokedDomainEvent,
            ],
            mutation: SaveInvitation,
            input: { invitation: body },
        },
    };
}

distributed::projection! {
    pub const ENTITLEMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_identity_entitlements",
        version: 1,
        model: IdentityEntitlements,
        source: aggregate_snapshot,
        on {
            events: [
                EntitlementGrantedDomainEvent,
                EntitlementRenewedDomainEvent,
                EntitlementRevokedDomainEvent,
            ],
            mutation: SaveEntitlement,
            input: { entitlement: body },
        },
    };
}

#[allow(dead_code)]
fn _state_types() {
    let _ = (
        std::any::type_name::<UserAccountState>(),
        std::any::type_name::<MachineUserState>(),
        std::any::type_name::<ApiKeyState>(),
        std::any::type_name::<OrganizationState>(),
        std::any::type_name::<InvitationState>(),
        std::any::type_name::<EntitlementState>(),
    );
}
