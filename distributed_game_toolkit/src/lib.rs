//! Server-side, renderer-agnostic game-service aggregates for `distributed`.
//!
//! Multiple games (Meridian, Mob Pit, Dungeon Crawler, and future titles)
//! share these [`sourced`](distributed::sourced) domains instead of copying
//! identity, social, matchmaking, economy, and content-review cells:
//!
//! | Area | Aggregates |
//! |---|---|
//! | Identity and sessions | [`PlayerProfile`], [`PlaySession`] |
//! | Social and safety | [`CommunicationPreferences`], [`Guild`], [`Party`] |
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
//! and `.with_http_command` primitives.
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
pub mod inventory;
pub mod lobby;
pub mod matchmaking;
pub mod party;
pub mod pipelines;
pub mod play_session;
pub mod player_profile;
pub mod roles;
pub mod skill_rating;
pub mod store;
pub mod trade;
pub mod views;
pub mod wallet;

pub use clock::{now_ms, rejected};
pub use communication::{
    mount_communication_preferences, ChatSettingsInput, CommunicationPreferences,
    CommunicationPreferencesState, EmptyInput, TargetInput, COMMUNICATION_PREFERENCES,
};
pub use content_release::{
    mount_content_release, ContentRelease, ContentReleaseState, Promote, PromoteReleaseInput,
    CONTENT_RELEASE, PROMOTE,
};
pub use content_review::{
    mount_content_review, Approve, ContentReview, ContentReviewState, DecideReviewInput, Reject,
    ReviewDecision, Submit, SubmitReviewInput, APPROVE, CONTENT_REVIEW, REJECT, STATUS_APPROVED,
    STATUS_PENDING, STATUS_REJECTED, SUBMIT,
};
pub use guild::{
    mount_guild, CreateGuildInput, Guild, GuildIdInput, GuildMember, GuildState, GuildTargetInput,
    SetGuildRoleInput, GUILD, ROLE_LEADER, ROLE_MEMBER, ROLE_OFFICER,
};
pub use inventory::{
    mount_inventory, ConsumeItemInput, CraftItemInput, EquipItemInput, GrantItemInput, Inventory,
    InventoryState, LockItemInput, UnequipItemInput, UnlockItemInput, INVENTORY,
};
pub use lobby::{
    mount_lobby, CreateLobbyInput, JoinLobbyInput, Lobby, LobbyBackfillInput, LobbyIdInput,
    LobbyJoinCodeInput, LobbyLaunch, LobbyMember, LobbyReadyInput, LobbyState, LobbyTargetInput,
    LobbyVisibilityInput, LobbyVote, LobbyVoteInput, LOBBY, STATUS_CLOSED as LOBBY_STATUS_CLOSED,
    STATUS_LAUNCHED, STATUS_OPEN as LOBBY_STATUS_OPEN, VISIBILITY_FRIENDS_ONLY,
    VISIBILITY_INVITE_ONLY, VISIBILITY_PUBLIC,
};
pub use matchmaking::{
    mount_matchmaking, mount_matchmaking_routes, ConfigurePoolInput, EnqueuePartyInput,
    EnqueueSoloInput, ExpireReadyCheckInput, MatchFormed, MatchResponseInput, MatchmakingPool,
    MatchmakingPoolState, PartyTicketMember, PoolIdInput, ProposedMatch, QueueTicket,
    MATCHMAKING_POOL,
};
pub use party::{
    mount_party, CreatePartyInput, Party, PartyIdInput, PartyMember, PartyState, PartyTargetInput,
    SetReadyInput, DECLINE, PARTY, REVOKE,
};
pub use pipelines::{
    mount_generation_job, AssetGenerationSaga, GenerationJob, GenerationJobState,
    GenerationSagaData, PipelineKind, VoiceGenerationSaga, WorldCompileSaga, GENERATION_JOB,
};
pub use play_session::{
    mount_play_session, Disconnect, Heartbeat, Login, LoginInput, PlaySession, PlaySessionState,
    SessionIdInput, DISCONNECT, HEARTBEAT, LOGIN, PLAY_SESSION, STATUS_CONNECTED,
    STATUS_DISCONNECTED,
};
pub use player_profile::{
    mount_player_profile, EntitlementInput, MetadataInput, PlayerProfile, PlayerProfileState,
    RegisterProfileInput, RemoveMetadataInput, RenameProfileInput, SetHandleInput, PLAYER_PROFILE,
};
pub use roles::{
    ADMIN_ROLE, CONTENT_ADMIN_ROLE, GENERATION_WORKER_ROLE, MODERATOR_ROLE, PLAYER_ROLE,
};
pub use skill_rating::{
    mount_skill_rating, ApplyMatchOutcomeInput, InitializeRatingInput, MatchOpponent,
    SeasonSoftResetInput, SkillRating, SkillRatingState, ALGORITHM_ELO, ALGORITHM_GLICKO2,
    SKILL_RATING,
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
    projectors, read_model_catalog, AuctionListings, ContentReleases, ContentReviews, GenerationJobs,
    Guilds, Inventories, ItemCatalogs, Lobbies, LootRolls, MatchmakingPools, Parties, PlaySessions,
    PlayerProfiles, RedemptionCodes, SkillRatings, StoreOffers, TradeSessions, Wallets, APPLICATION,
};
pub use wallet::{mount_wallet, Wallet, WalletState, WALLET};
