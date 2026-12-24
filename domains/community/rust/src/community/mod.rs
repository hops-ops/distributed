//! Skool-style community boards, posts, comments, reactions, and events.

pub mod projections;
pub mod read_models;

mod board;
mod comment;
mod event;
mod post;
mod reaction;

pub use board::{
    can_post, can_view, Board, BoardArchivedDomainEvent, BoardCreatedDomainEvent,
    BoardPinnedDomainEvent, BoardPostingSetDomainEvent, BoardState, BoardUnpinnedDomainEvent,
    BoardVisibility, BoardVisibilitySetDomainEvent, CommunityActor, CreateBoard, PostingPermission,
};
pub use comment::{
    comment_moderation_subject, Comment, CommentCreatedDomainEvent, CommentDeletedDomainEvent,
    CommentEditedDomainEvent, CommentFlaggedDomainEvent, CommentState, CreateComment,
};
pub use event::{
    CommunityEvent, CommunityEventCancelledDomainEvent, CommunityEventCreatedDomainEvent,
    CommunityEventRsvpSetDomainEvent, CommunityEventState,
    CommunityEventWaitlistPromotedDomainEvent, CreateCommunityEvent, EventRsvp, EventStatus,
    RsvpStatus,
};
pub use post::{
    post_moderation_subject, CreatePost, Post, PostCreatedDomainEvent, PostDeletedDomainEvent,
    PostEditedDomainEvent, PostFlaggedDomainEvent, PostLockedDomainEvent, PostPinnedDomainEvent,
    PostState, PostUnlockedDomainEvent, PostUnpinnedDomainEvent,
};
pub use reaction::{
    reaction_id_for, Reaction, ReactionAddedDomainEvent, ReactionRemovedDomainEvent, ReactionState,
    ReactionTargetKind,
};

/// Subject type stored on [`crate::ModerationReview`] for a flagged post.
pub const MODERATION_SUBJECT_POST: &str = "community.post";
/// Subject type stored on [`crate::ModerationReview`] for a flagged comment.
pub const MODERATION_SUBJECT_COMMENT: &str = "community.comment";
