//! The admission conformance suite: one set of cases every driver (the
//! `net` server, celld zone objects) must pass over a real WebSocket.
//! Both run [`distributed_game::admission`]; this checks they wire it the
//! same way. The target declares no ticket extensions, hosts every
//! `room-*` zone and keeps the default message rate (120/s, bursts of
//! 240).

#![allow(dead_code)]

use std::future::Future;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use distributed_game::protocol::{close, error, kick, ClientMessage, Hello, ServerMessage};
use distributed_game::ticket::TicketKey;
use distributed_game::{ClientMirror, Role, TicketClaims, TicketExtensions, PROTOCOL_VERSION};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A driver under test.
pub struct Target<A> {
    /// `ws://host:port` (zones at `{base}/zones/{zone}`).
    pub base: String,
    /// Its ticket key.
    pub key: TicketKey,
    /// Its Hello deadline.
    pub hello_timeout: Duration,
    /// Whether a zone is running (activated, awake) on the target.
    pub awake: A,
}

#[derive(Debug, PartialEq)]
enum Got {
    Message(ServerMessage),
    /// With this close code, if any.
    Closed(Option<u16>),
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn claims(zone: &str, case: &str) -> TicketClaims {
    let nonce = crate::unique::unique(case);
    TicketClaims::new("ana", zone, now() + 120, nonce, Role::Player)
}

async fn connect(base: &str, zone: &str) -> Ws {
    tokio_tungstenite::connect_async(format!("{base}/zones/{zone}"))
        .await
        .expect("connect")
        .0
}

async fn send(ws: &mut Ws, message: ClientMessage) {
    let _ = ws.send(Message::Binary(message.encode().into())).await;
}

fn hello(ticket: &str) -> ClientMessage {
    ClientMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION,
        ticket: ticket.into(),
        ..Hello::default()
    })
}

/// Next server message other than Delta/Event/Pong, or the close.
async fn next(ws: &mut Ws, within: Duration) -> Got {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, ws.next()).await {
            Err(_) => panic!("no answer within {within:?}"),
            Ok(Some(Ok(Message::Binary(bytes)))) => {
                match ServerMessage::decode(&bytes, &ClientMirror::new()) {
                    Ok(ServerMessage::Event { .. } | ServerMessage::Pong { .. }) | Err(_) => {
                        continue
                    }
                    Ok(message) => return Got::Message(message),
                }
            }
            Ok(Some(Ok(Message::Close(frame)))) => {
                return Got::Closed(frame.map(|f| u16::from(f.code)))
            }
            Ok(Some(Err(_))) | Ok(None) => return Got::Closed(None),
            Ok(Some(Ok(_))) => continue,
        }
    }
}

const ANSWER: Duration = Duration::from_secs(15);

/// The next message is an Error with this code.
async fn answers_error(ws: &mut Ws, what: &str) -> u32 {
    match next(ws, ANSWER).await {
        Got::Message(ServerMessage::Error { code, .. }) => code,
        other => panic!("{what}: expected an Error, got {other:?}"),
    }
}

/// The socket is closed as refused, with nothing more to say.
async fn closed_as_refused(ws: &mut Ws, what: &str) {
    let got = next(ws, ANSWER).await;
    assert_eq!(got, Got::Closed(Some(close::REFUSED)), "{what}");
}

async fn refused(target_base: &str, zone: &str, first: ClientMessage) -> u32 {
    let mut ws = connect(target_base, zone).await;
    send(&mut ws, first).await;
    let code = answers_error(&mut ws, zone).await;
    closed_as_refused(&mut ws, zone).await;
    code
}

async fn joins(base: &str, zone: &str, ticket: &str) -> Ws {
    let mut ws = connect(base, zone).await;
    send(&mut ws, hello(ticket)).await;
    match next(&mut ws, ANSWER).await {
        Got::Message(ServerMessage::Welcome(_)) => ws,
        other => panic!("{zone}: expected Welcome, got {other:?}"),
    }
}

/// Run every case against `target`.
pub async fn run<A, F>(target: Target<A>)
where
    A: Fn(String) -> F,
    F: Future<Output = bool>,
{
    let Target {
        base,
        key,
        hello_timeout,
        awake,
    } = target;
    let zone = "room-admission";

    // Refused tickets: nothing wakes.
    let expired = key.sign(&TicketClaims {
        expires_at: now() - 1,
        ..claims("room-adm-expired", "expired")
    });
    let forged = TicketKey::new("not-the-zone-key-at-all").sign(&claims("room-adm-forged", "f"));
    let elsewhere = key.sign(&claims("room-adm-other", "elsewhere"));
    let ext = key.sign(&TicketClaims {
        extensions: TicketExtensions::from_json(serde_json::json!({"team": 1})).unwrap(),
        ..claims("room-adm-ext", "ext")
    });
    for (room, ticket) in [
        ("room-adm-garbage", "garbage".to_string()),
        ("room-adm-expired", expired),
        ("room-adm-forged", forged),
        ("room-adm-wrong", elsewhere),
        ("room-adm-ext", ext),
    ] {
        assert_eq!(
            refused(&base, room, hello(&ticket)).await,
            error::UNAUTHORIZED,
            "{room}"
        );
        assert!(
            !awake(room.to_string()).await,
            "{room} woke for a refused Hello"
        );
    }

    // Another protocol version: refused before the ticket is used.
    let ticket = key.sign(&claims(zone, "version"));
    let future = ClientMessage::Hello(Hello {
        protocol_version: PROTOCOL_VERSION + 1,
        ticket: ticket.clone(),
        ..Hello::default()
    });
    assert_eq!(refused(&base, zone, future).await, error::VERSION_MISMATCH);

    // The first frame must be Hello: an unauthenticated Ping is refused.
    assert_eq!(
        refused(&base, zone, ClientMessage::Ping { client_time: 1.0 }).await,
        error::BAD_MESSAGE
    );
    assert!(!awake(zone.to_string()).await);
    // Text is a protocol violation.
    let mut text = connect(&base, zone).await;
    let _ = text.send(Message::text("hello")).await;
    assert_eq!(
        answers_error(&mut text, "text first").await,
        error::BAD_MESSAGE
    );
    closed_as_refused(&mut text, "text first").await;

    // A zone no target hosts. Its name makes the Error longer than a close
    // reason may be (123 bytes): the socket is closed all the same.
    let nowhere = format!("cave-{}", "a".repeat(120));
    let ticket_there = key.sign(&claims(&nowhere, "nowhere"));
    refused(&base, &nowhere, hello(&ticket_there)).await;

    // Single use: the same ticket joins once.
    let mut first = joins(&base, zone, &ticket).await;
    assert_eq!(
        refused(&base, zone, hello(&ticket)).await,
        error::UNAUTHORIZED,
        "replayed ticket"
    );

    // Silence after the upgrade: closed at the Hello deadline, without an
    // Error, which a client would take as final. The server
    // arms its timer before the upgrade response reaches us, so the clock
    // starts before `connect`: a lower bound on the server's start.
    let started = Instant::now();
    let mut silent = connect(&base, zone).await;
    let got = next(&mut silent, hello_timeout + Duration::from_secs(10)).await;
    assert_eq!(got, Got::Closed(Some(1000)));
    assert!(started.elapsed() >= hello_timeout, "closed early");

    // After the Welcome an unreadable or unexpected message is answered,
    // and the player stays in; text ends the connection.
    let _ = first.send(Message::binary(vec![0x7f])).await;
    assert_eq!(
        answers_error(&mut first, "unreadable").await,
        error::BAD_MESSAGE
    );
    send(&mut first, hello(&ticket)).await;
    assert_eq!(
        answers_error(&mut first, "second Hello").await,
        error::BAD_MESSAGE
    );
    let bo = TicketClaims {
        principal: "bo".into(),
        ..claims(zone, "text")
    };
    let mut text = joins(&base, zone, &key.sign(&bo)).await;
    let _ = text.send(Message::text("hello")).await;
    assert_eq!(answers_error(&mut text, "text").await, error::BAD_MESSAGE);
    closed_as_refused(&mut text, "text").await;

    // An input over the rate is dropped and acknowledged all the same: a
    // client that waits for its answers would wait forever.
    let cy = TicketClaims {
        principal: "cy".into(),
        ..claims(zone, "hasty")
    };
    let mut hasty = connect(&base, zone).await;
    send(&mut hasty, hello(&key.sign(&cy))).await;
    let (mut mirror, mut sent, mut limited) = (ClientMirror::new(), 0, false);
    let deadline = Instant::now() + 2 * ANSWER;
    while !limited || mirror.ack_seq < sent {
        // One more at once than the bucket holds. A slow machine may refill it
        // on the way, and then sends as many again.
        if !limited && mirror.welcome.is_some() && mirror.ack_seq == sent {
            for _ in 0..241 {
                sent += 1;
                let input = ClientMessage::Input {
                    seq: sent,
                    client_tick: 0,
                    payload: Vec::new(),
                };
                send(&mut hasty, input).await;
            }
        }
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(Some(Ok(message))) = tokio::time::timeout(left, hasty.next()).await else {
            panic!("only {} of {sent} inputs acknowledged", mirror.ack_seq);
        };
        if let Message::Binary(frame) = message {
            if let ServerMessage::Error { code, .. } = mirror.apply(&frame).expect("frame") {
                assert_eq!(code, error::RATE_LIMITED);
                limited = true;
            }
        }
    }

    // Every message after the Welcome is rate limited: a flood of Pings
    // (not inputs) is kicked.
    for _ in 0..2_000 {
        send(&mut first, ClientMessage::Ping { client_time: 0.0 }).await;
    }
    let kicked = loop {
        match next(&mut first, ANSWER).await {
            Got::Message(ServerMessage::Kick { code, .. }) => break Some(code),
            Got::Message(_) => continue,
            Got::Closed(_) => break None,
        }
    };
    assert_eq!(kicked, Some(kick::RATE_LIMITED));
    closed_as_refused(&mut first, "flood").await;
}
