//! Axum routes: WebSocket subscribe/unsubscribe/ping and SSE event streams.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use tokio::sync::{broadcast, mpsc};

use crate::microsvc::{session_from_headers, Session};

use super::error::BroadcastError;
use super::hub::{BroadcastHub, ConnectionSubscriptions};
use super::protocol::{BroadcastMessage, ClientFrame, ServerFrame};

/// Default WebSocket path.
pub const WS_PATH: &str = "/broadcast/ws";
/// Default SSE path.
pub const SSE_PATH: &str = "/broadcast/sse";

/// Mount [`WS_PATH`] and [`SSE_PATH`] on a new router.
pub fn router(hub: Arc<BroadcastHub>) -> Router {
    Router::new()
        .route(WS_PATH, get(ws_handler))
        .route(SSE_PATH, get(sse_handler))
        .with_state(hub)
}

/// `GET /broadcast/ws` — upgrade, then speak the JSON subscribe protocol.
///
/// Session identity comes from request headers, the same trust boundary as
/// [`crate::microsvc::Session`]: a trusted proxy must strip client-supplied
/// identity headers and inject authenticated ones.
pub(crate) async fn ws_handler(
    State(hub): State<Arc<BroadcastHub>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let session = session_from_headers(&headers);
    upgrade.on_upgrade(move |socket| handle_socket(socket, hub, session))
}

#[derive(Debug, Deserialize)]
pub(crate) struct SseQuery {
    channel: Option<String>,
    channels: Option<String>,
}

/// `GET /broadcast/sse?channel=` — unidirectional event stream.
///
/// `Last-Event-ID` replays later events still in the channel history.
/// Several channels: `?channels=public:a,public:b` or repeated `channel`.
pub(crate) async fn sse_handler(
    State(hub): State<Arc<BroadcastHub>>,
    headers: HeaderMap,
    Query(query): Query<SseQuery>,
) -> Response {
    let session = session_from_headers(&headers);
    let channels = requested_channels(&query);
    if channels.is_empty() {
        return error_response(BroadcastError::InvalidChannel(
            "pass channel or channels".into(),
        ));
    }
    let last_event_id = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);

    let mut subscriptions = ConnectionSubscriptions::new(Arc::clone(&hub));
    let mut receivers = Vec::new();
    for channel in &channels {
        match subscriptions.subscribe(&session, channel) {
            Ok(rx) => receivers.push((channel.clone(), rx)),
            Err(error) => return error_response(error),
        }
    }
    let replay = hub.history_after_channels(&channels, last_event_id.as_deref());

    let stream = sse_stream(subscriptions, receivers, replay);
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn requested_channels(query: &SseQuery) -> Vec<String> {
    let mut channels = Vec::new();
    if let Some(channel) = query.channel.as_deref() {
        channels.extend(split_channels(channel));
    }
    if let Some(list) = query.channels.as_deref() {
        channels.extend(split_channels(list));
    }
    channels.sort();
    channels.dedup();
    channels
}

fn split_channels(value: &str) -> impl Iterator<Item = String> + '_ {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(str::to_string)
}

fn sse_stream(
    subscriptions: ConnectionSubscriptions,
    receivers: Vec<(String, broadcast::Receiver<Arc<BroadcastMessage>>)>,
    replay: Vec<Arc<BroadcastMessage>>,
) -> impl futures_util::Stream<Item = Result<Event, Infallible>> {
    let (tx, rx) = mpsc::channel::<SseItem>(DEFAULT_SSE_BUFFER);
    tokio::spawn(async move {
        let _subscriptions = subscriptions;
        let mut replayed = std::collections::HashSet::new();
        for message in replay {
            replayed.insert(message.id.clone());
            if tx.send(SseItem::Message(message)).await.is_err() {
                return;
            }
        }
        forward_sse_ordered(receivers, tx, replayed).await;
    });

    futures_util::stream::unfold(rx, |mut rx| async move {
        let item = rx.recv().await?;
        Some((Ok(item.into_event()), rx))
    })
}

const DEFAULT_SSE_BUFFER: usize = 64;

enum SseItem {
    Message(Arc<BroadcastMessage>),
    Lagged { channel: String, skipped: u64 },
}

impl SseItem {
    fn into_event(self) -> Event {
        match self {
            Self::Message(message) => Event::default()
                .id(message.id.clone())
                .event(message.event.clone())
                .data(serde_json::to_string(&*message).unwrap_or_else(|_| "{}".into())),
            Self::Lagged { channel, skipped } => Event::default().event("lagged").data(
                serde_json::to_string(&ServerFrame::Lagged { channel, skipped })
                    .unwrap_or_else(|_| "{}".into()),
            ),
        }
    }
}

/// Deliver live SSE events in hub sequence order.
///
/// Publishes assign `seq` and send on the channel while holding the history
/// lock, so a later sequence is visible on its receiver only after every
/// earlier sequence has already been sent. Draining every receiver and
/// emitting by `seq` therefore keeps `Last-Event-ID` a high-water mark even
/// when channels race.
async fn forward_sse_ordered(
    mut receivers: Vec<(String, broadcast::Receiver<Arc<BroadcastMessage>>)>,
    tx: mpsc::Sender<SseItem>,
    replayed: std::collections::HashSet<String>,
) {
    loop {
        tokio::select! {
            _ = tx.closed() => break,
            ready = recv_any(&mut receivers) => {
                let Some((channel, received)) = ready else { break };
                let mut batch = Vec::new();
                let mut lagged = Vec::new();
                match received {
                    Ok(message) => batch.push(message),
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        lagged.push((channel, skipped));
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        receivers.retain(|(name, _)| name != &channel);
                    }
                }
                drain_ready(&mut receivers, &mut batch, &mut lagged);
                batch.retain(|message| !replayed.contains(&message.id));
                batch.sort_by_key(|message| message.seq);
                for message in batch {
                    if hold_channel(&message.channel, &tx).await {
                        return;
                    }
                    if tx.send(SseItem::Message(message)).await.is_err() {
                        return;
                    }
                }
                for (channel, skipped) in lagged {
                    if tx
                        .send(SseItem::Lagged { channel, skipped })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
        }
    }
}

async fn recv_any(
    receivers: &mut [(String, broadcast::Receiver<Arc<BroadcastMessage>>)],
) -> Option<(
    String,
    Result<Arc<BroadcastMessage>, broadcast::error::RecvError>,
)> {
    if receivers.is_empty() {
        return None;
    }
    let futures = receivers
        .iter_mut()
        .enumerate()
        .map(|(index, (_, receiver))| Box::pin(async move { (index, receiver.recv().await) }));
    let ((index, received), _, _) = futures_util::future::select_all(futures).await;
    Some((receivers[index].0.clone(), received))
}

fn drain_ready(
    receivers: &mut [(String, broadcast::Receiver<Arc<BroadcastMessage>>)],
    batch: &mut Vec<Arc<BroadcastMessage>>,
    lagged: &mut Vec<(String, u64)>,
) {
    for (channel, receiver) in receivers.iter_mut() {
        loop {
            match receiver.try_recv() {
                Ok(message) => batch.push(message),
                Err(broadcast::error::TryRecvError::Lagged(skipped)) => {
                    lagged.push((channel.clone(), skipped));
                }
                Err(broadcast::error::TryRecvError::Empty)
                | Err(broadcast::error::TryRecvError::Closed) => break,
            }
        }
    }
}

/// Returns true when the SSE client has gone away.
async fn hold_channel(channel: &str, tx: &mpsc::Sender<SseItem>) -> bool {
    #[cfg(test)]
    {
        sse_hold::wait(channel, tx).await
    }
    #[cfg(not(test))]
    {
        let _ = (channel, tx);
        false
    }
}

#[cfg(test)]
pub(crate) mod sse_hold {
    use std::sync::Mutex;

    use tokio::sync::{mpsc, Notify};

    use super::SseItem;

    static CHANNEL: Mutex<Option<String>> = Mutex::new(None);
    static RELEASE: Notify = Notify::const_new();

    pub(crate) fn hold(channel: &str) {
        *CHANNEL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(channel.to_string());
    }

    pub(crate) fn release() {
        CHANNEL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        RELEASE.notify_waiters();
    }

    pub(super) async fn wait(channel: &str, tx: &mpsc::Sender<SseItem>) -> bool {
        loop {
            let held = CHANNEL
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if held.as_deref() != Some(channel) {
                return false;
            }
            tokio::select! {
                _ = tx.closed() => return true,
                _ = RELEASE.notified() => {}
            }
        }
    }
}

async fn handle_socket(socket: WebSocket, hub: Arc<BroadcastHub>, session: Session) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<ServerFrame>(DEFAULT_SSE_BUFFER);
    let mut subscriptions = ConnectionSubscriptions::new(Arc::clone(&hub));
    let mut forwarders: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();

    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let replies = handle_client_frame(
                            &text,
                            &session,
                            &mut subscriptions,
                            &tx,
                            &mut forwarders,
                        );
                        let mut write_failed = false;
                        for frame in replies {
                            let Ok(payload) = serde_json::to_string(&frame) else {
                                continue;
                            };
                            if sink.send(Message::Text(payload.into())).await.is_err() {
                                write_failed = true;
                                break;
                            }
                        }
                        if write_failed {
                            break;
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        if sink.send(Message::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Pong(_))) | Some(Ok(Message::Binary(_))) => {}
                    Some(Err(_)) => break,
                }
            }
            outgoing = rx.recv() => {
                let Some(frame) = outgoing else { break };
                let Ok(text) = serde_json::to_string(&frame) else { continue };
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    }

    for (_, handle) in forwarders {
        handle.abort();
    }
}

fn handle_client_frame(
    text: &str,
    session: &Session,
    subscriptions: &mut ConnectionSubscriptions,
    tx: &mpsc::Sender<ServerFrame>,
    forwarders: &mut HashMap<String, tokio::task::JoinHandle<()>>,
) -> Vec<ServerFrame> {
    let frame = match ClientFrame::parse(text) {
        Ok(frame) => frame,
        Err(error) => {
            return vec![ServerFrame::Error {
                channel: None,
                message: error.to_string(),
            }];
        }
    };
    match frame {
        ClientFrame::Ping => vec![ServerFrame::Pong],
        ClientFrame::Subscribe { channel } => match subscriptions.subscribe(session, &channel) {
            Ok(receiver) => {
                if let Some(previous) = forwarders.remove(&channel) {
                    previous.abort();
                }
                forwarders.insert(
                    channel.clone(),
                    tokio::spawn(forward_ws(channel.clone(), receiver, tx.clone())),
                );
                vec![ServerFrame::Subscribed { channel }]
            }
            Err(error) => vec![ServerFrame::Error {
                channel: Some(channel),
                message: error.to_string(),
            }],
        },
        ClientFrame::Unsubscribe { channel } => {
            if let Some(handle) = forwarders.remove(&channel) {
                handle.abort();
            }
            subscriptions.unsubscribe(&channel);
            vec![ServerFrame::Unsubscribed { channel }]
        }
    }
}

async fn forward_ws(
    channel: String,
    mut receiver: broadcast::Receiver<Arc<BroadcastMessage>>,
    tx: mpsc::Sender<ServerFrame>,
) {
    loop {
        tokio::select! {
            _ = tx.closed() => break,
            received = receiver.recv() => {
                match received {
                    Ok(message) => {
                        if tx.send(ServerFrame::from_message(&message)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        if tx
                            .send(ServerFrame::Lagged {
                                channel: channel.clone(),
                                skipped,
                            })
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
}

fn error_response(error: BroadcastError) -> Response {
    let status = StatusCode::from_u16(error.status_code()).unwrap_or(StatusCode::BAD_REQUEST);
    (status, error.to_string()).into_response()
}
