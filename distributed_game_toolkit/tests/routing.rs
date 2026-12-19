//! Portable mounts declare shards so `CelldCommandHost::route_aggregate` can
//! address toolkit cells.

use std::sync::Arc;

use distributed::microsvc::cell_host::{CelldCommandHost, InternalHttpSecret};
use distributed::microsvc::schedule::{ScheduleWorker, ScheduleWorkerConfig};
use distributed::microsvc::{Routes, Service};
use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_game_toolkit::communication::{
    install_communication_preferences, CommunicationPreferences,
};
use distributed_game_toolkit::content_release::{install_content_release, ContentRelease};
use distributed_game_toolkit::content_review::{install_content_review, ContentReview};
use distributed_game_toolkit::guild::{install_guild, Guild};
use distributed_game_toolkit::inventory::{install_inventory, Inventory};
use distributed_game_toolkit::leaderboard::{
    install_leaderboard, install_season_rollover, Leaderboard, SeasonRollover,
};
use distributed_game_toolkit::lobby::{install_lobby, Lobby};
use distributed_game_toolkit::matchmaking::{mount_matchmaking_routes, MatchmakingPool};
use distributed_game_toolkit::party::{install_party, Party};
use distributed_game_toolkit::pipelines::{install_generation_job, GenerationJob};
use distributed_game_toolkit::play_session::{install_play_session, PlaySession};
use distributed_game_toolkit::player_profile::{install_player_profile, PlayerProfile};
use distributed_game_toolkit::progression::{
    install_achievement, install_progression, install_quest_tracker, install_season_pass,
    Achievement, Progression, QuestTracker, SeasonPass,
};
use distributed_game_toolkit::sanctions::{
    install_player_report, install_sanction, PlayerReport, Sanction,
};
use distributed_game_toolkit::skill_rating::{install_skill_rating, SkillRating};
use distributed_game_toolkit::social::{
    install_player_mail, install_relationship, PlayerMail, Relationship,
};
use distributed_game_toolkit::store::{
    install_item_catalog, install_loot_roll, install_redemption_code, install_store_offer,
    ItemCatalog, LootRoll, RedemptionCode, StoreOffer,
};
use distributed_game_toolkit::trade::{
    install_auction_listing, install_trade_session, AuctionListing, TradeSession,
};
use distributed_game_toolkit::wallet::{install_wallet, Wallet};

fn secret() -> InternalHttpSecret {
    InternalHttpSecret::new("test-only-internal-secret-32-bytes").unwrap()
}

macro_rules! assert_routes {
    ($aggregate:ty, $install:expr, $message:expr) => {{
        let (repo, _worker) =
            ScheduleWorker::attach(InMemoryRepository::new(), ScheduleWorkerConfig::default());
        let service = Arc::new(Service::new().named("game-toolkit").routes($install(
            Routes::new().with_repo(repo.aggregate::<$aggregate>()),
        )));
        CelldCommandHost::new("http://127.0.0.1:9", service, secret())
            .unwrap()
            .route_aggregate::<$aggregate>()
            .expect($message);
    }};
}

#[test]
fn consolidated_aggregates_declare_cell_shards() {
    assert_routes!(
        PlayerProfile,
        install_player_profile,
        "player profile commands declare principal shards"
    );
    assert_routes!(
        PlaySession,
        install_play_session,
        "play session commands declare session_id shards"
    );
    assert_routes!(
        CommunicationPreferences,
        install_communication_preferences,
        "communication commands declare principal shards"
    );
    assert_routes!(Guild, install_guild, "guild commands declare guild shards");
    assert_routes!(Party, install_party, "party commands declare party shards");
    assert_routes!(
        ContentReview,
        install_content_review,
        "content review commands declare review_id shards"
    );
    assert_routes!(
        ContentRelease,
        install_content_release,
        "content release commands declare channel shards"
    );
    assert_routes!(
        MatchmakingPool,
        mount_matchmaking_routes,
        "matchmaking commands declare pool shards"
    );
    assert_routes!(
        SkillRating,
        install_skill_rating,
        "skill rating commands declare rating shards"
    );
    assert_routes!(Lobby, install_lobby, "lobby commands declare lobby shards");
    assert_routes!(
        GenerationJob,
        install_generation_job,
        "generation job commands declare job shards"
    );
    assert_routes!(
        Inventory,
        install_inventory,
        "inventory commands declare player shards"
    );
    assert_routes!(
        Wallet,
        install_wallet,
        "wallet commands declare player shards"
    );
    assert_routes!(
        TradeSession,
        install_trade_session,
        "trade commands declare trade shards"
    );
    assert_routes!(
        AuctionListing,
        install_auction_listing,
        "auction commands declare listing shards"
    );
    assert_routes!(
        ItemCatalog,
        install_item_catalog,
        "catalog commands declare catalog shards"
    );
    assert_routes!(
        StoreOffer,
        install_store_offer,
        "store offer commands declare offer shards"
    );
    assert_routes!(
        RedemptionCode,
        install_redemption_code,
        "redemption commands declare code shards"
    );
    assert_routes!(
        LootRoll,
        install_loot_roll,
        "loot commands declare roll shards"
    );
    assert_routes!(
        Relationship,
        install_relationship,
        "relationship commands declare player shards"
    );
    assert_routes!(
        PlayerMail,
        install_player_mail,
        "mail commands declare player shards"
    );
    assert_routes!(
        Progression,
        install_progression,
        "progression commands declare track shards"
    );
    assert_routes!(
        QuestTracker,
        install_quest_tracker,
        "quest commands declare player shards"
    );
    assert_routes!(
        SeasonPass,
        install_season_pass,
        "season pass commands declare pass shards"
    );
    assert_routes!(
        Achievement,
        install_achievement,
        "achievement commands declare player shards"
    );
    assert_routes!(
        Leaderboard,
        install_leaderboard,
        "leaderboard commands declare board shards"
    );
    assert_routes!(
        SeasonRollover,
        install_season_rollover,
        "season rollover commands declare season shards"
    );
    assert_routes!(
        PlayerReport,
        install_player_report,
        "report commands declare report shards"
    );
    assert_routes!(
        Sanction,
        install_sanction,
        "sanction commands declare player shards"
    );
}
