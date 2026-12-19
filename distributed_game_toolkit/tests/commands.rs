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
use distributed_game_toolkit::party::mount_party;
use distributed_game_toolkit::play_session::{
    mount_play_session, DISCONNECT, HEARTBEAT, LOGIN, STATUS_CONNECTED, STATUS_DISCONNECTED,
};
use distributed_game_toolkit::player_profile::mount_player_profile;
use distributed_game_toolkit::roles::ENTITLEMENTS_CLAIM;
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
        json!({ "display_name": "Ada", "handle": "ada" }),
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
        json!({ "display_name": "Ada", "handle": "Ada_1" }),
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
        json!({ "display_name": "Ada Lovelace" }),
        player.clone(),
    )
    .await
    .unwrap();
    let replay = dispatch_id(
        &cell,
        "player_profile.rename",
        replay_id,
        json!({ "display_name": "Ada Lovelace" }),
        player.clone(),
    )
    .await
    .unwrap();
    assert_eq!(first, replay);

    dispatch(
        &cell,
        "player_profile.rename",
        json!({ "display_name": "Ada Lovelace" }),
        player.clone(),
    )
    .await
    .unwrap();

    let stolen = dispatch(
        &cell,
        "player_profile.rename",
        json!({ "display_name": "Eve" }),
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
        json!({ "key": "title", "value": "captain" }),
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
        json!({}),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.mute",
        json!({ "target_id": "p2" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.mute",
        json!({ "target_id": "p2" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.block",
        json!({ "target_id": "p3" }),
        player.clone(),
    )
    .await
    .unwrap();
    dispatch(
        &cell,
        "communication_preferences.set_chat",
        json!({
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
        json!({ "target_id": "p2" }),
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
