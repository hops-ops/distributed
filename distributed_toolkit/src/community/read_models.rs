//! Community and moderation read models and permissions.

use distributed::graphql::{col, lit, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::community::{BoardState, CommentState, CommunityEventState, PostState, ReactionState};
use crate::moderation::ModerationReviewState;

/// Moderation review query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_moderation_reviews")]
pub struct ToolkitModerationReviews {
    #[id("review_id")]
    pub review_id: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: String,
    #[readmodel(jsonb)]
    pub audit: Value,
}

impl AuthorizedReadModel for ToolkitModerationReviews {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ModerationReviewState> for ToolkitModerationReviews {
    fn from(state: ModerationReviewState) -> Self {
        Self {
            review_id: state.review_id,
            subject_type: state.subject_type,
            subject_id: state.subject_id,
            status: state.status,
            audit: serde_json::to_value(state.audit).unwrap_or(Value::Array(vec![])),
        }
    }
}

/// Board / space query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_boards")]
pub struct ToolkitBoards {
    #[id("board_id")]
    pub board_id: String,
    pub org_id: String,
    pub name: String,
    pub visibility: String,
    pub posting: String,
    pub entitlement_key: Option<String>,
    #[readmodel(jsonb)]
    pub pinned_post_ids: Vec<String>,
    pub archived: bool,
}

impl AuthorizedReadModel for ToolkitBoards {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read().all_columns().rows(col("archived").eq(lit(false))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<BoardState> for ToolkitBoards {
    fn from(state: BoardState) -> Self {
        Self {
            board_id: state.board_id,
            org_id: state.org_id,
            name: state.name,
            visibility: state.visibility,
            posting: state.posting,
            entitlement_key: state.entitlement_key,
            pinned_post_ids: state.pinned_post_ids,
            archived: state.archived,
        }
    }
}

/// Post query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_posts")]
pub struct ToolkitPosts {
    #[id("post_id")]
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

impl AuthorizedReadModel for ToolkitPosts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .columns([
                        "post_id",
                        "board_id",
                        "org_id",
                        "author_id",
                        "title",
                        "body",
                        "pinned",
                        "locked",
                        "deleted",
                        "flagged",
                        "created_at_ms",
                        "updated_at_ms",
                    ])
                    .rows(col("deleted").eq(lit(false))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<PostState> for ToolkitPosts {
    fn from(state: PostState) -> Self {
        Self {
            post_id: state.post_id,
            board_id: state.board_id,
            org_id: state.org_id,
            author_id: state.author_id,
            title: state.title,
            body: state.body,
            pinned: state.pinned,
            locked: state.locked,
            deleted: state.deleted,
            flagged: state.flagged,
            flag_reason: state.flag_reason,
            created_at_ms: state.created_at_ms,
            updated_at_ms: state.updated_at_ms,
        }
    }
}

/// Comment query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_comments")]
pub struct ToolkitComments {
    #[id("comment_id")]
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

impl AuthorizedReadModel for ToolkitComments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .columns([
                        "comment_id",
                        "post_id",
                        "board_id",
                        "org_id",
                        "author_id",
                        "parent_comment_id",
                        "body",
                        "deleted",
                        "flagged",
                        "created_at_ms",
                        "updated_at_ms",
                    ])
                    .rows(col("deleted").eq(lit(false))),
            )
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CommentState> for ToolkitComments {
    fn from(state: CommentState) -> Self {
        Self {
            comment_id: state.comment_id,
            post_id: state.post_id,
            board_id: state.board_id,
            org_id: state.org_id,
            author_id: state.author_id,
            parent_comment_id: state.parent_comment_id,
            body: state.body,
            deleted: state.deleted,
            flagged: state.flagged,
            flag_reason: state.flag_reason,
            created_at_ms: state.created_at_ms,
            updated_at_ms: state.updated_at_ms,
        }
    }
}

/// Reaction query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_reactions")]
pub struct ToolkitReactions {
    #[id("reaction_id")]
    pub reaction_id: String,
    pub principal_id: String,
    pub target_kind: String,
    pub target_id: String,
    pub emoji: String,
    pub active: bool,
}

impl AuthorizedReadModel for ToolkitReactions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ReactionState> for ToolkitReactions {
    fn from(state: ReactionState) -> Self {
        Self {
            reaction_id: state.reaction_id,
            principal_id: state.principal_id,
            target_kind: state.target_kind,
            target_id: state.target_id,
            emoji: state.emoji,
            active: state.active,
        }
    }
}

/// Community event query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_community_events")]
pub struct ToolkitCommunityEvents {
    #[id("event_id")]
    pub event_id: String,
    pub org_id: String,
    pub board_id: Option<String>,
    pub title: String,
    pub description: String,
    pub starts_at_ms: i64,
    pub ends_at_ms: i64,
    pub capacity: Option<u32>,
    pub status: String,
    #[readmodel(jsonb)]
    pub rsvps: Value,
}

impl AuthorizedReadModel for ToolkitCommunityEvents {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<CommunityEventState> for ToolkitCommunityEvents {
    fn from(state: CommunityEventState) -> Self {
        Self {
            event_id: state.event_id,
            org_id: state.org_id,
            board_id: state.board_id,
            title: state.title,
            description: state.description,
            starts_at_ms: state.starts_at_ms,
            ends_at_ms: state.ends_at_ms,
            capacity: state.capacity,
            status: state.status,
            rsvps: serde_json::to_value(state.rsvps).unwrap_or(Value::Array(vec![])),
        }
    }
}
