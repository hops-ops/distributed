//! Opt-in load test of live queries under a per-user row policy
//! (`make live-load-suite`; how to run and read it: `docs/live/README.md`).
//!
//! Every subscriber is a real `graphql-transport-ws` client signed in as its
//! own user and subscribed to its own rows. One projection commit changes one
//! row of one user; the test measures what that costs and when it arrives.
//!
//! The server is this same test in a process of its own ([`SERVER`] is set),
//! so its memory is measured without the clients'. The harness uses only the
//! public API and the wire protocol, so one copy of it measures any revision.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::process::Stdio;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::routing::{get, post};
use axum::{Json, Router};
use distributed::bus::{Bus, InMemoryBus, RunOptions};
use distributed::domain_event::{DomainEvent, DomainEventOccurrence, ExternalEventSource};
use distributed::graphql::delivery::GatewayVersionStore;
use distributed::graphql::{
    claim, col, read, GraphqlEngine, IdentityConfig, ModelPermissions, SurfaceProjector,
};
use distributed::microsvc::{
    CausalProjectorContext, HandlerError, PostgresStores, Routes, Service, SqlStores, SqliteStores,
};
use distributed::outbox::OutboxMessage;
use distributed::read_model::{ReadModel, RelationalReadModel};
use distributed::table::ReadModelCatalog;
use futures_util::{stream, SinkExt, StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{timeout, Instant};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};
use tokio_tungstenite::WebSocketStream;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

const NAME: &str = "live-load";
const TABLE: &str = "live_load_rows";
const FACT: &str = "live_load.rows_changed";
const ROWS_PER_USER: usize = 5;
const TITLE_BYTES: usize = 100;
/// The server's database URL. Set, this process is the server.
const SERVER: &str = "LIVE_LOAD_SERVER";
const SERVER_PORTS: &str = "LIVE_LOAD_SERVER_PORTS";
/// There are about 16,000 ephemeral ports on macOS, so past this many clients
/// the server listens on one more port and the clients use theirs again.
const CLIENTS_PER_PORT: usize = 10_000;
/// Below macOS's listen backlog of 128, past which a dial is dropped.
const DIALS_AT_ONCE: usize = 100;
/// A commit is over when nothing was read or delivered for this long: well
/// past the engine's 100 ms debounce.
const QUIET_MS: f64 = 1_000.0;
/// The changed row is lost when its subscriber has neither it nor an error by
/// now: past the engine's statement timeout, which ends a read that stalls.
/// Until then it is late, which `screenMs` shows.
const LOST_MS: f64 = 30_000.0;
const POLL: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "live_load_rows", primary_key = ["id"])]
struct LiveLoadRow {
    id: String,
    #[index]
    owner_id: String,
    title: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "live_load.rows_changed", version = 1)]
struct RowsChanged {
    /// The rows exist already: replace them. Otherwise they are created.
    replace: bool,
    rows: Vec<LiveLoadRow>,
}

fn user_id(user: usize) -> String {
    format!("user-{user}")
}

fn row(user: usize, index: usize, title: &str) -> LiveLoadRow {
    LiveLoadRow {
        id: format!("row-{user}-{index}"),
        owner_id: user_id(user),
        title: format!("{title:x<TITLE_BYTES$}"),
    }
}

/// Wall clock: the server and the clients are processes of one machine.
fn now_ms() -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_secs_f64() * 1_000.0
}

#[test]
#[ignore = "opt-in load benchmark, run make live-load-suite"]
fn fan_out() {
    // Both processes use every core; `#[tokio::test]` would not say so.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    match std::env::var(SERVER) {
        Ok(url) if url.starts_with("sqlite:") => runtime.block_on(serve::<SqliteStores>(&url)),
        Ok(url) => runtime.block_on(serve::<PostgresStores>(&url)),
        Err(_) => runtime.block_on(measure()),
    }
}

// --- The server process ----------------------------------------------------

/// SQL the server ran, from SQLx's own statement log.
#[derive(Default)]
struct Statements {
    all: AtomicU64,
    /// `SELECT`s that read the subscribed table.
    model_reads: AtomicU64,
    /// When the last of them finished, in milliseconds since the epoch.
    last_read_at: AtomicU64,
}

struct StatementLog(Arc<Statements>);

impl<S: tracing::Subscriber> Layer<S> for StatementLog {
    fn enabled(&self, metadata: &tracing::Metadata<'_>, _: Context<'_, S>) -> bool {
        metadata.target() == "sqlx::query"
    }

    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        #[derive(Default)]
        struct Text(String);
        impl tracing::field::Visit for Text {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                if matches!(field.name(), "summary" | "db.statement") {
                    self.0.push_str(value);
                }
            }
            fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
        }
        let mut text = Text::default();
        event.record(&mut text);
        self.0.all.fetch_add(1, Ordering::Relaxed);
        if text.0.trim_start().starts_with("SELECT") && text.0.contains(TABLE) {
            self.0.model_reads.fetch_add(1, Ordering::Relaxed);
            self.0
                .last_read_at
                .fetch_max(now_ms() as u64, Ordering::Relaxed);
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Counts {
    result_executions: u64,
    model_reads: u64,
    statements: u64,
    last_read_at: u64,
}

fn projector() -> SurfaceProjector {
    SurfaceProjector::new("project_live_load_rows")
        .facts([FACT])
        .models(["LiveLoadRow"])
}

/// Commit `rows` through a causal projector, as the fact at `position`.
/// Returns when the committed change was published to the engine.
async fn project<St: SqlStores>(
    stores: &St,
    bus: &InMemoryBus,
    position: u64,
    fact: RowsChanged,
) -> f64 {
    let occurrence = DomainEventOccurrence::capture_external(
        ExternalEventSource {
            producer: NAME.into(),
            stream: NAME.into(),
            position,
            key: "rows".into(),
            variant: None,
        },
        UNIX_EPOCH,
        [(
            distributed::trace_context::CAUSATION_ID.to_string(),
            format!("{NAME}-{position}"),
        )]
        .into(),
        &fact,
    )
    .unwrap();
    let message = OutboxMessage::from_domain_event_occurrence(&occurrence).unwrap();
    bus.publish_message(message.into()).await.unwrap();
    let service = Service::new()
        .named(NAME)
        .routes(
            Routes::new()
                .with_read_model_store(stores.read_models().clone())
                .causal_projector::<RowsChanged>(projector())
                .model::<LiveLoadRow>()
                .handle(
                    |context: CausalProjectorContext, fact: RowsChanged| async move {
                        for row in &fact.rows {
                            if fact.replace {
                                context.project(row).await?;
                            } else {
                                context.create(row)?;
                            }
                        }
                        Ok::<(), HandlerError>(())
                    },
                ),
        )
        .with_bus(bus.clone());
    let mut changes = stores.read_model_changes();
    let ((), committed_at) = tokio::join!(
        async { service.run(RunOptions::until_idle()).await.unwrap() },
        async {
            // The first change may be the feed's, which names no rows.
            while !changes.recv().await.unwrap().rows.contains_key(TABLE) {}
            now_ms()
        }
    );
    committed_at
}

async fn serve<St: SqlStores>(url: &str) {
    let statements = Arc::new(Statements::default());
    tracing::subscriber::set_global_default(
        tracing_subscriber::registry().with(StatementLog(Arc::clone(&statements))),
    )
    .unwrap();

    let stores = St::connect(url).await.unwrap();
    stores
        .bootstrap_read_models(
            &ReadModelCatalog::new(NAME).table_schema(LiveLoadRow::schema().clone()),
        )
        .await
        .unwrap();
    // The counter `docs/gateway/load-report.json` reports.
    let versions =
        GatewayVersionStore::install(stores.graphql_pool().pool(), NAME, [TABLE.to_string()])
            .await
            .unwrap();
    let engine = GraphqlEngine::builder(stores.graphql_pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(NAME)
        .protocol_token_key([0x6c; 32])
        .roles(&["user"])
        .model::<LiveLoadRow>(
            ModelPermissions::new().grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("owner_id").eq(claim("x-user-id"))),
            ),
        )
        .client_projectors([projector()])
        .gateway_versions(versions.clone())
        .change_stream(stores.read_model_changes())
        .build()
        .unwrap();

    let bus = InMemoryBus::new();
    let app = distributed::graphql::http::graphql_router_composed(Arc::new(engine), None, None)
        .merge(
            Router::new()
                .route(
                    "/project/{position}",
                    post(
                        move |axum::extract::Path(position): axum::extract::Path<u64>,
                              Json(fact): Json<RowsChanged>| async move {
                            Json(project(&stores, &bus, position, fact).await)
                        },
                    ),
                )
                .route(
                    "/counts",
                    get(move || async move {
                        Json(Counts {
                            result_executions: versions.metrics().result_executions,
                            model_reads: statements.model_reads.load(Ordering::Relaxed),
                            statements: statements.all.load(Ordering::Relaxed),
                            last_read_at: statements.last_read_at.load(Ordering::Relaxed),
                        })
                    }),
                ),
        );
    let mut servers = JoinSet::new();
    let mut ports = Vec::new();
    for _ in 0..std::env::var(SERVER_PORTS).unwrap().parse().unwrap() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        ports.push(listener.local_addr().unwrap().port());
        let app = app.clone();
        servers.spawn(async move { axum::serve(listener, app).await.unwrap() });
    }
    println!("{SERVER} {}", json!(ports));
    // Standard input ends with the process that measures.
    tokio::io::copy(&mut tokio::io::stdin(), &mut tokio::io::sink())
        .await
        .unwrap();
}

type Output = Lines<BufReader<ChildStdout>>;

/// A child killed when dropped, and its output.
fn spawn(command: &mut Command) -> (Child, Output) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap()).lines();
    (child, output)
}

/// The running server, killed when dropped.
struct Server {
    _process: Child,
    /// Held open: libtest exits when it cannot write its progress.
    _stdout: Output,
    /// Prints the server's resident kilobytes for every line it reads. It is
    /// started before the clients connect: macOS spawns nothing with a pipe
    /// past file descriptor 10,240.
    memory: (Child, Output),
    ports: Vec<u16>,
    http: reqwest::Client,
}

impl Server {
    async fn start(database: &str, subscribers: usize) -> Self {
        let ports = subscribers.div_ceil(CLIENTS_PER_PORT).max(1);
        let (process, mut lines) = spawn(
            Command::new(std::env::current_exe().unwrap())
                .args(["graphql_live_load::fan_out", "--exact", "--ignored"])
                .arg("--nocapture")
                .env(SERVER, database)
                .env(SERVER_PORTS, ports.to_string()),
        );
        let ports = loop {
            let line = lines.next_line().await.unwrap();
            let line = line.expect("the server exited before it listened");
            // libtest prints `test <name> ... ` before it on the same line.
            if let Some((_, ports)) = line.split_once(SERVER) {
                break serde_json::from_str(ports).unwrap();
            }
        };
        let pid = process.id().unwrap();
        let script = format!("while read -r _; do ps -o rss= -p {pid}; done");
        Self {
            _process: process,
            _stdout: lines,
            memory: spawn(Command::new("sh").args(["-c", &script])),
            ports,
            http: reqwest::Client::new(),
        }
    }

    async fn project(&self, position: u64, fact: &RowsChanged) -> Result<f64, String> {
        let url = format!("http://127.0.0.1:{}/project/{position}", self.ports[0]);
        let response = self.http.post(url).json(fact).send().await;
        response
            .map_err(|error| format!("projection commit: {error}"))?
            .json()
            .await
            .map_err(|error| format!("projection commit: {error}"))
    }

    async fn counts(&self) -> Result<Counts, String> {
        let url = format!("http://127.0.0.1:{}/counts", self.ports[0]);
        let response = self.http.get(url).send().await;
        response
            .map_err(|error| format!("server counts: {error}"))?
            .json()
            .await
            .map_err(|error| format!("server counts: {error}"))
    }

    /// Resident memory of the server process, in bytes.
    async fn rss(&mut self) -> u64 {
        let (shell, output) = &mut self.memory;
        shell
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"\n")
            .await
            .unwrap();
        let kilobytes = output.next_line().await.unwrap().unwrap();
        kilobytes.trim().parse::<u64>().unwrap() * 1_024
    }
}

// --- The clients -----------------------------------------------------------

/// One `next` message as its subscriber received it.
struct Frame {
    user: usize,
    at: f64,
    text: Utf8Bytes,
}

type Frames = mpsc::UnboundedReceiver<Result<Frame, String>>;
type Socket = WebSocketStream<TcpStream>;

/// One repetition's subscribers.
struct Clients {
    server_ports: Vec<u16>,
    /// The local port of each client of the first server port.
    local_ports: Vec<AtomicU16>,
    frames: mpsc::UnboundedSender<Result<Frame, String>>,
    following: Mutex<JoinSet<()>>,
}

impl Clients {
    fn new(server: &Server) -> (Self, Frames) {
        let (frames, received) = mpsc::unbounded_channel();
        let clients = Self {
            server_ports: server.ports.clone(),
            local_ports: (0..CLIENTS_PER_PORT).map(|_| AtomicU16::new(0)).collect(),
            frames,
            following: Mutex::default(),
        };
        (clients, received)
    }

    async fn close(self) {
        self.following.into_inner().unwrap().shutdown().await;
    }

    /// Connect `user` from the local port of the user [`CLIENTS_PER_PORT`]
    /// before it, which macOS allows but never picks by itself.
    async fn dial(&self, user: usize) -> Result<TcpStream, std::io::Error> {
        let local_port = &self.local_ports[user % CLIENTS_PER_PORT];
        let socket = TcpSocket::new_v4()?;
        socket.set_reuseport(true)?;
        socket.set_nodelay(true)?;
        // Closing frees the port at once, for the next repetition.
        socket.set_zero_linger()?;
        socket.bind((Ipv4Addr::LOCALHOST, local_port.load(Ordering::Relaxed)).into())?;
        local_port.store(socket.local_addr()?.port(), Ordering::Relaxed);
        let server_port = self.server_ports[user / CLIENTS_PER_PORT];
        socket
            .connect((Ipv4Addr::LOCALHOST, server_port).into())
            .await
    }

    /// Sign in as `user`, subscribe, and follow its frames from then on.
    /// Returns the milliseconds to `connection_ack` and to the first frame.
    async fn subscribe(&self, user: usize) -> Result<(f64, f64), String> {
        let failed = |error: String| format!("subscriber {user}: {error}");
        let started = now_ms();
        let stream = self.dial(user).await;
        let stream = stream.map_err(|error| failed(format!("dial: {error}")))?;
        let mut request = "ws://127.0.0.1/graphql/ws".into_client_request().unwrap();
        request.headers_mut().insert(
            SEC_WEBSOCKET_PROTOCOL,
            "graphql-transport-ws".parse().unwrap(),
        );
        // The default read buffer is 128 KiB per client.
        let config = WebSocketConfig::default()
            .read_buffer_size(4 << 10)
            .write_buffer_size(0);
        let (mut socket, _) =
            tokio_tungstenite::client_async_with_config(request, stream, Some(config))
                .await
                .map_err(|error| failed(format!("upgrade: {error}")))?;

        let init = json!({"type": "connection_init",
            "payload": {"x-user-id": user_id(user), "x-roles": "user"}});
        let ack = ask(&mut socket, init).await.map_err(failed)?;
        if ack["type"] != "connection_ack" {
            return Err(failed(format!("connection_init: {ack}")));
        }
        let connected_at = now_ms();
        let query = format!("subscription {{ {TABLE} {{ id title }} }}");
        let subscribe = json!({"type": "subscribe", "id": "1", "payload": {"query": query}});
        let first = ask(&mut socket, subscribe).await.map_err(failed)?;
        let rows = first["payload"]["data"][TABLE].as_array();
        if rows.map(Vec::len) != Some(ROWS_PER_USER) {
            return Err(failed(format!("first frame: {first}")));
        }
        let subscribed_at = now_ms();

        let frames = self.frames.clone();
        self.following.lock().unwrap().spawn(async move {
            loop {
                let text = next_text(&mut socket).await;
                let at = now_ms();
                let ended = text.is_err();
                let frame = text.map(|text| Frame { user, at, text });
                let sent =
                    frames.send(frame.map_err(|error| format!("subscriber {user}: {error}")));
                if ended || sent.is_err() {
                    return;
                }
            }
        });
        Ok((connected_at - started, subscribed_at - started))
    }
}

async fn ask(socket: &mut Socket, message: Value) -> Result<Value, String> {
    let sent = socket.send(Message::text(message.to_string())).await;
    sent.map_err(|error| error.to_string())?;
    let answer = next_text(socket).await?;
    serde_json::from_str(&answer).map_err(|error| error.to_string())
}

async fn next_text(socket: &mut Socket) -> Result<Utf8Bytes, String> {
    loop {
        match socket.next().await {
            Some(Ok(Message::Text(text))) => return Ok(text),
            // Reading on answers a ping.
            Some(Ok(Message::Ping(_))) => {}
            other => return Err(format!("the connection ended: {other:?}")),
        }
    }
}

// --- The measurement -------------------------------------------------------

/// What one commit caused, with times in milliseconds after it was committed.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    /// The subscriber whose row changed had the new row.
    #[serde(skip_serializing_if = "Option::is_none")]
    screen_ms: Option<f64>,
    /// The last frame arrived.
    delivered_ms: f64,
    /// The server finished its last read of the table.
    settled_ms: f64,
    frames: u64,
    receivers: usize,
    frame_bytes: usize,
    result_executions: u64,
    model_reads: u64,
    statements: u64,
}

struct Load {
    database: String,
    /// Commits per repetition, fewer when they do not fit in `share`.
    commits: usize,
    /// One repetition's part of the cell's time limit.
    share: Duration,
    /// The fact stream's next position and how many users have rows: both
    /// are kept in the database from one cell to the next.
    position: u64,
    seeded: usize,
}

impl Load {
    async fn commit(&mut self, server: &Server, fact: &RowsChanged) -> Result<f64, String> {
        self.position += 1;
        server.project(self.position, fact).await
    }

    /// Give every user up to `subscribers` its rows.
    async fn seed(&mut self, subscribers: usize) -> Result<(), String> {
        let server = Server::start(&self.database, 0).await;
        while self.seeded < subscribers {
            let users = self.seeded..subscribers.min(self.seeded + 100);
            self.seeded = users.end;
            let rows = users
                .flat_map(|user| (0..ROWS_PER_USER).map(move |index| row(user, index, "seed-")));
            let fact = RowsChanged {
                replace: false,
                rows: rows.collect(),
            };
            self.commit(&server, &fact).await?;
        }
        Ok(())
    }

    /// Change one row of `user` and wait until it has the row, if it is
    /// `subscribed`, and the server and the clients are quiet again.
    async fn sample(
        &mut self,
        server: &Server,
        frames: &mut Frames,
        user: usize,
        subscribed: bool,
    ) -> Result<Sample, String> {
        let before = server.counts().await?;
        let title = format!("commit-{}-", self.position + 1);
        let fact = RowsChanged {
            replace: true,
            rows: vec![row(user, 0, &title)],
        };
        let committed_at = self.commit(server, &fact).await?;
        let mut sample = Sample {
            screen_ms: None,
            delivered_ms: 0.0,
            settled_ms: 0.0,
            frames: 0,
            receivers: 0,
            frame_bytes: 0,
            result_executions: 0,
            model_reads: 0,
            statements: 0,
        };
        let mut receivers = HashSet::new();
        loop {
            if let Ok(frame) = timeout(POLL, frames.recv()).await {
                let frame = frame.expect("the repetition holds a sender")?;
                let message: Value = serde_json::from_str(&frame.text).unwrap();
                if message["type"] != "next" || !message["payload"]["errors"].is_null() {
                    return Err(format!("subscriber {}: {message}", frame.user));
                }
                let after = frame.at - committed_at;
                sample.delivered_ms = sample.delivered_ms.max(after);
                sample.frames += 1;
                sample.frame_bytes += frame.text.len();
                receivers.insert(frame.user);
                if frame.text.contains(&title) {
                    if frame.user != user {
                        return Err(format!("subscriber {} got {user}'s row", frame.user));
                    }
                    sample.screen_ms.get_or_insert(after);
                }
                continue;
            }
            let after = server.counts().await?;
            sample.settled_ms = (after.last_read_at as f64 - committed_at).max(0.0);
            sample.receivers = receivers.len();
            sample.result_executions = after.result_executions - before.result_executions;
            sample.model_reads = after.model_reads - before.model_reads;
            sample.statements = after.statements - before.statements;
            let waited = now_ms() - committed_at;
            if subscribed && sample.screen_ms.is_none() {
                if waited > LOST_MS {
                    let sample = serde_json::to_string(&sample).unwrap();
                    return Err(format!(
                        "subscriber {user} never got its changed row: {sample}"
                    ));
                }
            } else if waited > sample.settled_ms.max(sample.delivered_ms) + QUIET_MS {
                return Ok(sample);
            }
        }
    }

    /// Measure a new server with `subscribers`.
    async fn repetition(&mut self, subscribers: usize, turn: usize) -> Result<Value, String> {
        let load_average = load_average();
        let mut server = Server::start(&self.database, subscribers).await;
        let (clients, frames) = Clients::new(&server);
        // It ends in time by itself unless something hangs.
        let limit = self.share * 2;
        let measured = self.connect_and_commit(&mut server, &clients, frames, subscribers, turn);
        let measured = timeout(limit, measured).await;
        clients.close().await;
        let mut measured =
            measured.unwrap_or_else(|_| Err(format!("still running after {limit:?}")))?;
        measured["loadAverage"] = json!(load_average);
        Ok(measured)
    }

    /// Connect `subscribers`, then commit one change at a time.
    async fn connect_and_commit(
        &mut self,
        server: &mut Server,
        clients: &Clients,
        mut frames: Frames,
        subscribers: usize,
        turn: usize,
    ) -> Result<Value, String> {
        let end = Instant::now() + self.share;
        // With nobody connected: what the commit itself costs.
        let alone = self.sample(server, &mut frames, 0, false).await?;
        let rss_idle = server.rss().await;

        let started = now_ms();
        let opened: Vec<(f64, f64)> = stream::iter(0..subscribers)
            .map(|user| clients.subscribe(user))
            .buffer_unordered(DIALS_AT_ONCE)
            .try_collect()
            .await?;
        let all_subscribed_ms = now_ms() - started;
        let rss_subscribed = server.rss().await;

        let mut samples = Vec::new();
        for commit in 0..self.commits {
            // Spread evenly over the users.
            let nth = turn * self.commits + commit;
            let user = (nth as f64 * 0.618_033_988_749_895).fract() * subscribers as f64;
            let began = Instant::now();
            let sample = self.sample(server, &mut frames, user as usize, true);
            samples.push(sample.await?);
            // The next one takes about as long.
            if Instant::now() + began.elapsed() > end {
                break;
            }
        }
        let (connect, first_frame): (Vec<_>, Vec<_>) = opened.into_iter().unzip();
        Ok(json!({
            "connectMs": percentiles(connect),
            "firstFrameMs": percentiles(first_frame),
            "allSubscribedMs": all_subscribed_ms,
            "rssIdleBytes": rss_idle,
            "rssSubscribedBytes": rss_subscribed,
            "rssAfterCommitsBytes": server.rss().await,
            "commitWithNoSubscriber": alone,
            "commits": samples,
        }))
    }
}

/// The machine's 1, 5 and 15 minute load averages, as `uptime` prints them.
fn load_average() -> String {
    let output = std::process::Command::new("uptime").output().unwrap();
    let line = String::from_utf8(output.stdout).unwrap();
    line.rsplit(": ").next().unwrap().trim().to_string()
}

fn percentiles(mut values: Vec<f64>) -> Value {
    values.sort_by(f64::total_cmp);
    let at = |percent: usize| values.get((values.len() * percent).div_ceil(100).max(1) - 1);
    json!({"p50": at(50), "p95": at(95), "p99": at(99), "max": values.last()})
}

/// Percentiles over every commit of every finished repetition, and over the
/// repetitions for what is measured once in each.
fn summary(subscribers: usize, repetitions: &[Value]) -> Value {
    let commits = |field: &str| {
        let commits = repetitions
            .iter()
            .flat_map(|repetition| repetition["commits"].as_array().unwrap());
        percentiles(commits.map(|c| c[field].as_f64().unwrap()).collect())
    };
    let each = |value: &dyn Fn(&Value) -> f64| percentiles(repetitions.iter().map(value).collect());
    let mut summary = json!({
        "allSubscribedMs": each(&|r| r["allSubscribedMs"].as_f64().unwrap()),
        "serverBytesPerSubscriber": each(&|r| {
            let bytes = |field: &str| r[field].as_f64().unwrap();
            (bytes("rssSubscribedBytes") - bytes("rssIdleBytes")) / subscribers as f64
        }),
    });
    for field in [
        "screenMs",
        "deliveredMs",
        "settledMs",
        "frames",
        "receivers",
        "frameBytes",
        "resultExecutions",
        "modelReads",
        "statements",
    ] {
        summary[field] = commits(field);
    }
    summary
}

fn setting(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.into())
}

fn git(arguments: &[&str]) -> String {
    let output = std::process::Command::new("git").args(arguments).output();
    String::from_utf8(output.unwrap().stdout).unwrap()
}

async fn measure() {
    let number = |name, default| setting(name, default).parse::<usize>().unwrap();
    let repetitions = number("LIVE_LOAD_REPETITIONS", "5");
    let commits = number("LIVE_LOAD_COMMITS", "20");
    let cell_seconds = number("LIVE_LOAD_CELL_SECONDS", "600");
    let share = Duration::from_secs(cell_seconds as u64) / repetitions as u32;
    let subscribers = setting("LIVE_LOAD_SUBSCRIBERS", "1000,2000,5000,10000,20000,50000");
    let path = setting("LIVE_LOAD_REPORT", "target/live-load-report.json");
    let run = json!({
        "revision": git(&["rev-parse", "HEAD"]).trim(),
        "changedPaths": git(&["status", "--porcelain"]).lines().collect::<Vec<_>>(),
        "platform": format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
        "cores": std::thread::available_parallelism().unwrap(),
        "repetitions": repetitions,
        "commitsPerRepetition": commits,
        "cellLimitSeconds": cell_seconds,
        "rowsPerUser": ROWS_PER_USER,
        "titleBytes": TITLE_BYTES,
        "quietMs": QUIET_MS,
        "dialsAtOnce": DIALS_AT_ONCE,
    });
    let mut cells = Vec::new();
    for database in setting("LIVE_LOAD_DATABASES", "sqlite").split(',') {
        // Either is removed when dropped.
        let file = common::sqlite::TempDb::new(NAME);
        let schema;
        let (backend, url) = if database == "sqlite" {
            let options = file.pool().await.connect_options();
            (
                "sqlite",
                format!("sqlite:{}", options.get_filename().display()),
            )
        } else {
            schema = common::postgres::PostgresTestSchema::create(database, NAME)
                .await
                .unwrap();
            let mut url = url::Url::parse(database).unwrap();
            url.query_pairs_mut()
                .append_pair("options[search_path]", schema.schema_name());
            ("postgres", url.to_string())
        };
        let mut load = Load {
            database: url,
            commits,
            share,
            position: 0,
            seeded: 0,
        };
        for subscribers in subscribers.split(',').map(|n| n.trim().parse().unwrap()) {
            load.seed(subscribers).await.unwrap();
            let started = Instant::now();
            let mut finished = Vec::new();
            let mut stopped = None;
            while stopped.is_none() && finished.len() < repetitions {
                match load.repetition(subscribers, finished.len()).await {
                    Ok(repetition) => finished.push(repetition),
                    Err(reason) => stopped = Some(reason),
                }
            }
            let made: usize = finished
                .iter()
                .map(|repetition| repetition["commits"].as_array().unwrap().len())
                .sum();
            let planned = repetitions * commits;
            if stopped.is_none() && made * 2 < planned {
                stopped = Some(format!(
                    "over the time limit: {made} of {planned} commits in {cell_seconds} s"
                ));
            }
            let summary = summary(subscribers, &finished);
            println!(
                "{backend} {subscribers}: {} of {repetitions} repetitions in {:.0} s, stopped: {stopped:?}\n{summary}",
                finished.len(),
                started.elapsed().as_secs_f64(),
            );
            let ended = stopped.is_some();
            let cell = json!({
                "backend": backend,
                "subscribers": subscribers,
                "elapsedSeconds": started.elapsed().as_secs_f64(),
                "stopped": stopped,
                "summary": summary,
                "repetitions": finished,
            });
            cells.push(cell.to_string());
            // After every cell, so an interrupted run keeps what it measured.
            let report = format!(
                "{{\"run\":{run},\n\"cells\":[\n{}\n]}}\n",
                cells.join(",\n")
            );
            std::fs::write(&path, report).unwrap();
            if ended {
                break;
            }
        }
    }
    println!("report: {path}");
}
