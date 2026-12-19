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
use crate::lobby::{
    LobbyBackfillChangedDomainEvent, LobbyClosedDomainEvent, LobbyCreatedDomainEvent,
    LobbyHostLeftDomainEvent, LobbyInvitedDomainEvent, LobbyJoinCodeChangedDomainEvent,
    LobbyJoinedDomainEvent, LobbyKickedDomainEvent, LobbyLeftDomainEvent, LobbyMapVotedDomainEvent,
    LobbyMatchLaunchedDomainEvent, LobbyReadyChangedDomainEvent, LobbyRuleVotedDomainEvent,
    LobbyVisibilityChangedDomainEvent,
};
use crate::matchmaking::{
    MatchmakingPoolConfiguredDomainEvent, MatchmakingPoolMatchAcceptedDomainEvent,
    MatchmakingPoolMatchDeclinedDomainEvent, MatchmakingPoolMatchFormedDomainEvent,
    MatchmakingPoolMatchProposedDomainEvent, MatchmakingPoolPartyEnqueuedDomainEvent,
    MatchmakingPoolReadyCheckExpiredDomainEvent, MatchmakingPoolSoloEnqueuedDomainEvent,
    MatchmakingPoolTicketCancelledDomainEvent,
};
use crate::party::{
    PartyCreatedDomainEvent, PartyDisbandedDomainEvent, PartyInviteAcceptedDomainEvent,
    PartyInviteDeclinedDomainEvent, PartyInviteRevokedDomainEvent, PartyInvitedDomainEvent,
    PartyKickedDomainEvent, PartyLeaderLeftDomainEvent, PartyLeaderTransferredDomainEvent,
    PartyLeftDomainEvent, PartyReadyChangedDomainEvent,
};
use crate::pipelines::job::{
    GenerationJobCancelledDomainEvent, GenerationJobCompletedDomainEvent,
    GenerationJobDispatchedDomainEvent, GenerationJobFailedDomainEvent,
    GenerationJobHeartbeatDomainEvent, GenerationJobModerationRecordedDomainEvent,
    GenerationJobReadyDomainEvent, GenerationJobRequestedDomainEvent,
    GenerationJobRetryScheduledDomainEvent, GenerationJobReviewAttachedDomainEvent,
    GenerationJobVerifiedDomainEvent,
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
use crate::roles::{ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};
use crate::skill_rating::{
    SkillRatingInitializedDomainEvent, SkillRatingOutcomeAppliedDomainEvent,
    SkillRatingSeasonResetDomainEvent,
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

/// One `generation_jobs` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("generation_jobs")]
pub struct GenerationJobs {
    /// Job id.
    #[id("job_id")]
    pub job_id: String,
    /// Pipeline kind.
    pub pipeline_kind: String,
    /// Worker name.
    pub worker: String,
    /// Requester.
    pub requested_by: String,
    /// Input spec.
    pub input_spec: String,
    /// Lifecycle status.
    pub status: String,
    /// Current attempt.
    pub attempt: i64,
    /// Retry budget.
    pub max_attempts: i64,
    /// External run id.
    pub external_run_id: String,
    /// Artifact manifest JSON.
    pub artifacts_json: String,
    /// Moderation review id.
    pub moderation_review_id: String,
    /// Recorded moderation decision.
    pub moderation_status: String,
    /// Verified artifact revision.
    pub artifact_revision: String,
    /// Error history JSON.
    pub error_history_json: String,
    /// Last heartbeat (Unix ms).
    pub last_heartbeat_ms: i64,
    /// Backoff ms.
    pub backoff_ms: i64,
    /// Next retry (Unix ms).
    pub next_retry_at_ms: i64,
}

/// One `matchmaking_pools` row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("matchmaking_pools")]
pub struct MatchmakingPools {
    /// Pool shard (`{game_mode}:{region}`).
    #[id("pool_id")]
    pub pool_id: String,
    /// Game mode.
    pub game_mode: String,
    /// Region.
    pub region: String,
    /// `open` or `ready_check`.
    pub status: String,
    /// Teams per match.
    pub team_count: i64,
    /// Players per team.
    pub team_size: i64,
    /// Starting MMR window.
    pub initial_mmr_spread: f64,
    /// Window growth per second of wait.
    pub mmr_widen_per_second: f64,
    /// Cap on the widened window.
    pub max_spread: f64,
    /// Ready-check timeout.
    pub ready_check_timeout_ms: i64,
    /// Ranked pool.
    pub is_ranked: bool,
    /// Tickets waiting.
    pub queued_count: i64,
    /// Players currently queued.
    pub queued_player_ids: Vec<String>,
    /// Proposed match id, or empty.
    pub pending_match_id: String,
    /// Last formed match id, or empty.
    pub last_match_id: String,
    /// Last formed roster.
    pub last_roster: Vec<String>,
    /// Last formed teams, flattened as `team_index:player_id`.
    pub last_teams: Vec<String>,
    /// Matches formed so far.
    pub matches_formed: i64,
}

/// One `skill_ratings` row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("skill_ratings")]
pub struct SkillRatings {
    /// Rating shard (`{player_id}:{ladder_id}`).
    #[id("rating_id")]
    pub rating_id: String,
    /// Player.
    pub player_id: String,
    /// Ladder.
    pub ladder_id: String,
    /// `elo` or `glicko2`.
    pub algorithm: String,
    /// Displayed rating.
    pub rating: f64,
    /// Rating deviation.
    pub rd: f64,
    /// Volatility.
    pub volatility: f64,
    /// Settled matches.
    pub games_played: i64,
    /// Placement matches required.
    pub placement_required: i64,
    /// Placement matches played.
    pub placement_played: i64,
    /// Still in placement.
    pub in_placement: bool,
    /// Current season.
    pub season_id: String,
}

/// One `lobbies` row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("lobbies")]
pub struct Lobbies {
    /// Lobby id.
    #[id("lobby_id")]
    pub lobby_id: String,
    /// `pre_match` or `custom`.
    pub kind: String,
    /// `open`, `launched`, or `closed`.
    pub status: String,
    /// Current host.
    pub host_id: String,
    /// Visibility.
    pub visibility: String,
    /// Members.
    pub member_ids: Vec<String>,
    /// Ready members.
    pub ready_ids: Vec<String>,
    /// Every member is ready.
    pub all_ready: bool,
    /// Pending invites.
    pub invite_ids: Vec<String>,
    /// True when a private join code is set.
    pub has_join_code: bool,
    /// Plurality map.
    pub selected_map: String,
    /// Plurality rule set.
    pub selected_rule: String,
    /// Backfill enabled.
    pub backfill: bool,
    /// Slot cap.
    pub max_slots: i64,
    /// Launch roster after a successful launch.
    pub launch_roster: Vec<String>,
    /// Map chosen at launch.
    pub launch_map: String,
    /// Rule set chosen at launch.
    pub launch_rule: String,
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

impl AuthorizedReadModel for GenerationJobs {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                PLAYER_ROLE,
                read()
                    .all_columns()
                    .rows(col("requested_by").eq(claim("x-user-id"))),
            )
            .grant(MODERATOR_ROLE, read().all_columns())
            .grant(ADMIN_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for MatchmakingPools {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for SkillRatings {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
    }
}

impl AuthorizedReadModel for Lobbies {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(PLAYER_ROLE, read().all_columns())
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

/// Upsert a [`GenerationJobs`] row.
#[allow(non_snake_case)]
pub fn SaveGenerationJob() -> Mutation<()> {
    mutation_file!("src/mutations/save_generation_job.mutation.graphql")
}

/// Upsert a [`MatchmakingPools`] row.
#[allow(non_snake_case)]
pub fn SaveMatchmakingPool() -> Mutation<()> {
    mutation_file!("src/mutations/save_matchmaking_pool.mutation.graphql")
}

/// Upsert a [`SkillRatings`] row.
#[allow(non_snake_case)]
pub fn SaveSkillRating() -> Mutation<()> {
    mutation_file!("src/mutations/save_skill_rating.mutation.graphql")
}

/// Upsert a [`Lobbies`] row.
#[allow(non_snake_case)]
pub fn SaveLobby() -> Mutation<()> {
    mutation_file!("src/mutations/save_lobby.mutation.graphql")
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
    pub const GENERATION_JOBS: ProjectionDescriptor<EventualOnly> = {
        name: "project_generation_jobs",
        version: 1,
        model: GenerationJobs,
        source: aggregate_snapshot,
        on {
            events: [
                GenerationJobRequestedDomainEvent,
                GenerationJobDispatchedDomainEvent,
                GenerationJobHeartbeatDomainEvent,
                GenerationJobCompletedDomainEvent,
                GenerationJobVerifiedDomainEvent,
                GenerationJobReviewAttachedDomainEvent,
                GenerationJobModerationRecordedDomainEvent,
                GenerationJobReadyDomainEvent,
                GenerationJobRetryScheduledDomainEvent,
                GenerationJobFailedDomainEvent,
                GenerationJobCancelledDomainEvent,
            ],
            mutation: SaveGenerationJob,
            input: { job: body },
        },
    };
}

distributed::projection! {
    pub const MATCHMAKING_POOLS: ProjectionDescriptor<EventualOnly> = {
        name: "project_matchmaking_pools",
        version: 1,
        model: MatchmakingPools,
        source: aggregate_snapshot,
        on {
            events: [
                MatchmakingPoolConfiguredDomainEvent,
                MatchmakingPoolSoloEnqueuedDomainEvent,
                MatchmakingPoolPartyEnqueuedDomainEvent,
                MatchmakingPoolTicketCancelledDomainEvent,
                MatchmakingPoolMatchProposedDomainEvent,
                MatchmakingPoolMatchAcceptedDomainEvent,
                MatchmakingPoolMatchFormedDomainEvent,
                MatchmakingPoolMatchDeclinedDomainEvent,
                MatchmakingPoolReadyCheckExpiredDomainEvent,
            ],
            mutation: SaveMatchmakingPool,
            input: { pool: body },
        },
    };
}

distributed::projection! {
    pub const SKILL_RATINGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_skill_ratings",
        version: 1,
        model: SkillRatings,
        source: aggregate_snapshot,
        on {
            events: [
                SkillRatingInitializedDomainEvent,
                SkillRatingOutcomeAppliedDomainEvent,
                SkillRatingSeasonResetDomainEvent,
            ],
            mutation: SaveSkillRating,
            input: { rating: body },
        },
    };
}

distributed::projection! {
    pub const LOBBIES: ProjectionDescriptor<EventualOnly> = {
        name: "project_lobbies",
        version: 1,
        model: Lobbies,
        source: aggregate_snapshot,
        on {
            events: [
                LobbyCreatedDomainEvent,
                LobbyJoinedDomainEvent,
                LobbyLeftDomainEvent,
                LobbyHostLeftDomainEvent,
                LobbyInvitedDomainEvent,
                LobbyKickedDomainEvent,
                LobbyReadyChangedDomainEvent,
                LobbyVisibilityChangedDomainEvent,
                LobbyJoinCodeChangedDomainEvent,
                LobbyMapVotedDomainEvent,
                LobbyRuleVotedDomainEvent,
                LobbyBackfillChangedDomainEvent,
                LobbyMatchLaunchedDomainEvent,
                LobbyClosedDomainEvent,
            ],
            mutation: SaveLobby,
            input: { lobby: body },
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
        .table_schema(GenerationJobs::schema().clone())
        .table_schema(MatchmakingPools::schema().clone())
        .table_schema(SkillRatings::schema().clone())
        .table_schema(Lobbies::schema().clone())
}

/// Modeled projectors for every toolkit view, in catalog order.
pub fn projectors() -> [SurfaceProjector; 11] {
    let mounts = LocalProjectionMounts::builder(APPLICATION, "ordered-domain-events")
        .eventual(PLAYER_PROFILES)
        .eventual(PLAY_SESSIONS)
        .eventual(COMMUNICATION_PREFERENCES)
        .eventual(GUILDS)
        .eventual(PARTIES)
        .eventual(CONTENT_REVIEWS)
        .eventual(CONTENT_RELEASES)
        .eventual(GENERATION_JOBS)
        .eventual(MATCHMAKING_POOLS)
        .eventual(SKILL_RATINGS)
        .eventual(LOBBIES)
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
        mounts.projector(GENERATION_JOBS),
        mounts.projector(MATCHMAKING_POOLS),
        mounts.projector(SKILL_RATINGS),
        mounts.projector(LOBBIES),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_projectors_compile_against_every_outward_event() {
        assert_eq!(read_model_catalog().tables.len(), 11);
        let projectors = projectors();
        assert_eq!(projectors.len(), 11);
    }

    #[test]
    fn party_permissions_grant_players_moderators_and_admins() {
        let grants = Parties::permissions().by_role();
        assert!(grants.contains_key(PLAYER_ROLE));
        assert!(grants.contains_key(MODERATOR_ROLE));
        assert!(grants.contains_key(ADMIN_ROLE));
    }
}
