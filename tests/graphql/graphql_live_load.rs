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
//!
//! One machine has fewer sockets than one node should have subscribers, and
//! macOS's loopback fails before they run out. `LIVE_LOAD_OVER` picks how the
//! subscribers reach the server ([`Over`]); everything else stays the same.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::path::PathBuf;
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
    claim, col, read, GraphqlEngine, GraphqlPool, IdentityConfig, ModelPermissions,
    SurfaceProjector,
};
use distributed::microsvc::{
    CausalProjectorContext, HandlerError, PostgresStores, Routes, Service, SqlStores, SqliteStores,
};
use distributed::outbox::OutboxMessage;
use distributed::read_model::{ReadModel, ReadModelChange, RelationalReadModel};
use distributed::table::ReadModelCatalog;
use futures_util::{stream, SinkExt, StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, Lines};
use tokio::net::{TcpListener, TcpSocket, TcpStream, UnixListener, UnixStream};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio::time::{timeout, Instant};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::SEC_WEBSOCKET_PROTOCOL;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Message, Utf8Bytes};
use tokio_tungstenite::WebSocketStream;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

mod in_process;

const NAME: &str = "live-load";
const TABLE: &str = "live_load_rows";
const FACT: &str = "live_load.rows_changed";
const ROWS_PER_USER: usize = 5;
const TITLE_BYTES: usize = 100;
/// The server's database URL. Set, this process is the server.
const SERVER: &str = "LIVE_LOAD_SERVER";
const SERVER_PORTS: &str = "LIVE_LOAD_SERVER_PORTS";
/// Path of the Unix-domain socket the server listens on besides its ports.
const SERVER_SOCKET: &str = "LIVE_LOAD_SERVER_SOCKET";
/// There are about 16,000 ephemeral ports on macOS for the whole machine, so
/// past this many clients the server listens on one more port and the clients
/// use theirs again.
const CLIENTS_PER_PORT: usize = 2_000;
/// Below macOS's listen backlog of 128, past which a dial is dropped. A dial
/// is in the backlog until the server answers its upgrade.
const DIALS_AT_ONCE: usize = 100;
/// Subscribers waiting for their first frame at once.
const OPENING_AT_ONCE: usize = 1_000;
/// Files the machine's other programs may still open while the test runs.
const SPARE_FILES: usize = 30_000;
const USERS_SEEDED_AT_ONCE: usize = 1_000;
/// A commit is over when nothing was read or delivered for this long: well
/// past the 200 ms that a read may wait for its tick.
const QUIET_MS: f64 = 1_000.0;
/// The changed row is lost when its subscriber has neither it nor an error by
/// now: past the engine's statement timeout, which ends a read that stalls.
/// Until then it is late, which `screenMs` shows.
const LOST_MS: f64 = 30_000.0;
const POLL: Duration = Duration::from_millis(100);

/// How the subscribers reach the server.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Over {
    /// WebSockets over TCP on the loopback interface.
    Tcp,
    /// The same WebSockets over Unix-domain sockets: everything but TCP.
    Unix,
    /// No sockets: the server opens the subscriptions itself.
    InProcess,
}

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

/// How many users have rows.
async fn users(pool: &GraphqlPool) -> usize {
    let rows = sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {TABLE}"));
    let rows: i64 = match pool {
        GraphqlPool::Sqlite(pool) => sqlx::query_scalar(rows).fetch_one(pool).await,
        GraphqlPool::Postgres(pool) => sqlx::query_scalar(rows).fetch_one(pool).await,
    }
    .unwrap();
    rows as usize / ROWS_PER_USER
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

    let engine = Arc::new(engine);
    let pool = stores.graphql_pool().pool().clone();
    let bus = InMemoryBus::new();
    let counted = Arc::clone(&engine);
    let lagging = engine.change_hub().clone();
    let app = in_process::router(Arc::clone(&engine))
        .merge(distributed::graphql::http::graphql_router_composed(
            engine, None, None,
        ))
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
                )
                .route(
                    // Goes through them all, so not part of `/counts`.
                    "/subscribers",
                    get(move || async move { Json(counted.live_subscriber_count()) }),
                )
                .route(
                    "/users",
                    get(move || async move { Json(users(&pool).await) }),
                )
                .route(
                    // What the engine is told when it missed changes.
                    "/lag",
                    post(move || async move {
                        lagging.publish(ReadModelChange::default());
                        Json(())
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
    let listener = UnixListener::bind(std::env::var(SERVER_SOCKET).unwrap()).unwrap();
    servers.spawn(async move { axum::serve(listener, app).await.unwrap() });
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

/// Prints a [`Usage`] of process `$0` for every line it reads. macOS compresses
/// idle memory, which `rss` leaves out and the footprint counts; elsewhere
/// there is only `rss`.
const USAGE: &str = r#"while read -r _; do
    kernel=$(zprint 2>/dev/null | awk '$2 ~ /^[0-9]+$/ && $7 ~ /^[0-9]+$/ { b += $2 * $7 } END { print b + 0 }')
    memory=$(footprint -f bytes -p $0 2>/dev/null | awk '$1 == "phys_footprint:" { print $2 }')
    echo "${memory:-$(($(ps -o rss= -p $0) * 1024))} $(ps -o time= -p $0) $kernel"
done"#;

/// What the server uses, and the kernel's zones (sockets, their buffers and
/// everything else it allocates; 0 where `zprint` does not exist).
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    memory_bytes: u64,
    cpu_seconds: f64,
    kernel_zone_bytes: u64,
}

/// The running server, killed when dropped.
struct Server {
    process: Child,
    /// Held open: libtest exits when it cannot write its progress.
    _stdout: Output,
    /// Runs [`USAGE`]. It is started before the clients connect: macOS spawns
    /// nothing with a pipe past file descriptor 10,240.
    usage: (Child, Output),
    ports: Vec<u16>,
    socket: PathBuf,
    http: reqwest::Client,
}

impl Server {
    async fn start(database: &str, subscribers: usize) -> Self {
        let ports = subscribers.div_ceil(CLIENTS_PER_PORT).max(1);
        let socket = std::env::temp_dir().join(format!("{NAME}-{}", std::process::id()));
        let _ = std::fs::remove_file(&socket);
        let (process, mut lines) = spawn(
            Command::new(std::env::current_exe().unwrap())
                .args(["graphql_live_load::fan_out", "--exact", "--ignored"])
                .arg("--nocapture")
                .env(SERVER, database)
                .env(SERVER_PORTS, ports.to_string())
                .env(SERVER_SOCKET, &socket),
        );
        let ports = loop {
            let line = lines.next_line().await.unwrap();
            let line = line.expect("the server exited before it listened");
            // libtest prints `test <name> ... ` before it on the same line.
            if let Some((_, ports)) = line.split_once(SERVER) {
                break serde_json::from_str(ports).unwrap();
            }
        };
        let pid = process.id().unwrap().to_string();
        Self {
            process,
            _stdout: lines,
            usage: spawn(Command::new("sh").args(["-c", USAGE, &pid])),
            ports,
            socket,
            http: reqwest::Client::new(),
        }
    }

    /// Wait until it is gone: its sockets count against the machine's limit.
    async fn stop(mut self) {
        self.process.kill().await.unwrap();
        let _ = std::fs::remove_file(self.socket);
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}/{path}", self.ports[0])
    }

    async fn call<T: serde::de::DeserializeOwned>(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<T, String> {
        let answer = async { request.send().await?.error_for_status()?.json().await };
        answer.await.map_err(|error| format!("server: {error:?}"))
    }

    async fn project(&self, position: u64, fact: &RowsChanged) -> Result<f64, String> {
        let url = self.url(&format!("project/{position}"));
        self.call(self.http.post(url).json(fact)).await
    }

    async fn counts(&self) -> Result<Counts, String> {
        self.call(self.http.get(self.url("counts"))).await
    }

    async fn usage(&mut self) -> Usage {
        let (shell, output) = &mut self.usage;
        shell
            .stdin
            .as_mut()
            .unwrap()
            .write_all(b"\n")
            .await
            .unwrap();
        let line = output.next_line().await.unwrap().unwrap();
        let [memory, time, kernel] = line.split_whitespace().collect::<Vec<_>>()[..] else {
            panic!("the server is gone: {line}");
        };
        Usage {
            memory_bytes: memory.parse().unwrap(),
            // [hours:]minutes:seconds
            cpu_seconds: time.split(':').fold(0.0, |total, part| {
                total * 60.0 + part.parse::<f64>().unwrap()
            }),
            kernel_zone_bytes: kernel.parse().unwrap(),
        }
    }

    /// What became of the server when a subscriber failed.
    async fn state(&mut self) -> String {
        match self.process.try_wait().unwrap() {
            Some(status) => format!("the server ended with {status}"),
            None => match self
                .call::<usize>(self.http.get(self.url("subscribers")))
                .await
            {
                Ok(count) => format!("the server runs with {count} subscribers"),
                Err(error) => error,
            },
        }
    }
}

// --- The clients -----------------------------------------------------------

fn subscription() -> String {
    format!("subscription {{ {TABLE} {{ id title }} }}")
}

fn check_first_frame(user: usize, message: &str) -> Result<(), String> {
    let first: Value = serde_json::from_str(message).map_err(|error| error.to_string())?;
    let rows = first["payload"]["data"][TABLE].as_array();
    if rows.map(Vec::len) != Some(ROWS_PER_USER) {
        return Err(format!("subscriber {user}: first frame: {first}"));
    }
    Ok(())
}

/// One `next` message as its subscriber received it.
#[derive(Serialize, Deserialize)]
struct Frame {
    user: usize,
    at: f64,
    text: String,
}

type Frames = mpsc::UnboundedReceiver<Result<Frame, String>>;
type Socket = WebSocketStream<Box<dyn Connection>>;

trait Connection: AsyncRead + AsyncWrite + Send + Unpin {}
impl<C: AsyncRead + AsyncWrite + Send + Unpin> Connection for C {}

/// One repetition's subscribers.
struct Clients {
    over: Over,
    server_socket: PathBuf,
    server_ports: Vec<u16>,
    /// The local port of each client of the first server port.
    local_ports: Vec<AtomicU16>,
    dials: Semaphore,
    frames: mpsc::UnboundedSender<Result<Frame, String>>,
    following: Mutex<JoinSet<()>>,
}

impl Clients {
    fn new(
        over: Over,
        server: &Server,
        frames: mpsc::UnboundedSender<Result<Frame, String>>,
    ) -> Self {
        Self {
            over,
            server_socket: server.socket.clone(),
            server_ports: server.ports.clone(),
            local_ports: (0..CLIENTS_PER_PORT).map(|_| AtomicU16::new(0)).collect(),
            dials: Semaphore::new(DIALS_AT_ONCE),
            frames,
            following: Mutex::default(),
        }
    }

    async fn close(self) {
        self.following.into_inner().unwrap().shutdown().await;
    }

    async fn dial(&self, user: usize) -> Result<Box<dyn Connection>, std::io::Error> {
        Ok(match self.over {
            Over::Unix => Box::new(UnixStream::connect(&self.server_socket).await?),
            _ => Box::new(self.dial_tcp(user).await?),
        })
    }

    /// Connect `user` from the local port of the user [`CLIENTS_PER_PORT`]
    /// before it, which macOS allows but never picks by itself.
    async fn dial_tcp(&self, user: usize) -> Result<TcpStream, std::io::Error> {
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
        let dialing = self.dials.acquire().await.unwrap();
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
        drop(dialing);

        let init = json!({"type": "connection_init",
            "payload": {"x-user-id": user_id(user), "x-roles": "user"}});
        let ack = ask(&mut socket, init).await.map_err(failed)?;
        if !ack.contains("connection_ack") {
            return Err(failed(format!("connection_init: {ack}")));
        }
        let connected_at = now_ms();
        let subscribe =
            json!({"type": "subscribe", "id": "1", "payload": {"query": subscription()}});
        check_first_frame(user, &ask(&mut socket, subscribe).await.map_err(failed)?)?;
        let subscribed_at = now_ms();

        let frames = self.frames.clone();
        self.following.lock().unwrap().spawn(async move {
            loop {
                let text = next_text(&mut socket).await;
                let at = now_ms();
                let ended = text.is_err();
                let frame = text.map(|text| Frame {
                    user,
                    at,
                    text: text.to_string(),
                });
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

async fn ask(socket: &mut Socket, message: Value) -> Result<Utf8Bytes, String> {
    let sent = socket.send(Message::text(message.to_string())).await;
    sent.map_err(|error| error.to_string())?;
    next_text(socket).await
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
    /// Commits made while every live read runs again.
    lag_commits: usize,
    /// How long the server is watched with nothing to do.
    idle: Duration,
    /// One repetition's part of the cell's time limit.
    share: Duration,
    over: Over,
    /// The fact stream's last position: the clock, so that it grows from one
    /// run to the next on one database.
    position: u64,
}

impl Load {
    async fn commit(&mut self, server: &Server, fact: &RowsChanged) -> Result<f64, String> {
        self.position += 1;
        server.project(self.position, fact).await
    }

    /// Give every user up to `subscribers` its rows, unless it has them.
    async fn seed(&mut self, subscribers: usize) -> Result<(), String> {
        let server = Server::start(&self.database, 0).await;
        let mut seeded: usize = server.call(server.http.get(server.url("users"))).await?;
        while seeded < subscribers {
            let users = seeded..subscribers.min(seeded + USERS_SEEDED_AT_ONCE);
            seeded = users.end;
            let rows = users
                .flat_map(|user| (0..ROWS_PER_USER).map(move |index| row(user, index, "seed-")));
            let fact = RowsChanged {
                replace: false,
                rows: rows.collect(),
            };
            self.commit(&server, &fact).await?;
        }
        server.stop().await;
        Ok(())
    }

    /// Change one row of `user`. Returns when, and what the row says now.
    async fn change(&mut self, server: &Server, user: usize) -> Result<(f64, String), String> {
        let title = format!("commit-{}-", self.position + 1);
        let fact = RowsChanged {
            replace: true,
            rows: vec![row(user, 0, &title)],
        };
        Ok((self.commit(server, &fact).await?, title))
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
        let (committed_at, title) = self.change(server, user).await?;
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
                let frame = check_frame(frame)?;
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

    /// Tell the engine that it missed changes, so that every live read runs
    /// again, and change rows meanwhile. Returns how long each changed row
    /// took to its subscriber, and what the lag cost.
    async fn lag(
        &mut self,
        server: &Server,
        frames: &mut Frames,
        subscribers: usize,
        users: impl Iterator<Item = usize>,
    ) -> Result<Value, String> {
        let before = server.counts().await?;
        let started = now_ms();
        let () = server.call(server.http.post(server.url("lag"))).await?;
        let mut screen_ms = Vec::new();
        for user in users.take(self.lag_commits) {
            let (committed_at, title) = self.change(server, user).await?;
            let arrived_at = loop {
                let frame = check_frame(frames.recv().await)?;
                if frame.text.contains(&title) {
                    break frame.at;
                }
            };
            screen_ms.push(arrived_at - committed_at);
        }
        loop {
            let after = server.counts().await?;
            let executions = after.result_executions - before.result_executions;
            if executions >= subscribers as u64 && now_ms() > after.last_read_at as f64 + QUIET_MS {
                return Ok(json!({
                    "screenMs": screen_ms,
                    "settledMs": after.last_read_at as f64 - started,
                    "resultExecutions": executions,
                }));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    /// Measure a new server with `subscribers`.
    async fn repetition(&mut self, subscribers: usize, turn: usize) -> Result<Value, String> {
        let load_average = load_average();
        if self.over != Over::InProcess {
            check_spare_files(subscribers)?;
        }
        let mut server = Server::start(&self.database, subscribers).await;
        let (sender, mut frames) = mpsc::unbounded_channel();
        let clients = Clients::new(self.over, &server, sender);
        // It ends in time by itself unless something hangs.
        let limit = self.share * 2;
        let measured =
            self.connect_and_commit(&mut server, &clients, &mut frames, subscribers, turn);
        let mut measured = timeout(limit, measured)
            .await
            .unwrap_or_else(|_| Err(format!("still running after {limit:?}")));
        if let Err(reason) = &mut measured {
            // Whether it was one subscriber or all of them, and the server.
            tokio::time::sleep(Duration::from_secs(1)).await;
            let mut failed = 0;
            while let Ok(frame) = frames.try_recv() {
                failed += usize::from(frame.is_err());
            }
            let state = server.state().await;
            reason.push_str(&format!("; {failed} more failed, {state}"));
        }
        clients.close().await;
        server.stop().await;
        let mut measured = measured?;
        measured["loadAverage"] = json!(load_average);
        Ok(measured)
    }

    /// Connect `subscribers`, then commit one change at a time.
    async fn connect_and_commit(
        &mut self,
        server: &mut Server,
        clients: &Clients,
        frames: &mut Frames,
        subscribers: usize,
        turn: usize,
    ) -> Result<Value, String> {
        let end = Instant::now() + self.share;
        // With nobody connected: what the commit itself costs.
        let alone = self.sample(server, frames, 0, false).await?;
        let empty = server.usage().await;

        let started = now_ms();
        let (connect, first_frame) = if self.over == Over::InProcess {
            let sender = clients.frames.clone();
            let first_frame = in_process::subscribe(server, subscribers, sender).await?;
            (Vec::new(), first_frame)
        } else {
            let opened: Vec<(f64, f64)> = stream::iter(0..subscribers)
                .map(|user| clients.subscribe(user))
                .buffer_unordered(OPENING_AT_ONCE)
                .try_collect()
                .await?;
            opened.into_iter().unzip()
        };
        let all_subscribed_ms = now_ms() - started;
        let subscribed = server.usage().await;
        tokio::time::sleep(self.idle).await;
        let idle = server.usage().await;

        let mut samples = Vec::new();
        // Spread evenly over the users.
        let nth = |nth: usize| {
            ((nth as f64 * 0.618_033_988_749_895).fract() * subscribers as f64) as usize
        };
        for commit in 0..self.commits {
            let began = Instant::now();
            let user = nth(turn * self.commits + commit);
            samples.push(self.sample(server, frames, user, true).await?);
            // The next one takes about as long.
            if Instant::now() + began.elapsed() > end {
                break;
            }
        }
        let lag = match self.lag_commits {
            0 => Value::Null,
            _ => {
                self.lag(server, frames, subscribers, (1..).map(nth))
                    .await?
            }
        };
        Ok(json!({
            "connectMs": percentiles(connect),
            "firstFrameMs": percentiles(first_frame),
            "allSubscribedMs": all_subscribed_ms,
            "usageEmpty": empty,
            "usageSubscribed": subscribed,
            "usageIdle": idle,
            "usageAfterCommits": server.usage().await,
            "idleCpuPercent": (idle.cpu_seconds - subscribed.cpu_seconds)
                / self.idle.as_secs_f64() * 100.0,
            "commitWithNoSubscriber": alone,
            "commits": samples,
            "lag": lag,
        }))
    }
}

/// A frame of data, or why there is none.
fn check_frame(frame: Option<Result<Frame, String>>) -> Result<Frame, String> {
    let frame = frame.expect("the repetition holds a sender")?;
    let message: Value = serde_json::from_str(&frame.text).unwrap();
    if message["type"] != "next" || !message["payload"]["errors"].is_null() {
        return Err(format!("subscriber {}: {message}", frame.user));
    }
    Ok(frame)
}

/// Both ends of every connection are files of this machine. macOS has a fixed
/// number for all its programs, which break when there are none left.
fn check_spare_files(subscribers: usize) -> Result<(), String> {
    let limits = std::process::Command::new("sysctl")
        .args(["-n", "kern.maxfiles", "kern.num_files"])
        .output();
    let limits = String::from_utf8(limits.map(|output| output.stdout).unwrap_or_default()).unwrap();
    let limits: Vec<usize> = limits.lines().filter_map(|n| n.parse().ok()).collect();
    match limits[..] {
        [most, open] if open + 2 * subscribers + SPARE_FILES > most => Err(format!(
            "{subscribers} connections need {} files; {open} of {most} are open",
            2 * subscribers
        )),
        _ => Ok(()),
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
    let grown = |field: &'static str| {
        each(&move |r| {
            let bytes = |when: &str| r[when][field].as_f64().unwrap();
            (bytes("usageSubscribed") - bytes("usageEmpty")) / subscribers as f64
        })
    };
    let lagged = repetitions.iter().flat_map(|repetition| {
        repetition["lag"]["screenMs"]
            .as_array()
            .into_iter()
            .flatten()
    });
    let mut summary = json!({
        "allSubscribedMs": each(&|r| r["allSubscribedMs"].as_f64().unwrap()),
        "serverBytesPerSubscriber": grown("memoryBytes"),
        "kernelBytesPerSubscriber": grown("kernelZoneBytes"),
        "idleCpuPercent": each(&|r| r["idleCpuPercent"].as_f64().unwrap()),
        "lagScreenMs": percentiles(lagged.map(|ms| ms.as_f64().unwrap()).collect()),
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
    let lag_commits = number("LIVE_LOAD_LAG_COMMITS", "0");
    let idle_seconds = number("LIVE_LOAD_IDLE_SECONDS", "20");
    let over: Over = serde_json::from_value(json!(setting("LIVE_LOAD_OVER", "tcp"))).unwrap();
    let share = Duration::from_secs(cell_seconds as u64) / repetitions.max(1) as u32;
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
        "lagCommits": lag_commits,
        "idleSeconds": idle_seconds,
        "over": over,
        "dialsAtOnce": DIALS_AT_ONCE,
        "openingAtOnce": OPENING_AT_ONCE,
    });
    let mut cells = Vec::new();
    for database in setting("LIVE_LOAD_DATABASES", "sqlite").split(',') {
        // Either is removed when dropped, unlike a database that is named.
        let file = common::sqlite::TempDb::new(NAME);
        let schema;
        let (backend, url) = if database == "sqlite" {
            let options = file.pool().await.connect_options();
            (
                "sqlite",
                format!("sqlite:{}", options.get_filename().display()),
            )
        } else if database.starts_with("sqlite:") {
            ("sqlite", database.to_string())
        } else if database.contains("search_path") {
            ("postgres", database.to_string())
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
            lag_commits,
            idle: Duration::from_secs(idle_seconds as u64),
            share,
            over,
            position: now_ms() as u64,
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
