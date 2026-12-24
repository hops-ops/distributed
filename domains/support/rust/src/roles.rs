//! Session roles the toolkit commands declare.

/// A signed-in player.
pub const PLAYER_ROLE: &str = "player";
/// A moderator who may approve or reject content.
pub const MODERATOR_ROLE: &str = "moderator";
/// A platform administrator.
pub const ADMIN_ROLE: &str = "admin";
/// Role a content admin's session must carry to promote a release.
pub const CONTENT_ADMIN_ROLE: &str = "content-admin";
/// Role a generation worker's session must carry to advance a pipeline job.
pub const GENERATION_WORKER_ROLE: &str = "generation-worker";
/// Session claim holding comma-separated entitlements resolved by the host
/// from the player's profile. Command input must not carry entitlements.
pub const ENTITLEMENTS_CLAIM: &str = "x-entitlements";

/// Entitlements asserted on the verified session.
pub fn session_entitlements(session: &distributed::microsvc::Session) -> Vec<String> {
    session
        .get(ENTITLEMENTS_CLAIM)
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}
