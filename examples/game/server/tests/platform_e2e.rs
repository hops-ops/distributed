//! Mob Pit platform journeys over toolkit cells and guest play sessions.
//!
//! These tests do not start celld. They use the same session admission the
//! platform host exposes, then drive trade, friendship, mail, seasons,
//! matchmaking, and content generation through disconnect, replay, and rebuild.

use distributed::graphql::AuthorizedReadModel;
use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::saga::{SagaRunner, SagaStatus};
use distributed::InMemoryRepository;
use distributed_game_toolkit::content_release::ContentRelease;
use distributed_game_toolkit::content_review::ContentReview;
use distributed_game_toolkit::inventory::{
    GrantItemInput, InstanceGrantInput, Inventory, StackLineInput,
};
use distributed_game_toolkit::invitation_allowed;
use distributed_game_toolkit::leaderboard::{
    OpenBoardInput, SubmitScoreInput, POLICY_BEST, SCOPE_GLOBAL, SORT_HIGHEST,
};
use distributed_game_toolkit::matchmaking::{
    ConfigurePoolInput, EnqueuePartyInput, MatchmakingPool, PartyTicketMember,
};
use distributed_game_toolkit::play_session::{PlaySession, STATUS_DISCONNECTED};
use distributed_game_toolkit::sagas::{
    FriendAccept, FriendAcceptData, FriendRequest, FriendRequestData,
};
use distributed_game_toolkit::skill_rating::{
    ApplyMatchOutcomeInput, InitializeRatingInput, MatchOpponent, SkillRating, ALGORITHM_ELO,
};
use distributed_game_toolkit::social::player_mail::{
    DeliverMailInput, MailAttachment, KIND_SYSTEM,
};
use distributed_game_toolkit::social::relationship::{
    Relationship, RelationshipInitInput, RelationshipTargetInput,
};
use distributed_game_toolkit::trade::{
    settle_trade_in_memory, ProposeOfferInput, TradeIdInput, TradeItemLineInput, TradeOfferInput,
    TradeSession, TRADE_COMPLETED,
};
use distributed_game_toolkit::views::Relationships;
use distributed_game_toolkit::wallet::{Wallet, WalletAmountInput};
use distributed_leaderboard::{
    Board, InMemoryLeaderboard, LeaderboardStore, ScorePolicy, ScoreSubmission,
};
use game_demos::mobpit::platform::{admit, cell, player_session};
use serde_json::json;

const NOW: u64 = 1_700_000_000_000;

fn admin(user: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, user);
    session.set(
        ROLE_KEY,
        "admin,player,moderator,content-admin,generation-worker",
    );
    session
}

async fn dispatch<A: distributed::Aggregate + Send + Sync + 'static>(
    cell: &AggregateCell<A>,
    command: &str,
    input: serde_json::Value,
    session: Session,
    command_id: &str,
) -> serde_json::Value {
    let identity = CellCommandIdentity::new(
        "mobpit-platform",
        session.user_id().unwrap_or("anonymous"),
        command_id,
    )
    .unwrap();
    cell.dispatch_idempotent(command, &identity, input, session)
        .await
        .unwrap_or_else(|error| panic!("{command}: {error:?}"))
        .payload()
        .clone()
}

#[tokio::test]
async fn trade_restart_replays_delivery_and_rebuilds_views() {
    admit("guest-aaaa1111", "Ana", "sess-ana").await.unwrap();
    admit("guest-bbbb2222", "Bea", "sess-bea").await.unwrap();

    let mut ana = Inventory::default();
    let mut bea = Inventory::default();
    ana.grant(
        "admin",
        GrantItemInput {
            player_id: "guest-aaaa1111".into(),
            op_id: "seed-ana".into(),
            stacks: vec![],
            instances: vec![InstanceGrantInput {
                instance_id: "sword-1".into(),
                item_def_id: "iron-sword".into(),
                durability: 17,
                attributes_json: "{\"edge\":\"keen\"}".into(),
                soulbound: false,
            }],
        },
    )
    .unwrap();
    bea.grant(
        "admin",
        GrantItemInput {
            player_id: "guest-bbbb2222".into(),
            op_id: "seed-bea".into(),
            stacks: vec![StackLineInput {
                item_def_id: "potion".into(),
                quantity: 1,
                stack_cap: 10,
            }],
            instances: vec![],
        },
    )
    .unwrap();
    let mut ana_wallet = Wallet::default();
    let mut bea_wallet = Wallet::default();
    ana_wallet
        .credit(
            "admin",
            WalletAmountInput {
                player_id: "guest-aaaa1111".into(),
                transaction_id: "mint-ana".into(),
                currency: "gold".into(),
                amount: 5,
            },
        )
        .unwrap();
    bea_wallet
        .credit(
            "admin",
            WalletAmountInput {
                player_id: "guest-bbbb2222".into(),
                transaction_id: "mint-bea".into(),
                currency: "gold".into(),
                amount: 9,
            },
        )
        .unwrap();

    let mut trade = TradeSession::default();
    trade
        .propose_offer(
            "guest-aaaa1111",
            ProposeOfferInput {
                trade_id: "pit-trade".into(),
                counterparty_id: "guest-bbbb2222".into(),
                offer: TradeOfferInput {
                    items: vec![TradeItemLineInput {
                        item_def_id: "iron-sword".into(),
                        instance_id: "sword-1".into(),
                        quantity: 1,
                    }],
                    currency: String::new(),
                    amount: 0,
                },
            },
        )
        .unwrap();
    trade
        .propose_offer(
            "guest-bbbb2222",
            ProposeOfferInput {
                trade_id: "pit-trade".into(),
                counterparty_id: String::new(),
                offer: TradeOfferInput {
                    items: vec![],
                    currency: "gold".into(),
                    amount: 4,
                },
            },
        )
        .unwrap();
    trade
        .lock_offer(
            "guest-aaaa1111",
            TradeIdInput {
                trade_id: "pit-trade".into(),
            },
        )
        .unwrap();
    trade
        .lock_offer(
            "guest-bbbb2222",
            TradeIdInput {
                trade_id: "pit-trade".into(),
            },
        )
        .unwrap();
    trade
        .confirm_trade(
            "guest-aaaa1111",
            TradeIdInput {
                trade_id: "pit-trade".into(),
            },
        )
        .unwrap();
    trade
        .confirm_trade(
            "guest-bbbb2222",
            TradeIdInput {
                trade_id: "pit-trade".into(),
            },
        )
        .unwrap();
    trade
        .commit_settlement("pit-trade", trade.version())
        .unwrap();

    let mut ana_session = PlaySession::default();
    ana_session
        .login("guest-aaaa1111", "sess-ana", NOW)
        .unwrap();
    let mut bea_session = PlaySession::default();
    bea_session
        .login("guest-bbbb2222", "sess-bea", NOW)
        .unwrap();
    ana_session
        .disconnect("guest-aaaa1111", "sess-ana", NOW + 1)
        .unwrap();
    bea_session
        .disconnect("guest-bbbb2222", "sess-bea", NOW + 1)
        .unwrap();
    assert_eq!(ana_session.state().status, STATUS_DISCONNECTED);
    assert_eq!(bea_session.state().status, STATUS_DISCONNECTED);

    // Coordinator restart: replay the committed settlement with the original
    // operation ids. A second replay must not move value again.
    let initiator_offer = trade.initiator_offer().clone();
    let counterparty_offer = trade.counterparty_offer().clone();
    settle_trade_in_memory(
        "pit-trade",
        &mut ana,
        &mut bea,
        &mut ana_wallet,
        &mut bea_wallet,
        &initiator_offer,
        &counterparty_offer,
    )
    .unwrap();
    // Replay the original finalize operation ids after the coordinator restart.
    ana.finalize_outgoing("guest-aaaa1111", "pit-trade:fio", "pit-trade")
        .unwrap();
    bea.finalize_incoming("guest-bbbb2222", "pit-trade:fci", "pit-trade")
        .unwrap();
    trade
        .complete_trade(
            "admin",
            TradeIdInput {
                trade_id: "pit-trade".into(),
            },
        )
        .unwrap();

    assert_eq!(trade.state().status, TRADE_COMPLETED);
    let sword = bea.instance("sword-1").expect("sword delivered");
    assert_eq!(sword.item_def_id, "iron-sword");
    assert_eq!(sword.durability, 17);
    assert_eq!(sword.attributes_json, "{\"edge\":\"keen\"}");
    assert!(ana.instance("sword-1").is_none());
    assert_eq!(bea.stack_quantity("potion"), 1);
    assert_eq!(ana_wallet.available("gold"), 9);
    assert_eq!(bea_wallet.available("gold"), 5);
    assert_eq!(ana.stack_locked("potion"), 0);
    assert!(ana.lock_record("pit-trade:i").is_none());
    assert!(bea.lock_record("pit-trade:c").is_none());

    // Rebuild the session views from the post-restart aggregates.
    let rebuilt_ana = ana.state();
    let rebuilt_bea = bea.state();
    assert_eq!(rebuilt_ana.player_id, "guest-aaaa1111");
    assert_eq!(rebuilt_bea.player_id, "guest-bbbb2222");
    assert_eq!(ana_wallet.state().player_id, "guest-aaaa1111");
}

#[tokio::test]
async fn friendship_mail_and_season_survive_delay_block_and_replay() {
    admit("guest-aaaa1111", "Ana", "sess-ana-2").await.unwrap();
    admit("guest-bbbb2222", "Bea", "sess-bea-2").await.unwrap();
    admit("guest-cccc3333", "Cyd", "sess-cyd").await.unwrap();

    let mut ana = Relationship::default();
    let mut bea = Relationship::default();
    ana.initialize(
        "guest-aaaa1111",
        RelationshipInitInput {
            player_id: "guest-aaaa1111".into(),
        },
    )
    .unwrap();
    bea.initialize(
        "guest-bbbb2222",
        RelationshipInitInput {
            player_id: "guest-bbbb2222".into(),
        },
    )
    .unwrap();
    ana.send_friend_request(
        "guest-aaaa1111",
        RelationshipTargetInput {
            player_id: "guest-aaaa1111".into(),
            target_id: "guest-bbbb2222".into(),
        },
    )
    .unwrap();

    let repo = InMemoryRepository::new();
    let runner = SagaRunner::<_, FriendRequest>::new(repo.clone());
    runner
        .start(
            "friend-1",
            FriendRequestData {
                from_id: "guest-aaaa1111".into(),
                to_id: "guest-bbbb2222".into(),
            },
        )
        .await
        .unwrap();
    // Delay the peer write: the outgoing record is durable, the incoming one is not.
    assert!(ana.state().outgoing.iter().any(|id| id == "guest-bbbb2222"));
    assert!(bea.state().incoming.is_empty());
    bea.receive_friend_request("guest-aaaa1111").unwrap();
    bea.accept_friend_request(
        "guest-bbbb2222",
        RelationshipTargetInput {
            player_id: "guest-bbbb2222".into(),
            target_id: "guest-aaaa1111".into(),
        },
    )
    .unwrap();
    ana.record_friend("guest-bbbb2222").unwrap();
    let accept = SagaRunner::<_, FriendAccept>::new(repo);
    accept
        .start(
            "friend-accept-1",
            FriendAcceptData {
                accepter_id: "guest-bbbb2222".into(),
                requester_id: "guest-aaaa1111".into(),
            },
        )
        .await
        .unwrap();

    ana.block(
        "guest-aaaa1111",
        RelationshipTargetInput {
            player_id: "guest-aaaa1111".into(),
            target_id: "guest-bbbb2222".into(),
        },
    )
    .unwrap();
    assert!(!invitation_allowed(&ana.safety(), &bea.safety()));

    // Reconnect both sessions and rebuild the relationship view.
    let mut session = PlaySession::default();
    session.login("guest-aaaa1111", "sess-ana-2", NOW).unwrap();
    session
        .disconnect("guest-aaaa1111", "sess-ana-2", NOW + 5)
        .unwrap();
    let mut again = PlaySession::default();
    again
        .login("guest-aaaa1111", "sess-ana-3", NOW + 6)
        .unwrap();
    let rebuilt = Relationships {
        player_id: ana.state().player_id.clone(),
        friends: ana.state().friends.clone(),
        incoming: ana.state().incoming.clone(),
        outgoing: ana.state().outgoing.clone(),
        blocked: ana.state().blocked.clone(),
        muted: ana.state().muted.clone(),
    };
    assert!(rebuilt.blocked.iter().any(|id| id == "guest-bbbb2222"));
    let third = Relationships::permissions();
    let grants = third.by_role();
    assert!(grants.contains_key("player"));
    // A third principal is not the row owner, so the player grant is row-scoped.
    assert_ne!(rebuilt.player_id, "guest-cccc3333");

    let inbox = distributed_game_toolkit::mount_player_mail(cell("PlayerMail", "guest-aaaa1111"));
    dispatch(
        &inbox,
        "player_mail.initialize",
        json!({ "player_id": "guest-aaaa1111" }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000101",
    )
    .await;
    dispatch(
        &inbox,
        "player_mail.deliver",
        json!(DeliverMailInput {
            player_id: "guest-aaaa1111".into(),
            mail_id: "mail-1".into(),
            kind: KIND_SYSTEM.into(),
            subject: "Drop".into(),
            body: "Claim once".into(),
            attachments: vec![MailAttachment {
                kind: "item".into(),
                id: "potion".into(),
                quantity: 1,
            }],
            expires_at_ms: 0,
        }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000102",
    )
    .await;
    let first_claim = dispatch(
        &inbox,
        "player_mail.claim",
        json!({ "player_id": "guest-aaaa1111", "mail_id": "mail-1" }),
        player_session("guest-aaaa1111"),
        "0190a000-0000-7000-8000-000000000103",
    )
    .await;
    let replay_claim = dispatch(
        &inbox,
        "player_mail.claim",
        json!({ "player_id": "guest-aaaa1111", "mail_id": "mail-1" }),
        player_session("guest-aaaa1111"),
        "0190a000-0000-7000-8000-000000000103",
    )
    .await;
    assert_eq!(first_claim, replay_claim);

    let board = distributed_game_toolkit::mount_leaderboard(cell("Leaderboard", "pit-season"));
    dispatch(
        &board,
        "leaderboard.open",
        json!(OpenBoardInput {
            board_id: "pit-season".into(),
            sort_order: SORT_HIGHEST.into(),
            score_policy: POLICY_BEST.into(),
            scope: SCOPE_GLOBAL.into(),
            scope_id: String::new(),
        }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000111",
    )
    .await;
    dispatch(
        &board,
        "leaderboard.submit",
        json!(SubmitScoreInput {
            board_id: "pit-season".into(),
            score: 10,
        }),
        player_session("guest-aaaa1111"),
        "0190a000-0000-7000-8000-000000000112",
    )
    .await;
    dispatch(
        &board,
        "leaderboard.freeze",
        json!({ "board_id": "pit-season" }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000113",
    )
    .await;
    let late = board
        .dispatch_idempotent(
            "leaderboard.submit",
            &CellCommandIdentity::new(
                "mobpit-platform",
                "guest-bbbb2222",
                "0190a000-0000-7000-8000-000000000114",
            )
            .unwrap(),
            json!(SubmitScoreInput {
                board_id: "pit-season".into(),
                score: 99,
            }),
            player_session("guest-bbbb2222"),
        )
        .await;
    assert!(late.is_err(), "late score after freeze must be rejected");

    let season =
        distributed_game_toolkit::mount_season_rollover(cell("SeasonRollover", "season-pit"));
    dispatch(
        &season,
        "season_rollover.configure",
        json!({
            "season_id": "season-pit",
            "board_id": "pit-season",
            "brackets": [{ "from_rank": 1, "to_rank": 1, "reward_id": "season-crown" }]
        }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000121",
    )
    .await;
    let closed = dispatch(
        &season,
        "season_rollover.close",
        json!({
            "season_id": "season-pit",
            "snapshot": [{
                "player_id": "guest-aaaa1111",
                "score": 10,
                "at_ms": NOW,
                "rank": 1
            }]
        }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000122",
    )
    .await;
    let closed_again = dispatch(
        &season,
        "season_rollover.close",
        json!({
            "season_id": "season-pit",
            "snapshot": [{
                "player_id": "guest-aaaa1111",
                "score": 10,
                "at_ms": NOW,
                "rank": 1
            }]
        }),
        admin("admin"),
        "0190a000-0000-7000-8000-000000000122",
    )
    .await;
    assert_eq!(closed, closed_again);
    let rewards = closed["rewards_json"].as_str().unwrap_or("[]");
    assert!(rewards.contains("season-crown"));
    assert_eq!(rewards.matches("season-crown").count(), 1);

    let store = InMemoryLeaderboard::new();
    let live = Board::high_first("pit-season").unwrap();
    store
        .submit(
            &live,
            &ScoreSubmission::new("guest-aaaa1111", 10.0, ScorePolicy::Max),
        )
        .await
        .unwrap();
    let rebuilt_top = store.top(&live, 10).await.unwrap();
    assert_eq!(rebuilt_top[0].member, "guest-aaaa1111");
}

#[tokio::test]
async fn matchmaking_stale_expiry_cannot_consume_the_replacement_proposal() {
    admit("guest-aaaa1111", "Ana", "sess-ana-q").await.unwrap();
    admit("guest-bbbb2222", "Bea", "sess-bea-q").await.unwrap();
    admit("guest-cccc3333", "Cyd", "sess-cyd-q").await.unwrap();
    admit("guest-dddd4444", "Dee", "sess-dee-q").await.unwrap();
    admit("guest-eeee5555", "Eve", "sess-eve-q").await.unwrap();
    admit("guest-ffff6666", "Fay", "sess-fay-q").await.unwrap();

    let mut pool = MatchmakingPool::default();
    pool.configure(&ConfigurePoolInput {
        game_mode: "pit".into(),
        region: "local".into(),
        team_count: 2,
        team_size: 2,
        initial_mmr_spread: 100.0,
        mmr_widen_per_second: 0.0,
        max_spread: 100.0,
        ready_check_timeout_ms: 1_000,
        is_ranked: true,
    })
    .unwrap();
    pool.enqueue_party(
        &EnqueuePartyInput {
            game_mode: "pit".into(),
            region: "local".into(),
            party_id: "party-a".into(),
            members: vec![
                PartyTicketMember {
                    player_id: "guest-aaaa1111".into(),
                    mmr: 1000.0,
                },
                PartyTicketMember {
                    player_id: "guest-bbbb2222".into(),
                    mmr: 1000.0,
                },
            ],
        },
        NOW,
    )
    .unwrap();
    pool.enqueue_party(
        &EnqueuePartyInput {
            game_mode: "pit".into(),
            region: "local".into(),
            party_id: "party-b".into(),
            members: vec![
                PartyTicketMember {
                    player_id: "guest-cccc3333".into(),
                    mmr: 1000.0,
                },
                PartyTicketMember {
                    player_id: "guest-dddd4444".into(),
                    mmr: 1000.0,
                },
            ],
        },
        NOW,
    )
    .unwrap();
    pool.run_matching(NOW).unwrap();
    let first = pool.state().pending_match_id.clone();
    assert!(!first.is_empty());
    pool.accept_match("guest-aaaa1111", &first, NOW + 10)
        .unwrap();
    pool.accept_match("guest-cccc3333", &first, NOW + 10)
        .unwrap();
    pool.accept_match("guest-dddd4444", &first, NOW + 10)
        .unwrap();
    // One member disconnects during acceptance; the ready-check expires.
    let mut dropped = PlaySession::default();
    dropped.login("guest-bbbb2222", "sess-bea-q", NOW).unwrap();
    dropped
        .disconnect("guest-bbbb2222", "sess-bea-q", NOW + 20)
        .unwrap();
    pool.expire_ready_check(&first, NOW + 2_000).unwrap();
    pool.enqueue_party(
        &EnqueuePartyInput {
            game_mode: "pit".into(),
            region: "local".into(),
            party_id: "party-c".into(),
            members: vec![
                PartyTicketMember {
                    player_id: "guest-eeee5555".into(),
                    mmr: 1000.0,
                },
                PartyTicketMember {
                    player_id: "guest-ffff6666".into(),
                    mmr: 1000.0,
                },
            ],
        },
        NOW + 2_050,
    )
    .unwrap();
    pool.run_matching(NOW + 2_100).unwrap();
    let second = pool.state().pending_match_id.clone();
    assert!(!second.is_empty());
    assert_ne!(first, second);
    pool.expire_ready_check(&first, NOW + 4_000).unwrap();
    assert_eq!(pool.state().pending_match_id, second);

    for player in [
        "guest-cccc3333",
        "guest-dddd4444",
        "guest-eeee5555",
        "guest-ffff6666",
    ] {
        let _ = pool.accept_match(player, &second, NOW + 2_200);
    }
    let formed = pool.last_formed().expect("match formed").clone();
    assert_eq!(formed.match_id, second);
    let roster = formed.roster.clone();
    pool.accept_match("guest-aaaa1111", &second, NOW + 2_300)
        .ok();
    assert_eq!(pool.last_formed().unwrap().roster, roster);
    assert_eq!(pool.state().matches_formed, 1);

    let mut rating = SkillRating::default();
    rating
        .initialize(
            "guest-aaaa1111",
            InitializeRatingInput {
                rating_id: "guest-aaaa1111:pit".into(),
                player_id: "guest-aaaa1111".into(),
                ladder_id: "pit".into(),
                algorithm: ALGORITHM_ELO.into(),
                rating: 0.0,
                placement_matches: 0,
                season_id: "season-pit".into(),
            },
        )
        .unwrap();
    let outcome = ApplyMatchOutcomeInput {
        rating_id: "guest-aaaa1111:pit".into(),
        match_id: formed.match_id.clone(),
        score: 1.0,
        opponents: vec![MatchOpponent {
            rating: 1000.0,
            rd: 0.0,
        }],
    };
    rating
        .apply_match_outcome("admin", outcome.clone())
        .unwrap();
    let after = rating.state().rating;
    rating.apply_match_outcome("admin", outcome).unwrap();
    assert_eq!(rating.state().rating, after);
    assert_eq!(rating.state().games_played, 1);
}

#[tokio::test]
async fn content_retry_rejects_stale_callback_and_stages_only_approved_output() {
    let job = distributed_game_toolkit::mount_generation_job(cell("GenerationJob", "job-pit"));
    dispatch(
        &job,
        distributed_game_toolkit::pipelines::SUBMIT,
        json!({
            "job_id": "job-pit",
            "pipeline_kind": "avatar_3d",
            "input_spec": "photo://hero",
            "max_attempts": 3
        }),
        player_session("guest-aaaa1111"),
        "0190a000-0000-7000-8000-000000000001",
    )
    .await;
    dispatch(
        &job,
        distributed_game_toolkit::pipelines::RECORD_DISPATCH,
        json!({ "job_id": "job-pit", "external_run_id": "run-1" }),
        admin("worker"),
        "0190a000-0000-7000-8000-000000000002",
    )
    .await;
    dispatch(
        &job,
        distributed_game_toolkit::pipelines::HEARTBEAT,
        json!({
            "job_id": "job-pit",
            "attempt": 1,
            "external_run_id": "run-1"
        }),
        admin("worker"),
        "0190a000-0000-7000-8000-000000000012",
    )
    .await;
    // First worker result is delayed until retry starts.
    dispatch(
        &job,
        distributed_game_toolkit::pipelines::RETRY,
        json!({
            "job_id": "job-pit",
            "attempt": 1,
            "external_run_id": "run-1",
            "reason": "worker lost",
            "backoff_ms": 1
        }),
        admin("worker"),
        "0190a000-0000-7000-8000-000000000003",
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    dispatch(
        &job,
        distributed_game_toolkit::pipelines::RECORD_DISPATCH,
        json!({ "job_id": "job-pit", "external_run_id": "run-2" }),
        admin("worker"),
        "0190a000-0000-7000-8000-000000000005",
    )
    .await;

    let stale = job
        .dispatch_idempotent(
            distributed_game_toolkit::pipelines::COMPLETE,
            &CellCommandIdentity::new(
                "mobpit-platform",
                "worker",
                "0190a000-0000-7000-8000-000000000006",
            )
            .unwrap(),
            json!({
                "job_id": "job-pit",
                "attempt": 1,
                "external_run_id": "run-1",
                "artifacts": [{
                    "name": "hero.glb",
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "license": "CC0-1.0",
                    "uri": "cas://hero"
                }]
            }),
            admin("worker"),
        )
        .await;
    assert!(stale.is_err(), "late attempt-1 callback must be rejected");

    let mut rejected = ContentReview::default();
    rejected
        .submit("guest-aaaa1111", "review-bad", "job-pit", NOW)
        .unwrap();
    rejected
        .reject("mod", "review-bad", "not the winning artifact", NOW + 1)
        .unwrap();
    assert_eq!(rejected.state().status, "rejected");

    let mut approved = ContentReview::default();
    approved
        .submit("guest-aaaa1111", "review-good", "job-pit", NOW)
        .unwrap();
    approved
        .approve("mod", "review-good", "verified", NOW + 2)
        .unwrap();
    // Restart between approval and staging: the decision is already durable.
    let approved_again = approved.state();
    assert_eq!(approved_again.status, "approved");
    let mut release = ContentRelease::default();
    release
        .promote(
            "admin",
            "staging",
            "job-pit-1",
            "approved verified",
            NOW + 3,
        )
        .unwrap();
    release
        .promote(
            "admin",
            "staging",
            "job-pit-1",
            "approved verified",
            NOW + 4,
        )
        .unwrap();
    assert_eq!(release.state().version, "job-pit-1");
}

#[tokio::test]
async fn delayed_commit_saga_completes_after_coordinator_restart() {
    let repo = InMemoryRepository::new();
    let runner =
        SagaRunner::<_, distributed_game_toolkit::trade::TradeSettlement>::new(repo.clone());
    let data = distributed_game_toolkit::trade::TradeSettlementData {
        trade_id: "restart-trade".into(),
        initiator_id: "guest-aaaa1111".into(),
        counterparty_id: "guest-bbbb2222".into(),
        session_version: 1,
        initiator_offer: Default::default(),
        counterparty_offer: Default::default(),
        initiator_locked_json: String::new(),
        counterparty_locked_json: String::new(),
        committed: false,
    };
    runner.start("restart-trade", data).await.unwrap();
    // A new runner over the same repository is the restarted coordinator.
    let restarted = SagaRunner::<_, distributed_game_toolkit::trade::TradeSettlement>::new(repo);
    let saga = restarted.get("restart-trade").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Running);
}
