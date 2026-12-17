//! Zitadel user grants imported by the identity ingestor.

use distributed::graphql::{read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

/// One Zitadel user grant: a user's roles on a project. PK: `grant_id`
/// (the Zitadel `usergrant` aggregate id).
///
/// Populated only from the Zitadel ingestor projector, one row per grant.
/// A user's approval follows from these rows ([`approval_status`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("auth_user_grants")]
pub struct AuthUserGrants {
    #[id("grant_id")]
    pub grant_id: String,
    /// The granted user (`AuthUsers::user_id`).
    pub user_id: String,
    pub project_id: String,
    pub role_keys: Vec<String>,
    /// `active` | `inactive` | `removed`
    pub status: String,
    /// Position of the grant fact in the grant's stream (see
    /// `ZitadelUserGrant::source_position`); only grows.
    pub source_position: i64,
}

impl AuthorizedReadModel for AuthUserGrants {
    /// Read authorization attached to the imported grant query model.
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

/// The role a grant must hold for its user to leave the waitlist.
pub const APPROVED_ROLE: &str = "approved";

/// `approved` | `pending`: a machine user is approved; a human is approved
/// while one of their active grants holds [`APPROVED_ROLE`].
pub fn approval_status(user_kind: &str, grants: &[AuthUserGrants]) -> &'static str {
    let approved = user_kind == "machine"
        || grants.iter().any(|grant| {
            grant.status == "active"
                && grant
                    .role_keys
                    .iter()
                    .any(|role| role.eq_ignore_ascii_case(APPROVED_ROLE))
        });
    if approved {
        "approved"
    } else {
        "pending"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(roles: &[&str], status: &str) -> AuthUserGrants {
        AuthUserGrants {
            grant_id: "g-1".into(),
            user_id: "u-1".into(),
            project_id: "p-1".into(),
            role_keys: roles.iter().map(|role| role.to_string()).collect(),
            status: status.into(),
            source_position: 3,
        }
    }

    #[test]
    fn approval_follows_the_active_grants() {
        assert_eq!(approval_status("human", &[]), "pending");
        assert_eq!(approval_status("machine", &[]), "approved");
        assert_eq!(
            approval_status("human", &[grant(&["user"], "active")]),
            "pending"
        );
        assert_eq!(
            approval_status("human", &[grant(&["user", "Approved"], "active")]),
            "approved"
        );
        for status in ["inactive", "removed"] {
            assert_eq!(
                approval_status("human", &[grant(&["approved"], status)]),
                "pending",
                "{status}"
            );
        }
    }
}
