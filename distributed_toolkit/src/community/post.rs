//! Community posts.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::community::board::{can_post, Board, CommunityActor};
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Public post state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct PostState {
    pub post_id: String,
    pub board_id: String,
    pub org_id: String,
    pub author_id: String,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub locked: bool,
    pub deleted: bool,
    pub flagged: bool,
    pub flag_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Thread root on a board.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "post_id")]
pub struct Post {
    #[serde(skip, default)]
    pub entity: Entity,
    pub post_id: String,
    pub board_id: String,
    pub org_id: String,
    pub author_id: String,
    pub title: String,
    pub body: String,
    pub pinned: bool,
    pub locked: bool,
    pub deleted: bool,
    pub flagged: bool,
    pub flag_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl From<&Post> for PostState {
    fn from(post: &Post) -> Self {
        Self {
            post_id: post.post_id.clone(),
            board_id: post.board_id.clone(),
            org_id: post.org_id.clone(),
            author_id: post.author_id.clone(),
            title: post.title.clone(),
            body: post.body.clone(),
            pinned: post.pinned,
            locked: post.locked,
            deleted: post.deleted,
            flagged: post.flagged,
            flag_reason: post.flag_reason.clone(),
            created_at_ms: post.created_at_ms,
            updated_at_ms: post.updated_at_ms,
        }
    }
}

impl Post {
    pub fn is_created(&self) -> bool {
        !self.post_id.is_empty()
    }

    pub fn is_live(&self) -> bool {
        self.is_created() && !self.deleted
    }
}

/// `(subject_type, subject_id)` for opening a [`crate::ModerationReview`].
pub fn post_moderation_subject(post: &Post) -> (&'static str, &str) {
    (super::MODERATION_SUBJECT_POST, post.post_id.as_str())
}

fn can_edit(post: &Post, actor: &CommunityActor) -> bool {
    actor.principal_id == post.author_id || actor.is_moderator || actor.is_admin
}

fn require_moderator(actor: &CommunityActor) -> ToolkitResult<()> {
    if actor.is_moderator || actor.is_admin {
        Ok(())
    } else {
        Err(ToolkitError::rejected("moderator role required"))
    }
}

/// Create payload for a post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatePost {
    pub post_id: String,
    pub title: String,
    pub body: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PostCreated {
    post_id: String,
    board_id: String,
    org_id: String,
    author_id: String,
    title: String,
    body: String,
    at_ms: i64,
}

#[sourced(
    entity,
    events = "PostEvent",
    aggregate_type = "toolkit.post",
    domain_state = PostState,
)]
impl Post {
    pub fn create(
        &mut self,
        spec: CreatePost,
        board: &Board,
        actor: &CommunityActor,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("post already exists"));
        }
        if !can_post(board, actor) {
            return Err(ToolkitError::rejected("not allowed to post on this board"));
        }
        let created = PostCreated {
            post_id: require_nonempty(&spec.post_id, "post_id")?,
            board_id: board.board_id.clone(),
            org_id: board.org_id.clone(),
            author_id: require_nonempty(&actor.principal_id, "principal_id")?,
            title: require_nonempty(&spec.title, "title")?,
            body: require_nonempty(&spec.body, "body")?,
            at_ms: spec.at_ms,
        };
        self.record_created(created)?;
        Ok(())
    }

    #[event("toolkit.post.created", version = 1, domain)]
    fn record_created(&mut self, created: PostCreated) {
        self.entity.set_id(&created.post_id);
        self.post_id = created.post_id;
        self.board_id = created.board_id;
        self.org_id = created.org_id;
        self.author_id = created.author_id;
        self.title = created.title;
        self.body = created.body;
        self.pinned = false;
        self.locked = false;
        self.deleted = false;
        self.flagged = false;
        self.flag_reason = None;
        self.created_at_ms = created.at_ms;
        self.updated_at_ms = created.at_ms;
    }

    pub fn edit(
        &mut self,
        actor: &CommunityActor,
        title: impl Into<String>,
        body: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.require_live()?;
        if self.locked && !(actor.is_moderator || actor.is_admin) {
            return Err(ToolkitError::rejected("thread is locked"));
        }
        if !can_edit(self, actor) {
            return Err(ToolkitError::rejected("not allowed to edit this post"));
        }
        let title = require_nonempty(&title.into(), "title")?;
        let body = require_nonempty(&body.into(), "body")?;
        if self.title == title && self.body == body {
            return Ok(());
        }
        self.record_edited(title, body, at_ms)?;
        Ok(())
    }

    #[event("toolkit.post.edited", version = 1, domain)]
    fn record_edited(&mut self, title: String, body: String, at_ms: i64) {
        self.title = title;
        self.body = body;
        self.updated_at_ms = at_ms;
    }

    pub fn soft_delete(&mut self, actor: &CommunityActor, at_ms: i64) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("post not found"));
        }
        if !can_edit(self, actor) {
            return Err(ToolkitError::rejected("not allowed to delete this post"));
        }
        if self.deleted {
            return Ok(());
        }
        self.record_deleted(at_ms)?;
        Ok(())
    }

    #[event("toolkit.post.deleted", version = 1, domain)]
    fn record_deleted(&mut self, at_ms: i64) {
        self.deleted = true;
        self.pinned = false;
        self.updated_at_ms = at_ms;
    }

    pub fn pin(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        self.require_live()?;
        require_moderator(actor)?;
        if self.pinned {
            return Ok(());
        }
        self.record_pinned()?;
        Ok(())
    }

    #[event("toolkit.post.pinned", version = 1, domain)]
    fn record_pinned(&mut self) {
        self.pinned = true;
    }

    pub fn unpin(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        self.require_live()?;
        require_moderator(actor)?;
        if !self.pinned {
            return Ok(());
        }
        self.record_unpinned()?;
        Ok(())
    }

    #[event("toolkit.post.unpinned", version = 1, domain)]
    fn record_unpinned(&mut self) {
        self.pinned = false;
    }

    pub fn lock(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        self.require_live()?;
        require_moderator(actor)?;
        if self.locked {
            return Ok(());
        }
        self.record_locked()?;
        Ok(())
    }

    #[event("toolkit.post.locked", version = 1, domain)]
    fn record_locked(&mut self) {
        self.locked = true;
    }

    pub fn unlock(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        self.require_live()?;
        require_moderator(actor)?;
        if !self.locked {
            return Ok(());
        }
        self.record_unlocked()?;
        Ok(())
    }

    #[event("toolkit.post.unlocked", version = 1, domain)]
    fn record_unlocked(&mut self) {
        self.locked = false;
    }

    /// Flag the post. Callers open a [`crate::ModerationReview`] with
    /// [`post_moderation_subject`].
    pub fn flag(
        &mut self,
        actor: &CommunityActor,
        reason: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.require_live()?;
        let _ = require_nonempty(&actor.principal_id, "principal_id")?;
        let reason = require_nonempty(&reason.into(), "reason")?;
        if self.flagged && self.flag_reason.as_deref() == Some(reason.as_str()) {
            return Ok(());
        }
        self.record_flagged(reason, at_ms)?;
        Ok(())
    }

    #[event("toolkit.post.flagged", version = 1, domain)]
    fn record_flagged(&mut self, reason: String, at_ms: i64) {
        self.flagged = true;
        self.flag_reason = Some(reason);
        self.updated_at_ms = at_ms;
    }

    fn require_live(&self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("post not found"));
        }
        if self.deleted {
            return Err(ToolkitError::rejected("post is deleted"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::board::{BoardVisibility, PostingPermission};

    fn admin() -> CommunityActor {
        CommunityActor {
            principal_id: "admin".into(),
            is_org_member: true,
            is_moderator: true,
            is_admin: true,
            entitlement_keys: Vec::new(),
        }
    }

    fn board() -> Board {
        let mut board = Board::default();
        board
            .create(
                crate::community::CreateBoard {
                    board_id: "b1".into(),
                    org_id: "org-1".into(),
                    name: "General".into(),
                    visibility: BoardVisibility::Public,
                    posting: PostingPermission::Members,
                    entitlement_key: None,
                },
                &admin(),
            )
            .unwrap();
        board
    }

    #[test]
    fn create_edit_lock_and_soft_delete() {
        let board = board();
        let author = CommunityActor::member("alice");
        let mut post = Post::default();
        post.create(
            CreatePost {
                post_id: "p1".into(),
                title: "Hello".into(),
                body: "World".into(),
                at_ms: 1,
            },
            &board,
            &author,
        )
        .unwrap();
        post.edit(&author, "Hello", "World", 2).unwrap();
        post.lock(&admin()).unwrap();
        assert!(post.edit(&author, "Nope", "Nope", 3).is_err());
        post.edit(&admin(), "Staff", "Edit", 4).unwrap();
        post.unlock(&admin()).unwrap();
        post.pin(&admin()).unwrap();
        assert!(post.pinned);
        post.soft_delete(&author, 5).unwrap();
        post.soft_delete(&author, 6).unwrap();
        assert!(post.deleted);
        assert!(!post.pinned);
        assert!(post.edit(&author, "x", "y", 7).is_err());
    }

    #[test]
    fn flag_is_idempotent_and_exposes_moderation_subject() {
        let board = board();
        let author = CommunityActor::member("alice");
        let mut post = Post::default();
        post.create(
            CreatePost {
                post_id: "p1".into(),
                title: "Hello".into(),
                body: "World".into(),
                at_ms: 1,
            },
            &board,
            &author,
        )
        .unwrap();
        post.flag(&CommunityActor::member("bob"), "spam", 2)
            .unwrap();
        let version = post.entity.version();
        post.flag(&CommunityActor::member("cara"), "spam", 3)
            .unwrap();
        assert_eq!(post.entity.version(), version);
        assert_eq!(post_moderation_subject(&post), ("community.post", "p1"));
        let guest = CommunityActor {
            principal_id: "guest".into(),
            ..CommunityActor::default()
        };
        let mut denied = Post::default();
        assert!(denied
            .create(
                CreatePost {
                    post_id: "p2".into(),
                    title: "Hi".into(),
                    body: "There".into(),
                    at_ms: 1,
                },
                &board,
                &guest,
            )
            .is_err());
    }
}
