//! Axum routes: WebSocket subscribe/unsubscribe/ping and SSE event streams.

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
    let replay = hub.replay_channels(&channels, last_event_id.as_deref());

    let stream = sse_stream(Arc::clone(&hub), subscriptions, receivers, replay);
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
    hub: Arc<BroadcastHub>,
    subscriptions: ConnectionSubscriptions,
    receivers: Vec<(String, broadcast::Receiver<Arc<BroadcastMessage>>)>,
    replay: crate::broadcast::HistoryReplay,
) -> impl futures_util::Stream<Item = Result<Event, Infallible>> {
    let (tx, rx) = mpsc::channel::<SseItem>(DEFAULT_SSE_BUFFER);
    tokio::spawn(async move {
        let _subscriptions = subscriptions;
        let mut replayed = std::collections::HashSet::new();
        match replay {
            crate::broadcast::HistoryReplay::Live => {}
            crate::broadcast::HistoryReplay::CatchUp(messages) => {
                for message in messages {
                    replayed.insert(message.id.clone());
                    if tx.send(SseItem::Message(message)).await.is_err() {
                        return;
                    }
                }
            }
            crate::broadcast::HistoryReplay::Expired { last_event_id } => {
                if tx
                    .send(SseItem::HistoryGap { last_event_id })
                    .await
                    .is_err()
                {
                    return;
                }
            }
        }
        forward_sse_ordered(hub, receivers, tx, replayed).await;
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
    HistoryGap { last_event_id: String },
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
            Self::HistoryGap { last_event_id } => Event::default().event("history_gap").data(
                serde_json::to_string(&ServerFrame::HistoryGap { last_event_id })
                    .unwrap_or_else(|_| "{}".into()),
            ),
        }
    }
}

/// Deliver live SSE events in hub sequence order.
///
/// After a receiver wakes, the connection takes one cut of every subscribed
/// queue while publication is excluded. Sorting that cut by `seq` keeps
/// `Last-Event-ID` a high-water mark. The lock is released before any
/// network write.
async fn forward_sse_ordered(
    hub: Arc<BroadcastHub>,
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
                if pause_before_cut(&tx).await {
                    return;
                }
                hub.with_publish_lock(|| {
                    drain_ready(&mut receivers, &mut batch, &mut lagged);
                });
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
async fn pause_before_cut(tx: &mpsc::Sender<SseItem>) -> bool {
    #[cfg(test)]
    {
        sse_cut::pause(tx).await
    }
    #[cfg(not(test))]
    {
        let _ = tx;
        false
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
pub(crate) mod sse_cut {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use tokio::sync::{mpsc, Notify};

    use super::SseItem;

    static ARMED: AtomicBool = AtomicBool::new(false);
    static WAITING: AtomicBool = AtomicBool::new(false);
    static ENTERED: Notify = Notify::const_new();
    static RELEASE: Notify = Notify::const_new();
    static GATE: Mutex<()> = Mutex::new(());

    pub(crate) fn arm() {
        let _gate = GATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        ARMED.store(true, Ordering::SeqCst);
        WAITING.store(false, Ordering::SeqCst);
    }

    pub(crate) async fn wait_until_paused() {
        loop {
            let notified = ENTERED.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if WAITING.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }

    pub(crate) fn release() {
        ARMED.store(false, Ordering::SeqCst);
        WAITING.store(false, Ordering::SeqCst);
        RELEASE.notify_waiters();
    }

    pub(super) async fn pause(tx: &mpsc::Sender<SseItem>) -> bool {
        if !ARMED.load(Ordering::SeqCst) {
            return false;
        }
        WAITING.store(true, Ordering::SeqCst);
        ENTERED.notify_waiters();
        loop {
            let released = RELEASE.notified();
            tokio::pin!(released);
            released.as_mut().enable();
            if !ARMED.load(Ordering::SeqCst) {
                return false;
            }
            tokio::select! {
                _ = tx.closed() => return true,
                _ = released => {}
            }
        }
    }

    pub(super) async fn pause_ws(tx: &mpsc::Sender<crate::broadcast::ServerFrame>) -> bool {
        if !ARMED.load(Ordering::SeqCst) {
            return false;
        }
        WAITING.store(true, Ordering::SeqCst);
        ENTERED.notify_waiters();
        loop {
            let released = RELEASE.notified();
            tokio::pin!(released);
            released.as_mut().enable();
            if !ARMED.load(Ordering::SeqCst) {
                return false;
            }
            tokio::select! {
                _ = tx.closed() => return true,
                _ = released => {}
            }
        }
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

enum WsControl {
    Add {
        channel: String,
        receiver: broadcast::Receiver<Arc<BroadcastMessage>>,
        replay: crate::broadcast::HistoryReplay,
    },
    Remove {
        channel: String,
    },
}

async fn handle_socket(socket: WebSocket, hub: Arc<BroadcastHub>, session: Session) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::channel::<ServerFrame>(DEFAULT_SSE_BUFFER);
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<WsControl>(DEFAULT_SSE_BUFFER);
    let mut subscriptions = ConnectionSubscriptions::new(Arc::clone(&hub));
    let forwarder = tokio::spawn(forward_ws_ordered(Arc::clone(&hub), ctrl_rx, tx.clone()));

    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        let replies = handle_client_frame(
                            &text,
                            &session,
                            &hub,
                            &mut subscriptions,
                            &ctrl_tx,
                        )
                        .await;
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

    drop(ctrl_tx);
    drop(tx);
    let _ = forwarder.await;
}

async fn handle_client_frame(
    text: &str,
    session: &Session,
    hub: &BroadcastHub,
    subscriptions: &mut ConnectionSubscriptions,
    ctrl: &mpsc::Sender<WsControl>,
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
        ClientFrame::Subscribe {
            channel,
            last_event_id,
        } => match subscriptions.subscribe(session, &channel) {
            Ok(receiver) => {
                let replay =
                    hub.replay_channels(std::slice::from_ref(&channel), last_event_id.as_deref());
                let _ = ctrl
                    .send(WsControl::Add {
                        channel: channel.clone(),
                        receiver,
                        replay,
                    })
                    .await;
                vec![ServerFrame::Subscribed { channel }]
            }
            Err(error) => vec![ServerFrame::Error {
                channel: Some(channel),
                message: error.to_string(),
            }],
        },
        ClientFrame::Unsubscribe { channel } => {
            let _ = ctrl
                .send(WsControl::Remove {
                    channel: channel.clone(),
                })
                .await;
            subscriptions.unsubscribe(&channel);
            vec![ServerFrame::Unsubscribed { channel }]
        }
    }
}

async fn forward_ws_ordered(
    hub: Arc<BroadcastHub>,
    mut ctrl: mpsc::Receiver<WsControl>,
    tx: mpsc::Sender<ServerFrame>,
) {
    let mut receivers: Vec<(String, broadcast::Receiver<Arc<BroadcastMessage>>)> = Vec::new();
    let mut replayed = std::collections::HashSet::new();
    loop {
        tokio::select! {
            _ = tx.closed() => break,
            command = ctrl.recv() => {
                let Some(command) = command else { break };
                match command {
                    WsControl::Add { channel, receiver, replay } => {
                        receivers.retain(|(name, _)| name != &channel);
                        match replay {
                            crate::broadcast::HistoryReplay::Live => {}
                            crate::broadcast::HistoryReplay::CatchUp(messages) => {
                                for message in messages {
                                    replayed.insert(message.id.clone());
                                    if tx.send(ServerFrame::from_message(&message)).await.is_err() {
                                        return;
                                    }
                                }
                            }
                            crate::broadcast::HistoryReplay::Expired { last_event_id } => {
                                if tx.send(ServerFrame::HistoryGap { last_event_id }).await.is_err() {
                                    return;
                                }
                            }
                        }
                        receivers.push((channel, receiver));
                    }
                    WsControl::Remove { channel } => {
                        receivers.retain(|(name, _)| name != &channel);
                    }
                }
            }
            ready = recv_any(&mut receivers), if !receivers.is_empty() => {
                let Some((channel, received)) = ready else { continue };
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
                if pause_before_ws_cut(&tx).await {
                    return;
                }
                hub.with_publish_lock(|| {
                    drain_ready(&mut receivers, &mut batch, &mut lagged);
                });
                batch.retain(|message| !replayed.contains(&message.id));
                batch.sort_by_key(|message| message.seq);
                for message in batch {
                    if tx.send(ServerFrame::from_message(&message)).await.is_err() {
                        return;
                    }
                }
                for (channel, skipped) in lagged {
                    if tx.send(ServerFrame::Lagged { channel, skipped }).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

async fn pause_before_ws_cut(tx: &mpsc::Sender<ServerFrame>) -> bool {
    #[cfg(test)]
    {
        sse_cut::pause_ws(tx).await
    }
    #[cfg(not(test))]
    {
        let _ = tx;
        false
    }
}

fn error_response(error: BroadcastError) -> Response {
    let status = StatusCode::from_u16(error.status_code()).unwrap_or(StatusCode::BAD_REQUEST);
    (status, error.to_string()).into_response()
}
