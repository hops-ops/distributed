//! Zones as celld Durable Objects (`celld_zone`), end to end against
#![allow(clippy::await_holding_lock)] // one celld at a time (`serial`)
//! `tests/celld/zone-worker` (a tally zone, its Tally cells and its
//! ZoneActivity cell):
//!
//! - `single_node`: `celld dev`. Join with a ticket, input, facts settle in
//!   the player's cell, the empty zone goes dormant then hibernated, a new
//!   join wakes it with its state, tickets and transfer tickets are single
//!   use, a doorway hands the player to the next zone.
//! - `watchers`: `celld dev`. Observers are passive watchers: one is
//!   refused (`ASLEEP`) by a zone that never ran or sleeps, without waking
//!   it; it sees an awake zone, and does not keep it awake (dormant, then
//!   hibernated, its socket closed).
//! - `near_watchers`: `celld dev`. An observer whose ticket grants `wake`
//!   and that says it is near wakes a sleeping zone and keeps it ticking;
//!   `Near { near: false }` lets it go dormant, `Near { near: true }` makes
//!   it active again, and when it lets go for good the zone hibernates.
//!   Without the grant, or without saying near, a watcher stays passive.
//! - `pending_work`: `celld dev`. A zone message reaching a dormant zone
//!   (in memory, not ticking) that leaves it work to finish makes it
//!   active again: it ticks, says what the work is, finishes it, goes
//!   dormant and hibernates.
//! - `restarts`: `celld dev`. A new deployment replaces a room with a player
//!   in it: the player is told to rejoin (close 4012) and is back in, with
//!   the room's state.
//! - `slow_answers`: `celld dev`. A zone that takes longer to answer a Hello
//!   than the Hello may take to come still lets the player in; one who left
//!   meanwhile does not keep the zone awake.
//! - `admission`: `celld dev`. The admission conformance suite
//!   (`tests/support/admission.rs`), as the `net` server runs it.
//! - `fleet`: three celld nodes in production mode on one RustFS bucket
//!   (docker compose). A zone is reached through a node that does not own
//!   it, the owner is killed while 200 facts are in flight: the socket
//!   closes with 1012, the client rejoins through another node, the zone
//!   restores, and every fact reaches the cell exactly once.
//!
//! ```text
//! (cd tests/celld/zone-worker && worker-build --release)
//! CELLD_BIN=… CELLD_ESBUILD=… cargo test -p distributed_game \
//!   --features celld,net --test celld_zone -- --ignored
//! ```
//!
//! Every test is live (`#[ignore = "live: ..."]`): run them with
//! `-- --ignored`. Without a built worker or celld (and, for `fleet`, docker
//! and the aws CLI) they fail.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use distributed_game::protocol::{
    close, error, feature, ClientMessage, ClientMirror, Hello, ServerMessage, Welcome,
    PROTOCOL_VERSION,
};
use distributed_game::ticket::TicketKey;
use distributed_game::{Role, TicketClaims};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message;

#[path = "../support/admission.rs"]
mod admission;
#[path = "../support/celld.rs"]
mod celld_support;
#[path = "../support/fleet.rs"]
mod fleet;
#[path = "../support/unique.rs"]
mod unique;

const INTERNAL_SECRET: &str = "test-only-internal-secret-change-me-2026";
const TICKET_SECRET: &str = "test-only-ticket-secret-change-me-2026";

/// One `celld dev` at a time: two starting together race for the bundler.
/// This lock holds within one process; across processes the nextest
/// `celld-dev` test group (`.config/nextest.toml`) does.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn worker() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/celld/zone-worker")
}

fn ticket(principal: &str, zone: &str) -> String {
    ticket_as(principal, zone, Role::Player)
}

fn ticket_as(principal: &str, zone: &str, role: Role) -> String {
    let exp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 120;
    let nonce = unique::unique(&format!("{principal}-{zone}"));
    TicketKey::new(TICKET_SECRET)
        .sign(&TicketClaims::new(principal, zone, exp, nonce, role).with_name(principal))
}

/// An observer ticket that grants `wake` (a near watcher may wake the zone).
fn wake_ticket(principal: &str, zone: &str) -> String {
    let exp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 120;
    let nonce = unique::unique(&format!("{principal}-{zone}-wake"));
    TicketKey::new(TICKET_SECRET).sign(
        &TicketClaims::new(principal, zone, exp, nonce, Role::Observer)
            .with_name(principal)
            .with_wake(true),
    )
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Debug)]
enum Got {
    Server(ServerMessage),
    Closed(Option<u16>),
}

struct Player {
    ws: Ws,
    seq: u32,
    /// Protocol version offered in Hello (Welcomes decode in it).
    protocol: u32,
}

impl Player {
    async fn connect(base: &str, zone: &str) -> Self {
        Self::try_connect(base, zone).await.expect("connect")
    }

    async fn try_connect(base: &str, zone: &str) -> Result<Self, String> {
        let url = format!("{}/zones/{zone}", base.replacen("http://", "ws://", 1));
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self {
            ws,
            seq: 0,
            protocol: PROTOCOL_VERSION,
        })
    }

    async fn send(&mut self, message: ClientMessage) {
        self.ws
            .send(Message::Binary(message.encode().into()))
            .await
            .expect("send");
    }

    async fn hello(&mut self, ticket: &str) {
        self.hello_near(ticket, false).await;
    }

    async fn hello_near(&mut self, ticket: &str, near: bool) {
        self.hello_with(ticket, near, "").await;
    }

    async fn hello_with(&mut self, ticket: &str, near: bool, content_version: &str) {
        self.send(ClientMessage::Hello(Hello {
            protocol_version: self.protocol,
            content_version: content_version.into(),
            capabilities: 0,
            ticket: ticket.into(),
            reconnect_token: String::new(),
            near,
        }))
        .await;
    }

    async fn input(&mut self, payload: &[u8]) {
        self.seq += 1;
        self.send(ClientMessage::Input {
            seq: self.seq,
            client_tick: 0,
            payload: payload.to_vec(),
        })
        .await;
    }

    async fn next(&mut self, within: Duration) -> Option<Got> {
        let deadline = Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = tokio::time::timeout(left, self.ws.next()).await.ok()?;
            match frame {
                Some(Ok(Message::Binary(bytes))) => {
                    match ServerMessage::decode(&bytes, &ClientMirror::new()) {
                        Ok(message) => return Some(Got::Server(message)),
                        // Deltas need the Welcome's schema; these tests skip them.
                        Err(_) => continue,
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    return Some(Got::Closed(frame.map(|f| u16::from(f.code))))
                }
                Some(Ok(_)) => continue,
                Some(Err(_)) | None => return Some(Got::Closed(None)),
            }
        }
    }

    /// The first message matching `pick`, skipping others (Deltas, Pongs).
    async fn expect<T>(
        &mut self,
        within: Duration,
        what: &str,
        mut pick: impl FnMut(&Got) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + within;
        while let Some(got) = self
            .next(deadline.saturating_duration_since(Instant::now()))
            .await
        {
            if let Some(value) = pick(&got) {
                return value;
            }
            if let Got::Closed(code) = got {
                panic!("closed ({code:?}) while waiting for {what}");
            }
        }
        panic!("timed out waiting for {what}");
    }

    /// The code the server closes the socket with, while the player pings
    /// every second, as the SDK does.
    async fn closed(&mut self, within: Duration) -> Option<u16> {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            let ping = ClientMessage::Ping { client_time: 0.0 }.encode();
            let _ = self.ws.send(Message::Binary(ping.into())).await;
            let next_ping = Instant::now() + Duration::from_secs(1);
            while let Some(got) = self
                .next(next_ping.saturating_duration_since(Instant::now()))
                .await
            {
                if let Got::Closed(code) = got {
                    return code;
                }
            }
        }
        panic!("the socket is still open after {within:?}");
    }

    async fn welcome(&mut self) {
        self.welcome_message().await;
    }

    async fn welcome_message(&mut self) -> Welcome {
        self.expect(Duration::from_secs(20), "Welcome", |got| match got {
            Got::Server(ServerMessage::Welcome(w)) => Some(w.clone()),
            Got::Server(ServerMessage::Error { code, message }) => {
                panic!("join refused: {code} {message}")
            }
            _ => None,
        })
        .await
    }

    /// Event `type_id` carrying a u64 total.
    async fn total(&mut self, type_id: u32) -> u64 {
        self.expect(Duration::from_secs(20), "a total event", |got| match got {
            Got::Server(ServerMessage::Event {
                type_id: t,
                payload,
                ..
            }) if *t == type_id => Some(u64::from_le_bytes(payload[..8].try_into().unwrap())),
            _ => None,
        })
        .await
    }

    async fn refused(&mut self) -> u32 {
        self.expect(Duration::from_secs(20), "an Error", |got| match got {
            Got::Server(ServerMessage::Error { code, .. }) => Some(*code),
            Got::Server(ServerMessage::Welcome(_)) => panic!("admitted a used ticket"),
            _ => None,
        })
        .await
    }
}

/// GET a JSON route with the internal secret (Null on any failure: the
/// callers poll).
async fn get(base: &str, path: &str) -> Value {
    let response = reqwest::Client::new()
        .get(format!("{base}{path}"))
        .header("x-distributed-internal-secret", INTERNAL_SECRET)
        .send()
        .await
        .and_then(|r| r.error_for_status());
    match response {
        Ok(response) => response.json().await.unwrap_or(Value::Null),
        Err(_) => Value::Null,
    }
}

/// Poll `path` until `ok` (or panic after `within`).
async fn until(base: &str, path: &str, within: Duration, ok: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + within;
    loop {
        let value = get(base, path).await;
        if ok(&value) {
            return value;
        }
        assert!(Instant::now() < deadline, "{path}: last {value}");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

fn status(value: &Value) -> &str {
    value["activity"]["status"].as_str().unwrap_or("")
}

fn exactly_once(value: &Value, count: u64) -> bool {
    let hits: Vec<&str> = value["hits"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let distinct: std::collections::HashSet<_> = hits.iter().collect();
    assert_eq!(
        distinct.len(),
        hits.len(),
        "a fact committed twice: {value}"
    );
    hits.len() as u64 == count
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn single_node() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[]);
    let base = celld.base();
    let long = Duration::from_secs(30);

    // Join, input, facts.
    let mut ana = Player::connect(&base, "room-a").await;
    let first = ticket("ana", "room-a");
    ana.hello(&first).await;
    ana.welcome().await;
    assert_eq!(ana.total(1).await, 0);
    let active = until(&base, "/zone-activity/room-a", long, |v| {
        status(v) == "active"
    })
    .await;
    assert_eq!(active["activity"]["restored"], false);
    ana.input(&[1, 5]).await;
    assert_eq!(ana.total(2).await, 5);
    until(&base, "/tally/ana", long, |v| exactly_once(v, 5)).await;

    // A Welcome carries the runtime features; a version the zone does not
    // speak is refused before the ticket is used, so the same ticket then
    // joins.
    let mut new = Player::connect(&base, "room-a").await;
    new.hello(&ticket_as("new", "room-a", Role::Observer)).await;
    let w = new.welcome_message().await;
    assert_eq!(w.features & feature::FOCUS, feature::FOCUS);
    new.send(ClientMessage::Focus { x: 1.0, y: 2.0 }).await;
    let mut future = Player::connect(&base, "room-a").await;
    future.protocol = PROTOCOL_VERSION - 1;
    let same = ticket_as("future", "room-a", Role::Observer);
    future.hello(&same).await;
    assert_eq!(future.refused().await, error::VERSION_MISMATCH);
    let mut future = Player::connect(&base, "room-a").await;
    future.hello(&same).await;
    future.welcome().await;
    drop((new, future));

    // A used ticket is refused.
    let mut replay = Player::connect(&base, "room-a").await;
    replay.hello(&first).await;
    assert_eq!(replay.refused().await, error::UNAUTHORIZED);

    // Empty: dormant, then hibernated (dropped from memory).
    ana.send(ClientMessage::Leave).await;
    until(&base, "/zone-activity/room-a", long, |v| {
        status(v) == "dormant"
    })
    .await;
    until(&base, "/zone-activity/room-a", long, |v| {
        status(v) == "hibernated"
    })
    .await;
    let info = get(&base, "/zones/room-a/info").await;
    assert_eq!(info["awake"], false, "{info}");

    // Wake with state.
    let mut ana = Player::connect(&base, "room-a").await;
    ana.hello(&ticket("ana", "room-a")).await;
    ana.welcome().await;
    assert_eq!(ana.total(1).await, 5, "restored from the snapshot");
    let woke = until(&base, "/zone-activity/room-a", long, |v| {
        status(v) == "active"
    })
    .await;
    assert_eq!(woke["activity"]["restored"], true);
    assert!(woke["activity"]["activations"].as_u64().unwrap() >= 2);

    // A doorway: handoff to room-b with a single-use transfer ticket.
    ana.input(&[2, b'b']).await;
    let transfer = ana
        .expect(long, "Handoff", |got| match got {
            Got::Server(ServerMessage::Handoff {
                target_zone,
                transfer_ticket,
                ..
            }) => {
                assert_eq!(target_zone, "room-b");
                Some(transfer_ticket.clone())
            }
            _ => None,
        })
        .await;
    let mut ana_b = Player::connect(&base, "room-b").await;
    ana_b.hello(&transfer).await;
    ana_b.welcome().await;
    let mut again = Player::connect(&base, "room-b").await;
    again.hello(&transfer).await;
    assert_eq!(again.refused().await, error::UNAUTHORIZED);
    ana_b.input(&[1, 3]).await;
    assert_eq!(ana_b.total(2).await, 3);
    until(&base, "/tally/ana", long, |v| exactly_once(v, 8)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn pending_work() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[]);
    let base = celld.base();
    let long = Duration::from_secs(30);

    // room-q ran and emptied: dormant, still in memory (it hibernates
    // 2 s later unless something keeps it).
    let mut bo = Player::connect(&base, "room-q").await;
    bo.hello(&ticket("bo", "room-q")).await;
    bo.welcome().await;
    bo.send(ClientMessage::Leave).await;
    until(&base, "/zones/room-q/info", long, |v| {
        v["status"] == "dormant" && v["ticking"] == false && v["awake"] == true
    })
    .await;

    // From room-p next door, a zone message with work for it.
    let mut ana = Player::connect(&base, "room-p").await;
    ana.hello(&ticket("ana", "room-p")).await;
    ana.welcome().await;
    ana.input(&[3, b'q']).await;

    // room-q takes it and ticks again to finish it, saying what it is.
    let info = until(&base, "/zones/room-q/info", long, |v| {
        v["pendingWork"].is_string()
    })
    .await;
    assert!(
        info["pendingWork"]
            .as_str()
            .is_some_and(|w| w.ends_with(" ticks of work")),
        "{info}"
    );
    let info = until(&base, "/zones/room-q/info", long, |v| {
        v["ticking"] == true || v["pendingWork"].is_null()
    })
    .await;
    assert_eq!(
        info["ticking"], true,
        "a dormant zone left with work ticks: {info}"
    );
    assert_eq!(info["status"], "active", "{info}");
    // Done: dormant, then hibernated like any emptied zone.
    until(&base, "/zones/room-q/info", long, |v| {
        v["pendingWork"].is_null()
    })
    .await;
    until(&base, "/zone-activity/room-q", long, |v| {
        status(v) == "hibernated"
    })
    .await;
    let info = get(&base, "/zones/room-q/info").await;
    assert_eq!(info["awake"], false, "{info}");
    assert_eq!(info["wakes"], 1, "never woken again: {info}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn admission() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[]);
    let base = celld.base();
    let probe = base.clone();
    admission::run(admission::Target {
        base: base.replacen("http://", "ws://", 1),
        key: TicketKey::new(TICKET_SECRET),
        hello_timeout: Duration::from_secs(5),
        awake: move |zone: String| {
            let probe = probe.clone();
            async move { get(&probe, &format!("/zones/{zone}/info")).await["awake"] == true }
        },
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn restarts() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[]);
    let base = celld.base();
    let long = Duration::from_secs(30);
    let zone = "room-r";
    let info = "/zones/room-r/info";

    // Five hits, in the snapshot once the zone is dormant.
    let mut bo = Player::connect(&base, zone).await;
    bo.hello(&ticket("bo", zone)).await;
    bo.welcome().await;
    bo.input(&[1, 5]).await;
    assert_eq!(bo.total(2).await, 5);
    bo.send(ClientMessage::Leave).await;
    until(&base, info, long, |v| v["status"] == "dormant").await;

    let mut ana = Player::connect(&base, zone).await;
    ana.hello(&ticket("ana", zone)).await;
    ana.welcome().await;
    assert_eq!(ana.total(1).await, 5);
    // A socket that did not say Hello yet.
    let mut late = Player::connect(&base, zone).await;
    let before = get(&base, info).await["activation"].clone();

    // A new deployment replaces the room; its sockets stay open.
    let reload = reqwest::Client::new()
        .post(format!("{}/reload", celld.operator()))
        .send()
        .await
        .unwrap();
    assert!(reload.status().is_success(), "{reload:?}");
    let asleep = get(&base, info).await;
    assert_ne!(asleep["activation"], before);
    assert_eq!(asleep["awake"], false);
    assert_eq!(ana.closed(long).await, Some(close::RESTARTED));

    ana = Player::connect(&base, zone).await;
    ana.hello(&ticket("ana", zone)).await;
    ana.welcome().await;
    assert_eq!(ana.total(1).await, 5, "restored from the snapshot");
    late.hello(&ticket("late", zone)).await;
    late.welcome().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn slow_answers() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[("ZONE_CONTENT_ROLLOUT", "world")]);
    let base = celld.base();

    // The Hello deadline is for the Hello to come: a zone may take longer to
    // answer it (7 s here, `SlowContent`).
    let mut ana = Player::connect(&base, "room-s").await;
    let mut gone = Player::connect(&base, "room-t").await;
    ana.hello_with(&ticket("ana", "room-s"), false, "v1").await;
    gone.hello_with(&ticket("bo", "room-t"), false, "v1").await;
    // A player who leaves before the answer is not in the zone after it: the
    // zone goes back to sleep.
    until(&base, "/zones/room-t/info", Duration::from_secs(30), |v| {
        v["wakes"] == 1
    })
    .await;
    drop(gone);
    ana.welcome().await;
    until(&base, "/zones/room-t/info", Duration::from_secs(60), |v| {
        v["awake"] == false
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn watchers() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[]);
    let base = celld.base();
    let long = Duration::from_secs(30);

    // A zone that never ran is not woken by a watcher.
    let mut eve = Player::connect(&base, "room-w").await;
    eve.hello(&ticket_as("eve", "room-w", Role::Observer)).await;
    assert_eq!(eve.refused().await, error::ASLEEP);
    let info = get(&base, "/zones/room-w/info").await;
    assert_eq!(info["awake"], false, "{info}");
    assert_eq!(info["wakes"], 0, "{info}");

    // A player wakes it; a watcher then sees it.
    let mut ana = Player::connect(&base, "room-w").await;
    ana.hello(&ticket("ana", "room-w")).await;
    ana.welcome().await;
    let mut eve = Player::connect(&base, "room-w").await;
    eve.hello(&ticket_as("eve", "room-w", Role::Observer)).await;
    eve.welcome().await;

    // The watcher keeps nothing awake: the player leaves, the zone goes
    // dormant and hibernates, and the watcher is let go.
    ana.send(ClientMessage::Leave).await;
    until(&base, "/zone-activity/room-w", long, |v| {
        status(v) == "dormant"
    })
    .await;
    // A watcher joining the dormant zone is greeted, and it stays dormant.
    let mut late = Player::connect(&base, "room-w").await;
    late.hello(&ticket_as("late", "room-w", Role::Observer))
        .await;
    late.welcome().await;
    until(&base, "/zone-activity/room-w", long, |v| {
        status(v) == "hibernated"
    })
    .await;
    let closed = eve
        .expect(long, "the watcher let go", |got| match got {
            Got::Closed(code) => Some(*code),
            _ => None,
        })
        .await;
    assert_eq!(closed, Some(1000));
    let info = get(&base, "/zones/room-w/info").await;
    assert_eq!(info["awake"], false, "{info}");

    // Asleep: a watcher is refused again, the zone stays asleep.
    let mut eve = Player::connect(&base, "room-w").await;
    eve.hello(&ticket_as("eve", "room-w", Role::Observer)).await;
    assert_eq!(eve.refused().await, error::ASLEEP);
    let info = get(&base, "/zones/room-w/info").await;
    assert_eq!(info["awake"], false, "{info}");
    assert_eq!(info["wakes"], 1, "woken once, by the player: {info}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker and celld"]
async fn near_watchers() {
    let _serial = serial();
    let celld = celld_support::Celld::start_worker(&worker(), &[]);
    let base = celld.base();
    let long = Duration::from_secs(30);
    let zone = "room-n";

    // Near without the ticket's grant: passive, refused while asleep.
    let mut eve = Player::connect(&base, zone).await;
    eve.hello_near(&ticket_as("eve", zone, Role::Observer), true)
        .await;
    assert_eq!(eve.refused().await, error::ASLEEP);
    // The grant without saying near: passive too.
    let mut eve = Player::connect(&base, zone).await;
    eve.hello_near(&wake_ticket("eve", zone), false).await;
    assert_eq!(eve.refused().await, error::ASLEEP);
    let info = get(&base, &format!("/zones/{zone}/info")).await;
    assert_eq!(info["awake"], false, "{info}");
    assert_eq!(info["wakes"], 0, "{info}");

    // Granted and near: wakes the zone, which ticks with no player.
    let mut near = Player::connect(&base, zone).await;
    near.hello_near(&wake_ticket("ana", zone), true).await;
    near.welcome().await;
    until(&base, &format!("/zone-activity/{zone}"), long, |v| {
        status(v) == "active"
    })
    .await;
    // Kept awake past the hibernation delay (2 s here).
    tokio::time::sleep(Duration::from_secs(4)).await;
    let info = get(&base, &format!("/zones/{zone}/info")).await;
    assert_eq!(info["ticking"], true, "{info}");
    assert_eq!(info["players"], 0, "{info}");
    assert_eq!(info["near"], 1, "{info}");
    assert_eq!(
        status(&get(&base, &format!("/zone-activity/{zone}")).await),
        "active"
    );

    // A watcher without the grant cannot become near.
    let mut passive = Player::connect(&base, zone).await;
    passive.hello(&ticket_as("bo", zone, Role::Observer)).await;
    passive.welcome().await;
    passive.send(ClientMessage::Near { near: true }).await;
    let denied = passive
        .expect(long, "WAKE_DENIED", |got| match got {
            Got::Server(ServerMessage::Error { code, .. }) => Some(*code),
            _ => None,
        })
        .await;
    assert_eq!(denied, error::WAKE_DENIED);
    let info = get(&base, &format!("/zones/{zone}/info")).await;
    assert_eq!(info["near"], 1, "{info}");

    // Passive again: dormant; near again: active (no reconnect).
    near.send(ClientMessage::Near { near: false }).await;
    until(&base, &format!("/zone-activity/{zone}"), long, |v| {
        status(v) == "dormant"
    })
    .await;
    near.send(ClientMessage::Near { near: true }).await;
    until(&base, &format!("/zone-activity/{zone}"), long, |v| {
        status(v) == "active"
    })
    .await;
    let info = until(&base, &format!("/zones/{zone}/info"), long, |v| {
        v["ticking"] == true
    })
    .await;
    assert_eq!(info["wakes"], 1, "woken once: {info}");

    // Let go for good: dormant, then hibernated; the watchers are closed.
    near.send(ClientMessage::Near { near: false }).await;
    until(&base, &format!("/zone-activity/{zone}"), long, |v| {
        status(v) == "hibernated"
    })
    .await;
    for watcher in [&mut near, &mut passive] {
        let closed = watcher
            .expect(long, "the watcher let go", |got| match got {
                Got::Closed(code) => Some(*code),
                _ => None,
            })
            .await;
        assert_eq!(closed, Some(1000));
    }
    let info = get(&base, &format!("/zones/{zone}/info")).await;
    assert_eq!(info["awake"], false, "{info}");

    // A near watcher that disconnects releases the zone too.
    let mut near = Player::connect(&base, zone).await;
    near.hello_near(&wake_ticket("ana", zone), true).await;
    near.welcome().await;
    until(&base, &format!("/zone-activity/{zone}"), long, |v| {
        status(v) == "active"
    })
    .await;
    drop(near);
    until(&base, &format!("/zone-activity/{zone}"), long, |v| {
        status(v) == "hibernated"
    })
    .await;
    let info = get(&base, &format!("/zones/{zone}/info")).await;
    assert_eq!(info["wakes"], 2, "{info}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "live: needs a built tests/celld/zone-worker, celld, docker and the aws CLI"]
async fn fleet() {
    let _serial = serial();
    let mut fleet = fleet::Fleet::start(&worker(), 3, &[("CELLD_ZONE_NODES", "{nodes}")]);
    let long = Duration::from_secs(60);
    // First touch through node-a places the zone (celld: first touch).
    let a = fleet.base(0);
    let mut probe = Player::connect(&a, "room-x").await;
    probe.hello(&ticket("probe", "room-x")).await;
    probe.welcome().await;
    let info = until(&a, "/zones/room-x/info", long, |v| {
        v["node"].as_str().is_some_and(|n| !n.is_empty())
    })
    .await;
    let owner = fleet
        .index(info["node"].as_str().unwrap())
        .expect("known node");
    probe.send(ClientMessage::Leave).await;
    // Empty: the zone writes its snapshot and goes dormant.
    until(&a, "/zone-activity/room-x", long, |v| {
        status(v) == "dormant"
    })
    .await;
    let via = (owner + 1) % 3;
    let rejoin_via = (owner + 2) % 3;

    // Play through a node that does not own the zone (forwarded).
    let mut bo = Player::connect(&fleet.base(via), "room-x").await;
    bo.hello(&ticket("bo", "room-x")).await;
    bo.welcome().await;
    bo.input(&[1, 200]).await;
    assert_eq!(bo.total(2).await, 200);
    // Crash the owner once the 200 facts are in the zone's outbox (written
    // right after the tick that emitted them); some may already be
    // committed, most are in flight.
    until(&a, "/zones/room-x/info", long, |v| {
        v["spooledFacts"].as_u64().unwrap_or(0) >= 200
    })
    .await;
    fleet.kill(owner);
    let closed = bo
        .expect(Duration::from_secs(30), "the close", |got| match got {
            Got::Closed(code) => Some(*code),
            _ => None,
        })
        .await;
    assert_eq!(
        closed,
        Some(u16::from(CloseCode::Restart)),
        "a forwarded socket of a crashed zone closes with 1012"
    );

    // Rejoin through the third node: celld recovers the zone elsewhere.
    let base = fleet.base(rejoin_via);
    let deadline = Instant::now() + long;
    let (_bo, restored) = loop {
        let mut bo = match Player::try_connect(&base, "room-x").await {
            Ok(bo) => bo,
            // celld answers 500 until the dead owner's lease expires.
            Err(_) => {
                assert!(Instant::now() < deadline, "the zone never came back");
                tokio::time::sleep(Duration::from_millis(500)).await;
                continue;
            }
        };
        bo.hello(&ticket("bo", "room-x")).await;
        let got = bo
            .expect(
                Duration::from_secs(20),
                "Welcome or Error",
                |got| match got {
                    Got::Server(ServerMessage::Welcome(_)) => Some(true),
                    Got::Server(ServerMessage::Error { .. }) => Some(false),
                    Got::Closed(_) => Some(false),
                    _ => None,
                },
            )
            .await;
        if got {
            let total = bo.total(1).await;
            break (bo, total);
        }
        assert!(Instant::now() < deadline, "the zone never came back");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    assert!(restored <= 200, "restored total {restored}");
    // Every hit the zone emitted reaches the cell exactly once.
    until(&base, "/tally/bo", long, |v| exactly_once(v, 200)).await;
    let activity = until(&base, "/zone-activity/room-x", long, |v| {
        status(v) == "active" && v["activity"]["restored"] == true
    })
    .await;
    assert_ne!(
        activity["activity"]["node"].as_str().unwrap_or(""),
        fleet.nodes[owner].name,
        "recovered on a live node"
    );
}
