//! Toolkit role names and guards.

use distributed::microsvc::{CausalCommandContext, Session};
pub use distributed_identity::rbac::{authenticated, ROLE_ADMIN, ROLE_USER};

/// Moderator who may decide reviews.
pub const ROLE_MODERATOR: &str = "moderator";

/// Admin or the listed role.
pub fn admin_or(session: &Session, role: &str) -> bool {
    session.has_role(ROLE_ADMIN) || session.has_role(role)
}

/// Guard: moderator or admin.
pub fn moderator_guard<A: 'static>(ctx: &CausalCommandContext<'_, A>) -> bool {
    authenticated(ctx) && admin_or(ctx.session(), ROLE_MODERATOR)
}
