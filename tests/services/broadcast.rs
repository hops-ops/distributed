//! HTTP edge for the WebSocket and SSE broadcaster.
//!
//! Channel authorization, hub fan-out, lag, and bus ingest are owned by
//! `src/broadcast/tests.rs`. This module is the trust boundary: Session
//! headers on a real Axum upgrade and SSE response.

#![cfg(feature = "broadcast")]

use std::sync::Arc;
use std::time::Duration;

use distributed::broadcast::{BroadcastHub, ChannelAuthorizer, ClientFrame, ServerFrame};
use distributed::bus::{Bus, BusConsumer, InMemoryBus, RunOptions};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

async fn start_hub(hub: Arc<BroadcastHub>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = distributed::broadcast::router(hub);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("{addr}")
}

async fn connect_ws(
    addr: &str,
    user_id: Option<&str>,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let mut request = format!("ws://{addr}/broadcast/ws")
        .into_client_request()
        .unwrap();
    if let Some(user_id) = user_id {
        request
            .headers_mut()
            .insert("x-user-id", user_id.parse().unwrap());
    }
    let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
}

async fn next_frame(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> ServerFrame {
    let message = tokio::time::timeout(Duration::from_secs(2), socket.next())
        .await
        .expect("websocket timed out")
        .expect("websocket closed")
        .expect("websocket error");
    let text = message.into_text().expect("text frame");
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{text}: {error}"))
}

async fn send_frame(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    frame: &ClientFrame,
) {
    socket
        .send(Message::Text(serde_json::to_string(frame).unwrap().into()))
        .await
        .unwrap();
}

#[tokio::test]
async fn websocket_subscribe_receive_unsubscribe_round_trip() {
    let hub = Arc::new(BroadcastHub::new());
    let addr = start_hub(Arc::clone(&hub)).await;
    let mut socket = connect_ws(&addr, None).await;

    send_frame(
        &mut socket,
        &ClientFrame::Subscribe {
            channel: "public:news".into(),
            last_event_id: None,
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut socket).await,
        ServerFrame::Subscribed {
            channel: "public:news".into()
        }
    );

    send_frame(&mut socket, &ClientFrame::Ping).await;
    assert_eq!(next_frame(&mut socket).await, ServerFrame::Pong);

    hub.publish("public:news", "news.posted", json!({"headline": "hello"}))
        .unwrap();
    match next_frame(&mut socket).await {
        ServerFrame::Event {
            channel,
            event,
            payload,
            id,
            timestamp,
            ..
        } => {
            assert_eq!(channel, "public:news");
            assert_eq!(event, "news.posted");
            assert_eq!(payload["headline"], "hello");
            assert!(!id.is_empty());
            assert!(timestamp.ends_with('Z'));
        }
        other => panic!("expected event, got {other:?}"),
    }

    send_frame(
        &mut socket,
        &ClientFrame::Unsubscribe {
            channel: "public:news".into(),
        },
    )
    .await;
    assert_eq!(
        next_frame(&mut socket).await,
        ServerFrame::Unsubscribed {
            channel: "public:news".into()
        }
    );

    hub.publish("public:news", "news.posted", json!({"headline": "later"}))
        .unwrap();
    let missed = tokio::time::timeout(Duration::from_millis(150), socket.next()).await;
    assert!(
        missed.is_err(),
        "unsubscribed socket must not receive later events"
    );
}

#[tokio::test]
async fn websocket_denies_another_users_channel() {
    let hub = Arc::new(BroadcastHub::new());
    let addr = start_hub(hub).await;
    let mut socket = connect_ws(&addr, Some("alice")).await;
    send_frame(
        &mut socket,
        &ClientFrame::Subscribe {
            channel: "user:bob".into(),
            last_event_id: None,
        },
    )
    .await;
    match next_frame(&mut socket).await {
        ServerFrame::Error { channel, message } => {
            assert_eq!(channel.as_deref(), Some("user:bob"));
            assert!(message.contains("denied"), "{message}");
        }
        other => panic!("expected error, got {other:?}"),
    }
}

#[tokio::test]
async fn websocket_fan_out_reaches_two_subscribers() {
    let hub = Arc::new(BroadcastHub::new());
    let addr = start_hub(Arc::clone(&hub)).await;
    let mut a = connect_ws(&addr, None).await;
    let mut b = connect_ws(&addr, None).await;
    for socket in [&mut a, &mut b] {
        send_frame(
            socket,
            &ClientFrame::Subscribe {
                channel: "public:news".into(),
                last_event_id: None,
            },
        )
        .await;
        assert!(matches!(
            next_frame(socket).await,
            ServerFrame::Subscribed { .. }
        ));
    }
    hub.publish("public:news", "news.posted", json!({"n": 1}))
        .unwrap();
    for socket in [&mut a, &mut b] {
        match next_frame(socket).await {
            ServerFrame::Event { payload, .. } => assert_eq!(payload["n"], 1),
            other => panic!("expected event, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn sse_stream_delivers_events_and_replays_last_event_id() {
    let hub = Arc::new(BroadcastHub::new());
    let first = hub
        .publish("public:news", "news.posted", json!({"n": 1}))
        .unwrap();
    hub.publish("public:news", "news.posted", json!({"n": 2}))
        .unwrap();

    let addr = start_hub(Arc::clone(&hub)).await;
    let client = reqwest::Client::new();
    let response = client
        .get(format!("http://{addr}/broadcast/sse?channel=public:news"))
        .header("Last-Event-ID", first.id.as_str())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let mut response = response;

    let replayed = read_sse_data(&mut response).await;
    assert_eq!(replayed["payload"]["n"], 2);
    assert_eq!(replayed["channel"], "public:news");
    assert_eq!(replayed["event"], "news.posted");

    hub.publish("public:news", "news.posted", json!({"n": 3}))
        .unwrap();
    let live = read_sse_data(&mut response).await;
    assert_eq!(live["payload"]["n"], 3);
}

#[tokio::test]
async fn sse_disconnect_from_idle_presence_channel_leaves_immediately() {
    let hub = Arc::new(BroadcastHub::new());
    let mut observer_session = distributed::microsvc::Session::new();
    observer_session.set(distributed::microsvc::USER_ID_KEY, "observer");
    let mut observer = hub
        .subscribe(&observer_session, "presence:lobby", "observer")
        .unwrap();
    let observer_join = observer.recv().await.unwrap();
    assert_eq!(observer_join.event, "presence.join");

    let addr = start_hub(Arc::clone(&hub)).await;
    let response = reqwest::Client::new()
        .get(format!(
            "http://{addr}/broadcast/sse?channel=presence:lobby"
        ))
        .header("x-user-id", "alice")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let mut response = response;
    let _join = read_sse_data(&mut response).await;
    let alice_join = observer.recv().await.unwrap();
    assert_eq!(alice_join.event, "presence.join");
    assert_eq!(alice_join.payload["user_id"], "alice");

    drop(response);
    let leave = tokio::time::timeout(Duration::from_secs(2), observer.recv())
        .await
        .expect("presence leave timed out")
        .unwrap();
    assert_eq!(leave.event, "presence.leave");
    assert_eq!(leave.payload["user_id"], "alice");
    assert_eq!(hub.presence_members("presence:lobby").len(), 1);
}

#[tokio::test]
async fn sse_multi_channel_reconnect_replays_every_channel() {
    let hub = Arc::new(BroadcastHub::new());
    let first = hub
        .publish("public:a", "tick", json!({"ch": "a", "n": 1}))
        .unwrap();
    hub.publish("public:b", "tick", json!({"ch": "b", "n": 1}))
        .unwrap();
    hub.publish("public:a", "tick", json!({"ch": "a", "n": 2}))
        .unwrap();

    let addr = start_hub(Arc::clone(&hub)).await;
    let mut response = reqwest::Client::new()
        .get(format!(
            "http://{addr}/broadcast/sse?channels=public:a,public:b"
        ))
        .header("Last-Event-ID", first.id.as_str())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let mut seen = Vec::new();
    for _ in 0..2 {
        seen.push(read_sse_data(&mut response).await);
    }
    let channels: Vec<_> = seen
        .iter()
        .map(|event| event["channel"].as_str().unwrap().to_string())
        .collect();
    assert!(channels.contains(&"public:a".to_string()), "{seen:?}");
    assert!(channels.contains(&"public:b".to_string()), "{seen:?}");
}

#[tokio::test]
async fn sse_denies_private_channel_without_session() {
    let hub = Arc::new(BroadcastHub::new());
    let addr = start_hub(hub).await;
    let response = reqwest::Client::new()
        .get(format!("http://{addr}/broadcast/sse?channel=user:alice"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
}

#[tokio::test]
async fn published_domain_occurrence_routes_body_fields_through_outbox_and_bus() {
    use std::time::Duration;

    use distributed::domain_event::DomainState;
    use distributed::microsvc::HasOutboxStore;
    use distributed::outbox_worker::{BusPublisher, OutboxDispatcher, OutboxStore};
    use distributed::{sourced, AggregateBuilder, Entity, InMemoryRepository, Queueable};
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
    #[domain_state(version = 1)]
    struct BroadcastTodoState {
        todo_id: String,
        owner_id: String,
        title: String,
    }

    #[derive(Default)]
    struct BroadcastTodo {
        entity: Entity,
        owner_id: String,
        title: String,
    }

    impl From<&BroadcastTodo> for BroadcastTodoState {
        fn from(todo: &BroadcastTodo) -> Self {
            Self {
                todo_id: todo.entity.id().to_owned(),
                owner_id: todo.owner_id.clone(),
                title: todo.title.clone(),
            }
        }
    }

    #[sourced(
        entity,
        events = "BroadcastTodoEvent",
        aggregate_type = "todo",
        domain_state = BroadcastTodoState
    )]
    impl BroadcastTodo {
        #[event("todo.created", version = 1, domain)]
        fn create(&mut self, todo_id: String, owner_id: String, title: String) {
            self.entity.set_id(todo_id);
            self.owner_id = owner_id;
            self.title = title;
        }
    }

    let repo = InMemoryRepository::new()
        .queued()
        .aggregate::<BroadcastTodo>();
    let mut todo = BroadcastTodo::default();
    todo.create("todo-1".into(), "alice".into(), "milk".into())
        .unwrap();
    repo.publish_events().commit(&mut todo).await.unwrap();
    let pending = repo.outbox_store().pending(usize::MAX).await.unwrap();
    assert_eq!(pending.len(), 1);
    let occurrence_bytes = pending[0].payload.clone();
    let occurrence_id = pending[0].id().to_string();

    let bus = InMemoryBus::new();
    let dispatcher = OutboxDispatcher::new(
        repo.outbox_store(),
        BusPublisher::new(Arc::new(bus.clone())),
        "broadcast-outbox",
        Duration::from_secs(30),
        3,
    );
    dispatcher.dispatch_batch(10).await.unwrap();

    let hub = Arc::new(
        BroadcastHub::builder()
            .route("todo.created", "public:todos")
            .route("todo.created", "user:{owner_id}")
            .build(),
    );
    let mut alice = distributed::microsvc::Session::new();
    alice.set(distributed::microsvc::USER_ID_KEY, "alice");
    let mut user = hub.subscribe(&alice, "user:alice", "u").unwrap();

    bus.subscribe(Arc::clone(&hub), RunOptions::until_idle())
        .await
        .unwrap();
    let first = user.recv().await.unwrap();
    assert_eq!(first.event, "todo.created");
    assert_eq!(first.payload["owner_id"], "alice");
    assert_eq!(first.payload["title"], "milk");
    assert_eq!(first.occurrence_id.as_deref(), Some(occurrence_id.as_str()));

    hub.ingest(
        &distributed::bus::Message::new(
            "todo.created",
            distributed::bus::MessageKind::Event,
            occurrence_bytes,
        )
        .with_id(occurrence_id),
    );
    assert!(user.try_recv().is_err());
}

#[tokio::test]
async fn bus_events_reach_websocket_subscribers() {
    let hub = Arc::new(
        BroadcastHub::builder()
            .route("todo.created", "public:todos")
            .build(),
    );
    let addr = start_hub(Arc::clone(&hub)).await;
    let mut socket = connect_ws(&addr, None).await;
    send_frame(
        &mut socket,
        &ClientFrame::Subscribe {
            channel: "public:todos".into(),
            last_event_id: None,
        },
    )
    .await;
    assert!(matches!(
        next_frame(&mut socket).await,
        ServerFrame::Subscribed { .. }
    ));

    let bus = InMemoryBus::new();
    bus.publish(
        "todo.created",
        serde_json::to_vec(&json!({"title": "milk"})).unwrap(),
    )
    .await
    .unwrap();
    bus.subscribe(Arc::clone(&hub), RunOptions::until_idle())
        .await
        .unwrap();

    match next_frame(&mut socket).await {
        ServerFrame::Event { event, payload, .. } => {
            assert_eq!(event, "todo.created");
            assert_eq!(payload["title"], "milk");
        }
        other => panic!("expected event, got {other:?}"),
    }
}

async fn read_sse_data(response: &mut reqwest::Response) -> Value {
    let mut buf = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let chunk = tokio::time::timeout(remaining, response.chunk())
            .await
            .expect("sse timed out")
            .expect("sse error")
            .expect("sse closed");
        buf.extend_from_slice(&chunk);
        let text = String::from_utf8_lossy(&buf);
        if let Some(data) = sse_data_json(&text) {
            return data;
        }
    }
}

fn sse_data_json(text: &str) -> Option<Value> {
    for block in text.split("\n\n") {
        let mut data = None;
        for line in block.lines() {
            if let Some(value) = line.strip_prefix("data:") {
                data = Some(value.trim());
            }
        }
        if let Some(data) = data {
            if let Ok(value) = serde_json::from_str::<Value>(data) {
                if value.get("payload").is_some() {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn room_authorizer(
    session: &distributed::microsvc::Session,
    channel: &str,
) -> Result<(), distributed::broadcast::BroadcastError> {
    if let Some(room) = channel.strip_prefix("private:room.") {
        if session.get("x-room-id") == Some(room) {
            return Ok(());
        }
        return Err(distributed::broadcast::BroadcastError::Denied {
            channel: channel.to_string(),
            reason: "room channel is limited to that room".into(),
        });
    }
    if let Some(game) = channel.strip_prefix("private:game.") {
        if session.get("x-game-id") == Some(game) {
            return Ok(());
        }
        return Err(distributed::broadcast::BroadcastError::Denied {
            channel: channel.to_string(),
            reason: "game channel is limited to that game".into(),
        });
    }
    distributed::broadcast::DefaultChannelAuthorizer.authorize(session, channel)
}

/// Mob Pit room notice plus a second game's transfer notice: reconnect and isolation.
#[tokio::test]
async fn mobpit_room_notification_reconnects_without_crossing_rooms() {
    let hub = Arc::new(BroadcastHub::builder().authorizer(room_authorizer).build());
    let addr = start_hub(Arc::clone(&hub)).await;

    let room_a = reqwest::Client::new()
        .get(format!(
            "http://{addr}/broadcast/sse?channel=private:room.pit-a"
        ))
        .header("x-user-id", "alice")
        .header("x-room-id", "pit-a")
        .send()
        .await
        .unwrap();
    assert_eq!(room_a.status(), 200);
    let mut room_a = room_a;

    let denied = reqwest::Client::new()
        .get(format!(
            "http://{addr}/broadcast/sse?channel=private:room.pit-a"
        ))
        .header("x-user-id", "bob")
        .header("x-room-id", "pit-b")
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);

    let kill = hub
        .publish(
            "private:room.pit-a",
            "mob.killed",
            json!({"room_id": "pit-a", "mob": "wisp"}),
        )
        .unwrap();
    let notice = read_sse_data(&mut room_a).await;
    assert_eq!(notice["event"], "mob.killed");
    assert_eq!(notice["payload"]["room_id"], "pit-a");

    let transfer = hub
        .publish(
            "private:game.arena",
            "transfer.posted",
            json!({"game_id": "arena", "amount": 4}),
        )
        .unwrap();
    let later = hub
        .publish(
            "private:room.pit-a",
            "mob.killed",
            json!({"room_id": "pit-a", "mob": "brute"}),
        )
        .unwrap();
    let second = read_sse_data(&mut room_a).await;
    assert_eq!(second["payload"]["mob"], "brute");
    drop(room_a);

    let mut resumed = reqwest::Client::new()
        .get(format!(
            "http://{addr}/broadcast/sse?channel=private:room.pit-a"
        ))
        .header("x-user-id", "alice")
        .header("x-room-id", "pit-a")
        .header("Last-Event-ID", kill.id.as_str())
        .send()
        .await
        .unwrap();
    let replayed = read_sse_data(&mut resumed).await;
    assert_eq!(replayed["id"], later.id);
    assert_ne!(replayed["id"], transfer.id);

    let moved = reqwest::Client::new()
        .get(format!(
            "http://{addr}/broadcast/sse?channel=private:room.pit-a"
        ))
        .header("x-user-id", "alice")
        .header("x-room-id", "pit-b")
        .send()
        .await
        .unwrap();
    assert_eq!(moved.status(), 403, "a room change must deny the old room");
}
