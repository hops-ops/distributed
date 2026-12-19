//! Publish Mob Pit content packs, roll a verified pack out on celld, and
//! reconnect a player on that version. A corrupt candidate must not replace
//! the pack the room is already running.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use distributed_game::net::TicketKey;
use distributed_game::protocol::Hello;
use distributed_game::{ClientMessage, ClientMirror, Role, ServerMessage, TicketClaims};
use futures_util::{SinkExt, StreamExt};
use game_demos::common::random_hex;
use game_demos::devcelld::DevCelld;
use game_demos::mobpit::{self, MobPitWorld, RunningServices, WorldOptions};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

const ADMIN_SECRET: &str = "asset-rollout-secret";

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("mobpit-asset-rollout-{}", random_hex(10)))
}

async fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<Value>,
    admin: bool,
) -> (u16, Value) {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let admin_header = if admin {
        format!("x-game-admin-secret: {ADMIN_SECRET}\r\n")
    } else {
        String::new()
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\nContent-Type: application/json\r\n{admin_header}Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    let status = response[9..12].parse().unwrap();
    let json = response
        .split_once("\r\n\r\n")
        .and_then(|(_, b)| serde_json::from_str(b).ok())
        .unwrap_or(Value::Null);
    (status, json)
}

async fn join(
    celld: &DevCelld,
    room: &str,
    content_version: &str,
    reconnect_token: &str,
) -> (String, String) {
    let url = format!("{}/zones/{room}", celld.ws_url());
    let key = TicketKey::new(celld.ticket_secret());
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let ticket = key.sign(&TicketClaims::new(
        "guest-asset",
        room,
        4_000_000_000,
        format!("asset-rollout-{}", random_hex(8)),
        Role::Player,
    ));
    let hello = ClientMessage::Hello(Hello {
        protocol_version: distributed_game::PROTOCOL_VERSION,
        content_version: content_version.into(),
        capabilities: 0,
        ticket,
        reconnect_token: reconnect_token.into(),
        near: false,
    });
    ws.send(Message::Binary(hello.encode().into()))
        .await
        .unwrap();
    let mut mirror = ClientMirror::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let next = tokio::time::timeout_at(deadline, ws.next())
            .await
            .expect("welcome timed out")
            .unwrap()
            .unwrap();
        if let Message::Binary(bytes) = next {
            if let ServerMessage::Welcome(welcome) = mirror.apply(&bytes).unwrap() {
                return (welcome.reconnect_token, welcome.content_version);
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verified_pack_rolls_out_and_a_corrupt_candidate_does_not_replace_it() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!(
        "http://{}{}",
        listener.local_addr().unwrap(),
        distributed::bus::CELLD_QUEUE_RELAY_PATH
    );
    let celld = DevCelld::start_with(Some(relay), &[("ZONE_CONTENT_ROLLOUT", "world")])
        .unwrap_or_else(|error| panic!("celld dev: {error}"));
    let dir = temp_dir();
    let world = MobPitWorld::start(WorldOptions::new(&dir, celld.options()))
        .await
        .unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let services: RunningServices = mobpit::spawn(
        listener,
        TicketKey::new(celld.ticket_secret()),
        true,
        ADMIN_SECRET.to_string(),
        world.clone(),
        None,
        async move {
            let _ = stopped.await;
        },
    )
    .unwrap();

    let (status, content) = http(services.addr, "GET", "/dev/mobpit/content", None, false).await;
    assert_eq!(status, 200, "{content}");
    let frostfall = content["manifests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["gameVersion"] == "frostfall")
        .expect("frostfall manifest published");
    assert_eq!(frostfall["manifestSha256"].as_str().unwrap().len(), 64);

    let room = "pit.0.0";
    let (token, version) = join(&celld, room, "", "").await;
    assert_eq!(version, "");

    let (rollout_status, rollout) = http(
        services.addr,
        "POST",
        "/dev/mobpit/rollout",
        Some(json!({ "version": "frostfall", "notes": "verified pack", "freezeMs": 500 })),
        true,
    )
    .await;
    assert_eq!(rollout_status, 200, "{rollout}");

    let start = Instant::now();
    loop {
        let (_, body) = http(services.addr, "GET", "/dev/mobpit/content", None, false).await;
        let info = match reqwest::get(format!("{}/zones/{room}/info", celld.url())).await {
            Ok(response) => response.json::<Value>().await.unwrap_or(Value::Null),
            Err(_) => Value::Null,
        };
        if body["state"]["version"] == "frostfall"
            && body["state"]["phase"] == "running"
            && info["content"]["version"] == "frostfall"
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "rollout did not settle: content={body} room={info}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let (_, resumed) = join(&celld, room, "frostfall", &token).await;
    assert_eq!(resumed, "frostfall");

    world
        .assets()
        .unwrap()
        .reject_corrupt_candidate(br#"{"version":"nightfall"}"#, b"corrupt")
        .await
        .unwrap();
    let (bad_status, bad) = http(
        services.addr,
        "POST",
        "/dev/mobpit/rollout",
        Some(json!({ "version": "nightfall" })),
        true,
    )
    .await;
    assert_eq!(bad_status, 400, "{bad}");
    let (_, still) = http(services.addr, "GET", "/dev/mobpit/content", None, false).await;
    assert_eq!(still["state"]["version"], "frostfall");
    let (_, again) = join(&celld, room, "frostfall", "").await;
    assert_eq!(again, "frostfall");

    let _ = stop.send(());
    let _ = std::fs::remove_dir_all(dir);
}
