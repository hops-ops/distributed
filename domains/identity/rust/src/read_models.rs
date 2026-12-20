//! GraphQL read models and RBAC for identity aggregates.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::entitlements::EntitlementState;
use crate::identity::{ApiKeyState, MachineUserState, UserAccountState};
use crate::tenancy::{InvitationState, OrganizationState};

macro_rules! admin_all_user_owner {
    ($model:ty, $owner:literal) => {
        impl AuthorizedReadModel for $model {
            fn permissions() -> ModelPermissions<Self> {
                ModelPermissions::new()
                    .grant(
                        "user",
                        read()
                            .all_columns()
                            .rows(col($owner).eq(claim("x-user-id"))),
                    )
                    .grant("machine", read().all_columns())
                    .grant("admin", read().all_columns())
            }
        }
    };
}

/// Imported Zitadel / OIDC user. PK is the provider subject.
///
/// Written only by the AuthUsers projector from Zitadel ingress and scrape
/// facts. `user_kind` is `human` or `machine`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("auth_users")]
pub struct AuthUsers {
    #[id("user_id")]
    pub user_id: String,
    pub email: String,
    pub display_name: String,
    pub user_kind: String,
    pub status: String,
    pub source_position: i64,
}

impl AuthorizedReadModel for AuthUsers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("machine", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<&crate::zitadel::ZitadelUserProfile> for AuthUsers {
    fn from(profile: &crate::zitadel::ZitadelUserProfile) -> Self {
        Self {
            user_id: profile.user_id.clone(),
            email: profile.email.clone(),
            display_name: profile.display_name.clone(),
            user_kind: profile.user_kind.clone(),
            status: profile.status.clone(),
            source_position: profile.source_position,
        }
    }
}

/// User account query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("identity_user_accounts")]
pub struct IdentityUserAccounts {
    #[id("user_id")]
    pub user_id: String,
    pub issuer: String,
    pub subject: String,
    pub email: String,
    pub display_name: String,
    pub status: String,
}

admin_all_user_owner!(IdentityUserAccounts, "user_id");

impl From<UserAccountState> for IdentityUserAccounts {
    fn from(state: UserAccountState) -> Self {
        Self {
            user_id: state.user_id,
            issuer: state.issuer,
            subject: state.subject,
            email: state.email,
            display_name: state.display_name,
            status: state.status,
        }
    }
}

/// Machine user query row. MCP hosts grant `machine` only the rows they own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("identity_machine_users")]
pub struct IdentityMachineUsers {
    #[id("machine_id")]
    pub machine_id: String,
    pub name: String,
    #[readmodel(jsonb)]
    pub roles: Vec<String>,
    #[readmodel(jsonb)]
    pub permissions: Vec<String>,
    pub status: String,
}

impl AuthorizedReadModel for IdentityMachineUsers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "machine",
                read()
                    .all_columns()
                    .rows(col("machine_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<MachineUserState> for IdentityMachineUsers {
    fn from(state: MachineUserState) -> Self {
        Self {
            machine_id: state.machine_id,
            name: state.name,
            roles: state.roles,
            permissions: state.permissions,
            status: state.status,
        }
    }
}

/// API key query row (no secret hash).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("identity_api_keys")]
pub struct IdentityApiKeys {
    #[id("key_id")]
    pub key_id: String,
    pub principal_kind: String,
    pub principal_id: String,
    pub prefix: String,
    #[readmodel(jsonb)]
    pub scopes: Vec<String>,
    pub expires_at_ms: Option<i64>,
    pub revoked: bool,
    pub rotated_at_ms: Option<i64>,
}

admin_all_user_owner!(IdentityApiKeys, "principal_id");

impl From<ApiKeyState> for IdentityApiKeys {
    fn from(state: ApiKeyState) -> Self {
        Self {
            key_id: state.key_id,
            principal_kind: state.principal_kind,
            principal_id: state.principal_id,
            prefix: state.prefix,
            scopes: state.scopes,
            expires_at_ms: state.expires_at_ms,
            revoked: state.revoked,
            rotated_at_ms: state.rotated_at_ms,
        }
    }
}

/// Organization query row. Member identities and roles stay on this table, so
/// ordinary `user` sessions cannot list it: that would enumerate every tenant.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("identity_organizations")]
pub struct IdentityOrganizations {
    #[id("org_id")]
    pub org_id: String,
    pub name: String,
    #[readmodel(jsonb)]
    pub members: Value,
}

impl AuthorizedReadModel for IdentityOrganizations {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant("admin", read().all_columns())
    }
}

impl From<OrganizationState> for IdentityOrganizations {
    fn from(state: OrganizationState) -> Self {
        Self {
            org_id: state.org_id,
            name: state.name,
            members: serde_json::to_value(state.members).unwrap_or(Value::Array(vec![])),
        }
    }
}

/// Invitation query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("identity_invitations")]
pub struct IdentityInvitations {
    #[id("invitation_id")]
    pub invitation_id: String,
    pub org_id: String,
    pub email: String,
    pub role: String,
    pub expires_at_ms: i64,
    pub status: String,
    pub accepted_by: Option<String>,
}

/// Rows an invited account may read: the invitation addressed to its email,
/// or one it already accepted.
pub fn invitation_visible_to_user() -> distributed::graphql::FilterExpr {
    col("email")
        .eq(claim("x-email"))
        .or(col("accepted_by").eq(claim("x-user-id")))
}

impl AuthorizedReadModel for IdentityInvitations {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read().all_columns().rows(invitation_visible_to_user()),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<InvitationState> for IdentityInvitations {
    fn from(state: InvitationState) -> Self {
        Self {
            invitation_id: state.invitation_id,
            org_id: state.org_id,
            email: state.email,
            role: state.role,
            expires_at_ms: state.expires_at_ms,
            status: state.status,
            accepted_by: state.accepted_by,
        }
    }
}

/// Entitlement query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("identity_entitlements")]
pub struct IdentityEntitlements {
    #[id("entitlement_id")]
    pub entitlement_id: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub kind: String,
    pub external_ref: Option<String>,
    pub expires_at_ms: Option<i64>,
    pub revoked: bool,
}

impl AuthorizedReadModel for IdentityEntitlements {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("subject_id").eq(claim("x-user-id"))),
            )
            .grant("machine", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<EntitlementState> for IdentityEntitlements {
    fn from(state: EntitlementState) -> Self {
        Self {
            entitlement_id: state.entitlement_id,
            subject_kind: state.subject_kind,
            subject_id: state.subject_id,
            kind: state.kind,
            external_ref: state.external_ref,
            expires_at_ms: state.expires_at_ms,
            revoked: state.revoked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_users_are_hidden_from_plain_users() {
        let permissions = IdentityMachineUsers::permissions().by_role();
        assert!(!permissions.contains_key("user"));
        assert!(permissions.contains_key("machine"));
        assert!(permissions.contains_key("admin"));
    }

    #[test]
    fn organizations_are_hidden_from_plain_users() {
        let permissions = IdentityOrganizations::permissions().by_role();
        assert!(!permissions.contains_key("user"));
        assert!(permissions.contains_key("admin"));
    }

    #[test]
    fn invitations_are_scoped_to_the_invited_account() {
        use distributed::graphql::{LitValue, Truth};
        use distributed::read_model::RelationalReadModel;
        use serde_json::{json, Map};

        let permissions = IdentityInvitations::permissions().by_role();
        assert!(permissions.contains_key("user"));
        assert!(permissions.contains_key("admin"));

        let schema = IdentityInvitations::schema();
        let policy = invitation_visible_to_user();
        let row = |email: &str, accepted_by: Option<&str>| {
            let mut row = Map::new();
            row.insert("invitation_id".into(), json!("inv-1"));
            row.insert("org_id".into(), json!("org-a"));
            row.insert("email".into(), json!(email));
            row.insert("role".into(), json!("member"));
            row.insert("expires_at_ms".into(), json!(1));
            row.insert("status".into(), json!("pending"));
            row.insert(
                "accepted_by".into(),
                accepted_by.map_or(json!(null), |id| json!(id)),
            );
            row
        };
        let claims = |header: &str| match header {
            "x-email" => Some(LitValue::String("ada@example.com".into())),
            "x-user-id" => Some(LitValue::String("user-ada".into())),
            _ => None,
        };
        let resolve = |claim: &distributed::graphql::ClaimRef,
                       _: &distributed::table::ColumnType| {
            claims(&claim.header)
        };

        assert_eq!(
            policy.evaluate(schema, &row("ada@example.com", None), &resolve),
            Truth::True
        );
        assert_eq!(
            policy.evaluate(
                schema,
                &row("other@example.com", Some("user-ada")),
                &resolve
            ),
            Truth::True
        );
        assert_ne!(
            policy.evaluate(schema, &row("other@example.com", None), &resolve),
            Truth::True
        );
        assert_ne!(
            policy.evaluate(
                schema,
                &row("other@example.com", Some("user-other")),
                &resolve
            ),
            Truth::True
        );
    }
}
