//! Projection descriptors and mutations for the engagement feature.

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

use crate::engagement::read_models::{
    ToolkitAchievements, ToolkitCommunityLeaderboards, ToolkitContacts, ToolkitDripCampaigns,
    ToolkitDripEnrollments, ToolkitPointsLedgers, ToolkitReferrals, ToolkitSegments,
    ToolkitStreaks, ToolkitWaitlists,
};
use crate::gamification::{
    AchievementDefinedDomainEvent, AchievementProgressRecordedDomainEvent,
    AchievementUnlockedDomainEvent, CommunityLeaderboardOpenedDomainEvent,
    CommunityLeaderboardPointsRecordedDomainEvent, CommunityLeaderboardPointsRevokedDomainEvent,
    CommunityLeaderboardRefreshedDomainEvent, PointsLedgerAwardedDomainEvent,
    PointsLedgerConfiguredDomainEvent, PointsLedgerOpenedDomainEvent,
    PointsLedgerRevokedDomainEvent, StreakActivityRecordedDomainEvent,
    StreakFreezeGrantedDomainEvent, StreakOpenedDomainEvent,
};
use crate::nurture::{
    ContactActivityRecordedDomainEvent, ContactAttributeSetDomainEvent,
    ContactConsentSetDomainEvent, ContactConvertedDomainEvent, ContactOpenedDomainEvent,
    ContactStageChangedDomainEvent, ContactTagAddedDomainEvent, ContactTagRemovedDomainEvent,
    ContactUnsubscribedDomainEvent, DripCampaignDefinedDomainEvent,
    DripCampaignSagaCancelledDomainEvent, DripCampaignSagaStartedDomainEvent,
    DripCampaignSagaStepAdvancedDomainEvent, ReferralAttributedDomainEvent,
    ReferralIssuedDomainEvent, ReferralRewardEligibleDomainEvent, SegmentDefinedDomainEvent,
    SegmentUpdatedDomainEvent, WaitlistJoinedDomainEvent, WaitlistLeftDomainEvent,
    WaitlistOpenedDomainEvent, WaitlistPriorityBumpedDomainEvent,
};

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
