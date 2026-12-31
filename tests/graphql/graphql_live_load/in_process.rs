//! Subscribers without sockets: the server opens them itself, through the
//! executor a WebSocket connection runs its operations with, and tells the
//! test what they receive.
//!
//! What a connection adds is missing here: its task, buffers, timers, pings
//! and kernel memory. Everything from the subscription stream inward, the
//! JSON encoding of each frame included, is the socket server's.

use async_graphql::{Data, Executor, Request, Response};
use axum::body::Body;
use distributed::graphql::http::GraphqlSessionExecutor;
use distributed::microsvc::Session;
use futures_util::stream::BoxStream;

use super::*;

type Received = mpsc::UnboundedSender<Result<Frame, String>>;

pub(super) fn router(engine: Arc<GraphqlEngine>) -> Router {
    let (sender, receiver) = mpsc::unbounded_channel::<Result<Frame, String>>();
    let receiver = Arc::new(Mutex::new(Some(receiver)));
    Router::new()
        .route(
            "/open/{subscribers}",
            post(
                move |axum::extract::Path(subscribers): axum::extract::Path<usize>| async move {
                    let opened: Result<Vec<f64>, String> = stream::iter(0..subscribers)
                        .map(|user| tokio::spawn(open(Arc::clone(&engine), sender.clone(), user)))
                        .buffer_unordered(OPENING_AT_ONCE)
                        .map(|opened| opened.unwrap())
                        .try_collect()
                        .await;
                    Json(opened)
                },
            ),
        )
        .route(
            "/frames",
            get(move || async move {
                let received = receiver
                    .lock()
                    .unwrap()
                    .take()
                    .expect("one test reads them");
                Body::from_stream(stream::unfold(received, |mut received| async {
                    let mut line = serde_json::to_vec(&received.recv().await?).unwrap();
                    line.push(b'\n');
                    Some((Ok::<_, std::convert::Infallible>(line), received))
                }))
            }),
        )
}

/// Subscribe `user` and follow its frames from then on. Returns the
/// milliseconds to the first one.
async fn open(engine: Arc<GraphqlEngine>, received: Received, user: usize) -> Result<f64, String> {
    let started = now_ms();
    let mut session = Session::new();
    session.set("x-user-id", user_id(user));
    session.set("x-roles", "user");
    let mut data = Data::default();
    data.insert(session);
    let executor = GraphqlSessionExecutor::new(engine, Session::new());
    let mut frames: BoxStream<'static, Response> =
        executor.execute_stream(Request::new(subscription()), Some(Arc::new(data)));
    let first = frames.next().await.map(next_message);
    check_first_frame(user, first.as_deref().unwrap_or("null"))?;
    let took = now_ms() - started;
    tokio::spawn(async move {
        while let Some(response) = frames.next().await {
            let text = next_message(response);
            let frame = Frame {
                user,
                at: now_ms(),
                text,
            };
            if received.send(Ok(frame)).is_err() {
                return;
            }
        }
        let _ = received.send(Err(format!("subscriber {user}: the subscription ended")));
    });
    Ok(took)
}

/// The message a WebSocket client would get.
fn next_message(response: Response) -> String {
    json!({"type": "next", "id": "1", "payload": response}).to_string()
}

/// Open `subscribers` in `server` and pass on what they receive.
pub(super) async fn subscribe(
    server: &Server,
    subscribers: usize,
    frames: Received,
) -> Result<Vec<f64>, String> {
    let lines = server.http.get(server.url("frames")).send().await;
    let mut lines = lines.map_err(|error| error.to_string())?;
    tokio::spawn(async move {
        let mut unread = Vec::new();
        while let Ok(Some(chunk)) = lines.chunk().await {
            unread.extend_from_slice(&chunk);
            while let Some(end) = unread.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = unread.drain(..=end).collect();
                if frames.send(serde_json::from_slice(&line).unwrap()).is_err() {
                    return;
                }
            }
        }
        let _ = frames.send(Err("the server stopped sending frames".into()));
    });
    let url = server.url(&format!("open/{subscribers}"));
    server
        .call::<Result<Vec<f64>, String>>(server.http.post(url))
        .await?
}
