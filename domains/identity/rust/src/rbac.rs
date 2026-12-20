//! Role names and organization roles.

use distributed::microsvc::{CausalCommandContext, Session};

/// Signed-in application user.
pub const ROLE_USER: &str = "user";
/// Platform administrator.
pub const ROLE_ADMIN: &str = "admin";
/// Machine / automation principal.
pub const ROLE_MACHINE: &str = "machine";
/// Organization owner.
pub const ROLE_ORG_OWNER: &str = "org_owner";
/// Organization administrator.
pub const ROLE_ORG_ADMIN: &str = "org_admin";

/// Session names a user.
pub fn authenticated<A>(ctx: &CausalCommandContext<'_, A>) -> bool {
    ctx.user_id().is_ok()
}

/// Session holds `role`.
pub fn has_role(session: &Session, role: &str) -> bool {
    session.has_role(role)
}

/// Admin or the listed role.
pub fn admin_or(session: &Session, role: &str) -> bool {
    session.has_role(ROLE_ADMIN) || session.has_role(role)
}

/// Moderator who may decide reviews.
pub const ROLE_MODERATOR: &str = "moderator";

/// Allow a moderator or an administrator.
pub fn moderator_guard<A: 'static>(ctx: &CausalCommandContext<'_, A>) -> bool {
    authenticated(ctx) && admin_or(ctx.session(), ROLE_MODERATOR)
}

/// Organization member roles stored on the aggregate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrgRole {
    Owner,
    Admin,
    #[default]
    Member,
}

impl OrgRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Member => "member",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "owner" => Some(Self::Owner),
            "admin" => Some(Self::Admin),
            "member" => Some(Self::Member),
            _ => None,
        }
    }

    pub fn can_manage_members(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn org_roles_parse_and_manage() {
        assert_eq!(OrgRole::parse("admin"), Some(OrgRole::Admin));
        assert!(OrgRole::Owner.can_manage_members());
        assert!(!OrgRole::Member.can_manage_members());
        assert!(OrgRole::parse("guest").is_none());
    }
}
