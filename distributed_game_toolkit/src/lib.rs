//! Server-side, renderer-agnostic game-service aggregates for `distributed`.
//!
//! Multiple games (Meridian, Mob Pit, Dungeon Crawler, and future titles)
//! share these [`sourced`](distributed::sourced) domains instead of copying
//! identity, social, matchmaking, economy, progression, and content-review cells:
//!
//! | Area | Aggregates |
//! |---|---|
//! | Identity and sessions | [`PlayerProfile`], [`PlaySession`] |
//! | Social and safety | [`CommunicationPreferences`], [`Guild`], [`Party`] |
//! | Friends and mail | [`Relationship`], [`PlayerMail`] |
//! | Progression | [`Progression`], [`QuestTracker`], [`SeasonPass`], [`Achievement`] |
//! | Leaderboards | [`Leaderboard`], [`SeasonRollover`] |
//! | Sanctions | [`PlayerReport`], [`Sanction`] |
//! | Match flow | [`MatchmakingPool`], [`SkillRating`], [`Lobby`] |
//! | Content and review | [`ContentReview`], [`ContentRelease`] |
//! | Generation pipelines | [`GenerationJob`] plus asset, voice, and world-compile sagas |
//! | Economy | [`Inventory`], [`Wallet`], [`TradeSession`], [`AuctionListing`] |
//! | Store | [`ItemCatalog`], [`StoreOffer`], [`RedemptionCode`], [`LootRoll`] |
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
#[path = "players/communication.rs"]
pub mod communication;
pub mod content;
#[path = "content/release.rs"]
pub mod content_release;
#[path = "content/review.rs"]
pub mod content_review;
pub mod economy;
pub mod error;
pub mod groups;
#[path = "groups/guild.rs"]
pub mod guild;
#[path = "economy/inventory.rs"]
pub mod inventory;
pub use progression::leaderboard;
#[path = "matches/lobby.rs"]
pub mod lobby;
pub mod matches;
#[path = "matches/matchmaking.rs"]
pub mod matchmaking;
#[path = "groups/party.rs"]
pub mod party;
#[path = "content/generation/mod.rs"]
pub mod pipelines;
#[path = "players/session.rs"]
pub mod play_session;
#[path = "players/profile.rs"]
pub mod player_profile;
pub mod players;
pub mod progression;
pub mod roles;
pub mod safety;
pub mod sagas;
pub use safety as sanctions;
#[path = "matches/skill_rating.rs"]
pub mod skill_rating;
pub mod social;
#[path = "economy/store/mod.rs"]
pub mod store;
#[path = "economy/trade/mod.rs"]
pub mod trade;
pub mod views;
#[path = "economy/wallet.rs"]
pub mod wallet;

pub use clock::{now_ms, rejected};
pub use communication::{
    install_communication_preferences, mount_communication_preferences, ChatSettingsInput,
    CommunicationPreferences, CommunicationPreferencesState, EmptyInput, TargetInput,
    COMMUNICATION_PREFERENCES,
};
pub use content_release::{
    install_content_release, mount_content_release, ContentRelease, ContentReleaseState, Promote,
    PromoteReleaseInput, CONTENT_RELEASE, PROMOTE,
};
pub use content_review::{
    install_content_review, mount_content_review, Approve, ContentReview, ContentReviewState,
    DecideReviewInput, Reject, ReviewDecision, Submit, SubmitReviewInput, APPROVE, CONTENT_REVIEW,
    REJECT, STATUS_APPROVED, STATUS_PENDING, STATUS_REJECTED, SUBMIT,
};
pub use guild::{
    install_guild, mount_guild, CreateGuildInput, Guild, GuildIdInput, GuildMember, GuildState,
    GuildTargetInput, SetGuildRoleInput, GUILD, ROLE_LEADER, ROLE_MEMBER, ROLE_OFFICER,
};
pub use inventory::{
    install_inventory, mount_inventory, ConsumeItemInput, CraftItemInput, EquipItemInput,
    GrantItemInput, Inventory, InventoryState, LockItemInput, UnequipItemInput, UnlockItemInput,
    INVENTORY,
};
pub use leaderboard::{
    mount_leaderboard, mount_season_rollover, Leaderboard, LeaderboardState, SeasonRollover,
    SeasonRolloverState, LEADERBOARD, SEASON_ROLLOVER,
};
pub use lobby::{
    install_lobby, mount_lobby, CreateLobbyInput, JoinLobbyInput, Lobby, LobbyBackfillInput,
    LobbyIdInput, LobbyJoinCodeInput, LobbyLaunch, LobbyMember, LobbyReadyInput, LobbyState,
    LobbyTargetInput, LobbyVisibilityInput, LobbyVote, LobbyVoteInput, LOBBY,
    STATUS_CLOSED as LOBBY_STATUS_CLOSED, STATUS_LAUNCHED, STATUS_OPEN as LOBBY_STATUS_OPEN,
    VISIBILITY_FRIENDS_ONLY, VISIBILITY_INVITE_ONLY, VISIBILITY_PUBLIC,
};
pub use matchmaking::{
    mount_matchmaking, mount_matchmaking_routes, ConfigurePoolInput, EnqueuePartyInput,
    EnqueueSoloInput, ExpireReadyCheckInput, MatchFormed, MatchResponseInput, MatchmakingPool,
    MatchmakingPoolState, PartyTicketMember, PoolIdInput, ProposedMatch, QueueTicket,
    MATCHMAKING_POOL,
};
pub use party::{
    install_party, mount_party, CreatePartyInput, Party, PartyIdInput, PartyMember, PartyState,
    PartyTargetInput, SetReadyInput, DECLINE, PARTY, REVOKE,
};
pub use pipelines::{
    install_generation_job, mount_generation_job, AssetGenerationSaga, GenerationJob,
    GenerationJobState, GenerationSagaData, PipelineKind, VoiceGenerationSaga, WorldCompileSaga,
    GENERATION_JOB,
};
pub use play_session::{
    install_play_session, mount_play_session, Disconnect, Heartbeat, Login, LoginInput,
    PlaySession, PlaySessionState, SessionIdInput, DISCONNECT, HEARTBEAT, LOGIN, PLAY_SESSION,
    STATUS_CONNECTED, STATUS_DISCONNECTED,
};
pub use player_profile::{
    install_player_profile, mount_player_profile, EntitlementInput, MetadataInput, PlayerProfile,
    PlayerProfileState, RegisterProfileInput, RemoveMetadataInput, RenameProfileInput,
    SetHandleInput, PLAYER_PROFILE,
};
pub use progression::{
    mount_achievement, mount_progression, mount_quest_tracker, mount_season_pass, Achievement,
    AchievementState, Progression, ProgressionState, QuestTracker, QuestTrackerState, SeasonPass,
    SeasonPassState, ACHIEVEMENT, PROGRESSION, QUEST_TRACKER, SEASON_PASS,
};
pub use roles::{
    ADMIN_ROLE, CONTENT_ADMIN_ROLE, GENERATION_WORKER_ROLE, MODERATOR_ROLE, PLAYER_ROLE,
};
pub use sanctions::{
    active_sanctions, mount_player_report, mount_sanction, PlayerReport, PlayerReportState,
    Sanction, SanctionState, PLAYER_REPORT, SANCTION,
};
pub use skill_rating::{
    install_skill_rating, mount_skill_rating, ApplyMatchOutcomeInput, InitializeRatingInput,
    MatchOpponent, SeasonSoftResetInput, SkillRating, SkillRatingState, ALGORITHM_ELO,
    ALGORITHM_GLICKO2, SKILL_RATING,
};
pub use social::{
    invitation_allowed, mount_player_mail, mount_relationship, reconcile_blocks, voice_allowed,
    whisper_allowed, PlayerMail, PlayerMailState, Relationship, RelationshipState, SocialSafety,
    PLAYER_MAIL, RELATIONSHIP,
};
pub use store::{
    mount_item_catalog, mount_loot_roll, mount_redemption_code, mount_store_offer, roll_loot,
    ItemCatalog, ItemCatalogState, LootRoll, LootRollState, RedemptionCode, RedemptionCodeState,
    StoreOffer, StoreOfferState, ITEM_CATALOG, LOOT_ROLL, REDEMPTION_CODE, STORE_OFFER,
};
pub use trade::{
    mount_auction_listing, mount_trade_session, AuctionListing, AuctionListingState, TradeSession,
    TradeSessionState, TradeSettlement, AUCTION_LISTING, TRADE_SESSION,
};
pub use views::{
    projectors, read_model_catalog, Achievements, AuctionListings, ContentReleases, ContentReviews,
    GenerationJobs, Guilds, Inventories, ItemCatalogs, Leaderboards, Lobbies, LootRolls,
    MatchmakingPools, Parties, PlaySessions, PlayerProfiles, PlayerReports, Progressions,
    QuestTrackers, RedemptionCodes, Relationships, Sanctions, SeasonPasses, SeasonRollovers,
    SkillRatings, StoreOffers, TradeSessions, Wallets, APPLICATION,
};
pub use wallet::{install_wallet, mount_wallet, Wallet, WalletState, WALLET};
