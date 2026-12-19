//! Read-model projections for every toolkit aggregate: cell outbox → SQLite
//! bus → modeled projectors → SQL rows.

#[path = "support/mod.rs"]
mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use distributed::bus::{Message, MessagePublisher, SqliteBus};
use distributed::microsvc::{
    spawn_service_consumer_loop, CausalProjectorContext, HandlerError, ModeledProjection, Routes,
    Service,
};
use distributed::outbox_worker::BusPublisher;
use distributed::SqliteRepository;
use distributed_game_toolkit::communication::mount_communication_preferences;
use distributed_game_toolkit::content_release::{mount_content_release, PROMOTE};
use distributed_game_toolkit::content_review::{mount_content_review, APPROVE, SUBMIT};
use distributed_game_toolkit::guild::mount_guild;
use distributed_game_toolkit::inventory::mount_inventory;
use distributed_game_toolkit::leaderboard::{mount_leaderboard, mount_season_rollover};
use distributed_game_toolkit::lobby::mount_lobby;
use distributed_game_toolkit::matchmaking::{mount_matchmaking, CONFIGURE, ENQUEUE_SOLO};
use distributed_game_toolkit::party::mount_party;
use distributed_game_toolkit::pipelines::{mount_generation_job, SUBMIT as JOB_SUBMIT};
use distributed_game_toolkit::play_session::{mount_play_session, LOGIN};
use distributed_game_toolkit::player_profile::mount_player_profile;
use distributed_game_toolkit::progression::{
    mount_achievement, mount_progression, mount_quest_tracker, mount_season_pass,
};
use distributed_game_toolkit::sanctions::{mount_player_report, mount_sanction};
use distributed_game_toolkit::skill_rating::{mount_skill_rating, ALGORITHM_ELO, INITIALIZE};
use distributed_game_toolkit::social::{mount_player_mail, mount_relationship};
use distributed_game_toolkit::store::{
    mount_item_catalog, mount_loot_roll, mount_redemption_code, mount_store_offer,
};
use distributed_game_toolkit::trade::{mount_auction_listing, mount_trade_session};
use distributed_game_toolkit::views::{
    projectors, read_model_catalog, ACHIEVEMENTS, APPLICATION, AUCTION_LISTINGS,
    COMMUNICATION_PREFERENCES, CONTENT_RELEASES, CONTENT_REVIEWS, GENERATION_JOBS, GUILDS,
    INVENTORIES, ITEM_CATALOGS, LEADERBOARDS, LOBBIES, LOOT_ROLLS, MATCHMAKING_POOLS, PARTIES,
    PLAYER_MAIL, PLAYER_PROFILES, PLAYER_REPORTS, PLAY_SESSIONS, PROGRESSIONS, QUEST_TRACKERS,
    REDEMPTION_CODES, RELATIONSHIPS, SANCTIONS, SEASON_PASSES, SEASON_ROLLOVERS, SKILL_RATINGS,
    STORE_OFFERS, TRADE_SESSIONS, WALLETS,
};
use distributed_game_toolkit::wallet::mount_wallet;
use serde_json::json;
use support::{cell, clock, dispatch, session};

async fn project_profiles(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(PLAYER_PROFILES, &context).await
}
async fn project_sessions(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(PLAY_SESSIONS, &context).await
}
async fn project_preferences(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(COMMUNICATION_PREFERENCES, &context).await
}
async fn project_guilds(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(GUILDS, &context).await
}
async fn project_parties(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(PARTIES, &context).await
}
async fn project_reviews(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(CONTENT_REVIEWS, &context).await
}
async fn project_releases(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(CONTENT_RELEASES, &context).await
}
async fn project_jobs(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(GENERATION_JOBS, &context).await
}
async fn project_matchmaking(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(MATCHMAKING_POOLS, &context).await
}
async fn project_ratings(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(SKILL_RATINGS, &context).await
}
async fn project_lobbies(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(LOBBIES, &context).await
}

async fn project_inventories(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(INVENTORIES, &context).await
}
async fn project_wallets(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(WALLETS, &context).await
}
async fn project_trades(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(TRADE_SESSIONS, &context).await
}
async fn project_auctions(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(AUCTION_LISTINGS, &context).await
}
async fn project_catalogs(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(ITEM_CATALOGS, &context).await
}
async fn project_offers(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(STORE_OFFERS, &context).await
}
async fn project_codes(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(REDEMPTION_CODES, &context).await
}
async fn project_rolls(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(LOOT_ROLLS, &context).await
}

async fn project_relationships(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(RELATIONSHIPS, &context).await
}
async fn project_mail(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(PLAYER_MAIL, &context).await
}
async fn project_progressions(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(PROGRESSIONS, &context).await
}
async fn project_quests(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(QUEST_TRACKERS, &context).await
}
async fn project_passes(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(SEASON_PASSES, &context).await
}
async fn project_achievements(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(ACHIEVEMENTS, &context).await
}
async fn project_leaderboards(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(LEADERBOARDS, &context).await
}
async fn project_rollovers(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(SEASON_ROLLOVERS, &context).await
}
async fn project_reports(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(PLAYER_REPORTS, &context).await
}
async fn project_sanctions(
    context: CausalProjectorContext,
    projection: ModeledProjection,
) -> Result<(), HandlerError> {
    projection.apply(SANCTIONS, &context).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_aggregate_projects_its_post_transition_row() {
    let clock = clock();
    let player = session("p1", "player");

    let profiles = mount_player_profile(cell("PlayerProfile", "p1", &clock));
    dispatch(
        &profiles,
        "player_profile.register",
        json!({ "player_id": "p1", "display_name": "Ada", "handle": "ada" }),
        player.clone(),
    )
    .await
    .unwrap();

    let sessions = mount_play_session(cell("PlaySession", "s1", &clock));
    dispatch(
        &sessions,
        LOGIN,
        json!({ "session_id": "s1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let prefs = mount_communication_preferences(cell("CommunicationPreferences", "p1", &clock));
    dispatch(
        &prefs,
        "communication_preferences.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let guilds = mount_guild(cell("Guild", "g1", &clock));
    dispatch(
        &guilds,
        "guild.create",
        json!({ "guild_id": "g1", "name": "Raiders" }),
        session("leader", "player"),
    )
    .await
    .unwrap();

    let parties = mount_party(cell("Party", "party-1", &clock));
    dispatch(
        &parties,
        "party.create",
        json!({ "party_id": "party-1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let reviews = mount_content_review(cell("ContentReview", "r1", &clock));
    dispatch(
        &reviews,
        SUBMIT,
        json!({ "review_id": "r1", "content_id": "map-1" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &reviews,
        APPROVE,
        json!({ "review_id": "r1", "reason": "ok" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();

    let releases = mount_content_release(cell("ContentRelease", "stable", &clock));
    dispatch(
        &releases,
        PROMOTE,
        json!({ "channel": "stable", "version": "1.0.0", "notes": "ga" }),
        session("rel", "content-admin"),
    )
    .await
    .unwrap();

    let jobs = mount_generation_job(cell("GenerationJob", "job-1", &clock));
    dispatch(
        &jobs,
        JOB_SUBMIT,
        json!({
            "job_id": "job-1",
            "pipeline_kind": "avatar_3d",
            "input_spec": "photo://hero",
            "max_attempts": 3
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let pools = mount_matchmaking(cell("MatchmakingPool", "ranked:us-east", &clock));
    dispatch(
        &pools,
        CONFIGURE,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "team_count": 2,
            "team_size": 1,
            "initial_mmr_spread": 50.0,
            "mmr_widen_per_second": 25.0,
            "max_spread": 200.0,
            "ready_check_timeout_ms": 10_000,
            "is_ranked": true
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &pools,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "player_id": "p1",
            "mmr": 1500.0
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let ratings = mount_skill_rating(cell("SkillRating", "p1:ranked", &clock));
    dispatch(
        &ratings,
        INITIALIZE,
        json!({
            "rating_id": "p1:ranked",
            "player_id": "p1",
            "ladder_id": "ranked",
            "algorithm": ALGORITHM_ELO,
            "rating": 0.0,
            "placement_matches": 0,
            "season_id": "season-1"
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let lobbies = mount_lobby(cell("Lobby", "lobby-1", &clock));
    dispatch(
        &lobbies,
        "lobby.create",
        json!({
            "lobby_id": "lobby-1",
            "kind": "custom",
            "visibility": "Public",
            "join_code": "",
            "max_slots": 4,
            "map_options": ["dust"],
            "rule_options": ["standard"],
            "backfill": false
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let inventories = mount_inventory(cell("Inventory", "p1", &clock));
    dispatch(
        &inventories,
        "inventory.grant",
        json!({
            "player_id": "p1",
            "op_id": "g1",
            "stacks": [{ "item_def_id": "potion", "quantity": 2, "stack_cap": 10 }],
            "instances": []
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let wallets = mount_wallet(cell("Wallet", "p1", &clock));
    dispatch(
        &wallets,
        "wallet.credit",
        json!({
            "player_id": "p1",
            "transaction_id": "mint-1",
            "currency": "gold",
            "amount": 25
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let trades = mount_trade_session(cell("TradeSession", "t1", &clock));
    dispatch(
        &trades,
        "trade.propose_offer",
        json!({
            "trade_id": "t1",
            "counterparty_id": "p2",
            "offer": { "items": [], "currency": "gold", "amount": 5 }
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let auctions = mount_auction_listing(cell("AuctionListing", "l1", &clock));
    dispatch(
        &auctions,
        "auction.create",
        json!({
            "listing_id": "l1",
            "item_def_id": "sword",
            "instance_id": "sword-1",
            "quantity": 1,
            "currency": "gold",
            "min_bid": 10,
            "buyout": 40,
            "house_fee_bps": 500,
            "ends_at_ms": 0
        }),
        session("seller", "player"),
    )
    .await
    .unwrap();

    let catalogs = mount_item_catalog(cell("ItemCatalog", "main", &clock));
    dispatch(
        &catalogs,
        "catalog.publish",
        json!({
            "catalog_id": "main",
            "items": [{
                "item_def_id": "potion",
                "stackable": true,
                "stack_cap": 20,
                "soulbound": false
            }],
            "loot_tables": []
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let offers = mount_store_offer(cell("StoreOffer", "starter", &clock));
    dispatch(
        &offers,
        "store.create_offer",
        json!({
            "offer_id": "starter",
            "item_def_id": "potion",
            "quantity": 1,
            "currency": "gold",
            "price": 5,
            "starts_at_ms": 0,
            "ends_at_ms": 0,
            "purchase_limit": 2,
            "entitlement": ""
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let codes = mount_redemption_code(cell("RedemptionCode", "welcome", &clock));
    dispatch(
        &codes,
        "code.create",
        json!({
            "code_id": "welcome",
            "max_uses": 1,
            "expires_at_ms": 0,
            "reward_item_def_id": "potion",
            "reward_quantity": 1,
            "reward_currency": "",
            "reward_amount": 0
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let rolls = mount_loot_roll(cell("LootRoll", "r1", &clock));
    dispatch(
        &rolls,
        "loot.roll",
        json!({
            "roll_id": "r1",
            "table_id": "chest",
            "player_id": "p1",
            "seed": 42,
            "entries": [
                { "item_def_id": "potion", "weight": 3, "quantity": 1 },
                { "item_def_id": "sword", "weight": 1, "quantity": 1 }
            ]
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let relationships = mount_relationship(cell("Relationship", "p1", &clock));
    dispatch(
        &relationships,
        "relationship.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let mail = mount_player_mail(cell("PlayerMail", "p1", &clock));
    dispatch(
        &mail,
        "player_mail.deliver",
        json!({
            "player_id": "p1",
            "mail_id": "m1",
            "kind": "system",
            "subject": "Gift",
            "body": "Enjoy",
            "attachments": [],
            "expires_at_ms": 0
        }),
        session("gm", "moderator"),
    )
    .await
    .unwrap();

    let progressions = mount_progression(cell("Progression", "p1:combat", &clock));
    dispatch(
        &progressions,
        "progression.open",
        json!({ "progression_id": "p1:combat", "track": "combat", "xp_per_level": 100 }),
        player.clone(),
    )
    .await
    .unwrap();

    let quests = mount_quest_tracker(cell("QuestTracker", "p1", &clock));
    dispatch(
        &quests,
        "quest_tracker.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let passes = mount_season_pass(cell("SeasonPass", "p1:s1", &clock));
    dispatch(
        &passes,
        "season_pass.open",
        json!({
            "pass_id": "p1:s1",
            "season_id": "s1",
            "tiers": [{
                "tier": 1,
                "xp_required": 10,
                "free_reward": "free-1",
                "premium_reward": "prem-1"
            }]
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let achievements = mount_achievement(cell("Achievement", "p1", &clock));
    dispatch(
        &achievements,
        "achievement.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let leaderboards = mount_leaderboard(cell("Leaderboard", "b1", &clock));
    dispatch(
        &leaderboards,
        "leaderboard.open",
        json!({
            "board_id": "b1",
            "sort_order": "highest",
            "score_policy": "best",
            "scope": "global",
            "scope_id": ""
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let rollovers = mount_season_rollover(cell("SeasonRollover", "s1", &clock));
    dispatch(
        &rollovers,
        "season_rollover.configure",
        json!({
            "season_id": "s1",
            "board_id": "b1",
            "brackets": [{ "from_rank": 1, "to_rank": 1, "reward_id": "gold" }]
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let reports = mount_player_report(cell("PlayerReport", "rep-1", &clock));
    dispatch(
        &reports,
        "player_report.submit",
        json!({
            "report_id": "rep-1",
            "subject_id": "p2",
            "category": "cheat",
            "evidence": ["replay-1"],
            "details": "speed"
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let sanctions = mount_sanction(cell("Sanction", "p1", &clock));
    dispatch(
        &sanctions,
        "sanction.initialize",
        json!({ "player_id": "p1" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();

    let dir = std::env::temp_dir().join(format!(
        "game-toolkit-proj-{}-{}",
        std::process::id(),
        support::T0
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let bus_url = format!("sqlite:{}?mode=rwc", dir.join("bus.db").display());
    let pool = sqlx::SqlitePool::connect(&bus_url).await.unwrap();
    let bus = SqliteBus::new(pool.clone());
    bus.ensure_tables().await.unwrap();
    let publisher = BusPublisher::new(Arc::new(bus));
    let mut messages = Vec::new();
    messages.extend(profiles.durable_outbox().unwrap());
    messages.extend(sessions.durable_outbox().unwrap());
    messages.extend(prefs.durable_outbox().unwrap());
    messages.extend(guilds.durable_outbox().unwrap());
    messages.extend(parties.durable_outbox().unwrap());
    messages.extend(reviews.durable_outbox().unwrap());
    messages.extend(releases.durable_outbox().unwrap());
    messages.extend(jobs.durable_outbox().unwrap());
    messages.extend(pools.durable_outbox().unwrap());
    messages.extend(ratings.durable_outbox().unwrap());
    messages.extend(lobbies.durable_outbox().unwrap());
    messages.extend(inventories.durable_outbox().unwrap());
    messages.extend(wallets.durable_outbox().unwrap());
    messages.extend(trades.durable_outbox().unwrap());
    messages.extend(auctions.durable_outbox().unwrap());
    messages.extend(catalogs.durable_outbox().unwrap());
    messages.extend(offers.durable_outbox().unwrap());
    messages.extend(codes.durable_outbox().unwrap());
    messages.extend(rolls.durable_outbox().unwrap());
    messages.extend(relationships.durable_outbox().unwrap());
    messages.extend(mail.durable_outbox().unwrap());
    messages.extend(progressions.durable_outbox().unwrap());
    messages.extend(quests.durable_outbox().unwrap());
    messages.extend(passes.durable_outbox().unwrap());
    messages.extend(achievements.durable_outbox().unwrap());
    messages.extend(leaderboards.durable_outbox().unwrap());
    messages.extend(rollovers.durable_outbox().unwrap());
    messages.extend(reports.durable_outbox().unwrap());
    messages.extend(sanctions.durable_outbox().unwrap());
    assert!(
        messages.len() >= 31,
        "expected outward events from every aggregate, got {}",
        messages.len()
    );
    for message in messages {
        publisher.publish(Message::from(message)).await.unwrap();
    }

    let read_url = format!("sqlite:{}?mode=rwc", dir.join("read.db").display());
    let repo = SqliteRepository::connect_and_migrate(&read_url)
        .await
        .unwrap();
    repo.bootstrap_table_schema_for_dev(&read_model_catalog().table_registry().unwrap())
        .await
        .unwrap();
    let read_models = repo.clone();
    spawn_service_consumer_loop(move || {
        let [profiles, sessions, preferences, guilds, parties, reviews, releases, jobs, matchmaking, ratings, lobbies, inventories, wallets, trades, auctions, catalogs, offers, codes, rolls, relationships, mail, progressions, quests, passes, achievements, leaderboards, rollovers, reports, sanctions] =
            projectors();
        Service::new()
            .named(APPLICATION)
            .routes(
                Routes::new()
                    .with_read_model_store(read_models.clone())
                    .modeled_projector(profiles)
                    .handle(project_profiles)
                    .modeled_projector(sessions)
                    .handle(project_sessions)
                    .modeled_projector(preferences)
                    .handle(project_preferences)
                    .modeled_projector(guilds)
                    .handle(project_guilds)
                    .modeled_projector(parties)
                    .handle(project_parties)
                    .modeled_projector(reviews)
                    .handle(project_reviews)
                    .modeled_projector(releases)
                    .handle(project_releases)
                    .modeled_projector(jobs)
                    .handle(project_jobs)
                    .modeled_projector(matchmaking)
                    .handle(project_matchmaking)
                    .modeled_projector(ratings)
                    .handle(project_ratings)
                    .modeled_projector(lobbies)
                    .handle(project_lobbies)
                    .modeled_projector(inventories)
                    .handle(project_inventories)
                    .modeled_projector(wallets)
                    .handle(project_wallets)
                    .modeled_projector(trades)
                    .handle(project_trades)
                    .modeled_projector(auctions)
                    .handle(project_auctions)
                    .modeled_projector(catalogs)
                    .handle(project_catalogs)
                    .modeled_projector(offers)
                    .handle(project_offers)
                    .modeled_projector(codes)
                    .handle(project_codes)
                    .modeled_projector(rolls)
                    .handle(project_rolls)
                    .modeled_projector(relationships)
                    .handle(project_relationships)
                    .modeled_projector(mail)
                    .handle(project_mail)
                    .modeled_projector(progressions)
                    .handle(project_progressions)
                    .modeled_projector(quests)
                    .handle(project_quests)
                    .modeled_projector(passes)
                    .handle(project_passes)
                    .modeled_projector(achievements)
                    .handle(project_achievements)
                    .modeled_projector(leaderboards)
                    .handle(project_leaderboards)
                    .modeled_projector(rollovers)
                    .handle(project_rollovers)
                    .modeled_projector(reports)
                    .handle(project_reports)
                    .modeled_projector(sanctions)
                    .handle(project_sanctions),
            )
            .with_bus(SqliteBus::new(pool.clone()))
    });

    let start = Instant::now();
    loop {
        let profiles: Option<(String, String)> =
            sqlx::query_as("SELECT player_id, handle FROM player_profiles WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let sessions: Option<(String, String)> =
            sqlx::query_as("SELECT session_id, status FROM play_sessions WHERE session_id = ?")
                .bind("s1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let prefs: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM communication_preferences WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let guilds: Option<(String, String)> =
            sqlx::query_as("SELECT guild_id, name FROM guilds WHERE guild_id = ?")
                .bind("g1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let parties: Option<(String, String)> =
            sqlx::query_as("SELECT party_id, leader_id FROM parties WHERE party_id = ?")
                .bind("party-1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let reviews: Option<(String, String)> =
            sqlx::query_as("SELECT review_id, status FROM content_reviews WHERE review_id = ?")
                .bind("r1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let releases: Option<(String, String)> =
            sqlx::query_as("SELECT channel, version FROM content_releases WHERE channel = ?")
                .bind("stable")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let jobs: Option<(String, String)> =
            sqlx::query_as("SELECT job_id, status FROM generation_jobs WHERE job_id = ?")
                .bind("job-1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let pools: Option<(String, i64)> =
            sqlx::query_as("SELECT pool_id, queued_count FROM matchmaking_pools WHERE pool_id = ?")
                .bind("ranked:us-east")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let ratings: Option<(String, String)> =
            sqlx::query_as("SELECT rating_id, algorithm FROM skill_ratings WHERE rating_id = ?")
                .bind("p1:ranked")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let lobbies: Option<(String, String)> =
            sqlx::query_as("SELECT lobby_id, host_id FROM lobbies WHERE lobby_id = ?")
                .bind("lobby-1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let inventories: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM inventories WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let wallets: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM wallets WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let trades: Option<(String, String)> =
            sqlx::query_as("SELECT trade_id, status FROM trade_sessions WHERE trade_id = ?")
                .bind("t1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let auctions: Option<(String, String)> =
            sqlx::query_as("SELECT listing_id, status FROM auction_listings WHERE listing_id = ?")
                .bind("l1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let catalogs: Option<(String, i64)> =
            sqlx::query_as("SELECT catalog_id, version FROM item_catalogs WHERE catalog_id = ?")
                .bind("main")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let offers: Option<(String,)> =
            sqlx::query_as("SELECT offer_id FROM store_offers WHERE offer_id = ?")
                .bind("starter")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let codes: Option<(String,)> =
            sqlx::query_as("SELECT code_id FROM redemption_codes WHERE code_id = ?")
                .bind("welcome")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let rolls: Option<(String, i64)> =
            sqlx::query_as("SELECT roll_id, seed FROM loot_rolls WHERE roll_id = ?")
                .bind("r1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let relationships: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM relationships WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let mail: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM player_mail WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let progressions: Option<(String,)> =
            sqlx::query_as("SELECT progression_id FROM progressions WHERE progression_id = ?")
                .bind("p1:combat")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let quests: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM quest_trackers WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let passes: Option<(String,)> =
            sqlx::query_as("SELECT pass_id FROM season_passes WHERE pass_id = ?")
                .bind("p1:s1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let achievements: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM achievements WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let leaderboards: Option<(String,)> =
            sqlx::query_as("SELECT board_id FROM leaderboards WHERE board_id = ?")
                .bind("b1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let rollovers: Option<(String,)> =
            sqlx::query_as("SELECT season_id FROM season_rollovers WHERE season_id = ?")
                .bind("s1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let reports: Option<(String,)> =
            sqlx::query_as("SELECT report_id FROM player_reports WHERE report_id = ?")
                .bind("rep-1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        let sanctions: Option<(String,)> =
            sqlx::query_as("SELECT player_id FROM sanctions WHERE player_id = ?")
                .bind("p1")
                .fetch_optional(repo.pool())
                .await
                .unwrap();
        if profiles.as_ref().is_some_and(|(_, handle)| handle == "ada")
            && sessions
                .as_ref()
                .is_some_and(|(_, status)| status == "connected")
            && prefs.is_some()
            && guilds.as_ref().is_some_and(|(_, name)| name == "Raiders")
            && parties.as_ref().is_some_and(|(_, leader)| leader == "p1")
            && reviews
                .as_ref()
                .is_some_and(|(_, status)| status == "approved")
            && releases
                .as_ref()
                .is_some_and(|(_, version)| version == "1.0.0")
            && jobs
                .as_ref()
                .is_some_and(|(_, status)| status == "requested")
            && pools.as_ref().is_some_and(|(_, queued)| *queued == 1)
            && ratings
                .as_ref()
                .is_some_and(|(_, algorithm)| algorithm == "elo")
            && lobbies.as_ref().is_some_and(|(_, host)| host == "p1")
            && inventories.is_some()
            && wallets.is_some()
            && trades.as_ref().is_some_and(|(_, status)| status == "open")
            && auctions
                .as_ref()
                .is_some_and(|(_, status)| status == "active")
            && catalogs.as_ref().is_some_and(|(_, version)| *version == 1)
            && offers.is_some()
            && codes.is_some()
            && rolls.as_ref().is_some_and(|(_, seed)| *seed == 42)
            && relationships.is_some()
            && mail.is_some()
            && progressions.is_some()
            && quests.is_some()
            && passes.is_some()
            && achievements.is_some()
            && leaderboards.is_some()
            && rollovers.is_some()
            && reports.is_some()
            && sanctions.is_some()
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "projection timed out: profiles={profiles:?} sessions={sessions:?} prefs={prefs:?} guilds={guilds:?} parties={parties:?} reviews={reviews:?} releases={releases:?} jobs={jobs:?} pools={pools:?} ratings={ratings:?} lobbies={lobbies:?} inventories={inventories:?} wallets={wallets:?} trades={trades:?} auctions={auctions:?} catalogs={catalogs:?} offers={offers:?} codes={codes:?} rolls={rolls:?} relationships={relationships:?} mail={mail:?} progressions={progressions:?} quests={quests:?} passes={passes:?} achievements={achievements:?} leaderboards={leaderboards:?} rollovers={rollovers:?} reports={reports:?} sanctions={sanctions:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
