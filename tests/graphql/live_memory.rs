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
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use distributed::graphql::{
    claim, col, http::graphql_router_composed, read, GraphqlEngine, IdentityConfig,
    ModelPermissions,
};
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::SqliteRepository;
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

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "memory_rows", primary_key = ["id"])]
struct MemoryRow {
    #[readmodel(id)]
    id: String,
    #[index]
    owner_id: String,
    title: String,
}

/// Subscribe `user` to its own rows and wait for them. The client keeps only
/// its bare socket, so nearly everything still allocated is the server's.
async fn subscribe(address: std::net::SocketAddr, user: usize) -> TcpStream {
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
            "payload": {"query": "subscription { memory_rows { id title } }"}}),
    ] {
        socket
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
        let Some(Ok(Message::Text(answer))) = socket.next().await else {
            panic!("subscriber {user}: the connection ended");
        };
        let answer: Value = serde_json::from_str(&answer).unwrap();
        if message["type"] == "subscribe" {
            let rows = answer["payload"]["data"]["memory_rows"].as_array();
            assert_eq!(rows.map(Vec::len), Some(ROWS_PER_USER), "{answer}");
        }
    }
    socket.into_inner()
}

#[tokio::test]
async fn an_idle_subscriber_holds_little_memory() {
    let store = SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    let rows = (0..WARM_UP + MEASURED).flat_map(|user| {
        (0..ROWS_PER_USER)
            .map(move |index| json!([format!("{user}-{index}"), format!("user-{user}"), "t"]))
    });
    common::graphql::Db::Sqlite(store.clone())
        .table(MemoryRow::schema(), Value::Array(rows.collect()))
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
        .change_stream(store.read_model_changes())
        .build()
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            graphql_router_composed(Arc::new(engine), None, None),
        )
        .await
        .unwrap();
    });

    let mut sockets = Vec::with_capacity(WARM_UP + MEASURED);
    for user in 0..WARM_UP {
        sockets.push(subscribe(address, user).await);
    }
    let warm = LIVE_BYTES.load(Ordering::Relaxed);
    for user in WARM_UP..WARM_UP + MEASURED {
        sockets.push(subscribe(address, user).await);
    }
    // The last subscribers' executions may still be giving their memory back.
    let mut each = isize::MAX;
    for _ in 0..100 {
        each = (LIVE_BYTES.load(Ordering::Relaxed) - warm) / MEASURED as isize;
        if each <= MOST_BYTES_PER_SUBSCRIBER {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("{each} bytes per idle subscriber");
    assert!(
        each <= MOST_BYTES_PER_SUBSCRIBER,
        "an idle subscriber holds {each} bytes, more than {MOST_BYTES_PER_SUBSCRIBER}"
    );
}
