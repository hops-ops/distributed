//! Saga runner coverage for mail delivery and friendship compensation.

#[path = "support/mod.rs"]
mod support;

use distributed::microsvc::{Session, TRANSPORT_MESSAGE_ID_CLAIM, TRANSPORT_ROLE};
use distributed::outbox::OutboxMessage;
use distributed::saga::{SagaMessage, SagaRunner, SagaStatus, SAGA_REPLY};
use distributed::InMemoryRepository;
use distributed_game_toolkit::leaderboard::{mount_leaderboard, mount_season_rollover};
use distributed_game_toolkit::sagas::{
    FriendRequest, FriendRequestData, MailDeliver, SeasonClose, SeasonCloseData,
};
use distributed_game_toolkit::social::player_mail::DeliverMailInput;
use distributed_game_toolkit::social::relationship::{CANCEL_INCOMING, RECORD_INCOMING};
use distributed_game_toolkit::social::{mount_player_mail, mount_relationship};
use serde_json::json;
use support::{cell, clock, dispatch, session};

fn saga_session(command: &OutboxMessage) -> Session {
    let mut session = session("saga", TRANSPORT_ROLE);
    session.set(TRANSPORT_MESSAGE_ID_CLAIM, command.id());
    for (key, value) in &command.metadata {
        session.set(key, value);
    }
    session
}

fn reply_from(cell_outbox: Vec<OutboxMessage>) -> OutboxMessage {
    cell_outbox
        .into_iter()
        .find(|message| message.event_type == SAGA_REPLY)
        .expect("participant stages a saga reply")
}

#[tokio::test]
async fn mail_deliver_completes_through_the_saga_runner() {
    let clock = clock();
    let repo = InMemoryRepository::new();
    let runner = SagaRunner::<_, MailDeliver, _>::with_clock(repo, clock.clone());
    let data = DeliverMailInput {
        player_id: "p1".into(),
        mail_id: "m1".into(),
        kind: "system".into(),
        subject: "Gift".into(),
        body: "Enjoy".into(),
        attachments: Vec::new(),
        expires_at_ms: 0,
    };
    let started = runner.start("mail-1", data).await.unwrap();
    assert_eq!(started.messages.len(), 1);
    let command = &started.messages[0];
    assert_eq!(command.event_type, "player_mail.deliver");

    let inbox = mount_player_mail(cell("PlayerMail", "p1", &clock));
    dispatch(
        &inbox,
        &command.event_type,
        serde_json::from_slice(&command.payload).unwrap(),
        saga_session(command),
    )
    .await
    .unwrap();
    let reply = reply_from(inbox.durable_outbox().unwrap());
    runner
        .handle(&SagaMessage::from_outbox(&reply).unwrap())
        .await
        .unwrap();
    let saga = runner.get("mail-1").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Completed);
    let state = inbox.load().await.unwrap().unwrap().state();
    assert_eq!(state.message_count, 1);
}

#[tokio::test]
async fn friend_request_records_both_cells_through_the_saga_runner() {
    let clock = clock();
    let repo = InMemoryRepository::new();
    let runner = SagaRunner::<_, FriendRequest, _>::with_clock(repo, clock.clone());
    let started = runner
        .start(
            "fr-1",
            FriendRequestData {
                from_id: "p1".into(),
                to_id: "p2".into(),
            },
        )
        .await
        .unwrap();
    let outgoing = &started.messages[0];
    let sender = mount_relationship(cell("Relationship", "p1", &clock));
    dispatch(
        &sender,
        &outgoing.event_type,
        serde_json::from_slice(&outgoing.payload).unwrap(),
        saga_session(outgoing),
    )
    .await
    .unwrap();
    let next = runner
        .handle(&SagaMessage::from_outbox(&reply_from(sender.durable_outbox().unwrap())).unwrap())
        .await
        .unwrap();
    let incoming = &next.messages[0];
    assert_eq!(incoming.event_type, RECORD_INCOMING);
    let recipient = mount_relationship(cell("Relationship", "p2", &clock));
    dispatch(
        &recipient,
        &incoming.event_type,
        serde_json::from_slice(&incoming.payload).unwrap(),
        saga_session(incoming),
    )
    .await
    .unwrap();
    runner
        .handle(
            &SagaMessage::from_outbox(&reply_from(recipient.durable_outbox().unwrap())).unwrap(),
        )
        .await
        .unwrap();
    let saga = runner.get("fr-1").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Completed);
    assert_eq!(
        sender.load().await.unwrap().unwrap().state().outgoing,
        vec!["p2"]
    );
    assert_eq!(
        recipient.load().await.unwrap().unwrap().state().incoming,
        vec!["p1"]
    );
}

#[tokio::test]
async fn late_incoming_after_compensation_does_not_create_a_ghost_request() {
    let clock = clock();
    let recipient = mount_relationship(cell("Relationship", "p2", &clock));
    let mut action = session("saga", TRANSPORT_ROLE);
    action.set(TRANSPORT_MESSAGE_ID_CLAIM, "cmd-action");
    action.set("saga-id", "fr-late");
    action.set("saga-type", "game.friend_request");
    action.set("saga-step", "record_incoming");
    action.set("saga-phase", "action");
    action.set("saga-attempt", "1");
    action.set("saga-reply-to", "game-friend-request-saga");

    dispatch(
        &recipient,
        RECORD_INCOMING,
        json!({ "player_id": "p2", "peer_id": "p1" }),
        action.clone(),
    )
    .await
    .unwrap();
    assert_eq!(
        recipient.load().await.unwrap().unwrap().state().incoming,
        vec!["p1"]
    );

    let mut compensation = action.clone();
    compensation.set(TRANSPORT_MESSAGE_ID_CLAIM, "cmd-comp");
    compensation.set("saga-phase", "compensation");
    dispatch(
        &recipient,
        CANCEL_INCOMING,
        json!({ "player_id": "p2", "peer_id": "p1" }),
        compensation,
    )
    .await
    .unwrap();
    assert!(recipient
        .load()
        .await
        .unwrap()
        .unwrap()
        .state()
        .incoming
        .is_empty());

    let mut late = action;
    late.set(TRANSPORT_MESSAGE_ID_CLAIM, "cmd-late");
    dispatch(
        &recipient,
        RECORD_INCOMING,
        json!({ "player_id": "p2", "peer_id": "p1" }),
        late,
    )
    .await
    .unwrap();
    assert!(recipient
        .load()
        .await
        .unwrap()
        .unwrap()
        .state()
        .incoming
        .is_empty());
    let failed = recipient
        .durable_outbox()
        .unwrap()
        .into_iter()
        .find(|message| {
            message.event_type == SAGA_REPLY
                && message.metadata.get("saga-command-id").map(String::as_str) == Some("cmd-late")
        })
        .expect("late delivery still replies");
    assert_eq!(
        failed.metadata.get("saga-outcome").map(String::as_str),
        Some("failed")
    );
}

#[tokio::test]
async fn season_close_completes_through_the_saga_runner() {
    let clock = clock();
    let board = mount_leaderboard(cell("Leaderboard", "b1", &clock));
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

    let rollover = mount_season_rollover(cell("SeasonRollover", "s1", &clock));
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

    let repo = InMemoryRepository::new();
    let runner = SagaRunner::<_, SeasonClose, _>::with_clock(repo, clock.clone());
    let started = runner
        .start(
            "season-1",
            SeasonCloseData {
                season_id: "s1".into(),
                board_id: "b1".into(),
                snapshot: Vec::new(),
            },
        )
        .await
        .unwrap();
    let freeze = &started.messages[0];
    dispatch(
        &board,
        &freeze.event_type,
        serde_json::from_slice(&freeze.payload).unwrap(),
        saga_session(freeze),
    )
    .await
    .unwrap();
    let next = runner
        .handle(&SagaMessage::from_outbox(&reply_from(board.durable_outbox().unwrap())).unwrap())
        .await
        .unwrap();
    let close = &next.messages[0];
    assert_eq!(close.event_type, "season_rollover.close");
    let close_input: serde_json::Value = serde_json::from_slice(&close.payload).unwrap();
    assert!(
        close_input["snapshot"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty()),
        "{close_input}"
    );
    dispatch(
        &rollover,
        &close.event_type,
        close_input,
        saga_session(close),
    )
    .await
    .unwrap();
    runner
        .handle(&SagaMessage::from_outbox(&reply_from(rollover.durable_outbox().unwrap())).unwrap())
        .await
        .unwrap();
    let saga = runner.get("season-1").await.unwrap().unwrap();
    assert_eq!(saga.status(), SagaStatus::Completed);
    assert_eq!(
        rollover.load().await.unwrap().unwrap().state().status,
        "closed"
    );
}
