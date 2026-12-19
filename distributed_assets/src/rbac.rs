//! Role names and session checks for the asset registry.

use distributed::microsvc::Session;

/// Registers assets, commits uploads, publishes packs.
pub const ASSET_PUBLISHER_ROLE: &str = "asset-publisher";
/// Full registry control, including verification failure and retag of any asset.
pub const ASSET_ADMIN_ROLE: &str = "asset-admin";

/// Roles allowed to mutate the registry.
pub const ASSET_WRITE_ROLES: [&str; 2] = [ASSET_PUBLISHER_ROLE, ASSET_ADMIN_ROLE];

/// True when the session holds `asset-admin`.
pub fn is_asset_admin(session: &Session) -> bool {
    session.has_role(ASSET_ADMIN_ROLE)
}

/// True when the session holds `asset-publisher` or `asset-admin`.
pub fn can_publish_assets(session: &Session) -> bool {
    session.has_role(ASSET_PUBLISHER_ROLE) || is_asset_admin(session)
}

/// True when `principal` may change an asset uploaded by `uploader`.
pub fn can_mutate_asset(session: &Session, principal: &str, uploader: &str) -> bool {
    is_asset_admin(session) || (can_publish_assets(session) && principal == uploader)
}
