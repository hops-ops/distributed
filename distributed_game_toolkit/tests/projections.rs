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
use distributed_game_toolkit::lobby::mount_lobby;
use distributed_game_toolkit::matchmaking::{mount_matchmaking, CONFIGURE, ENQUEUE_SOLO};
use distributed_game_toolkit::party::mount_party;
use distributed_game_toolkit::pipelines::{mount_generation_job, SUBMIT as JOB_SUBMIT};
use distributed_game_toolkit::play_session::{mount_play_session, LOGIN};
use distributed_game_toolkit::player_profile::mount_player_profile;
use distributed_game_toolkit::skill_rating::{mount_skill_rating, ALGORITHM_ELO, INITIALIZE};
use distributed_game_toolkit::views::{
    projectors, read_model_catalog, APPLICATION, COMMUNICATION_PREFERENCES, CONTENT_RELEASES,
    CONTENT_REVIEWS, GENERATION_JOBS, GUILDS, LOBBIES, MATCHMAKING_POOLS, PARTIES, PLAYER_PROFILES,
    PLAY_SESSIONS, SKILL_RATINGS,
};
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_aggregate_projects_its_post_transition_row() {
    let clock = clock();
    let player = session("p1", "player");

    let profiles = mount_player_profile(cell("PlayerProfile", "p1", &clock));
    dispatch(
        &profiles,
        "player_profile.register",
        json!({ "display_name": "Ada", "handle": "ada" }),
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
        json!({}),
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
    assert!(
        messages.len() >= 13,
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
        let [profiles, sessions, preferences, guilds, parties, reviews, releases, jobs, matchmaking, ratings, lobbies] =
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
                    .handle(project_lobbies),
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
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "projection timed out: profiles={profiles:?} sessions={sessions:?} prefs={prefs:?} guilds={guilds:?} parties={parties:?} reviews={reviews:?} releases={releases:?} jobs={jobs:?} pools={pools:?} ratings={ratings:?} lobbies={lobbies:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
