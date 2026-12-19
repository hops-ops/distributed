//! Projection descriptors and mutations for the community feature.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

use crate::community::read_models::{
    ToolkitBoards, ToolkitComments, ToolkitCommunityEvents, ToolkitModerationReviews, ToolkitPosts,
    ToolkitReactions,
};
use crate::community::{
    BoardArchivedDomainEvent, BoardCreatedDomainEvent, BoardPinnedDomainEvent,
    BoardPostingSetDomainEvent, BoardUnpinnedDomainEvent, BoardVisibilitySetDomainEvent,
    CommentCreatedDomainEvent, CommentDeletedDomainEvent, CommentEditedDomainEvent,
    CommentFlaggedDomainEvent, CommunityEventCancelledDomainEvent,
    CommunityEventCreatedDomainEvent, CommunityEventRsvpSetDomainEvent,
    CommunityEventWaitlistPromotedDomainEvent, PostCreatedDomainEvent, PostDeletedDomainEvent,
    PostEditedDomainEvent, PostFlaggedDomainEvent, PostLockedDomainEvent, PostPinnedDomainEvent,
    PostUnlockedDomainEvent, PostUnpinnedDomainEvent, ReactionAddedDomainEvent,
    ReactionRemovedDomainEvent,
};
use crate::moderation::{
    ModerationReviewApprovedDomainEvent, ModerationReviewEscalatedDomainEvent,
    ModerationReviewOpenedDomainEvent, ModerationReviewRejectedDomainEvent,
};

save_mutation!(
    SaveModerationReview,
    "src/mutations/save_moderation_review.mutation.graphql"
);
save_mutation!(SaveBoard, "src/mutations/save_board.mutation.graphql");
save_mutation!(SavePost, "src/mutations/save_post.mutation.graphql");
save_mutation!(SaveComment, "src/mutations/save_comment.mutation.graphql");
save_mutation!(SaveReaction, "src/mutations/save_reaction.mutation.graphql");
save_mutation!(
    SaveCommunityEvent,
    "src/mutations/save_community_event.mutation.graphql"
);

distributed::projection! {
    pub const MODERATION_REVIEWS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_moderation_reviews",
        version: 1,
        model: ToolkitModerationReviews,
        source: aggregate_snapshot,
        on {
            events: [
                ModerationReviewOpenedDomainEvent,
                ModerationReviewApprovedDomainEvent,
                ModerationReviewRejectedDomainEvent,
                ModerationReviewEscalatedDomainEvent,
            ],
            mutation: SaveModerationReview,
            input: { review: body },
        },
    };
}

distributed::projection! {
    pub const BOARDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_boards",
        version: 1,
        model: ToolkitBoards,
        source: aggregate_snapshot,
        on {
            events: [
                BoardCreatedDomainEvent,
                BoardVisibilitySetDomainEvent,
                BoardPostingSetDomainEvent,
                BoardPinnedDomainEvent,
                BoardUnpinnedDomainEvent,
                BoardArchivedDomainEvent,
            ],
            mutation: SaveBoard,
            input: { board: body },
        },
    };
}

distributed::projection! {
    pub const POSTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_posts",
        version: 1,
        model: ToolkitPosts,
        source: aggregate_snapshot,
        on {
            events: [
                PostCreatedDomainEvent,
                PostEditedDomainEvent,
                PostDeletedDomainEvent,
                PostPinnedDomainEvent,
                PostUnpinnedDomainEvent,
                PostLockedDomainEvent,
                PostUnlockedDomainEvent,
                PostFlaggedDomainEvent,
            ],
            mutation: SavePost,
            input: { post: body },
        },
    };
}

distributed::projection! {
    pub const COMMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_comments",
        version: 1,
        model: ToolkitComments,
        source: aggregate_snapshot,
        on {
            events: [
                CommentCreatedDomainEvent,
                CommentEditedDomainEvent,
                CommentDeletedDomainEvent,
                CommentFlaggedDomainEvent,
            ],
            mutation: SaveComment,
            input: { comment: body },
        },
    };
}

distributed::projection! {
    pub const REACTIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_reactions",
        version: 1,
        model: ToolkitReactions,
        source: aggregate_snapshot,
        on {
            events: [ReactionAddedDomainEvent, ReactionRemovedDomainEvent],
            mutation: SaveReaction,
            input: { reaction: body },
        },
    };
}

distributed::projection! {
    pub const COMMUNITY_EVENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_community_events",
        version: 1,
        model: ToolkitCommunityEvents,
        source: aggregate_snapshot,
        on {
            events: [
                CommunityEventCreatedDomainEvent,
                CommunityEventRsvpSetDomainEvent,
                CommunityEventWaitlistPromotedDomainEvent,
                CommunityEventCancelledDomainEvent,
            ],
            mutation: SaveCommunityEvent,
            input: { event: body },
        },
    };
}
