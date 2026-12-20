//! Tenant identity and actor authorization hooks.

use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, CommerceError, CommerceResult};

/// Who a grant or billing account belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    /// A single user.
    User,
    /// An organization / tenant.
    Org,
    /// A machine principal.
    Machine,
}

impl SubjectKind {
    /// Stable lowercase label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Org => "org",
            Self::Machine => "machine",
        }
    }

    /// Parse a subject kind label.
    pub fn parse(value: &str) -> CommerceResult<Self> {
        match value {
            "user" => Ok(Self::User),
            "org" => Ok(Self::Org),
            "machine" => Ok(Self::Machine),
            other => Err(CommerceError::rejected(format!(
                "unknown subject kind '{other}'"
            ))),
        }
    }
}

/// Authenticated caller presented to commerce commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    /// Verified principal id (`x-user-id`).
    pub principal_id: String,
    /// Tenant the session is scoped to.
    pub tenant_id: String,
    /// Role names from the verified session.
    pub roles: Vec<String>,
}

impl Actor {
    /// Build an actor, rejecting empty ids.
    pub fn new(
        principal_id: impl Into<String>,
        tenant_id: impl Into<String>,
        roles: impl IntoIterator<Item = impl Into<String>>,
    ) -> CommerceResult<Self> {
        Ok(Self {
            principal_id: require_nonempty(&principal_id.into(), "principal_id")?,
            tenant_id: require_nonempty(&tenant_id.into(), "tenant_id")?,
            roles: roles.into_iter().map(Into::into).collect(),
        })
    }

    /// Whether this actor carries `role`.
    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|candidate| candidate == role)
    }

    /// Whether this actor may administer billing for `tenant_id`.
    pub fn can_manage_billing(&self, tenant_id: &str) -> bool {
        self.tenant_id == tenant_id && (self.has_role("admin") || self.has_role("billing"))
    }

    /// Whether this actor may read billing state for `tenant_id`.
    pub fn can_read_billing(&self, tenant_id: &str) -> bool {
        self.tenant_id == tenant_id
            && (self.has_role("admin")
                || self.has_role("billing")
                || self.has_role("user")
                || self.principal_id == tenant_id)
    }

    /// Reject when the actor cannot manage billing for `tenant_id`.
    pub fn require_manage_billing(&self, tenant_id: &str) -> CommerceResult<()> {
        if self.can_manage_billing(tenant_id) {
            Ok(())
        } else {
            Err(CommerceError::forbidden(
                "actor cannot manage billing for this tenant",
            ))
        }
    }

    /// Reject when the actor cannot read billing for `tenant_id`.
    pub fn require_read_billing(&self, tenant_id: &str) -> CommerceResult<()> {
        if self.can_read_billing(tenant_id) {
            Ok(())
        } else {
            Err(CommerceError::forbidden(
                "actor cannot read billing for this tenant",
            ))
        }
    }

    /// Reject when `tenant_id` is not this actor's tenant.
    pub fn require_tenant(&self, tenant_id: &str) -> CommerceResult<()> {
        if self.tenant_id == tenant_id {
            Ok(())
        } else {
            Err(CommerceError::forbidden("tenant mismatch"))
        }
    }
}
