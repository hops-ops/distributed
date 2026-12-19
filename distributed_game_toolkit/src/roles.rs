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
