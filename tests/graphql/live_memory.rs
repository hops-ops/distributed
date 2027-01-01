//! What an idle live subscriber costs the server, over real sockets.
//!
//! A subscriber is idle nearly all the time and there may be a million of
//! them, so what the server keeps for one that waits decides how many fit. A
//! global allocator counts the live heap bytes: unlike resident memory they do
//! not depend on the machine, its load or the allocator, so the bound can be
//! close to the figure. It counts the whole process, so this is a test target
//! of its own and not a module of `main.rs`.
//!
//! `make live-load-suite` measures resident memory under many more subscribers
//! (`docs/live/README.md`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_graphql::Response;
use distributed::graphql::{
    claim, col, http::graphql_router_composed, read, GraphqlEngine, IdentityConfig,
    ModelPermissions, WebsocketLimits,
};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::SqliteRepository;
use futures_util::stream::BoxStream;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
use tokio_tungstenite::tungstenite::Message;

struct Counting;

static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

fn count(bytes: usize, sign: isize) {
    LIVE_BYTES.fetch_add(sign * bytes as isize, Ordering::Relaxed);
}

// SAFETY: forwards every call to `System` unchanged; only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), 1);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size(), 1);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(layout.size(), -1);
        count(new_size, 1);
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(layout.size(), -1);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

const ROWS_PER_USER: usize = 5;
/// Subscribers before the first reading: pools, caches and buffers that grow
/// with use have grown by then.
const WARM_UP: usize = 50;
const MEASURED: usize = 100;
/// About 19,400 are held (`docs/live/memory.md` says by what); the rest is room
/// for a new compiler or dependency, not for a buffer nobody uses.
const MOST_BYTES_PER_SUBSCRIBER: isize = 21_000;
/// What asking for differences may add, with these rows.
const MOST_BYTES_FOR_DIFFERENCES: isize = 1_000;
/// People who follow one feed, each under a session of their own.
const FOLLOWERS: usize = 5_000;
/// Measured: 9.2 KB. 12.7 KB if each had a read of their own.
const MOST_BYTES_PER_FOLLOWER: isize = 10_000;

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "memory_rows", primary_key = ["id"])]
struct MemoryRow {
    #[readmodel(id)]
    id: String,
    #[index]
    owner_id: String,
    title: String,
}

/// A row that everybody may read.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "memory_feed", primary_key = ["id"])]
struct FeedRow {
    #[readmodel(id)]
    id: String,
    title: String,
}

/// Subscribe `user` to its own rows and wait for them. The client keeps only
/// its bare socket, so nearly everything still allocated is the server's.
async fn subscribe(address: SocketAddr, user: usize, differences: bool) -> TcpStream {
    let mut request = format!("ws://{address}/graphql/ws")
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        "graphql-transport-ws".parse().unwrap(),
    );
    let stream = TcpStream::connect(address).await.unwrap();
    let (mut socket, _) = tokio_tungstenite::client_async(request, stream)
        .await
        .unwrap();
    for message in [
        json!({"type": "connection_init",
            "payload": {"x-user-id": format!("user-{user}"), "x-roles": "user"}}),
        json!({"type": "subscribe", "id": "1",
        "payload": {
            "query": "subscription { memory_rows { id title } }",
            "extensions": {"distributed": {"differences": differences}},
        }}),
    ] {
        socket
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
        let answer = loop {
            match socket.next().await {
                Some(Ok(Message::Text(answer))) => break answer,
                Some(Ok(Message::Ping(_))) => {}
                other => panic!("subscriber {user}: the connection ended: {other:?}"),
            }
        };
        let answer: Value = serde_json::from_str(&answer).unwrap();
        if message["type"] == "subscribe" {
            let rows = answer["payload"]["data"]["memory_rows"].as_array();
            assert_eq!(rows.map(Vec::len), Some(ROWS_PER_USER), "{answer}");
            let live = &answer["payload"]["extensions"]["distributed"]["live"];
            assert_eq!(live["frame"] == 1, differences, "{answer}");
        }
    }
    socket.into_inner()
}

#[tokio::test]
async fn an_idle_subscriber_holds_little_memory() {
    let store = SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    let rows = (0..WARM_UP + 2 * MEASURED).flat_map(|user| {
        (0..ROWS_PER_USER)
            .map(move |index| json!([format!("{user}-{index}"), format!("user-{user}"), "t"]))
    });
    common::graphql::Db::Sqlite(store.clone())
        .table(MemoryRow::schema(), Value::Array(rows.collect()))
        .await;
    let rows = (0..ROWS_PER_USER).map(|index| json!([index.to_string(), "t"]));
    common::graphql::Db::Sqlite(store.clone())
        .table(FeedRow::schema(), Value::Array(rows.collect()))
        .await;
    let engine = GraphqlEngine::builder(store.pool().clone())
        .identity(IdentityConfig::dev_headers())
        .service_id("live-memory")
        .protocol_token_key([7; 32])
        .roles(&["user"])
        .model::<MemoryRow>(
            ModelPermissions::new().grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("owner_id").eq(claim("x-user-id"))),
            ),
        )
        .model::<FeedRow>(ModelPermissions::new().grant("user", read().all_columns()))
        .change_stream(store.read_model_changes())
        // The clients answer no ping, and stay however long this takes.
        .websocket_limits(WebsocketLimits {
            idle_timeout: Duration::from_secs(60 * 60),
            ..WebsocketLimits::default()
        })
        .build()
        .unwrap();
    let engine = Arc::new(engine);
    let served = Arc::clone(&engine);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, graphql_router_composed(served, None, None))
            .await
            .unwrap();
    });

    let mut sockets = Vec::with_capacity(WARM_UP + 2 * MEASURED);
    for user in 0..WARM_UP {
        sockets.push(subscribe(address, user, true).await);
    }
    for (differences, most) in [
        (false, MOST_BYTES_PER_SUBSCRIBER),
        (true, MOST_BYTES_PER_SUBSCRIBER + MOST_BYTES_FOR_DIFFERENCES),
    ] {
        let before = settled().await;
        for user in sockets.len()..sockets.len() + MEASURED {
            sockets.push(subscribe(address, user, differences).await);
        }
        let each = (settled().await - before) / MEASURED as isize;
        println!("{each} bytes per idle subscriber, differences: {differences}");
        assert!(
            each <= most,
            "an idle subscriber (differences: {differences}) holds {each} bytes, more than {most}"
        );
    }

    // Many who share one read, without their connections.
    let reads = engine.live_producer_count();
    let before = settled().await;
    let mut followers = Vec::with_capacity(FOLLOWERS);
    for user in 0..FOLLOWERS {
        followers.push(follow(&engine, user).await);
    }
    let each = (settled().await - before) / FOLLOWERS as isize;
    println!("{each} bytes for each of {FOLLOWERS} subscribers to one read, without a connection");
    assert_eq!(engine.live_producer_count(), reads + 1);
    assert!(each <= MOST_BYTES_PER_FOLLOWER);
}

/// Subscribe `user` to the feed in this process, and take the first frame.
async fn follow(engine: &GraphqlEngine, user: usize) -> BoxStream<'static, Response> {
    let mut session = Session::new();
    session.set(ROLE_KEY, "user");
    session.set(USER_ID_KEY, format!("user-{user}"));
    let document = "subscription { memory_feed { id title } }";
    let mut frames = engine.execute_stream(&session, document.into()).boxed();
    let frame = frames.next().await.unwrap();
    assert!(frame.errors.is_empty(), "{:?}", frame.errors);
    frames
}

/// The live bytes once they stay as they are: the last subscriber's execution
/// may still be giving its memory back.
async fn settled() -> isize {
    let mut bytes = LIVE_BYTES.load(Ordering::Relaxed);
    loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let now = LIVE_BYTES.load(Ordering::Relaxed);
        if now == bytes {
            return bytes;
        }
        bytes = now;
    }
}
