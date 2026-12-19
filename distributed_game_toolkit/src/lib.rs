//! Server-side, renderer-agnostic game-service aggregates for `distributed`.
//!
//! Multiple games (Meridian, Mob Pit, Dungeon Crawler, and future titles)
//! share these [`sourced`](distributed::sourced) domains instead of copying
//! identity, social, and content-review cells:
//!
//! | Area | Aggregates |
//! |---|---|
//! | Identity and sessions | [`PlayerProfile`], [`PlaySession`] |
//! | Social and safety | [`CommunicationPreferences`], [`Guild`], [`Party`] |
//! | Friends and mail | [`Relationship`], [`PlayerMail`] |
//! | Progression | [`Progression`], [`QuestTracker`], [`SeasonPass`], [`Achievement`] |
//! | Leaderboards | [`Leaderboard`], [`SeasonRollover`] |
//! | Sanctions | [`PlayerReport`], [`Sanction`] |
//! | Content and review | [`ContentReview`], [`ContentRelease`] |
//!
//! Zone runtime primitives stay in `distributed_game`: `ZoneLease`,
//! `ZoneState`, `ZoneActivity`, `ContentRollout`, and `PlayerPresence` are
//! not redefined here. This crate has no WebGPU, WASM, or renderer
//! dependency. External async jobs use the core `Bus`, `Saga`, `Schedule`,
//! and `.with_http_command` primitives. Cross-cell friendship, mail
//! delivery, and season close are [`sagas`].
//!
//! Each aggregate publishes its post-transition state as a domain event.
//! [`views`] projects those events into GraphQL read-model rows.

#![warn(missing_docs)]

pub mod clock;
pub mod communication;
pub mod content_release;
pub mod content_review;
pub mod error;
pub mod guild;
pub mod leaderboard;
pub mod party;
pub mod play_session;
pub mod player_profile;
pub mod progression;
pub mod roles;
pub mod sagas;
pub mod sanctions;
pub mod social;
pub mod views;

pub use clock::{now_ms, rejected};
pub use communication::{
    mount_communication_preferences, ChatSettingsInput, CommunicationPreferences,
    CommunicationPreferencesState, EmptyInput, TargetInput, COMMUNICATION_PREFERENCES,
};
pub use content_release::{
    mount_content_release, ContentRelease, ContentReleaseState, PromoteReleaseInput,
    CONTENT_RELEASE, PROMOTE,
};
pub use content_review::{
    mount_content_review, ContentReview, ContentReviewState, DecideReviewInput, ReviewDecision,
    SubmitReviewInput, APPROVE, CONTENT_REVIEW, REJECT, STATUS_APPROVED, STATUS_PENDING,
    STATUS_REJECTED, SUBMIT,
};
pub use guild::{
    mount_guild, CreateGuildInput, Guild, GuildIdInput, GuildMember, GuildState, GuildTargetInput,
    SetGuildRoleInput, GUILD, ROLE_LEADER, ROLE_MEMBER, ROLE_OFFICER,
};
pub use leaderboard::{
    mount_leaderboard, mount_season_rollover, Leaderboard, LeaderboardState, SeasonRollover,
    SeasonRolloverState, LEADERBOARD, SEASON_ROLLOVER,
};
pub use party::{
    mount_party, CreatePartyInput, Party, PartyIdInput, PartyMember, PartyState, PartyTargetInput,
    SetReadyInput, DECLINE, PARTY, REVOKE,
};
pub use play_session::{
    mount_play_session, LoginInput, PlaySession, PlaySessionState, SessionIdInput, DISCONNECT,
    HEARTBEAT, LOGIN, PLAY_SESSION, STATUS_CONNECTED, STATUS_DISCONNECTED,
};
pub use player_profile::{
    mount_player_profile, EntitlementInput, MetadataInput, PlayerProfile, PlayerProfileState,
    RegisterProfileInput, RemoveMetadataInput, RenameProfileInput, SetHandleInput, PLAYER_PROFILE,
};
pub use progression::{
    mount_achievement, mount_progression, mount_quest_tracker, mount_season_pass, Achievement,
    AchievementState, Progression, ProgressionState, QuestTracker, QuestTrackerState, SeasonPass,
    SeasonPassState, ACHIEVEMENT, PROGRESSION, QUEST_TRACKER, SEASON_PASS,
};
pub use roles::{ADMIN_ROLE, CONTENT_ADMIN_ROLE, MODERATOR_ROLE, PLAYER_ROLE};
pub use sanctions::{
    active_sanctions, mount_player_report, mount_sanction, PlayerReport, PlayerReportState,
    Sanction, SanctionState, PLAYER_REPORT, SANCTION,
};
pub use social::{
    mount_player_mail, mount_relationship, PlayerMail, PlayerMailState, Relationship,
    RelationshipState, PLAYER_MAIL, RELATIONSHIP,
};
pub use views::{
    projectors, read_model_catalog, ContentReleases, ContentReviews, Guilds, Parties, PlaySessions,
    PlayerProfiles, APPLICATION,
};
