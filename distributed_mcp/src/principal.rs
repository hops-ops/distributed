//! Authenticated MCP callers and the permission check they share.

use std::sync::Arc;

use distributed::command_dispatch::{InvalidPrincipal, VerifiedPrincipal};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};

use crate::McpAuthError;

/// An authenticated MCP caller.
///
/// Discovery (`tools/list`, `resources/list`) and execution (`tools/call`,
/// `resources/read`) both ask this trait whether the caller holds a required
/// permission. Roles (`distributed` RBAC) and scopes (machine-user
/// entitlements) are the same check: a permission matches either list.
pub trait McpPrincipal: Send + Sync {
    /// Stable subject (`x-user-id` / machine-user id).
    fn subject(&self) -> &str;

    /// `distributed` RBAC roles asserted for this caller.
    fn roles(&self) -> &[String];

    /// Machine-user scopes / entitlements. Empty for a role-only principal.
    fn scopes(&self) -> &[String] {
        &[]
    }

    /// Session handed to command dispatch. Must carry [`USER_ID_KEY`] equal
    /// to [`Self::subject`] and [`ROLE_KEY`] listing [`Self::roles`].
    fn session(&self) -> Session;

    /// Proof the command host admits. Never constructed from client input.
    fn verified_principal(&self) -> Result<VerifiedPrincipal, McpAuthError>;

    /// True when `permission` is one of this caller's roles or scopes.
    fn has_permission(&self, permission: &str) -> bool {
        self.roles().iter().any(|role| role == permission)
            || self.scopes().iter().any(|scope| scope == permission)
    }

    /// True when `required` is empty or the caller holds at least one entry.
    fn allows(&self, required: &[String]) -> bool {
        required.is_empty()
            || required
                .iter()
                .any(|permission| self.has_permission(permission))
    }
}

/// Shared principal handle stored on a request.
pub type SharedPrincipal = Arc<dyn McpPrincipal>;

/// Role-based principal compatible with `distributed` command and GraphQL RBAC.
#[derive(Clone, Debug)]
pub struct RbacPrincipal {
    subject: String,
    roles: Vec<String>,
    scopes: Vec<String>,
    verified: VerifiedPrincipal,
}

impl RbacPrincipal {
    /// A human or service principal identified by RBAC roles.
    ///
    /// # Errors
    ///
    /// When `subject` is empty.
    pub fn new(
        subject: impl Into<String>,
        roles: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        Self::build(subject.into(), roles, std::iter::empty::<String>())
    }

    /// Attach machine-user scopes / entitlements.
    #[must_use]
    pub fn with_scopes(mut self, scopes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.scopes = unique(scopes);
        self
    }

    fn build(
        subject: String,
        roles: impl IntoIterator<Item = impl Into<String>>,
        scopes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        let verified = VerifiedPrincipal::internal(&subject).map_err(invalid_principal)?;
        Ok(Self {
            subject,
            roles: unique(roles),
            scopes: unique(scopes),
            verified,
        })
    }
}

impl McpPrincipal for RbacPrincipal {
    fn subject(&self) -> &str {
        &self.subject
    }

    fn roles(&self) -> &[String] {
        &self.roles
    }

    fn scopes(&self) -> &[String] {
        &self.scopes
    }

    fn session(&self) -> Session {
        session_for(&self.subject, &self.roles)
    }

    fn verified_principal(&self) -> Result<VerifiedPrincipal, McpAuthError> {
        Ok(self.verified.clone())
    }
}

/// Machine-user principal for the upcoming `distributed_identity` crate.
///
/// Entitlements become MCP scopes. Optional RBAC roles are copied onto the
/// command session so `distributed` command-role admission still runs.
#[derive(Clone, Debug)]
pub struct MachineUserPrincipal {
    inner: RbacPrincipal,
}

impl MachineUserPrincipal {
    /// A machine user whose entitlements are the MCP permission set.
    ///
    /// # Errors
    ///
    /// When `machine_user_id` is empty.
    pub fn new(
        machine_user_id: impl Into<String>,
        entitlements: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        let entitlements = unique(entitlements);
        let inner = RbacPrincipal::build(
            machine_user_id.into(),
            entitlements.iter().cloned(),
            entitlements.iter().cloned(),
        )?;
        Ok(Self { inner })
    }

    /// Also assert `distributed` RBAC roles on the command session.
    #[must_use]
    pub fn with_roles(mut self, roles: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.inner.roles = unique(roles);
        self
    }
}

impl McpPrincipal for MachineUserPrincipal {
    fn subject(&self) -> &str {
        self.inner.subject()
    }

    fn roles(&self) -> &[String] {
        self.inner.roles()
    }

    fn scopes(&self) -> &[String] {
        self.inner.scopes()
    }

    fn session(&self) -> Session {
        self.inner.session()
    }

    fn verified_principal(&self) -> Result<VerifiedPrincipal, McpAuthError> {
        self.inner.verified_principal()
    }
}

/// Build a command session from a subject and RBAC roles.
pub fn session_for(subject: &str, roles: &[String]) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, subject);
    if !roles.is_empty() {
        session.set(ROLE_KEY, roles.join(","));
    }
    session
}

fn unique(values: impl IntoIterator<Item = impl Into<String>>) -> Vec<String> {
    let mut out = Vec::new();
    for value in values {
        let value = value.into();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn invalid_principal(error: InvalidPrincipal) -> McpAuthError {
    McpAuthError::Principal(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rbac_principal_matches_roles_and_scopes() {
        let principal = RbacPrincipal::new("alice", ["user"])
            .unwrap()
            .with_scopes(["todos:read"]);
        assert!(principal.allows(&["user".into()]));
        assert!(principal.allows(&["todos:read".into()]));
        assert!(!principal.allows(&["admin".into()]));
        assert!(principal.allows(&[]));
        assert_eq!(principal.session().user_id(), Some("alice"));
        assert_eq!(principal.session().roles(), vec!["user"]);
    }

    #[test]
    fn machine_user_entitlements_are_scopes_and_roles() {
        let principal = MachineUserPrincipal::new("bot-1", ["todo.create", "todos:read"]).unwrap();
        assert!(principal.has_permission("todo.create"));
        assert_eq!(principal.session().user_id(), Some("bot-1"));
        assert!(principal.verified_principal().is_ok());
    }

    #[test]
    fn empty_subject_is_rejected() {
        assert!(RbacPrincipal::new("  ", ["user"]).is_err());
        assert!(MachineUserPrincipal::new("", ["x"]).is_err());
    }
}
