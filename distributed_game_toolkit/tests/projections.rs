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
use distributed_game_toolkit::party::mount_party;
use distributed_game_toolkit::play_session::{mount_play_session, LOGIN};
use distributed_game_toolkit::player_profile::mount_player_profile;
use distributed_game_toolkit::views::{
    projectors, read_model_catalog, ACHIEVEMENTS, APPLICATION, COMMUNICATION_PREFERENCES,
    CONTENT_RELEASES, CONTENT_REVIEWS, GUILDS, LEADERBOARDS, PARTIES, PLAYER_MAIL, PLAYER_PROFILES,
    PLAYER_REPORTS, PLAY_SESSIONS, PROGRESSIONS, QUEST_TRACKERS, RELATIONSHIPS, SANCTIONS,
    SEASON_PASSES, SEASON_ROLLOVERS,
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
    assert!(
        messages.len() >= 8,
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
        let [profiles, sessions, preferences, guilds, parties, reviews, releases, relationships, mail, progressions, quests, passes, achievements, leaderboards, rollovers, reports, sanctions] =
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
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "projection timed out: profiles={profiles:?} sessions={sessions:?} prefs={prefs:?} guilds={guilds:?} parties={parties:?} reviews={reviews:?} releases={releases:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
