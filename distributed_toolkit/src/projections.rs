//! Domain-event projections into toolkit read models.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

use crate::agenda::{
    AgendaCancelledDomainEvent, AgendaDefinedDomainEvent, AgendaFailedDomainEvent,
    AgendaPausedDomainEvent, AgendaRanDomainEvent, AgendaRedefinedDomainEvent,
    AgendaResumedDomainEvent, AgendaState,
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
    PointsLedgerUnlockedDomainEvent, StreakActivityRecordedDomainEvent,
    StreakFreezeGrantedDomainEvent, StreakMilestoneReachedDomainEvent, StreakOpenedDomainEvent,
    StreakState,
};
use crate::moderation::{
    ModerationReviewApprovedDomainEvent, ModerationReviewEscalatedDomainEvent,
    ModerationReviewOpenedDomainEvent, ModerationReviewRejectedDomainEvent, ModerationReviewState,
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
    ToolkitAchievements, ToolkitAgendaJobs, ToolkitCommunityLeaderboards, ToolkitContacts,
    ToolkitDripCampaigns, ToolkitDripEnrollments, ToolkitFeatureFlags, ToolkitModerationReviews,
    ToolkitPointsLedgers, ToolkitReferrals, ToolkitSegments, ToolkitStreaks, ToolkitWaitlists,
    ToolkitWebhookEndpoints,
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
                PointsLedgerUnlockedDomainEvent,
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
                StreakMilestoneReachedDomainEvent,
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
        std::any::type_name::<PointsLedgerState>(),
        std::any::type_name::<AchievementState>(),
        std::any::type_name::<StreakState>(),
        std::any::type_name::<CommunityLeaderboardState>(),
        std::any::type_name::<ContactState>(),
        std::any::type_name::<SegmentState>(),
        std::any::type_name::<DripCampaignState>(),
        std::any::type_name::<DripCampaignSagaState>(),
        std::any::type_name::<ReferralState>(),
        std::any::type_name::<WaitlistState>(),
    );
}
