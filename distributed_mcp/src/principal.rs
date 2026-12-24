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
    /// When `subject` is empty, or a role cannot round-trip through `Session`.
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
        let subject = normalize_subject(&subject)?;
        let verified = VerifiedPrincipal::internal(&subject).map_err(invalid_principal)?;
        Ok(Self {
            subject,
            roles: unique_roles(roles)?,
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
        let mut session = Session::new();
        session.set(USER_ID_KEY, &self.subject);
        if !self.roles.is_empty() {
            session.set(ROLE_KEY, self.roles.join(","));
        }
        session
    }

    fn verified_principal(&self) -> Result<VerifiedPrincipal, McpAuthError> {
        Ok(self.verified.clone())
    }
}

/// Principal built from a framework [`Session`] and [`VerifiedPrincipal`].
///
/// The session is kept intact, including organization and row-policy claims.
/// MCP scopes are an explicit extra filter; command and query RBAC still run
/// on the preserved session.
#[derive(Clone, Debug)]
pub struct FrameworkPrincipal {
    session: Session,
    verified: VerifiedPrincipal,
    subject: String,
    roles: Vec<String>,
    scopes: Vec<String>,
}

impl FrameworkPrincipal {
    /// Adopt a session and proof the caller already verified.
    ///
    /// # Errors
    ///
    /// When the session has no subject.
    pub fn new(
        session: Session,
        verified: VerifiedPrincipal,
        scopes: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        let subject = session
            .user_id()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| McpAuthError::Principal("session subject must not be empty".into()))?
            .to_string();
        let roles = session
            .roles()
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let roles = unique_roles(roles)?;
        Ok(Self {
            session,
            verified,
            subject,
            roles,
            scopes: unique(scopes),
        })
    }
}

impl McpPrincipal for FrameworkPrincipal {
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
        self.session.clone()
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
            std::iter::empty::<String>(),
            entitlements,
        )?;
        Ok(Self { inner })
    }

    /// Also assert `distributed` RBAC roles on the command session.
    ///
    /// # Errors
    ///
    /// When a role contains a comma.
    pub fn with_roles(
        mut self,
        roles: impl IntoIterator<Item = impl Into<String>>,
    ) -> Result<Self, McpAuthError> {
        self.inner.roles = unique_roles(roles)?;
        Ok(self)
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
///
/// # Errors
///
/// When the subject is empty or a role contains a comma.
pub fn session_for(subject: &str, roles: &[String]) -> Result<Session, McpAuthError> {
    let subject = normalize_subject(subject)?;
    let roles = unique_roles(roles.iter().cloned())?;
    let mut session = Session::new();
    session.set(USER_ID_KEY, subject);
    if !roles.is_empty() {
        session.set(ROLE_KEY, roles.join(","));
    }
    Ok(session)
}

fn normalize_subject(subject: &str) -> Result<String, McpAuthError> {
    let subject = subject.trim();
    if subject.is_empty() {
        return Err(McpAuthError::Principal(
            "principal subject must not be empty".into(),
        ));
    }
    Ok(subject.to_string())
}

fn unique_roles(
    values: impl IntoIterator<Item = impl Into<String>>,
) -> Result<Vec<String>, McpAuthError> {
    let mut out = Vec::new();
    for value in values {
        let value = value.into();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.contains(',') {
            return Err(McpAuthError::Principal(format!(
                "role `{trimmed}` must not contain a comma"
            )));
        }
        if !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    Ok(out)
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
        let trimmed = RbacPrincipal::new(" alice ", ["user"]).unwrap();
        assert_eq!(trimmed.subject(), "alice");
        assert!(RbacPrincipal::new("alice", ["reader,admin"]).is_err());
    }

    #[test]
    fn machine_user_entitlements_are_scopes_and_roles() {
        let principal = MachineUserPrincipal::new("bot-1", ["todo.create", "todos:read"]).unwrap();
        assert!(principal.has_permission("todo.create"));
        assert!(principal.roles().is_empty());
        assert_eq!(principal.session().user_id(), Some("bot-1"));
        assert!(principal.session().roles().is_empty());
        assert!(principal.verified_principal().is_ok());
        let with_roles = principal.with_roles(["writer"]).unwrap();
        assert_eq!(with_roles.session().roles(), vec!["writer"]);
    }

    #[test]
    fn empty_subject_is_rejected() {
        assert!(RbacPrincipal::new("  ", ["user"]).is_err());
        assert!(MachineUserPrincipal::new("", ["x"]).is_err());
    }

    #[test]
    fn framework_principal_preserves_session_claims() {
        let mut session = Session::new();
        session.set(USER_ID_KEY, "alice");
        session.set(ROLE_KEY, "user");
        session.set("x-org-id", "org-9");
        let principal = FrameworkPrincipal::new(
            session,
            VerifiedPrincipal::internal("alice").unwrap(),
            ["notes:read"],
        )
        .unwrap();
        assert_eq!(principal.session().get("x-org-id"), Some("org-9"));
        assert_eq!(principal.roles(), ["user"]);
        assert!(principal.has_permission("notes:read"));
    }
}
