//! GraphQL read-model views of the toolkit aggregates.
//!
//! Each domain event carries the aggregate's whole post-transition state, so
//! a row is an upsert fenced on the cell's aggregate sequence
//! (`source: aggregate_snapshot`). Mount [`projectors`] on a consumer
//! service fed by the bus the cells' outbox reaches.

#![allow(missing_docs)]

use distributed::graphql::claim;
use distributed::graphql::col;
use distributed::graphql::read;
use distributed::graphql::AuthorizedReadModel;
use distributed::graphql::ModelPermissions;
use distributed::graphql::SurfaceProjector;
use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};
use distributed::projection::LocalProjectionMounts;
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::table::ReadModelCatalog;
use serde::{Deserialize, Serialize};

use crate::communication::{
    CommunicationPreferencesBlockedDomainEvent,
    CommunicationPreferencesChatSettingsChangedDomainEvent,
    CommunicationPreferencesInitializedDomainEvent, CommunicationPreferencesMutedDomainEvent,
    CommunicationPreferencesUnblockedDomainEvent, CommunicationPreferencesUnmutedDomainEvent,
};
use crate::content_release::ContentReleasePromotedDomainEvent;
use crate::content_review::{
    ContentReviewApprovedDomainEvent, ContentReviewRejectedDomainEvent,
    ContentReviewSubmittedDomainEvent,
};
use crate::guild::{
    GuildCreatedDomainEvent, GuildDisbandedDomainEvent, GuildInviteAcceptedDomainEvent,
    GuildInviteDeclinedDomainEvent, GuildInvitedDomainEvent, GuildKickedDomainEvent,
    GuildLeftDomainEvent, GuildRoleChangedDomainEvent,
};
use crate::leaderboard::board::{
    LeaderboardFrozenDomainEvent, LeaderboardOpenedDomainEvent,
    LeaderboardScoreSubmittedDomainEvent,
};
use crate::leaderboard::season_rollover::{
    SeasonRolloverClosedDomainEvent, SeasonRolloverConfiguredDomainEvent,
};
use crate::party::{
    PartyCreatedDomainEvent, PartyDisbandedDomainEvent, PartyInviteAcceptedDomainEvent,
    PartyInviteDeclinedDomainEvent, PartyInviteRevokedDomainEvent, PartyInvitedDomainEvent,
    PartyKickedDomainEvent, PartyLeaderLeftDomainEvent, PartyLeaderTransferredDomainEvent,
    PartyLeftDomainEvent, PartyReadyChangedDomainEvent,
};
use crate::play_session::{
    PlaySessionDisconnectedDomainEvent, PlaySessionHeartbeatDomainEvent,
    PlaySessionLoggedInDomainEvent,
};
use crate::player_profile::{
    PlayerProfileEntitlementGrantedDomainEvent, PlayerProfileEntitlementRevokedDomainEvent,
    PlayerProfileHandleChangedDomainEvent, PlayerProfileMetadataRemovedDomainEvent,
    PlayerProfileMetadataSetDomainEvent, PlayerProfileRegisteredDomainEvent,
    PlayerProfileRenamedDomainEvent,
};
use crate::progression::achievement::{
    AchievementClaimedDomainEvent, AchievementInitializedDomainEvent,
    AchievementProgressedDomainEvent,
};
use crate::progression::quest_tracker::{
    QuestTrackerAbandonedDomainEvent, QuestTrackerAcceptedDomainEvent,
    QuestTrackerAdvancedDomainEvent, QuestTrackerCompletedDomainEvent,
    QuestTrackerInitializedDomainEvent, QuestTrackerResetDomainEvent,
};
use crate::progression::season_pass::{
    SeasonPassOpenedDomainEvent, SeasonPassPremiumUnlockedDomainEvent,
    SeasonPassRewardClaimedDomainEvent, SeasonPassXpGrantedDomainEvent,
};
use crate::progression::track::{
    ProgressionLeveledUpDomainEvent, ProgressionOpenedDomainEvent, ProgressionXpGrantedDomainEvent,
};
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};
use crate::sanctions::player_report::{
    PlayerReportResolvedDomainEvent, PlayerReportSubmittedDomainEvent,
};
use crate::sanctions::sanction::{
    SanctionAppealedDomainEvent, SanctionAppliedDomainEvent, SanctionExpiredDomainEvent,
    SanctionInitializedDomainEvent, SanctionRevokedDomainEvent,
};
use crate::social::player_mail::{
    PlayerMailAttachmentsClaimedDomainEvent, PlayerMailDeletedDomainEvent,
    PlayerMailDeliveredDomainEvent, PlayerMailExpiredDomainEvent, PlayerMailInitializedDomainEvent,
    PlayerMailReadDomainEvent,
};
use crate::social::relationship::{
    RelationshipBlockedDomainEvent, RelationshipFriendRecordedDomainEvent,
    RelationshipFriendRemovedDomainEvent, RelationshipFriendRequestAcceptedDomainEvent,
    RelationshipFriendRequestDeclinedDomainEvent, RelationshipFriendRequestReceivedDomainEvent,
    RelationshipFriendRequestSentDomainEvent, RelationshipInitializedDomainEvent,
    RelationshipMutedDomainEvent, RelationshipOutgoingCancelledDomainEvent,
    RelationshipPeerClearedDomainEvent, RelationshipUnblockedDomainEvent,
    RelationshipUnmutedDomainEvent,
};

/// Application of the read model (catalog and projector owner).
pub const APPLICATION: &str = "game-toolkit";

/// One `player_profiles` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_profiles")]
pub struct PlayerProfiles {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Display name.
    pub display_name: String,
    /// Handle.
    pub handle: String,
    /// Entitlements and badges.
    pub entitlements: Vec<String>,
    /// Metadata JSON object.
    pub metadata_json: String,
}

/// One `play_sessions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("play_sessions")]
pub struct PlaySessions {
    /// Session id.
    #[id("session_id")]
    pub session_id: String,
    /// Owning player.
    pub player_id: String,
    /// `connected` or `disconnected`.
    pub status: String,
    /// Login time (Unix ms).
    pub started_at_ms: i64,
    /// Last heartbeat (Unix ms).
    pub last_heartbeat_ms: i64,
    /// Disconnect time, or 0.
    pub ended_at_ms: i64,
}

/// One `communication_preferences` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("communication_preferences")]
pub struct CommunicationPreferences {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Muted players.
    pub muted: Vec<String>,
    /// Blocked players.
    pub blocked: Vec<String>,
    /// Whispers accepted.
    pub allow_whispers: bool,
    /// Party chat accepted.
    pub allow_party_chat: bool,
    /// Guild chat accepted.
    pub allow_guild_chat: bool,
}

/// One `guilds` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("guilds")]
pub struct Guilds {
    /// Guild id.
    #[id("guild_id")]
    pub guild_id: String,
    /// Display name.
    pub name: String,
    /// `active` or `disbanded`.
    pub status: String,
    /// Leader.
    pub leader_id: String,
    /// Members.
    pub member_ids: Vec<String>,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// Member count.
    pub member_count: i64,
}

/// One `parties` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("parties")]
pub struct Parties {
    /// Party id.
    #[id("party_id")]
    pub party_id: String,
    /// `active` or `disbanded`.
    pub status: String,
    /// Leader.
    pub leader_id: String,
    /// Members.
    pub member_ids: Vec<String>,
    /// Ready members.
    pub ready_ids: Vec<String>,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// Member count.
    pub member_count: i64,
    /// Every member is ready.
    pub all_ready: bool,
}

/// One `content_reviews` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("content_reviews")]
pub struct ContentReviews {
    /// Review id.
    #[id("review_id")]
    pub review_id: String,
    /// Content id.
    pub content_id: String,
    /// Submitter.
    pub submitter_id: String,
    /// `pending`, `approved`, or `rejected`.
    pub status: String,
    /// Last reason.
    pub reason: String,
    /// Audit-trail length.
    pub trail_len: i64,
    /// Last actor.
    pub last_actor_id: String,
}

/// One `content_releases` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("content_releases")]
pub struct ContentReleases {
    /// Channel.
    #[id("channel")]
    pub channel: String,
    /// Live version.
    pub version: String,
    /// Previous version.
    pub previous_version: String,
    /// Notes.
    pub notes: String,
    /// Who promoted it.
    pub promoted_by: String,
    /// When (Unix ms).
    pub promoted_at_ms: i64,
    /// Promotion count.
    pub promotions: i64,
}

impl AuthorizedReadModel for PlayerProfiles {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for PlaySessions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for CommunicationPreferences {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for Guilds {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Parties {
    /// Parties are private groups. Players may list discovery fields only;
    /// roster, pending invites, and ready state stay off the public surface.
    /// Moderators and admins see the full row.
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                PLAYER_ROLE,
                read().columns(["party_id", "status", "leader_id", "member_count"]),
            )
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for ContentReviews {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for ContentReleases {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

/// One `relationships` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("relationships")]
pub struct Relationships {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Friends.
    pub friends: Vec<String>,
    /// Incoming requests.
    pub incoming: Vec<String>,
    /// Outgoing requests.
    pub outgoing: Vec<String>,
    /// Blocked players.
    pub blocked: Vec<String>,
    /// Muted players.
    pub muted: Vec<String>,
}

/// One `player_mail` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_mail")]
pub struct PlayerMail {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Message count.
    pub message_count: i64,
    /// Unread count.
    pub unread_count: i64,
    /// Unclaimed attachment count.
    pub unclaimed_count: i64,
    /// Inbox JSON.
    pub messages_json: String,
    /// Last claimed mail id.
    pub last_claimed_mail_id: String,
    /// Last claim grants JSON.
    pub last_claim_grants_json: String,
}

/// One `progressions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("progressions")]
pub struct Progressions {
    /// Track id.
    #[id("progression_id")]
    pub progression_id: String,
    /// Player.
    pub player_id: String,
    /// Track name.
    pub track: String,
    /// Total XP.
    pub xp: i64,
    /// Level.
    pub level: i64,
    /// Last grant amount.
    pub last_grant_xp: i64,
    /// Levels gained by the last grant.
    pub last_levels_gained: i64,
    /// Last update.
    pub updated_at_ms: i64,
}

/// One `quest_trackers` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("quest_trackers")]
pub struct QuestTrackers {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Active quests.
    pub active_ids: Vec<String>,
    /// Completed quests.
    pub complete_ids: Vec<String>,
    /// Quest log JSON.
    pub quests_json: String,
}

/// One `season_passes` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("season_passes")]
pub struct SeasonPasses {
    /// Pass id.
    #[id("pass_id")]
    pub pass_id: String,
    /// Player.
    pub player_id: String,
    /// Season.
    pub season_id: String,
    /// Season XP.
    pub xp: i64,
    /// Highest unlocked tier.
    pub unlocked_tier: i64,
    /// Premium unlocked.
    pub premium: bool,
    /// Claimed free tiers.
    pub claimed_free: Vec<i64>,
    /// Claimed premium tiers.
    pub claimed_premium: Vec<i64>,
    /// Last claimed reward.
    pub last_claim_reward: String,
}

/// One `achievements` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("achievements")]
pub struct Achievements {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Unlocked ids.
    pub unlocked_ids: Vec<String>,
    /// Claimed ids.
    pub claimed_ids: Vec<String>,
    /// Progress JSON.
    pub entries_json: String,
    /// Last claimed reward.
    pub last_claim_reward: String,
}

/// One `leaderboards` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("leaderboards")]
pub struct Leaderboards {
    /// Board id.
    #[id("board_id")]
    pub board_id: String,
    /// Sort order.
    pub sort_order: String,
    /// Score policy.
    pub score_policy: String,
    /// Scope kind.
    pub scope: String,
    /// Scope qualifier.
    pub scope_id: String,
    /// Frozen.
    pub frozen: bool,
    /// Entry count.
    pub entry_count: i64,
    /// Ranked entries JSON.
    pub entries_json: String,
}

/// One `season_rollovers` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("season_rollovers")]
pub struct SeasonRollovers {
    /// Season id.
    #[id("season_id")]
    pub season_id: String,
    /// Board id.
    pub board_id: String,
    /// `open` or `closed`.
    pub status: String,
    /// Snapshot JSON.
    pub snapshot_json: String,
    /// Reward intents JSON.
    pub rewards_json: String,
    /// Close time.
    pub closed_at_ms: i64,
}

/// One `player_reports` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("player_reports")]
pub struct PlayerReports {
    /// Report id.
    #[id("report_id")]
    pub report_id: String,
    /// Reporter.
    pub reporter_id: String,
    /// Subject.
    pub subject_id: String,
    /// Category.
    pub category: String,
    /// Dedup key.
    pub dedup_key: String,
    /// Status.
    pub status: String,
    /// Evidence JSON.
    pub evidence_json: String,
    /// Resolution.
    pub resolution: String,
    /// Resolver.
    pub resolver_id: String,
}

/// One `sanctions` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("sanctions")]
pub struct Sanctions {
    /// Principal.
    #[id("player_id")]
    pub player_id: String,
    /// Active kinds.
    pub active_kinds: Vec<String>,
    /// Mute active.
    pub muted: bool,
    /// Queue cooldown active.
    pub queue_cooldown: bool,
    /// Ban active.
    pub banned: bool,
    /// Records JSON.
    pub records_json: String,
    /// Trail length.
    pub trail_len: i64,
}

impl AuthorizedReadModel for Relationships {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for PlayerMail {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for Progressions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for QuestTrackers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for SeasonPasses {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Achievements {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            PLAYER_ROLE,
            read()
                .all_columns()
                .rows(col("player_id").eq(claim("x-user-id"))),
        )
    }
}

impl AuthorizedReadModel for Leaderboards {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for SeasonRollovers {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for PlayerReports {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Sanctions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                PLAYER_ROLE,
                read()
                    .all_columns()
                    .rows(col("player_id").eq(claim("x-user-id"))),
            )
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

/// Upsert a [`PlayerProfiles`] row.
#[allow(non_snake_case)]
pub fn SavePlayerProfile() -> Mutation<()> {
    mutation_file!("src/mutations/save_player_profile.mutation.graphql")
}

/// Upsert a [`PlaySessions`] row.
#[allow(non_snake_case)]
pub fn SavePlaySession() -> Mutation<()> {
    mutation_file!("src/mutations/save_play_session.mutation.graphql")
}

/// Upsert a [`CommunicationPreferences`] row.
#[allow(non_snake_case)]
pub fn SaveCommunicationPreferences() -> Mutation<()> {
    mutation_file!("src/mutations/save_communication_preferences.mutation.graphql")
}

/// Upsert a [`Guilds`] row.
#[allow(non_snake_case)]
pub fn SaveGuild() -> Mutation<()> {
    mutation_file!("src/mutations/save_guild.mutation.graphql")
}

/// Upsert a [`Parties`] row.
#[allow(non_snake_case)]
pub fn SaveParty() -> Mutation<()> {
    mutation_file!("src/mutations/save_party.mutation.graphql")
}

/// Upsert a [`ContentReviews`] row.
#[allow(non_snake_case)]
pub fn SaveContentReview() -> Mutation<()> {
    mutation_file!("src/mutations/save_content_review.mutation.graphql")
}

/// Upsert a [`ContentReleases`] row.
#[allow(non_snake_case)]
pub fn SaveContentRelease() -> Mutation<()> {
    mutation_file!("src/mutations/save_content_release.mutation.graphql")
}

/// Upsert a [`Relationships`] row.
#[allow(non_snake_case)]
pub fn SaveRelationship() -> Mutation<()> {
    mutation_file!("src/mutations/save_relationship.mutation.graphql")
}

/// Upsert a [`PlayerMail`] row.
#[allow(non_snake_case)]
pub fn SavePlayerMail() -> Mutation<()> {
    mutation_file!("src/mutations/save_player_mail.mutation.graphql")
}

/// Upsert a [`Progressions`] row.
#[allow(non_snake_case)]
pub fn SaveProgression() -> Mutation<()> {
    mutation_file!("src/mutations/save_progression.mutation.graphql")
}

/// Upsert a [`QuestTrackers`] row.
#[allow(non_snake_case)]
pub fn SaveQuestTracker() -> Mutation<()> {
    mutation_file!("src/mutations/save_quest_tracker.mutation.graphql")
}

/// Upsert a [`SeasonPasses`] row.
#[allow(non_snake_case)]
pub fn SaveSeasonPass() -> Mutation<()> {
    mutation_file!("src/mutations/save_season_pass.mutation.graphql")
}

/// Upsert an [`Achievements`] row.
#[allow(non_snake_case)]
pub fn SaveAchievement() -> Mutation<()> {
    mutation_file!("src/mutations/save_achievement.mutation.graphql")
}

/// Upsert a [`Leaderboards`] row.
#[allow(non_snake_case)]
pub fn SaveLeaderboard() -> Mutation<()> {
    mutation_file!("src/mutations/save_leaderboard.mutation.graphql")
}

/// Upsert a [`SeasonRollovers`] row.
#[allow(non_snake_case)]
pub fn SaveSeasonRollover() -> Mutation<()> {
    mutation_file!("src/mutations/save_season_rollover.mutation.graphql")
}

/// Upsert a [`PlayerReports`] row.
#[allow(non_snake_case)]
pub fn SavePlayerReport() -> Mutation<()> {
    mutation_file!("src/mutations/save_player_report.mutation.graphql")
}

/// Upsert a [`Sanctions`] row.
#[allow(non_snake_case)]
pub fn SaveSanction() -> Mutation<()> {
    mutation_file!("src/mutations/save_sanction.mutation.graphql")
}

distributed::projection! {
    pub const PLAYER_PROFILES: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_profiles",
        version: 1,
        model: PlayerProfiles,
        source: aggregate_snapshot,
        on {
            events: [
                PlayerProfileRegisteredDomainEvent,
                PlayerProfileRenamedDomainEvent,
                PlayerProfileHandleChangedDomainEvent,
                PlayerProfileEntitlementGrantedDomainEvent,
                PlayerProfileEntitlementRevokedDomainEvent,
                PlayerProfileMetadataSetDomainEvent,
                PlayerProfileMetadataRemovedDomainEvent,
            ],
            mutation: SavePlayerProfile,
            input: { profile: body },
        },
    };
}

distributed::projection! {
    pub const PLAY_SESSIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_play_sessions",
        version: 1,
        model: PlaySessions,
        source: aggregate_snapshot,
        on {
            events: [
                PlaySessionLoggedInDomainEvent,
                PlaySessionHeartbeatDomainEvent,
                PlaySessionDisconnectedDomainEvent,
            ],
            mutation: SavePlaySession,
            input: { session: body },
        },
    };
}

distributed::projection! {
    pub const COMMUNICATION_PREFERENCES: ProjectionDescriptor<EventualOnly> = {
        name: "project_communication_preferences",
        version: 1,
        model: CommunicationPreferences,
        source: aggregate_snapshot,
        on {
            events: [
                CommunicationPreferencesInitializedDomainEvent,
                CommunicationPreferencesMutedDomainEvent,
                CommunicationPreferencesUnmutedDomainEvent,
                CommunicationPreferencesBlockedDomainEvent,
                CommunicationPreferencesUnblockedDomainEvent,
                CommunicationPreferencesChatSettingsChangedDomainEvent,
            ],
            mutation: SaveCommunicationPreferences,
            input: { preferences: body },
        },
    };
}

distributed::projection! {
    pub const GUILDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_guilds",
        version: 1,
        model: Guilds,
        source: aggregate_snapshot,
        on {
            events: [
                GuildCreatedDomainEvent,
                GuildInvitedDomainEvent,
                GuildInviteAcceptedDomainEvent,
                GuildInviteDeclinedDomainEvent,
                GuildLeftDomainEvent,
                GuildKickedDomainEvent,
                GuildRoleChangedDomainEvent,
                GuildDisbandedDomainEvent,
            ],
            mutation: SaveGuild,
            input: { guild: body },
        },
    };
}

distributed::projection! {
    pub const PARTIES: ProjectionDescriptor<EventualOnly> = {
        name: "project_parties",
        version: 1,
        model: Parties,
        source: aggregate_snapshot,
        on {
            events: [
                PartyCreatedDomainEvent,
                PartyInvitedDomainEvent,
                PartyInviteAcceptedDomainEvent,
                PartyInviteDeclinedDomainEvent,
                PartyInviteRevokedDomainEvent,
                PartyLeftDomainEvent,
                PartyLeaderLeftDomainEvent,
                PartyKickedDomainEvent,
                PartyLeaderTransferredDomainEvent,
                PartyReadyChangedDomainEvent,
                PartyDisbandedDomainEvent,
            ],
            mutation: SaveParty,
            input: { party: body },
        },
    };
}

distributed::projection! {
    pub const CONTENT_REVIEWS: ProjectionDescriptor<EventualOnly> = {
        name: "project_content_reviews",
        version: 1,
        model: ContentReviews,
        source: aggregate_snapshot,
        on {
            events: [
                ContentReviewSubmittedDomainEvent,
                ContentReviewApprovedDomainEvent,
                ContentReviewRejectedDomainEvent,
            ],
            mutation: SaveContentReview,
            input: { review: body },
        },
    };
}

distributed::projection! {
    pub const CONTENT_RELEASES: ProjectionDescriptor<EventualOnly> = {
        name: "project_content_releases",
        version: 1,
        model: ContentReleases,
        source: aggregate_snapshot,
        on {
            events: [ContentReleasePromotedDomainEvent],
            mutation: SaveContentRelease,
            input: { release: body },
        },
    };
}

distributed::projection! {
    pub const RELATIONSHIPS: ProjectionDescriptor<EventualOnly> = {
        name: "project_relationships",
        version: 1,
        model: Relationships,
        source: aggregate_snapshot,
        on {
            events: [
                RelationshipInitializedDomainEvent,
                RelationshipFriendRequestSentDomainEvent,
                RelationshipFriendRequestReceivedDomainEvent,
                RelationshipFriendRequestAcceptedDomainEvent,
                RelationshipFriendRequestDeclinedDomainEvent,
                RelationshipFriendRemovedDomainEvent,
                RelationshipFriendRecordedDomainEvent,
                RelationshipPeerClearedDomainEvent,
                RelationshipOutgoingCancelledDomainEvent,
                RelationshipBlockedDomainEvent,
                RelationshipUnblockedDomainEvent,
                RelationshipMutedDomainEvent,
                RelationshipUnmutedDomainEvent,
            ],
            mutation: SaveRelationship,
            input: { relationship: body },
        },
    };
}

distributed::projection! {
    pub const PLAYER_MAIL: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_mail",
        version: 1,
        model: PlayerMail,
        source: aggregate_snapshot,
        on {
            events: [
                PlayerMailInitializedDomainEvent,
                PlayerMailDeliveredDomainEvent,
                PlayerMailReadDomainEvent,
                PlayerMailAttachmentsClaimedDomainEvent,
                PlayerMailDeletedDomainEvent,
                PlayerMailExpiredDomainEvent,
            ],
            mutation: SavePlayerMail,
            input: { mail: body },
        },
    };
}

distributed::projection! {
    pub const PROGRESSIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_progressions",
        version: 1,
        model: Progressions,
        source: aggregate_snapshot,
        on {
            events: [
                ProgressionOpenedDomainEvent,
                ProgressionXpGrantedDomainEvent,
                ProgressionLeveledUpDomainEvent,
            ],
            mutation: SaveProgression,
            input: { progression: body },
        },
    };
}

distributed::projection! {
    pub const QUEST_TRACKERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_quest_trackers",
        version: 1,
        model: QuestTrackers,
        source: aggregate_snapshot,
        on {
            events: [
                QuestTrackerInitializedDomainEvent,
                QuestTrackerAcceptedDomainEvent,
                QuestTrackerAdvancedDomainEvent,
                QuestTrackerCompletedDomainEvent,
                QuestTrackerAbandonedDomainEvent,
                QuestTrackerResetDomainEvent,
            ],
            mutation: SaveQuestTracker,
            input: { tracker: body },
        },
    };
}

distributed::projection! {
    pub const SEASON_PASSES: ProjectionDescriptor<EventualOnly> = {
        name: "project_season_passes",
        version: 1,
        model: SeasonPasses,
        source: aggregate_snapshot,
        on {
            events: [
                SeasonPassOpenedDomainEvent,
                SeasonPassXpGrantedDomainEvent,
                SeasonPassPremiumUnlockedDomainEvent,
                SeasonPassRewardClaimedDomainEvent,
            ],
            mutation: SaveSeasonPass,
            input: { pass: body },
        },
    };
}

distributed::projection! {
    pub const ACHIEVEMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_achievements",
        version: 1,
        model: Achievements,
        source: aggregate_snapshot,
        on {
            events: [
                AchievementInitializedDomainEvent,
                AchievementProgressedDomainEvent,
                AchievementClaimedDomainEvent,
            ],
            mutation: SaveAchievement,
            input: { achievement: body },
        },
    };
}

distributed::projection! {
    pub const LEADERBOARDS: ProjectionDescriptor<EventualOnly> = {
        name: "project_leaderboards",
        version: 1,
        model: Leaderboards,
        source: aggregate_snapshot,
        on {
            events: [
                LeaderboardOpenedDomainEvent,
                LeaderboardScoreSubmittedDomainEvent,
                LeaderboardFrozenDomainEvent,
            ],
            mutation: SaveLeaderboard,
            input: { leaderboard: body },
        },
    };
}

distributed::projection! {
    pub const SEASON_ROLLOVERS: ProjectionDescriptor<EventualOnly> = {
        name: "project_season_rollovers",
        version: 1,
        model: SeasonRollovers,
        source: aggregate_snapshot,
        on {
            events: [
                SeasonRolloverConfiguredDomainEvent,
                SeasonRolloverClosedDomainEvent,
            ],
            mutation: SaveSeasonRollover,
            input: { rollover: body },
        },
    };
}

distributed::projection! {
    pub const PLAYER_REPORTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_player_reports",
        version: 1,
        model: PlayerReports,
        source: aggregate_snapshot,
        on {
            events: [
                PlayerReportSubmittedDomainEvent,
                PlayerReportResolvedDomainEvent,
            ],
            mutation: SavePlayerReport,
            input: { report: body },
        },
    };
}

distributed::projection! {
    pub const SANCTIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_sanctions",
        version: 1,
        model: Sanctions,
        source: aggregate_snapshot,
        on {
            events: [
                SanctionInitializedDomainEvent,
                SanctionAppliedDomainEvent,
                SanctionAppealedDomainEvent,
                SanctionRevokedDomainEvent,
                SanctionExpiredDomainEvent,
            ],
            mutation: SaveSanction,
            input: { sanction: body },
        },
    };
}

/// Physical read-model catalog.
pub fn read_model_catalog() -> ReadModelCatalog {
    ReadModelCatalog::new(APPLICATION)
        .table_schema(PlayerProfiles::schema().clone())
        .table_schema(PlaySessions::schema().clone())
        .table_schema(CommunicationPreferences::schema().clone())
        .table_schema(Guilds::schema().clone())
        .table_schema(Parties::schema().clone())
        .table_schema(ContentReviews::schema().clone())
        .table_schema(ContentReleases::schema().clone())
        .table_schema(Relationships::schema().clone())
        .table_schema(PlayerMail::schema().clone())
        .table_schema(Progressions::schema().clone())
        .table_schema(QuestTrackers::schema().clone())
        .table_schema(SeasonPasses::schema().clone())
        .table_schema(Achievements::schema().clone())
        .table_schema(Leaderboards::schema().clone())
        .table_schema(SeasonRollovers::schema().clone())
        .table_schema(PlayerReports::schema().clone())
        .table_schema(Sanctions::schema().clone())
}

/// Modeled projectors for every toolkit view, in catalog order.
pub fn projectors() -> [SurfaceProjector; 17] {
    let mounts = LocalProjectionMounts::builder(APPLICATION, "ordered-domain-events")
        .eventual(PLAYER_PROFILES)
        .eventual(PLAY_SESSIONS)
        .eventual(COMMUNICATION_PREFERENCES)
        .eventual(GUILDS)
        .eventual(PARTIES)
        .eventual(CONTENT_REVIEWS)
        .eventual(CONTENT_RELEASES)
        .eventual(RELATIONSHIPS)
        .eventual(PLAYER_MAIL)
        .eventual(PROGRESSIONS)
        .eventual(QUEST_TRACKERS)
        .eventual(SEASON_PASSES)
        .eventual(ACHIEVEMENTS)
        .eventual(LEADERBOARDS)
        .eventual(SEASON_ROLLOVERS)
        .eventual(PLAYER_REPORTS)
        .eventual(SANCTIONS)
        .build()
        .expect("game toolkit projections");
    [
        mounts.projector(PLAYER_PROFILES),
        mounts.projector(PLAY_SESSIONS),
        mounts.projector(COMMUNICATION_PREFERENCES),
        mounts.projector(GUILDS),
        mounts.projector(PARTIES),
        mounts.projector(CONTENT_REVIEWS),
        mounts.projector(CONTENT_RELEASES),
        mounts.projector(RELATIONSHIPS),
        mounts.projector(PLAYER_MAIL),
        mounts.projector(PROGRESSIONS),
        mounts.projector(QUEST_TRACKERS),
        mounts.projector(SEASON_PASSES),
        mounts.projector(ACHIEVEMENTS),
        mounts.projector(LEADERBOARDS),
        mounts.projector(SEASON_ROLLOVERS),
        mounts.projector(PLAYER_REPORTS),
        mounts.projector(SANCTIONS),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_projectors_compile_against_every_outward_event() {
        assert_eq!(read_model_catalog().tables.len(), 17);
        let projectors = projectors();
        assert_eq!(projectors.len(), 17);
    }

    #[test]
    fn party_permissions_grant_players_moderators_and_admins() {
        let grants = Parties::permissions().by_role();
        assert!(grants.contains_key(PLAYER_ROLE));
        assert!(grants.contains_key(MODERATOR_ROLE));
        assert!(grants.contains_key(ADMIN_ROLE));
    }
}
