//! Command, event, idempotency, and RBAC coverage for every toolkit aggregate.

#[path = "support/mod.rs"]
mod support;

use distributed::microsvc::CausalDispatchError;
use distributed_game_toolkit::communication::mount_communication_preferences;
use distributed_game_toolkit::content_release::{mount_content_release, PROMOTE};
use distributed_game_toolkit::content_review::{
    mount_content_review, APPROVE, REJECT, STATUS_APPROVED, STATUS_PENDING, STATUS_REJECTED, SUBMIT,
};
use distributed_game_toolkit::guild::mount_guild;
use distributed_game_toolkit::lobby::{
    mount_lobby, LaunchMatch, STATUS_LAUNCHED, VISIBILITY_INVITE_ONLY,
};
use distributed_game_toolkit::matchmaking::{
    mount_matchmaking, ACCEPT_MATCH, CONFIGURE, DECLINE_MATCH, ENQUEUE_PARTY, ENQUEUE_SOLO,
    RUN_MATCHING,
};
use distributed_game_toolkit::party::mount_party;
use distributed_game_toolkit::play_session::{
    mount_play_session, DISCONNECT, HEARTBEAT, LOGIN, STATUS_CONNECTED, STATUS_DISCONNECTED,
};
use distributed_game_toolkit::player_profile::mount_player_profile;
use distributed_game_toolkit::roles::ENTITLEMENTS_CLAIM;
use distributed_game_toolkit::skill_rating::{
    mount_skill_rating, ALGORITHM_ELO, APPLY_MATCH_OUTCOME, INITIALIZE,
};
use distributed_game_toolkit::store::{mount_store_offer, CREATE_OFFER, PURCHASE};
use distributed_game_toolkit::trade::{mount_auction_listing, CREATE_LISTING, PLACE_BID};
use serde_json::json;
use support::{cell, clock, dispatch, dispatch_id, rejected_with, session};

#[tokio::test]
async fn player_profile_commands_events_idempotency_and_rbac() {
    let clock = clock();
    let cell = mount_player_profile(cell("PlayerProfile", "p1", &clock));
    let player = session("p1", "player");

    let denied = dispatch(
        &cell,
        "player_profile.register",
        json!({ "player_id": "p1", "display_name": "Ada", "handle": "ada" }),
        session("p1", "guest"),
    )
    .await;
    assert!(
        matches!(denied, Err(CausalDispatchError::Forbidden)),
        "{denied:?}"
    );

    let created = dispatch(
        &cell,
        "player_profile.register",
        json!({ "player_id": "p1", "display_name": "Ada", "handle": "Ada_1" }),
        player.clone(),
    )
    .await
    .unwrap();
    assert_eq!(created["handle"], "ada_1");

    let replay_id = "0190a000-0000-7000-8000-00000000aa01";
    let first = dispatch_id(
        &cell,
        "player_profile.rename",
        replay_id,
        json!({ "player_id": "p1", "display_name": "Ada Lovelace" }),
        player.clone(),
    )
    .await
    .unwrap();
    let replay = dispatch_id(
        &cell,
        "player_profile.rename",
        replay_id,
        json!({ "player_id": "p1", "display_name": "Ada Lovelace" }),
        player.clone(),
    )
    .await
    .unwrap();
    assert_eq!(first, replay);

    dispatch(
        &cell,
        "player_profile.rename",
        json!({ "player_id": "p1", "display_name": "Ada Lovelace" }),
        player.clone(),
    )
    .await
    .unwrap();

    let stolen = dispatch(
        &cell,
        "player_profile.rename",
        json!({ "player_id": "p1", "display_name": "Eve" }),
        session("p2", "player"),
    )
    .await;
    assert!(stolen.is_err(), "{stolen:?}");

    let grant_denied = dispatch(
        &cell,
        "player_profile.grant_entitlement",
        json!({ "player_id": "p1", "entitlement": "founder" }),
        player.clone(),
    )
    .await;
    assert!(matches!(grant_denied, Err(CausalDispatchError::Forbidden)));

    dispatch(
        &cell,
        "player_profile.grant_entitlement",
        json!({ "player_id": "p1", "entitlement": "founder" }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "player_profile.grant_entitlement",
        json!({ "player_id": "p1", "entitlement": "founder" }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "player_profile.set_metadata",
        json!({ "player_id": "p1", "key": "title", "value": "captain" }),
        player.clone(),
    )
    .await
    .unwrap();

    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.display_name, "Ada Lovelace");
    assert_eq!(state.entitlements, vec!["founder"]);
    assert!(state.metadata_json.contains("captain"));

    let events: Vec<_> = cell
        .durable_outbox()
        .unwrap()
        .into_iter()
        .map(|m| m.event_type)
        .collect();
    assert!(
        events.iter().any(|e| e.contains("registered")),
        "{events:?}"
    );
}

#[tokio::test]
async fn play_session_login_heartbeat_disconnect_use_the_host_clock() {
    let clock = clock();
    let cell = mount_play_session(cell("PlaySession", "s1", &clock));
    let player = session("p1", "player");

    let anonymous = dispatch(
        &cell,
        LOGIN,
        json!({ "session_id": "s1" }),
        session("p1", "guest"),
    )
    .await;
    assert!(
        matches!(anonymous, Err(CausalDispatchError::Forbidden)),
        "{anonymous:?}"
    );

    let logged_in = dispatch(&cell, LOGIN, json!({ "session_id": "s1" }), player.clone())
        .await
        .unwrap();
    assert_eq!(logged_in["status"], STATUS_CONNECTED);
    assert_eq!(logged_in["started_at_ms"], support::T0);

    clock.advance(std::time::Duration::from_millis(5_000));
    let beat = dispatch(
        &cell,
        HEARTBEAT,
        json!({ "session_id": "s1" }),
        player.clone(),
    )
    .await
    .unwrap();
    assert_eq!(beat["last_heartbeat_ms"], support::T0 + 5_000);

    let other = dispatch(
        &cell,
        HEARTBEAT,
        json!({ "session_id": "s1" }),
        session("p2", "player"),
    )
    .await;
    assert!(rejected_with(
        other.as_ref().unwrap_err(),
        "not your session"
    ));

    let ended = dispatch(
        &cell,
        DISCONNECT,
        json!({ "session_id": "s1" }),
        player.clone(),
    )
    .await
    .unwrap();
    assert_eq!(ended["status"], STATUS_DISCONNECTED);

    let again = dispatch(&cell, DISCONNECT, json!({ "session_id": "s1" }), player)
        .await
        .unwrap();
    assert_eq!(again["status"], STATUS_DISCONNECTED);
}

#[tokio::test]
async fn communication_preferences_mute_block_and_chat_are_owner_scoped() {
    let clock = clock();
    let cell = mount_communication_preferences(cell("CommunicationPreferences", "p1", &clock));
    let player = session("p1", "player");

    dispatch(
        &cell,
        "communication_preferences.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.mute",
        json!({ "player_id": "p1", "target_id": "p2" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.mute",
        json!({ "player_id": "p1", "target_id": "p2" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.block",
        json!({ "player_id": "p1", "target_id": "p3" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.set_chat",
        json!({
            "player_id": "p1",
            "allow_whispers": false,
            "allow_party_chat": true,
            "allow_guild_chat": false
        }),
        player.clone(),
    )
    .await
    .unwrap();

    let other = dispatch(
        &cell,
        "communication_preferences.unmute",
        json!({ "player_id": "p1", "target_id": "p2" }),
        session("p9", "player"),
    )
    .await;
    assert!(other.is_err(), "{other:?}");

    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.muted, vec!["p2"]);
    assert_eq!(state.blocked, vec!["p3"]);
    assert!(!state.allow_whispers);
    assert!(!state.allow_guild_chat);
}

#[tokio::test]
async fn guild_membership_roles_invites_and_disband() {
    let clock = clock();
    let cell = mount_guild(cell("Guild", "g1", &clock));
    let leader = session("leader", "player");

    dispatch(
        &cell,
        "guild.create",
        json!({ "guild_id": "g1", "name": "Raiders" }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "guild.invite",
        json!({ "guild_id": "g1", "player_id": "p2" }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "guild.invite",
        json!({ "guild_id": "g1", "player_id": "p2" }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "guild.accept",
        json!({ "guild_id": "g1" }),
        session("p2", "player"),
    )
    .await
    .unwrap();

    let member_invite = dispatch(
        &cell,
        "guild.invite",
        json!({ "guild_id": "g1", "player_id": "p3" }),
        session("p2", "player"),
    )
    .await;
    assert!(rejected_with(
        member_invite.as_ref().unwrap_err(),
        "officer role required"
    ));

    dispatch(
        &cell,
        "guild.set_role",
        json!({ "guild_id": "g1", "player_id": "p2", "role": "officer" }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "guild.kick",
        json!({ "guild_id": "g1", "player_id": "p2" }),
        leader.clone(),
    )
    .await
    .unwrap();

    let leave = dispatch(
        &cell,
        "guild.leave",
        json!({ "guild_id": "g1" }),
        leader.clone(),
    )
    .await;
    assert!(rejected_with(
        leave.as_ref().unwrap_err(),
        "leader must disband"
    ));

    dispatch(&cell, "guild.disband", json!({ "guild_id": "g1" }), leader)
        .await
        .unwrap();
    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.status, "disbanded");
    assert!(state.member_ids.is_empty());
}

#[tokio::test]
async fn party_leader_invites_ready_and_transfer() {
    let clock = clock();
    let cell = mount_party(cell("Party", "party-1", &clock));
    let leader = session("p1", "player");

    dispatch(
        &cell,
        "party.create",
        json!({ "party_id": "party-1" }),
        leader.clone(),
    )
    .await
    .unwrap();
    let stolen = dispatch(
        &cell,
        "party.invite",
        json!({ "party_id": "party-1", "player_id": "p3" }),
        session("p2", "player"),
    )
    .await;
    assert!(rejected_with(
        stolen.as_ref().unwrap_err(),
        "only the leader"
    ));

    dispatch(
        &cell,
        "party.invite",
        json!({ "party_id": "party-1", "player_id": "p2" }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "party.accept",
        json!({ "party_id": "party-1" }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "party.set_ready",
        json!({ "party_id": "party-1", "ready": true }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "party.set_ready",
        json!({ "party_id": "party-1", "ready": true }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    assert!(cell.load().await.unwrap().unwrap().state().all_ready);

    dispatch(
        &cell,
        "party.transfer_leader",
        json!({ "party_id": "party-1", "player_id": "p2" }),
        leader,
    )
    .await
    .unwrap();
    assert_eq!(cell.load().await.unwrap().unwrap().state().leader_id, "p2");
}

#[tokio::test]
async fn party_decline_and_revoke_release_reserved_invite_slots() {
    let clock = clock();
    let cell = mount_party(cell("Party", "party-cap", &clock));
    let leader = session("p1", "player");
    dispatch(
        &cell,
        "party.create",
        json!({ "party_id": "party-cap" }),
        leader.clone(),
    )
    .await
    .unwrap();
    for i in 2..=8 {
        dispatch(
            &cell,
            "party.invite",
            json!({ "party_id": "party-cap", "player_id": format!("p{i}") }),
            leader.clone(),
        )
        .await
        .unwrap();
    }
    let full = dispatch(
        &cell,
        "party.invite",
        json!({ "party_id": "party-cap", "player_id": "overflow" }),
        leader.clone(),
    )
    .await;
    assert!(rejected_with(full.as_ref().unwrap_err(), "party is full"));

    dispatch(
        &cell,
        "party.decline",
        json!({ "party_id": "party-cap" }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "party.revoke",
        json!({ "party_id": "party-cap", "player_id": "p3" }),
        leader.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "party.invite",
        json!({ "party_id": "party-cap", "player_id": "p9" }),
        leader,
    )
    .await
    .unwrap();
    let state = cell.load().await.unwrap().unwrap().state();
    assert!(!state.invite_ids.iter().any(|id| id == "p2" || id == "p3"));
    assert!(state.invite_ids.iter().any(|id| id == "p9"));
}

#[tokio::test]
async fn content_review_is_rbac_gated_and_keeps_an_audit_trail() {
    let clock = clock();
    let cell = mount_content_review(cell("ContentReview", "r1", &clock));

    dispatch(
        &cell,
        SUBMIT,
        json!({ "review_id": "r1", "content_id": "map-1" }),
        session("author", "player"),
    )
    .await
    .unwrap();
    assert_eq!(
        cell.load().await.unwrap().unwrap().state().status,
        STATUS_PENDING
    );

    let player_approve = dispatch(
        &cell,
        APPROVE,
        json!({ "review_id": "r1", "reason": "looks good" }),
        session("author", "player"),
    )
    .await;
    assert!(
        matches!(player_approve, Err(CausalDispatchError::Forbidden)),
        "{player_approve:?}"
    );

    dispatch(
        &cell,
        APPROVE,
        json!({ "review_id": "r1", "reason": "looks good" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        APPROVE,
        json!({ "review_id": "r1", "reason": "looks good" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();

    let review = cell.load().await.unwrap().unwrap();
    assert_eq!(review.state().status, STATUS_APPROVED);
    assert_eq!(review.trail().len(), 2);
    assert_eq!(review.trail()[1].reason, "looks good");

    let reject_after = dispatch(
        &cell,
        REJECT,
        json!({ "review_id": "r1", "reason": "too late" }),
        session("mod", "moderator"),
    )
    .await;
    assert!(rejected_with(
        reject_after.as_ref().unwrap_err(),
        "already decided"
    ));
    let _ = STATUS_REJECTED;
}

#[tokio::test]
async fn matchmaking_solo_party_ready_check_and_dodge_requeue() {
    let clock = clock();
    let pool_id = "ranked:us-east";
    let cell = mount_matchmaking(cell("MatchmakingPool", pool_id, &clock));
    let admin = session("admin", "admin");

    let denied = dispatch(
        &cell,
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
        session("p1", "player"),
    )
    .await;
    assert!(
        matches!(denied, Err(CausalDispatchError::Forbidden)),
        "{denied:?}"
    );

    dispatch(
        &cell,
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
        admin.clone(),
    )
    .await
    .unwrap();

    let player_enqueue = dispatch(
        &cell,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "player_id": "p1",
            "mmr": 9999.0
        }),
        session("p1", "player"),
    )
    .await;
    assert!(
        matches!(player_enqueue, Err(CausalDispatchError::Forbidden)),
        "{player_enqueue:?}"
    );

    dispatch(
        &cell,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "player_id": "p1",
            "mmr": 1500.0
        }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "player_id": "p2",
            "mmr": 1520.0
        }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        RUN_MATCHING,
        json!({ "game_mode": "ranked", "region": "us-east" }),
        admin.clone(),
    )
    .await
    .unwrap();
    let pending = cell
        .load()
        .await
        .unwrap()
        .unwrap()
        .pending()
        .cloned()
        .expect("proposal");
    dispatch(
        &cell,
        ACCEPT_MATCH,
        json!({ "game_mode": "ranked", "region": "us-east", "match_id": pending.match_id }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        DECLINE_MATCH,
        json!({ "game_mode": "ranked", "region": "us-east", "match_id": pending.match_id }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    let pool = cell.load().await.unwrap().unwrap();
    assert_eq!(pool.tickets().len(), 1);
    assert!(pool.tickets()[0].priority);
    assert_eq!(pool.tickets()[0].player_ids, vec!["p1"]);

    dispatch(
        &cell,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "player_id": "p3",
            "mmr": 1510.0
        }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        RUN_MATCHING,
        json!({ "game_mode": "ranked", "region": "us-east" }),
        admin.clone(),
    )
    .await
    .unwrap();
    let pending = cell
        .load()
        .await
        .unwrap()
        .unwrap()
        .pending()
        .cloned()
        .expect("second proposal");
    dispatch(
        &cell,
        ACCEPT_MATCH,
        json!({ "game_mode": "ranked", "region": "us-east", "match_id": pending.match_id }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    clock.advance(std::time::Duration::from_millis(10_000));
    let fired = cell.fire_due_schedules().await.unwrap();
    assert_eq!(fired.fired.len(), 1, "{fired:?}");
    let stale = dispatch(
        &cell,
        ACCEPT_MATCH,
        json!({
            "game_mode": "ranked",
            "region": "us-east",
            "match_id": pending.match_id
        }),
        session("p1", "player"),
    )
    .await;
    assert!(rejected_with(stale.as_ref().unwrap_err(), "no match"));
    let pool = cell.load().await.unwrap().unwrap();
    assert_eq!(pool.tickets().len(), 1);
    assert_eq!(pool.tickets()[0].player_ids, vec!["p1"]);

    let party_clock = support::clock();
    let party_pool = mount_matchmaking(support::cell("MatchmakingPool", "custom:eu", &party_clock));
    dispatch(
        &party_pool,
        CONFIGURE,
        json!({
            "game_mode": "custom",
            "region": "eu",
            "team_count": 2,
            "team_size": 2,
            "initial_mmr_spread": 80.0,
            "mmr_widen_per_second": 10.0,
            "max_spread": 200.0,
            "ready_check_timeout_ms": 5_000,
            "is_ranked": false
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &party_pool,
        ENQUEUE_PARTY,
        json!({
            "game_mode": "custom",
            "region": "eu",
            "party_id": "party-a",
            "members": [
                { "player_id": "a1", "mmr": 1500.0 },
                { "player_id": "a2", "mmr": 1510.0 }
            ]
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &party_pool,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "custom",
            "region": "eu",
            "player_id": "b1",
            "mmr": 1490.0
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &party_pool,
        ENQUEUE_SOLO,
        json!({
            "game_mode": "custom",
            "region": "eu",
            "player_id": "b2",
            "mmr": 1505.0
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    dispatch(
        &party_pool,
        RUN_MATCHING,
        json!({ "game_mode": "custom", "region": "eu" }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    let pending = party_pool
        .load()
        .await
        .unwrap()
        .unwrap()
        .pending()
        .cloned()
        .expect("party proposal");
    let together = pending
        .teams
        .iter()
        .any(|team| team.contains(&"a1".into()) && team.contains(&"a2".into()));
    assert!(together, "{:?}", pending.teams);
}

#[tokio::test]
async fn skill_rating_elo_is_idempotent_on_match_id() {
    let clock = clock();
    let cell = mount_skill_rating(cell("SkillRating", "p1:ranked", &clock));
    dispatch(
        &cell,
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
        session("p1", "player"),
    )
    .await
    .unwrap();

    let denied = dispatch(
        &cell,
        APPLY_MATCH_OUTCOME,
        json!({
            "rating_id": "p1:ranked",
            "match_id": "m1",
            "score": 1.0,
            "opponents": [{ "rating": 1500.0, "rd": 30.0 }]
        }),
        session("p1", "player"),
    )
    .await;
    assert!(
        matches!(denied, Err(CausalDispatchError::Forbidden)),
        "{denied:?}"
    );

    dispatch(
        &cell,
        APPLY_MATCH_OUTCOME,
        json!({
            "rating_id": "p1:ranked",
            "match_id": "m1",
            "score": 1.0,
            "opponents": [{ "rating": 1500.0, "rd": 30.0 }]
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    let after = cell.load().await.unwrap().unwrap().state().rating;
    dispatch(
        &cell,
        APPLY_MATCH_OUTCOME,
        json!({
            "rating_id": "p1:ranked",
            "match_id": "m1",
            "score": 0.0,
            "opponents": [{ "rating": 1500.0, "rd": 30.0 }]
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.rating, after);
    assert_eq!(state.games_played, 1);
}

#[tokio::test]
async fn lobby_host_migration_voting_and_launch() {
    let clock = clock();
    let cell = mount_lobby(cell("Lobby", "lobby-1", &clock));
    dispatch(
        &cell,
        "lobby.create",
        json!({
            "lobby_id": "lobby-1",
            "kind": "custom",
            "visibility": VISIBILITY_INVITE_ONLY,
            "join_code": "JOIN42",
            "max_slots": 4,
            "map_options": ["dust", "forge"],
            "rule_options": ["standard"],
            "backfill": false
        }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "lobby.join",
        json!({ "lobby_id": "lobby-1", "join_code": "JOIN42" }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "lobby.vote_map",
        json!({ "lobby_id": "lobby-1", "choice": "forge" }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "lobby.leave",
        json!({ "lobby_id": "lobby-1" }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    assert_eq!(cell.load().await.unwrap().unwrap().state().host_id, "p2");

    dispatch(
        &cell,
        "lobby.set_ready",
        json!({ "lobby_id": "lobby-1", "ready": true }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "lobby.vote_map",
        json!({ "lobby_id": "lobby-1", "choice": "dust" }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "lobby.launch_match",
        json!({ "lobby_id": "lobby-1" }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.status, STATUS_LAUNCHED);
    assert_eq!(state.launch_map, "dust");
    let _ = LaunchMatch::COMMAND;
}

#[tokio::test]
async fn content_release_promotion_requires_content_admin_and_is_idempotent() {
    let clock = clock();
    let cell = mount_content_release(cell("ContentRelease", "stable", &clock));

    let denied = dispatch(
        &cell,
        PROMOTE,
        json!({ "channel": "stable", "version": "1.2.0", "notes": "ships" }),
        session("p1", "player"),
    )
    .await;
    assert!(
        matches!(denied, Err(CausalDispatchError::Forbidden)),
        "{denied:?}"
    );

    let admin = session("rel", "content-admin");
    let first = dispatch(
        &cell,
        PROMOTE,
        json!({ "channel": "stable", "version": "1.2.0", "notes": "ships" }),
        admin.clone(),
    )
    .await
    .unwrap();
    assert_eq!(first["version"], "1.2.0");
    assert_eq!(first["promoted_at_ms"], support::T0);

    let same = dispatch(
        &cell,
        PROMOTE,
        json!({ "channel": "stable", "version": "1.2.0", "notes": "ships" }),
        admin.clone(),
    )
    .await
    .unwrap();
    assert_eq!(same["promotions"], 1);

    clock.advance(std::time::Duration::from_millis(10));
    let next = dispatch(
        &cell,
        PROMOTE,
        json!({ "channel": "stable", "version": "1.3.0", "notes": "hotfix" }),
        admin,
    )
    .await
    .unwrap();
    assert_eq!(next["previous_version"], "1.2.0");
    assert_eq!(next["promotions"], 2);
}

#[tokio::test]
async fn store_purchase_uses_host_clock_and_session_entitlements() {
    let clock = clock();
    let cell = mount_store_offer(cell("StoreOffer", "starter", &clock));
    dispatch(
        &cell,
        CREATE_OFFER,
        json!({
            "offer_id": "starter",
            "item_def_id": "potion",
            "quantity": 1,
            "currency": "gold",
            "price": 5,
            "starts_at_ms": support::T0,
            "ends_at_ms": support::T0 + 1_000,
            "purchase_limit": 1,
            "entitlement": "founder"
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let forged = dispatch(
        &cell,
        PURCHASE,
        json!({
            "offer_id": "starter",
            "purchase_id": "buy-forged",
            "entitlements": ["founder"],
            "now_ms": support::T0
        }),
        session("p1", "player"),
    )
    .await;
    assert!(forged.is_err(), "{forged:?}");

    let missing = dispatch(
        &cell,
        PURCHASE,
        json!({ "offer_id": "starter", "purchase_id": "buy-1" }),
        session("p1", "player"),
    )
    .await;
    assert!(rejected_with(
        missing.as_ref().unwrap_err(),
        "entitlement required"
    ));

    let mut entitled = session("p1", "player");
    entitled.set(ENTITLEMENTS_CLAIM, "founder");
    dispatch(
        &cell,
        PURCHASE,
        json!({ "offer_id": "starter", "purchase_id": "buy-1" }),
        entitled.clone(),
    )
    .await
    .unwrap();
    assert_eq!(cell.load().await.unwrap().unwrap().purchases_of("p1"), 1);

    clock.advance(std::time::Duration::from_millis(1_000));
    let mut late_session = session("p2", "player");
    late_session.set(ENTITLEMENTS_CLAIM, "founder");
    let ended = dispatch(
        &cell,
        PURCHASE,
        json!({ "offer_id": "starter", "purchase_id": "buy-late" }),
        late_session,
    )
    .await;
    assert!(rejected_with(ended.as_ref().unwrap_err(), "ended"));
}

#[tokio::test]
async fn auction_deadline_is_enforced_on_the_host_clock() {
    let clock = clock();
    let cell = mount_auction_listing(cell("AuctionListing", "l-deadline", &clock));
    dispatch(
        &cell,
        CREATE_LISTING,
        json!({
            "listing_id": "l-deadline",
            "item_def_id": "sword",
            "instance_id": "",
            "quantity": 1,
            "currency": "gold",
            "min_bid": 10,
            "buyout": 40,
            "house_fee_bps": 0,
            "ends_at_ms": support::T0 + 50
        }),
        session("seller", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        PLACE_BID,
        json!({
            "listing_id": "l-deadline",
            "amount": 10,
            "hold_id": "h1"
        }),
        session("b1", "player"),
    )
    .await
    .unwrap();
    clock.advance(std::time::Duration::from_millis(50));
    let late = dispatch(
        &cell,
        PLACE_BID,
        json!({
            "listing_id": "l-deadline",
            "amount": 12,
            "hold_id": "h2"
        }),
        session("b2", "player"),
    )
    .await;
    assert!(rejected_with(late.as_ref().unwrap_err(), "has ended"));
}

#[tokio::test]
async fn player_cannot_debit_another_players_wallet() {
    let clock = clock();
    let cell = distributed_game_toolkit::wallet::mount_wallet(cell("Wallet", "p1", &clock));
    dispatch(
        &cell,
        "wallet.credit",
        json!({
            "player_id": "p1",
            "transaction_id": "mint-1",
            "currency": "gold",
            "amount": 20
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    let stolen = dispatch(
        &cell,
        "wallet.debit",
        json!({
            "player_id": "p1",
            "transaction_id": "steal-1",
            "currency": "gold",
            "amount": 5
        }),
        session("p2", "player"),
    )
    .await;
    assert!(stolen.is_err(), "{stolen:?}");
    let wallet = cell.load().await.unwrap().unwrap();
    assert_eq!(wallet.available("gold"), 20);
}

#[tokio::test]
async fn relationship_friend_block_and_mute_invariants() {
    let clock = clock();
    let cell =
        distributed_game_toolkit::social::mount_relationship(cell("Relationship", "p1", &clock));
    let player = session("p1", "player");
    dispatch(
        &cell,
        "relationship.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "relationship.send_friend_request",
        json!({ "player_id": "p1", "target_id": "p2" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "relationship.mute",
        json!({ "player_id": "p1", "target_id": "p3" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "relationship.block",
        json!({ "player_id": "p1", "target_id": "p2" }),
        player.clone(),
    )
    .await
    .unwrap();
    let blocked = dispatch(
        &cell,
        "relationship.send_friend_request",
        json!({ "player_id": "p1", "target_id": "p2" }),
        player,
    )
    .await;
    assert!(rejected_with(
        blocked.as_ref().unwrap_err(),
        "blocked player"
    ));
    let state = cell.load().await.unwrap().unwrap().state();
    assert_eq!(state.blocked, vec!["p2"]);
    assert_eq!(state.muted, vec!["p3"]);
    assert!(state.outgoing.is_empty());
}

#[tokio::test]
async fn player_mail_claim_is_idempotent() {
    let clock = clock();
    let cell =
        distributed_game_toolkit::social::mount_player_mail(cell("PlayerMail", "p1", &clock));
    dispatch(
        &cell,
        "player_mail.deliver",
        json!({
            "player_id": "p1",
            "mail_id": "m1",
            "kind": "system",
            "subject": "Gift",
            "body": "Enjoy",
            "attachments": [{ "kind": "currency", "id": "gold", "quantity": 5 }],
            "expires_at_ms": 0
        }),
        session("gm", "moderator"),
    )
    .await
    .unwrap();
    let first = dispatch(
        &cell,
        "player_mail.claim",
        json!({ "player_id": "p1", "mail_id": "m1" }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    assert!(first["last_claim_grants_json"]
        .as_str()
        .unwrap()
        .contains("gold"));
    let second = dispatch(
        &cell,
        "player_mail.claim",
        json!({ "player_id": "p1", "mail_id": "m1" }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    assert_eq!(second["unclaimed_count"], 0);
    assert_eq!(first["last_claimed_mail_id"], "m1");
    let claimed = cell
        .durable_outbox()
        .unwrap()
        .into_iter()
        .find(|message| message.event_type.contains("attachments_claimed"))
        .expect("claim publishes a durable occurrence");
    let envelope: serde_json::Value = serde_json::from_slice(&claimed.payload).unwrap();
    let body = envelope["body"].as_str().expect("state body");
    let decoded = String::from_utf8(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, body).unwrap(),
    )
    .unwrap();
    assert!(decoded.contains("gold"), "{decoded}");
    assert!(
        decoded.contains("\"last_claimed_mail_id\":\"m1\""),
        "{decoded}"
    );
}

#[tokio::test]
async fn progression_quest_and_season_pass_are_idempotent() {
    let clock = clock();
    let xp = distributed_game_toolkit::progression::mount_progression(cell(
        "Progression",
        "p1:combat",
        &clock,
    ));
    let player = session("p1", "player");
    let admin = session("admin", "admin");
    dispatch(
        &xp,
        "progression.open",
        json!({ "progression_id": "p1:combat", "track": "combat", "xp_per_level": 100 }),
        player.clone(),
    )
    .await
    .unwrap();
    let player_grant = dispatch(
        &xp,
        "progression.grant_xp",
        json!({ "progression_id": "p1:combat", "grant_id": "g1", "amount": 250 }),
        player.clone(),
    )
    .await;
    assert!(matches!(player_grant, Err(CausalDispatchError::Forbidden)));
    dispatch(
        &xp,
        "progression.grant_xp",
        json!({ "progression_id": "p1:combat", "grant_id": "g1", "amount": 250 }),
        admin.clone(),
    )
    .await
    .unwrap();
    let replay = dispatch(
        &xp,
        "progression.grant_xp",
        json!({ "progression_id": "p1:combat", "grant_id": "g1", "amount": 250 }),
        admin.clone(),
    )
    .await
    .unwrap();
    assert_eq!(replay["xp"], 250);
    assert_eq!(replay["level"], 2);

    let quests = distributed_game_toolkit::progression::mount_quest_tracker(cell(
        "QuestTracker",
        "p1",
        &clock,
    ));
    dispatch(
        &quests,
        "quest_tracker.initialize",
        json!({ "player_id": "p1" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &quests,
        "quest_tracker.accept",
        json!({
            "player_id": "p1",
            "quest_id": "q1",
            "cadence": "daily",
            "objectives": [{ "objective_id": "kills", "current": 0, "target": 1 }]
        }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &quests,
        "quest_tracker.advance",
        json!({
            "player_id": "p1",
            "quest_id": "q1",
            "objective_id": "kills",
            "amount": 1,
            "event_id": "e1"
        }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &quests,
        "quest_tracker.advance",
        json!({
            "player_id": "p1",
            "quest_id": "q1",
            "objective_id": "kills",
            "amount": 1,
            "event_id": "e1"
        }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &quests,
        "quest_tracker.complete",
        json!({ "player_id": "p1", "quest_id": "q1" }),
        player.clone(),
    )
    .await
    .unwrap();

    let pass = distributed_game_toolkit::progression::mount_season_pass(cell(
        "SeasonPass",
        "p1:s1",
        &clock,
    ));
    dispatch(
        &pass,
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
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &pass,
        "season_pass.grant_xp",
        json!({ "pass_id": "p1:s1", "grant_id": "sx1", "amount": 10 }),
        admin.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &pass,
        "season_pass.claim",
        json!({ "pass_id": "p1:s1", "tier": 1, "track": "free" }),
        player.clone(),
    )
    .await
    .unwrap();
    let claimed = dispatch(
        &pass,
        "season_pass.claim",
        json!({ "pass_id": "p1:s1", "tier": 1, "track": "free" }),
        player,
    )
    .await
    .unwrap();
    assert_eq!(claimed["claimed_free"], json!([1]));
}

#[tokio::test]
async fn leaderboard_ranks_and_season_rollover_freezes() {
    let clock = clock();
    let board =
        distributed_game_toolkit::leaderboard::mount_leaderboard(cell("Leaderboard", "b1", &clock));
    dispatch(
        &board,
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
    dispatch(
        &board,
        "leaderboard.submit",
        json!({ "board_id": "b1", "score": 10 }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    clock.advance(std::time::Duration::from_millis(5));
    dispatch(
        &board,
        "leaderboard.submit",
        json!({ "board_id": "b1", "score": 10 }),
        session("p2", "player"),
    )
    .await
    .unwrap();
    let state = board.load().await.unwrap().unwrap().state();
    assert!(state.entries_json.contains("\"player_id\":\"p1\""));
    let ranked: Vec<serde_json::Value> = serde_json::from_str(&state.entries_json).unwrap();
    assert_eq!(ranked[0]["player_id"], "p1");

    dispatch(
        &board,
        "leaderboard.freeze",
        json!({ "board_id": "b1" }),
        session("admin", "admin"),
    )
    .await
    .unwrap();

    let rollover = distributed_game_toolkit::leaderboard::mount_season_rollover(cell(
        "SeasonRollover",
        "s1",
        &clock,
    ));
    dispatch(
        &rollover,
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
    let closed = dispatch(
        &rollover,
        "season_rollover.close",
        json!({
            "season_id": "s1",
            "snapshot": ranked
        }),
        session("admin", "admin"),
    )
    .await
    .unwrap();
    assert_eq!(closed["status"], "closed");
    assert!(closed["rewards_json"].as_str().unwrap().contains("gold"));
}

#[tokio::test]
async fn sanctions_apply_appeal_revoke_and_active_helper() {
    let clock = clock();
    let sanctions =
        distributed_game_toolkit::sanctions::mount_sanction(cell("Sanction", "p1", &clock));
    dispatch(
        &sanctions,
        "sanction.apply",
        json!({
            "player_id": "p1",
            "sanction_id": "s1",
            "kind": "mute",
            "reason": "spam",
            "duration_ms": 60_000
        }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();
    let applied = sanctions.load().await.unwrap().unwrap();
    assert!(applied.state_at(support::T0).muted);
    dispatch(
        &sanctions,
        "sanction.appeal",
        json!({ "player_id": "p1", "sanction_id": "s1", "appeal": "sorry" }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &sanctions,
        "sanction.revoke",
        json!({ "player_id": "p1", "sanction_id": "s1", "reason": "ok" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();
    let ledger = sanctions.load().await.unwrap().unwrap();
    assert!(!ledger.state_at(support::T0).muted);
    assert!(distributed_game_toolkit::active_sanctions(ledger.records(), support::T0).is_empty());
    assert!(ledger.trail().len() >= 3);

    let reports = distributed_game_toolkit::sanctions::mount_player_report(cell(
        "PlayerReport",
        "r1",
        &clock,
    ));
    dispatch(
        &reports,
        "player_report.submit",
        json!({
            "report_id": "r1",
            "subject_id": "p2",
            "category": "cheat",
            "evidence": ["replay-1"],
            "details": "speed"
        }),
        session("p1", "player"),
    )
    .await
    .unwrap();
    dispatch(
        &reports,
        "player_report.resolve",
        json!({ "report_id": "r1", "status": "upheld", "resolution": "confirmed" }),
        session("mod", "moderator"),
    )
    .await
    .unwrap();
    assert_eq!(
        reports.load().await.unwrap().unwrap().state().status,
        "upheld"
    );
}
