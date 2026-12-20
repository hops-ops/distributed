//! Threaded comments on a post.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::community::board::CommunityActor;
use crate::community::post::Post;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Public comment state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct CommentState {
    pub comment_id: String,
    pub post_id: String,
    pub board_id: String,
    pub org_id: String,
    pub author_id: String,
    pub parent_comment_id: Option<String>,
    pub body: String,
    pub deleted: bool,
    pub flagged: bool,
    pub flag_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Reply on a post thread. `parent_comment_id` nests under another comment.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "comment_id")]
pub struct Comment {
    #[serde(skip, default)]
    pub entity: Entity,
    pub comment_id: String,
    pub post_id: String,
    pub board_id: String,
    pub org_id: String,
    pub author_id: String,
    pub parent_comment_id: Option<String>,
    pub body: String,
    pub deleted: bool,
    pub flagged: bool,
    pub flag_reason: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

impl From<&Comment> for CommentState {
    fn from(comment: &Comment) -> Self {
        Self {
            comment_id: comment.comment_id.clone(),
            post_id: comment.post_id.clone(),
            board_id: comment.board_id.clone(),
            org_id: comment.org_id.clone(),
            author_id: comment.author_id.clone(),
            parent_comment_id: comment.parent_comment_id.clone(),
            body: comment.body.clone(),
            deleted: comment.deleted,
            flagged: comment.flagged,
            flag_reason: comment.flag_reason.clone(),
            created_at_ms: comment.created_at_ms,
            updated_at_ms: comment.updated_at_ms,
        }
    }
}

impl Comment {
    pub fn is_created(&self) -> bool {
        !self.comment_id.is_empty()
    }
}

/// `(subject_type, subject_id)` for opening a [`crate::ModerationReview`].
pub fn comment_moderation_subject(comment: &Comment) -> (&'static str, &str) {
    (
        super::MODERATION_SUBJECT_COMMENT,
        comment.comment_id.as_str(),
    )
}

fn can_edit(comment: &Comment, actor: &CommunityActor) -> bool {
    actor.principal_id == comment.author_id || actor.is_moderator || actor.is_admin
}

/// Create payload for a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateComment {
    pub comment_id: String,
    pub parent_comment_id: Option<String>,
    pub body: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CommentCreated {
    comment_id: String,
    post_id: String,
    board_id: String,
    org_id: String,
    author_id: String,
    parent_comment_id: Option<String>,
    body: String,
    at_ms: i64,
}

#[sourced(
    entity,
    events = "CommentEvent",
    aggregate_type = "toolkit.comment",
    domain_state = CommentState,
)]
impl Comment {
    /// Create a comment using the caller's current [`Post`] snapshot.
    ///
    /// Lock and deletion checks apply to that snapshot. The post stream and
    /// the comment stream are separate, so a later lock does not rewrite an
    /// already accepted comment.
    pub fn create(
        &mut self,
        spec: CreateComment,
        post: &Post,
        actor: &CommunityActor,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("comment already exists"));
        }
        if !post.is_live() {
            return Err(ToolkitError::rejected("post is not open for comments"));
        }
        if post.locked {
            return Err(ToolkitError::rejected("thread is locked"));
        }
        if actor.principal_id.trim().is_empty() {
            return Err(ToolkitError::rejected("principal_id must not be empty"));
        }
        let comment_id = require_nonempty(&spec.comment_id, "comment_id")?;
        let body = require_nonempty(&spec.body, "body")?;
        let parent_comment_id = match spec.parent_comment_id {
            Some(parent) => Some(require_nonempty(&parent, "parent_comment_id")?),
            None => None,
        };
        if parent_comment_id.as_deref() == Some(comment_id.as_str()) {
            return Err(ToolkitError::rejected("comment cannot parent itself"));
        }
        self.record_created(CommentCreated {
            comment_id,
            post_id: post.post_id.clone(),
            board_id: post.board_id.clone(),
            org_id: post.org_id.clone(),
            author_id: actor.principal_id.trim().to_string(),
            parent_comment_id,
            body,
            at_ms: spec.at_ms,
        })?;
        Ok(())
    }

    #[event("toolkit.comment.created", version = 1, domain)]
    fn record_created(&mut self, created: CommentCreated) {
        self.entity.set_id(&created.comment_id);
        self.comment_id = created.comment_id;
        self.post_id = created.post_id;
        self.board_id = created.board_id;
        self.org_id = created.org_id;
        self.author_id = created.author_id;
        self.parent_comment_id = created.parent_comment_id;
        self.body = created.body;
        self.deleted = false;
        self.flagged = false;
        self.flag_reason = None;
        self.created_at_ms = created.at_ms;
        self.updated_at_ms = created.at_ms;
    }

    pub fn edit(
        &mut self,
        post: &Post,
        actor: &CommunityActor,
        body: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.require_live()?;
        if post.post_id != self.post_id {
            return Err(ToolkitError::rejected(
                "comment does not belong to this post",
            ));
        }
        if post.locked && !(actor.is_moderator || actor.is_admin) {
            return Err(ToolkitError::rejected("thread is locked"));
        }
        if !can_edit(self, actor) {
            return Err(ToolkitError::rejected("not allowed to edit this comment"));
        }
        let body = require_nonempty(&body.into(), "body")?;
        if self.body == body {
            return Ok(());
        }
        self.record_edited(body, at_ms)?;
        Ok(())
    }

    #[event("toolkit.comment.edited", version = 1, domain)]
    fn record_edited(&mut self, body: String, at_ms: i64) {
        self.body = body;
        self.updated_at_ms = at_ms;
    }

    pub fn soft_delete(&mut self, actor: &CommunityActor, at_ms: i64) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("comment not found"));
        }
        if !can_edit(self, actor) {
            return Err(ToolkitError::rejected("not allowed to delete this comment"));
        }
        if self.deleted {
            return Ok(());
        }
        self.record_deleted(at_ms)?;
        Ok(())
    }

    #[event("toolkit.comment.deleted", version = 1, domain)]
    fn record_deleted(&mut self, at_ms: i64) {
        self.deleted = true;
        self.updated_at_ms = at_ms;
    }

    /// Flag the comment. Callers open a [`crate::ModerationReview`] with
    /// [`comment_moderation_subject`].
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

    #[event("toolkit.comment.flagged", version = 1, domain)]
    fn record_flagged(&mut self, reason: String, at_ms: i64) {
        self.flagged = true;
        self.flag_reason = Some(reason);
        self.updated_at_ms = at_ms;
    }

    fn require_live(&self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("comment not found"));
        }
        if self.deleted {
            return Err(ToolkitError::rejected("comment is deleted"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::board::{Board, BoardVisibility, PostingPermission};

    fn admin() -> CommunityActor {
        CommunityActor {
            principal_id: "admin".into(),
            is_org_member: true,
            is_moderator: true,
            is_admin: true,
            entitlement_keys: Vec::new(),
        }
    }

    fn live_post() -> Post {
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
        let mut post = Post::default();
        post.create(
            crate::community::CreatePost {
                post_id: "p1".into(),
                title: "Hello".into(),
                body: "World".into(),
                at_ms: 1,
            },
            &board,
            &CommunityActor::member("alice"),
        )
        .unwrap();
        post
    }

    #[test]
    fn threaded_comment_respects_lock_and_soft_delete() {
        let mut post = live_post();
        let author = CommunityActor::member("bob");
        let mut comment = Comment::default();
        comment
            .create(
                CreateComment {
                    comment_id: "c1".into(),
                    parent_comment_id: None,
                    body: "Nice".into(),
                    at_ms: 2,
                },
                &post,
                &author,
            )
            .unwrap();
        let mut reply = Comment::default();
        reply
            .create(
                CreateComment {
                    comment_id: "c2".into(),
                    parent_comment_id: Some("c1".into()),
                    body: "Agreed".into(),
                    at_ms: 3,
                },
                &post,
                &author,
            )
            .unwrap();
        assert_eq!(comment.org_id, "org-1");
        assert_eq!(reply.parent_comment_id.as_deref(), Some("c1"));
        post.lock(&admin()).unwrap();
        let mut blocked = Comment::default();
        assert!(blocked
            .create(
                CreateComment {
                    comment_id: "c3".into(),
                    parent_comment_id: None,
                    body: "Nope".into(),
                    at_ms: 4,
                },
                &post,
                &author,
            )
            .is_err());
        comment.soft_delete(&author, 5).unwrap();
        comment.soft_delete(&author, 6).unwrap();
        assert!(comment.deleted);
        assert!(comment.edit(&post, &author, "x", 7).is_err());

        let mut other = live_post();
        other.post_id = "other".into();
        let mut live = Comment::default();
        live.create(
            CreateComment {
                comment_id: "c9".into(),
                parent_comment_id: None,
                body: "Hi".into(),
                at_ms: 8,
            },
            &live_post(),
            &author,
        )
        .unwrap();
        assert!(live.edit(&other, &author, "nope", 9).is_err());
    }

    #[test]
    fn flag_comment_for_moderation_review() {
        let post = live_post();
        let mut comment = Comment::default();
        comment
            .create(
                CreateComment {
                    comment_id: "c1".into(),
                    parent_comment_id: None,
                    body: "Hi".into(),
                    at_ms: 2,
                },
                &post,
                &CommunityActor::member("bob"),
            )
            .unwrap();
        comment
            .flag(&CommunityActor::member("alice"), "abuse", 3)
            .unwrap();
        assert_eq!(
            comment_moderation_subject(&comment),
            ("community.comment", "c1")
        );
        let mut review = crate::ModerationReview::default();
        let (subject_type, subject_id) = comment_moderation_subject(&comment);
        review
            .open("r1", subject_type, subject_id, "alice", 4)
            .unwrap();
        assert_eq!(review.subject_type, "community.comment");
        assert_eq!(review.subject_id, "c1");
    }
}
