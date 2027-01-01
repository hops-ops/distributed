//! What stands between a gateway and its origin here, and does to the frames
//! of an upstream what a test says: a frame is lost, sent twice, overtaken or
//! changed, a socket is cut, an operation fails, a credential is short-lived.
use super::super::*;
use axum::body::Bytes;
use axum::extract::ws::{Message as Near, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use tokio::sync::Notify;
use tokio::time::Instant;

/// What becomes of one frame of an upstream. After each but `Pass`, `Late` and
/// `Say`, the next thing that the gateway hears does not fit, or is the end: no
/// frame is lost without it being able to know.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Harm {
    Pass,
    /// It comes after the next one, or alone a little later.
    Late,
    /// It never comes. What comes a little later does not fit.
    Lose,
    Repeat,
    /// A place that no list has.
    Misplace,
    Renumber,
    /// The connection is gone, and the frame with it.
    Cut,
    /// The origin's `error` instead of it.
    Fail,
    /// It, and right after it a difference that does not fit.
    PassThenMisfit,
    /// This payload instead of it.
    Say(Value),
}

type Choose = Box<dyn FnMut(&Value) -> Harm + Send>;

pub(crate) struct Relay {
    pub(crate) server: Server,
    pub(crate) acts: Arc<Acts>,
}

pub(crate) struct Acts {
    far: String,
    http: reqwest::Client,
    choose: Mutex<Choose>,
    /// For how many seconds the next client is admitted.
    admitted_for: Mutex<Box<dyn FnMut() -> Option<u64> + Send>>,
    /// The first second at which the last one of those is not any more.
    pub(crate) admitted_until: AtomicU64,
    /// What whoever asks is answered instead of by the origin.
    instead: Mutex<Option<(u16, &'static str)>>,
    /// Cut every upstream that is open.
    pub(crate) cut: Notify,
    /// Upstream subscriptions that the gateway opened.
    pub(crate) opened: AtomicUsize,
    pub(crate) harmed: AtomicUsize,
}

pub(crate) fn difference(payload: &Value) -> Option<&Value> {
    payload.pointer("/extensions/distributed/difference")
}

/// The number of a frame, complete or not.
pub(crate) fn number(payload: &Value) -> Option<u64> {
    let complete = payload.pointer("/extensions/distributed/live/frame");
    let number = difference(payload).map(|difference| &difference["frame"]);
    number.or(complete).and_then(Value::as_u64)
}

fn misfit(number: u64) -> Value {
    json!({"data": null, "extensions": {"distributed": {"protocolVersion": 1, "difference": {
        "frame": number, "change": {"items": [[100_000, 1]]},
    }}}})
}

impl Relay {
    pub(crate) async fn before(origin: &Server) -> Self {
        let acts = Arc::new(Acts {
            far: origin.origin.clone(),
            http: reqwest::Client::new(),
            choose: Mutex::new(Box::new(|_| Harm::Pass)),
            admitted_for: Mutex::new(Box::new(|| None)),
            admitted_until: AtomicU64::new(u64::MAX),
            instead: Mutex::new(None),
            cut: Notify::new(),
            opened: AtomicUsize::new(0),
            harmed: AtomicUsize::new(0),
        });
        let router = axum::Router::new()
            .route("/graphql", post(answer))
            .route("/graphql/ws", get(upgrade))
            .with_state(acts.clone());
        Self {
            server: serve(router).await,
            acts,
        }
    }

    pub(crate) fn choose(&self, choose: impl FnMut(&Value) -> Harm + Send + 'static) {
        *self.acts.choose.lock().unwrap() = Box::new(choose);
    }

    pub(crate) fn admit_for(&self, seconds: impl FnMut() -> Option<u64> + Send + 'static) {
        *self.acts.admitted_for.lock().unwrap() = Box::new(seconds);
    }

    pub(crate) fn answer(&self, instead: Option<(u16, &'static str)>) {
        *self.acts.instead.lock().unwrap() = instead;
    }

    pub(crate) fn opened(&self) -> usize {
        self.acts.opened.load(Ordering::SeqCst)
    }

    pub(crate) fn harmed(&self) -> usize {
        self.acts.harmed.load(Ordering::SeqCst)
    }
}

/// In seconds, as the gateway and the origin count it.
pub(crate) fn unix_time() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_secs()
}

async fn answer(State(acts): State<Arc<Acts>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some((status, body)) = *acts.instead.lock().unwrap() {
        return (StatusCode::from_u16(status).unwrap(), body).into_response();
    }
    let mut request = acts.http.post(format!("{}/graphql", acts.far)).body(body);
    for (name, value) in &headers {
        if !matches!(name.as_str(), "host" | "content-length" | "connection") {
            request = request.header(name, value);
        }
    }
    let Ok(answer) = request.send().await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let status = answer.status();
    let mut answer: Value = answer.json().await.unwrap();
    if let Some(expiry) = answer.pointer_mut("/extensions/gatewayDelivery/admission/expiresAt") {
        let seconds = (acts.admitted_for.lock().unwrap())();
        let until = seconds.map_or(u64::MAX, |seconds| unix_time() + seconds);
        acts.admitted_until.store(until, Ordering::SeqCst);
        *expiry = json!(until);
    }
    (status, axum::Json(answer)).into_response()
}

async fn upgrade(
    State(acts): State<Arc<Acts>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let address = format!("{}/graphql/ws", acts.far.replace("http:", "ws:"));
    let mut request = address.into_client_request().unwrap();
    for (name, value) in &headers {
        if matches!(name.as_str(), "authorization" | "sec-websocket-protocol") {
            request.headers_mut().insert(name.clone(), value.clone());
        }
    }
    let Ok((far, _)) = tokio_tungstenite::connect_async(request).await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    upgrade
        .protocols(["graphql-transport-ws"])
        .on_upgrade(move |near| async move {
            let _ = carry(&acts, near, far).await;
        })
}

/// Until either end is gone, which is `None`.
async fn carry(acts: &Acts, mut near: WebSocket, mut far: Socket) -> Option<()> {
    let mut late: Option<(Value, Instant)> = None;
    let soon = |payload| Some((payload, Instant::now() + Duration::from_millis(60)));
    loop {
        let due = late.as_ref().map(|(_, due)| *due);
        let mut say = Vec::new();
        tokio::select! {
            () = acts.cut.notified() => return None,
            said = near.recv() => {
                if let Near::Text(text) = said?.ok()? {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if message["type"] == "subscribe" {
                        acts.opened.fetch_add(1, Ordering::SeqCst);
                    }
                    far.send(WsMessage::Text(text.as_str().into())).await.ok()?;
                }
                continue;
            }
            said = far.next() => {
                let WsMessage::Text(text) = said?.ok()? else { continue };
                let mut message: Value = serde_json::from_str(&text).unwrap();
                if message["type"] != "next" || message["id"] != "upstream" {
                    near.send(Near::Text(text.as_str().into())).await.ok()?;
                    continue;
                }
                let payload = message["payload"].take();
                let harm = (acts.choose.lock().unwrap())(&payload);
                if !matches!(harm, Harm::Pass | Harm::Late) {
                    acts.harmed.fetch_add(1, Ordering::SeqCst);
                }
                let number = number(&payload).unwrap_or(0);
                let before = late.take();
                match harm {
                    Harm::Pass => say.push(payload),
                    Harm::Late => late = soon(payload),
                    Harm::Lose => late = soon(misfit(number + 1)),
                    Harm::Repeat => say.extend([payload.clone(), payload]),
                    Harm::Misplace => say.push(misfit(number)),
                    Harm::Renumber => {
                        let mut payload = payload;
                        let member = if difference(&payload).is_some() { "difference" } else { "live" };
                        payload["extensions"]["distributed"][member]["frame"] = json!(number + 1);
                        say.push(payload);
                    }
                    Harm::Cut => return None,
                    Harm::Fail => {
                        let error = json!({"id": "upstream", "type": "error", "payload": [{"message": "no"}]});
                        near.send(Near::Text(error.to_string().into())).await.ok()?;
                        return std::future::pending().await;
                    }
                    Harm::PassThenMisfit => say.extend([payload, misfit(number + 1)]),
                    Harm::Say(other) => say.push(other),
                }
                say.extend(before.map(|(payload, _)| payload));
            }
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                say.extend(late.take().map(|(payload, _)| payload));
            }
        }
        for payload in say {
            let message = json!({"id": "upstream", "type": "next", "payload": payload});
            near.send(Near::Text(message.to_string().into()))
                .await
                .ok()?;
        }
    }
}
