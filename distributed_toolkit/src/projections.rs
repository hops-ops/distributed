//! Domain-event projections into toolkit read models.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

use crate::agenda::{
    AgendaCancelledDomainEvent, AgendaDefinedDomainEvent, AgendaFailedDomainEvent,
    AgendaPausedDomainEvent, AgendaRanDomainEvent, AgendaRedefinedDomainEvent,
    AgendaResumedDomainEvent, AgendaState,
};
use crate::billing::{
    BillingAccountCustomerLinkedDomainEvent, BillingAccountOpenedDomainEvent, BillingAccountState,
    BillingWebhookReceiptProcessedDomainEvent, BillingWebhookReceiptState,
    SubscriptionCanceledDomainEvent, SubscriptionPastDueDomainEvent,
    SubscriptionStartedDomainEvent, SubscriptionState, SubscriptionUpdatedDomainEvent,
};
use crate::community::{
    BoardArchivedDomainEvent, BoardCreatedDomainEvent, BoardPinnedDomainEvent,
    BoardPostingSetDomainEvent, BoardState, BoardUnpinnedDomainEvent,
    BoardVisibilitySetDomainEvent, CommentCreatedDomainEvent, CommentDeletedDomainEvent,
    CommentEditedDomainEvent, CommentFlaggedDomainEvent, CommentState,
    CommunityEventCancelledDomainEvent, CommunityEventCreatedDomainEvent,
    CommunityEventRsvpSetDomainEvent, CommunityEventState,
    CommunityEventWaitlistPromotedDomainEvent, PostCreatedDomainEvent, PostDeletedDomainEvent,
    PostEditedDomainEvent, PostFlaggedDomainEvent, PostLockedDomainEvent, PostPinnedDomainEvent,
    PostState, PostUnlockedDomainEvent, PostUnpinnedDomainEvent, ReactionAddedDomainEvent,
    ReactionRemovedDomainEvent, ReactionState,
};
use crate::courses::{
    CertificateIssuedDomainEvent, CertificateRevokedDomainEvent, CertificateState,
    CourseArchivedDomainEvent, CourseCreatedDomainEvent, CourseModulesSetDomainEvent,
    CoursePublishedDomainEvent, CourseState, EnrollmentCompletedDomainEvent,
    EnrollmentCreatedDomainEvent, EnrollmentProgressSyncedDomainEvent, EnrollmentState,
    EnrollmentWithdrawnDomainEvent, LessonProgressCompletedDomainEvent,
    LessonProgressQuizRecordedDomainEvent, LessonProgressStartedDomainEvent, LessonProgressState,
};
use crate::entitlements::{
    FeatureFlagCreatedDomainEvent, FeatureFlagEnabledSetDomainEvent,
    FeatureFlagRolloutSetDomainEvent, FeatureFlagState,
};
use crate::gamification::{
    AchievementDefinedDomainEvent, AchievementProgressRecordedDomainEvent, AchievementState,
    AchievementUnlockedDomainEvent, CommunityLeaderboardOpenedDomainEvent,
    CommunityLeaderboardPointsRecordedDomainEvent, CommunityLeaderboardPointsRevokedDomainEvent,
    CommunityLeaderboardRefreshedDomainEvent, CommunityLeaderboardState,
    PointsLedgerAwardedDomainEvent, PointsLedgerConfiguredDomainEvent,
    PointsLedgerOpenedDomainEvent, PointsLedgerRevokedDomainEvent, PointsLedgerState,
    StreakActivityRecordedDomainEvent, StreakFreezeGrantedDomainEvent, StreakOpenedDomainEvent,
    StreakState,
};
use crate::moderation::{
    ModerationReviewApprovedDomainEvent, ModerationReviewEscalatedDomainEvent,
    ModerationReviewOpenedDomainEvent, ModerationReviewRejectedDomainEvent, ModerationReviewState,
};
use crate::notifications::{
    NotificationDeliveredDomainEvent, NotificationFailedDomainEvent,
    NotificationPreferenceSetDomainEvent, NotificationPreferenceState,
    NotificationQueuedDomainEvent, NotificationReadDomainEvent, NotificationSentDomainEvent,
    NotificationState,
};
use crate::nurture::{
    ContactActivityRecordedDomainEvent, ContactAttributeSetDomainEvent,
    ContactConsentSetDomainEvent, ContactConvertedDomainEvent, ContactOpenedDomainEvent,
    ContactStageChangedDomainEvent, ContactState, ContactTagAddedDomainEvent,
    ContactTagRemovedDomainEvent, ContactUnsubscribedDomainEvent, DripCampaignDefinedDomainEvent,
    DripCampaignSagaCancelledDomainEvent, DripCampaignSagaStartedDomainEvent,
    DripCampaignSagaState, DripCampaignSagaStepAdvancedDomainEvent, DripCampaignState,
    ReferralAttributedDomainEvent, ReferralIssuedDomainEvent, ReferralRewardEligibleDomainEvent,
    ReferralState, SegmentDefinedDomainEvent, SegmentState, SegmentUpdatedDomainEvent,
    WaitlistJoinedDomainEvent, WaitlistLeftDomainEvent, WaitlistOpenedDomainEvent,
    WaitlistPriorityBumpedDomainEvent, WaitlistState,
};
use crate::read_models::{
    ToolkitAchievements, ToolkitAgendaJobs, ToolkitBillingAccounts, ToolkitBillingWebhookReceipts,
    ToolkitBoards, ToolkitCertificates, ToolkitComments, ToolkitCommunityEvents,
    ToolkitCommunityLeaderboards, ToolkitContacts, ToolkitCourses, ToolkitDripCampaigns,
    ToolkitDripEnrollments, ToolkitEnrollments, ToolkitFeatureFlags, ToolkitLessonProgress,
    ToolkitModerationReviews, ToolkitNotificationPreferences, ToolkitNotifications,
    ToolkitPointsLedgers, ToolkitPosts, ToolkitReactions, ToolkitReferrals, ToolkitSegments,
    ToolkitStreaks, ToolkitSubscriptions, ToolkitWaitlists, ToolkitWebhookEndpoints,
};
use crate::webhooks::{
    WebhookEndpointEnabledSetDomainEvent, WebhookEndpointRegisteredDomainEvent,
    WebhookEndpointState,
};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

save_mutation!(
    SaveFeatureFlag,
    "src/mutations/save_feature_flag.mutation.graphql"
);
save_mutation!(
    SaveWebhookEndpoint,
    "src/mutations/save_webhook_endpoint.mutation.graphql"
);
save_mutation!(
    SaveModerationReview,
    "src/mutations/save_moderation_review.mutation.graphql"
);
save_mutation!(
    SaveAgendaJob,
    "src/mutations/save_agenda_job.mutation.graphql"
);
save_mutation!(
    SaveNotification,
    "src/mutations/save_notification.mutation.graphql"
);
save_mutation!(
    SaveNotificationPreference,
    "src/mutations/save_notification_preference.mutation.graphql"
);
save_mutation!(
    SaveBillingAccount,
    "src/mutations/save_billing_account.mutation.graphql"
);
save_mutation!(
    SaveSubscription,
    "src/mutations/save_subscription.mutation.graphql"
);
save_mutation!(
    SaveBillingWebhookReceipt,
    "src/mutations/save_billing_webhook_receipt.mutation.graphql"
);

save_mutation!(SaveBoard, "src/mutations/save_board.mutation.graphql");
save_mutation!(SavePost, "src/mutations/save_post.mutation.graphql");
save_mutation!(SaveComment, "src/mutations/save_comment.mutation.graphql");
save_mutation!(SaveReaction, "src/mutations/save_reaction.mutation.graphql");
save_mutation!(
    SaveCommunityEvent,
    "src/mutations/save_community_event.mutation.graphql"
);
save_mutation!(SaveCourse, "src/mutations/save_course.mutation.graphql");
save_mutation!(
    SaveEnrollment,
    "src/mutations/save_enrollment.mutation.graphql"
);
save_mutation!(
    SaveLessonProgress,
    "src/mutations/save_lesson_progress.mutation.graphql"
);
save_mutation!(
    SaveCertificate,
    "src/mutations/save_certificate.mutation.graphql"
);

save_mutation!(
    SavePointsLedger,
    "src/mutations/save_points_ledger.mutation.graphql"
);

save_mutation!(
    SaveAchievement,
    "src/mutations/save_achievement.mutation.graphql"
);

save_mutation!(SaveStreak, "src/mutations/save_streak.mutation.graphql");

save_mutation!(
    SaveCommunityLeaderboard,
    "src/mutations/save_community_leaderboard.mutation.graphql"
);

save_mutation!(SaveContact, "src/mutations/save_contact.mutation.graphql");

save_mutation!(SaveSegment, "src/mutations/save_segment.mutation.graphql");

save_mutation!(
    SaveDripCampaign,
    "src/mutations/save_drip_campaign.mutation.graphql"
);

save_mutation!(
    SaveDripEnrollment,
    "src/mutations/save_drip_enrollment.mutation.graphql"
);

save_mutation!(SaveReferral, "src/mutations/save_referral.mutation.graphql");

save_mutation!(SaveWaitlist, "src/mutations/save_waitlist.mutation.graphql");

distributed::projection! {
    pub const FEATURE_FLAGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_feature_flags",
        version: 1,
        model: ToolkitFeatureFlags,
        source: aggregate_snapshot,
        on {
            events: [
                FeatureFlagCreatedDomainEvent,
                FeatureFlagEnabledSetDomainEvent,
                FeatureFlagRolloutSetDomainEvent,
            ],
            mutation: SaveFeatureFlag,
            input: { flag: body },
        },
    };
}

distributed::projection! {
    pub const WEBHOOK_ENDPOINTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_webhook_endpoints",
        version: 1,
        model: ToolkitWebhookEndpoints,
        source: aggregate_snapshot,
        on {
            events: [
                WebhookEndpointRegisteredDomainEvent,
                WebhookEndpointEnabledSetDomainEvent,
            ],
            mutation: SaveWebhookEndpoint,
            input: { endpoint: body },
        },
    };
}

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
    pub const AGENDA_JOBS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_agenda_jobs",
        version: 1,
        model: ToolkitAgendaJobs,
        source: aggregate_snapshot,
        on {
            events: [
                AgendaDefinedDomainEvent,
                AgendaRedefinedDomainEvent,
                AgendaPausedDomainEvent,
                AgendaResumedDomainEvent,
                AgendaCancelledDomainEvent,
                AgendaRanDomainEvent,
                AgendaFailedDomainEvent,
            ],
            mutation: SaveAgendaJob,
            input: { job: body },
        },
    };
}

distributed::projection! {
    pub const NOTIFICATIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_notifications",
        version: 1,
        model: ToolkitNotifications,
        source: aggregate_snapshot,
        on {
            events: [
                NotificationQueuedDomainEvent,
                NotificationSentDomainEvent,
                NotificationDeliveredDomainEvent,
                NotificationFailedDomainEvent,
                NotificationReadDomainEvent,
            ],
            mutation: SaveNotification,
            input: { notification: body },
        },
    };
}

distributed::projection! {
    pub const NOTIFICATION_PREFERENCES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_notification_preferences",
        version: 1,
        model: ToolkitNotificationPreferences,
        source: aggregate_snapshot,
        on {
            events: [NotificationPreferenceSetDomainEvent],
            mutation: SaveNotificationPreference,
            input: { preference: body },
        },
    };
}

distributed::projection! {
    pub const BILLING_ACCOUNTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_billing_accounts",
        version: 1,
        model: ToolkitBillingAccounts,
        source: aggregate_snapshot,
        on {
            events: [
                BillingAccountOpenedDomainEvent,
                BillingAccountCustomerLinkedDomainEvent,
            ],
            mutation: SaveBillingAccount,
            input: { account: body },
        },
    };
}

distributed::projection! {
    pub const SUBSCRIPTIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_subscriptions",
        version: 1,
        model: ToolkitSubscriptions,
        source: aggregate_snapshot,
        on {
            events: [
                SubscriptionStartedDomainEvent,
                SubscriptionUpdatedDomainEvent,
                SubscriptionPastDueDomainEvent,
                SubscriptionCanceledDomainEvent,
            ],
            mutation: SaveSubscription,
            input: { subscription: body },
        },
    };
}

distributed::projection! {
    pub const BILLING_WEBHOOK_RECEIPTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_billing_webhook_receipts",
        version: 1,
        model: ToolkitBillingWebhookReceipts,
        source: aggregate_snapshot,
        on {
            events: [BillingWebhookReceiptProcessedDomainEvent],
            mutation: SaveBillingWebhookReceipt,
            input: { receipt: body },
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

distributed::projection! {
    pub const COURSES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_courses",
        version: 1,
        model: ToolkitCourses,
        source: aggregate_snapshot,
        on {
            events: [
                CourseCreatedDomainEvent,
                CourseModulesSetDomainEvent,
                CoursePublishedDomainEvent,
                CourseArchivedDomainEvent,
            ],
            mutation: SaveCourse,
            input: { course: body },
        },
    };
}

distributed::projection! {
    pub const ENROLLMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_enrollments",
        version: 1,
        model: ToolkitEnrollments,
        source: aggregate_snapshot,
        on {
            events: [
                EnrollmentCreatedDomainEvent,
                EnrollmentProgressSyncedDomainEvent,
                EnrollmentCompletedDomainEvent,
                EnrollmentWithdrawnDomainEvent,
            ],
            mutation: SaveEnrollment,
            input: { enrollment: body },
        },
    };
}

distributed::projection! {
    pub const LESSON_PROGRESS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_lesson_progress",
        version: 1,
        model: ToolkitLessonProgress,
        source: aggregate_snapshot,
        on {
            events: [
                LessonProgressStartedDomainEvent,
                LessonProgressCompletedDomainEvent,
                LessonProgressQuizRecordedDomainEvent,
            ],
            mutation: SaveLessonProgress,
            input: { progress: body },
        },
    };
}

distributed::projection! {
    pub const CERTIFICATES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_certificates",
        version: 1,
        model: ToolkitCertificates,
        source: aggregate_snapshot,
        on {
            events: [
                CertificateIssuedDomainEvent,
                CertificateRevokedDomainEvent,
            ],
            mutation: SaveCertificate,
            input: { certificate: body },
        },
    };
}

distributed::projection! {
    pub const POINTS_LEDGERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_points_ledgers",
        version: 1,
        model: ToolkitPointsLedgers,
        source: aggregate_snapshot,
        on {
            events: [
                PointsLedgerOpenedDomainEvent,
                PointsLedgerConfiguredDomainEvent,
                PointsLedgerAwardedDomainEvent,
                PointsLedgerRevokedDomainEvent,
            ],
            mutation: SavePointsLedger,
            input: { ledger: body },
        },
    };
}

distributed::projection! {
    pub const ACHIEVEMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_achievements",
        version: 1,
        model: ToolkitAchievements,
        source: aggregate_snapshot,
        on {
            events: [
                AchievementDefinedDomainEvent,
                AchievementProgressRecordedDomainEvent,
                AchievementUnlockedDomainEvent,
            ],
            mutation: SaveAchievement,
            input: { achievement: body },
        },
    };
}

distributed::projection! {
    pub const STREAKS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_streaks",
        version: 1,
        model: ToolkitStreaks,
        source: aggregate_snapshot,
        on {
            events: [
                StreakOpenedDomainEvent,
                StreakFreezeGrantedDomainEvent,
                StreakActivityRecordedDomainEvent,
            ],
            mutation: SaveStreak,
            input: { streak: body },
        },
    };
}

distributed::projection! {
    pub const COMMUNITY_LEADERBOARDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_community_leaderboards",
        version: 1,
        model: ToolkitCommunityLeaderboards,
        source: aggregate_snapshot,
        on {
            events: [
                CommunityLeaderboardOpenedDomainEvent,
                CommunityLeaderboardPointsRecordedDomainEvent,
                CommunityLeaderboardPointsRevokedDomainEvent,
                CommunityLeaderboardRefreshedDomainEvent,
            ],
            mutation: SaveCommunityLeaderboard,
            input: { leaderboard: body },
        },
    };
}

distributed::projection! {
    pub const CONTACTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_contacts",
        version: 1,
        model: ToolkitContacts,
        source: aggregate_snapshot,
        on {
            events: [
                ContactOpenedDomainEvent,
                ContactStageChangedDomainEvent,
                ContactTagAddedDomainEvent,
                ContactTagRemovedDomainEvent,
                ContactAttributeSetDomainEvent,
                ContactConsentSetDomainEvent,
                ContactUnsubscribedDomainEvent,
                ContactActivityRecordedDomainEvent,
                ContactConvertedDomainEvent,
            ],
            mutation: SaveContact,
            input: { contact: body },
        },
    };
}

distributed::projection! {
    pub const SEGMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_segments",
        version: 1,
        model: ToolkitSegments,
        source: aggregate_snapshot,
        on {
            events: [SegmentDefinedDomainEvent, SegmentUpdatedDomainEvent],
            mutation: SaveSegment,
            input: { segment: body },
        },
    };
}

distributed::projection! {
    pub const DRIP_CAMPAIGNS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_drip_campaigns",
        version: 1,
        model: ToolkitDripCampaigns,
        source: aggregate_snapshot,
        on {
            events: [DripCampaignDefinedDomainEvent],
            mutation: SaveDripCampaign,
            input: { campaign: body },
        },
    };
}

distributed::projection! {
    pub const DRIP_ENROLLMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_drip_enrollments",
        version: 1,
        model: ToolkitDripEnrollments,
        source: aggregate_snapshot,
        on {
            events: [
                DripCampaignSagaStartedDomainEvent,
                DripCampaignSagaStepAdvancedDomainEvent,
                DripCampaignSagaCancelledDomainEvent,
            ],
            mutation: SaveDripEnrollment,
            input: { enrollment: body },
        },
    };
}

distributed::projection! {
    pub const REFERRALS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_referrals",
        version: 1,
        model: ToolkitReferrals,
        source: aggregate_snapshot,
        on {
            events: [
                ReferralIssuedDomainEvent,
                ReferralAttributedDomainEvent,
                ReferralRewardEligibleDomainEvent,
            ],
            mutation: SaveReferral,
            input: { referral: body },
        },
    };
}

distributed::projection! {
    pub const WAITLISTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_waitlists",
        version: 1,
        model: ToolkitWaitlists,
        source: aggregate_snapshot,
        on {
            events: [
                WaitlistOpenedDomainEvent,
                WaitlistJoinedDomainEvent,
                WaitlistPriorityBumpedDomainEvent,
                WaitlistLeftDomainEvent,
            ],
            mutation: SaveWaitlist,
            input: { waitlist: body },
        },
    };
}

#[allow(dead_code)]
fn _state_types() {
    let _ = (
        std::any::type_name::<FeatureFlagState>(),
        std::any::type_name::<WebhookEndpointState>(),
        std::any::type_name::<ModerationReviewState>(),
        std::any::type_name::<AgendaState>(),
        std::any::type_name::<NotificationState>(),
        std::any::type_name::<NotificationPreferenceState>(),
        std::any::type_name::<BillingAccountState>(),
        std::any::type_name::<SubscriptionState>(),
        std::any::type_name::<BillingWebhookReceiptState>(),
        std::any::type_name::<BoardState>(),
        std::any::type_name::<PostState>(),
        std::any::type_name::<CommentState>(),
        std::any::type_name::<ReactionState>(),
        std::any::type_name::<CommunityEventState>(),
        std::any::type_name::<CourseState>(),
        std::any::type_name::<EnrollmentState>(),
        std::any::type_name::<LessonProgressState>(),
        std::any::type_name::<CertificateState>(),
        std::any::type_name::<WaitlistState>(),
        std::any::type_name::<ReferralState>(),
        std::any::type_name::<DripCampaignSagaState>(),
        std::any::type_name::<DripCampaignState>(),
        std::any::type_name::<SegmentState>(),
        std::any::type_name::<ContactState>(),
        std::any::type_name::<CommunityLeaderboardState>(),
        std::any::type_name::<StreakState>(),
        std::any::type_name::<AchievementState>(),
        std::any::type_name::<PointsLedgerState>(),
    );
}
