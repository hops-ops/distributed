//! A quiet shared live read behind the native gateway: what keeps its upstream
//! open, and what its subscribers are told when the upstream ends.
//!
//! A subscriber reads its socket, which answers the pings on it, and
//! subscribes again when told `LIVE_RESET_REQUIRED`. `complete` tells it that
//! the read is over.
use super::*;
use distributed::gateway::{
    delivery::LiveLimits, native::*, Binding, BindingKind, DeliveryCapabilities, GatewayConfig,
    GraphqlCapabilities, GraphqlExecutor, Route, RoutePath,
};
use distributed::graphql::{delivery::GatewayVersionStore, WebsocketLimits};
use futures_util::stream::SplitSink;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinSet;

/// The silence after which a WebSocket's peer is given up. Both ends of every
/// socket here run on this test's one thread, so a starved machine delays a
/// ping and its pong together.
const IDLE: Duration = Duration::from_millis(300);

/// What a [`Link`] does to the WebSockets through it.
#[derive(Clone, Copy, Debug)]
enum Cut {
    /// Nothing sent to the far end arrives any more.
    Deaf,
    /// Nothing arrives at either end any more, and neither is told.
    Silent,
    /// A TCP reset.
    Reset,
    /// The far end sends this WebSocket frame: its opcode and payload.
    Frame(u8, &'static [u8]),
}

/// TCP connections to `far` that a test can cut. Dropping it is the far
/// process going away: its listener and every connection are gone.
struct Link {
    near: Server,
    cuts: broadcast::Sender<Cut>,
}

impl Link {
    async fn to(far: &Server) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let far = far.origin.trim_start_matches("http://").to_owned();
        let cuts = broadcast::Sender::new(4);
        let subscribe = cuts.clone();
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                let (near, _) = listener.accept().await.unwrap();
                let far = TcpStream::connect(&far).await.unwrap();
                connections.spawn(Self::carry(near, far, subscribe.subscribe()));
            }
        });
        Self {
            near: Server { origin, task },
            cuts,
        }
    }

    async fn carry(mut near: TcpStream, mut far: TcpStream, mut cuts: broadcast::Receiver<Cut>) {
        let (mut up, mut down) = ([0; 4096], [0; 4096]);
        let (mut websocket, mut deaf) = (false, false);
        loop {
            tokio::select! {
                read = near.read(&mut up) => match read {
                    Ok(length @ 1..) => {
                        // An upgrade can follow other requests on a connection.
                        websocket |= up.starts_with(b"GET ");
                        if !deaf && far.write_all(&up[..length]).await.is_err() {
                            return;
                        }
                    }
                    _ => return,
                },
                read = far.read(&mut down) => match read {
                    Ok(length @ 1..) => if near.write_all(&down[..length]).await.is_err() {
                        return;
                    },
                    _ => return,
                },
                Ok(cut) = cuts.recv() => if websocket {
                    match cut {
                        Cut::Deaf => deaf = true,
                        Cut::Silent => std::future::pending().await,
                        Cut::Reset => return near.set_zero_linger().unwrap(),
                        Cut::Frame(opcode, payload) => {
                            let head = [0x80 | opcode, payload.len() as u8];
                            near.write_all(&[&head, payload].concat()).await.unwrap();
                        }
                    }
                },
            }
        }
    }
}

struct Shared {
    fixture: ProtocolFixture,
    engine: Arc<GraphqlEngine>,
    delivery: Arc<NativeDelivery>,
    gateway: Server,
    /// Between the gateway and a remote origin.
    link: Option<Link>,
    origin: Server,
}

impl Shared {
    async fn new(db: Db, remote: bool) -> Self {
        Self::with_idle(db, remote, IDLE).await
    }

    /// Whose WebSockets give up a peer that is silent for `idle`, and one that
    /// takes no message for as long or for [`HUNG`].
    async fn with_idle(db: Db, remote: bool, idle: Duration) -> Self {
        let fixture = protocol_fixture_with_retention(db, 10).await;
        let versions = GatewayVersionStore::install(
            &fixture.repository.graphql_pool(),
            "upstream-fixture",
            ["causal_query_views".into()],
        )
        .await
        .unwrap();
        let engine = Arc::new(
            GraphqlEngine::builder(fixture.repository.pool())
                .service_id(SERVICE_ID)
                .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
                .roles(&["user"])
                .identity(IdentityConfig::dev_headers())
                .model::<CausalQueryView>(
                    ModelPermissions::new().grant("user", read().all_columns()),
                )
                .client_projectors([projector()])
                .change_stream(fixture.repository.read_model_changes())
                .gateway_versions(versions)
                .statement_timeout(HUNG)
                .websocket_limits(WebsocketLimits {
                    idle_timeout: idle,
                    ..Default::default()
                })
                .build()
                .unwrap(),
        );
        let origin = serve(distributed::graphql::http::graphql_router_composed(
            engine.clone(),
            None,
            None,
        ))
        .await;
        let capabilities = GraphqlCapabilities {
            queries: true,
            live: true,
            ..Default::default()
        };
        let (link, executor, binding) = if remote {
            let link = Link::to(&origin).await;
            let executor = GraphqlExecutor::Remote {
                origin: link.near.origin.clone(),
            };
            let binding = GraphqlBinding::Remote(RemoteGraphql::default());
            (Some(link), executor, binding)
        } else {
            let embedded = EmbeddedGraphql::new(engine.clone(), None, capabilities).unwrap();
            (
                None,
                GraphqlExecutor::Embedded,
                GraphqlBinding::Embedded(embedded),
            )
        };
        let delivery = Arc::new(NativeDelivery::live(LiveLimits::default()).unwrap());
        let config = GatewayConfig {
            bindings: vec![Binding::new(
                "api",
                BindingKind::Graphql {
                    executor,
                    capabilities,
                    delivery: DeliveryCapabilities {
                        live_sharing: true,
                        ..Default::default()
                    },
                    schema_extensions: vec![],
                },
            )],
            routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "api")],
        }
        .build()
        .unwrap();
        let mut options = patient_gateway();
        options.limits.idle_timeout = idle;
        options.limits.read_timeout = idle.max(HUNG);
        let gateway = serve(
            NativeGateway::new(
                config,
                options,
                [(
                    "api".into(),
                    NativeBinding::GraphqlWithDelivery(binding, delivery.clone()),
                )],
                NativeAuth::anonymous(),
            )
            .unwrap()
            .router(),
        )
        .await;
        Self {
            fixture,
            engine,
            delivery,
            gateway,
            link,
            origin,
        }
    }

    /// The gateway's groups and their subscribers, and the origin's producers.
    fn live(&self) -> (usize, usize, usize) {
        let counts = self.delivery.live_counts();
        (counts.0, counts.1, self.engine.live_producer_count())
    }

    fn assert_never_reset(&self) {
        let counts = self.delivery.live_counts();
        assert_eq!((counts.2, counts.3), (1, 0), "one upstream, never reset");
    }

    fn cut(&self, cut: Cut) {
        self.link.as_ref().unwrap().cuts.send(cut).unwrap();
    }

    async fn commit(&self, sequence: u64, title: &str) {
        project_item(&self.fixture.repository, &self.fixture.bus, sequence, title).await;
    }
}

/// A subscriber's socket, read all the time as a browser reads it.
struct Client {
    sink: SplitSink<Socket, WsMessage>,
    messages: mpsc::UnboundedReceiver<Value>,
    _reader: JoinSet<()>,
}

/// A socket to `origin`, which nobody reads.
async fn connect(origin: &str) -> Socket {
    let mut request = format!("{}/graphql/ws", origin.replace("http:", "ws:"))
        .into_client_request()
        .unwrap();
    request.headers_mut().insert(
        SEC_WEBSOCKET_PROTOCOL,
        "graphql-transport-ws".parse().unwrap(),
    );
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    let identity = json!({"x-roles":"user","x-user-id":"alice"});
    let init = json!({"type":"connection_init","payload":identity});
    socket.send(text(init)).await.unwrap();
    socket
}

fn text(message: Value) -> WsMessage {
    WsMessage::Text(message.to_string().into())
}

fn subscription(id: &str, differences: bool) -> Value {
    let extensions = json!({"distributed": {"differences": differences}});
    let payload = json!({"query": LIVE_SUBSCRIPTION, "extensions": extensions});
    json!({"id": id, "type": "subscribe", "payload": payload})
}

impl Client {
    async fn connect(origin: &str) -> Self {
        let socket = connect(origin).await;
        let (sink, mut stream) = socket.split();
        let (said, messages) = mpsc::unbounded_channel();
        let mut reader = JoinSet::new();
        reader.spawn(async move {
            loop {
                match stream.next().await {
                    Some(Ok(WsMessage::Text(text))) => {
                        let _ = said.send(serde_json::from_str(&text).unwrap());
                    }
                    Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_))) => {}
                    end => {
                        let _ = said.send(json!(format!("the socket ended: {end:?}")));
                        return;
                    }
                }
            }
        });
        let mut client = Self {
            sink,
            messages,
            _reader: reader,
        };
        assert_eq!(client.message().await["type"], "connection_ack");
        client
    }

    async fn send(&mut self, message: Value) {
        self.sink.send(text(message)).await.unwrap();
    }

    async fn subscribe(&mut self, id: &str) {
        self.send(json!({"id":id,"type":"subscribe","payload":{"query":LIVE_SUBSCRIPTION}}))
            .await;
    }

    async fn message(&mut self) -> Value {
        tokio::time::timeout(HUNG, self.messages.recv())
            .await
            .expect("the subscriber is told nothing")
            .unwrap()
    }

    async fn assert_shows(&mut self, id: &str, title: &str) {
        let frame = self.message().await;
        assert_eq!((&frame["id"], &frame["type"]), (&json!(id), &json!("next")));
        let rows = &frame["payload"]["data"]["causal_query_views"];
        assert_eq!(rows[0]["title"], title, "{frame}");
    }

    /// Hear nothing for longer than any peer may be silent.
    async fn assert_quiet(&mut self) {
        if let Ok(message) = tokio::time::timeout(IDLE * 4, self.messages.recv()).await {
            panic!("a quiet read said {message:?}");
        }
    }
}

pub async fn a_quiet_subscriber_gets_the_next_change_embedded(db: Db) {
    a_quiet_subscriber_gets_the_next_change(db, false).await;
}

pub async fn a_quiet_subscriber_gets_the_next_change_remote(db: Db) {
    a_quiet_subscriber_gets_the_next_change(db, true).await;
}

async fn a_quiet_subscriber_gets_the_next_change(db: Db, remote: bool) {
    let shared = Shared::new(db, remote).await;
    let mut client = Client::connect(&shared.gateway.origin).await;
    client.subscribe("quiet").await;
    client.assert_shows("quiet", "causal row").await;
    client.assert_quiet().await;
    shared.commit(2, "after the quiet").await;
    client.assert_shows("quiet", "after the quiet").await;
    shared.assert_never_reset();
}

/// A starved or suspended process pings and answers nobody meanwhile. No peer
/// has failed it.
pub async fn a_stalled_process_keeps_its_quiet_upstream(db: Db) {
    let shared = Shared::new(db, true).await;
    let mut client = Client::connect(&shared.gateway.origin).await;
    client.subscribe("quiet").await;
    client.assert_shows("quiet", "causal row").await;
    std::thread::sleep(IDLE * 2);
    client.assert_quiet().await;
    shared.commit(2, "after the stall").await;
    client.assert_shows("quiet", "after the stall").await;
    shared.assert_never_reset();
}

fn reset(id: &str) -> Value {
    json!({"id":id,"type":"error","payload":[
        {"message":"LIVE_RESET_REQUIRED","extensions":{"code":"LIVE_RESET_REQUIRED"}}]})
}

/// Two subscribers share an upstream that `end` ends. Each is told `told`,
/// nothing keeps serving nobody, and subscribing again on the same socket
/// gives the change made meanwhile and the one after it.
async fn assert_told(shared: &Shared, end: impl AsyncFnOnce(), told: impl Fn(&str) -> Value) {
    let mut clients = [
        Client::connect(&shared.gateway.origin).await,
        Client::connect(&shared.gateway.origin).await,
    ];
    for client in &mut clients {
        client.subscribe("first").await;
        client.assert_shows("first", "causal row").await;
    }
    assert_eq!(shared.live(), (1, 2, 1), "one shared upstream");
    end().await;
    for client in &mut clients {
        assert_eq!(client.message().await, told("first"));
    }
    reaches("nothing serves nobody", || shared.live(), (0, 0, 0)).await;

    shared.commit(2, "made meanwhile").await;
    for client in &mut clients {
        client.subscribe("again").await;
        client.assert_shows("again", "made meanwhile").await;
    }
    shared.commit(3, "and the next").await;
    for client in &mut clients {
        client.assert_shows("again", "and the next").await;
    }
}

async fn assert_cut_is_told(db: Db, cut: Cut, told: impl Fn(&str) -> Value) {
    let shared = Shared::new(db, true).await;
    assert_told(&shared, async || shared.cut(cut), told).await;
}

/// The origin hears no pong, and closes the upstream at its idle limit.
pub async fn an_origin_that_gives_the_gateway_up_resets_every_subscriber(db: Db) {
    assert_cut_is_told(db, Cut::Deaf, reset).await;
}

/// Each side is alive, and neither hears the other.
pub async fn an_upstream_gone_silent_resets_every_subscriber(db: Db) {
    assert_cut_is_told(db, Cut::Silent, reset).await;
}

pub async fn an_upstream_socket_reset_resets_every_subscriber(db: Db) {
    assert_cut_is_told(db, Cut::Reset, reset).await;
}

pub async fn an_origin_close_frame_resets_every_subscriber(db: Db) {
    assert_cut_is_told(db, Cut::Frame(8, b"\x03\xf4restarting"), reset).await;
}

pub async fn an_upstream_error_frame_resets_every_subscriber(db: Db) {
    const ERROR: &[u8] = br#"{"id":"upstream","type":"error","payload":[{"message":"no"}]}"#;
    assert_cut_is_told(db, Cut::Frame(1, ERROR), reset).await;
}

pub async fn an_upstream_that_completes_completes_every_subscriber(db: Db) {
    const COMPLETE: &[u8] = br#"{"id":"upstream","type":"complete"}"#;
    assert_cut_is_told(
        db,
        Cut::Frame(1, COMPLETE),
        |id| json!({"id":id,"type":"complete"}),
    )
    .await;
}

/// The origin's terminal failure frame of a live read it cannot refresh.
pub async fn a_failed_origin_execution_resets_every_subscriber(db: Db) {
    let shared = Shared::new(db, true).await;
    let repository = &shared.fixture.repository;
    let fail = async || {
        rename_causal_table(repository, "causal_query_views", "causal_query_views_away").await;
        repository.publish_read_model_change(ReadModelChange::new(["causal_query_views"]));
        // Back before anyone subscribes again.
        reaches("the read fails", || shared.engine.live_producer_count(), 0).await;
        rename_causal_table(repository, "causal_query_views_away", "causal_query_views").await;
    };
    assert_told(&shared, fail, reset).await;
}

/// The origin's process is gone: subscribing again keeps saying so, in words
/// that keep a subscriber trying.
pub async fn an_origin_that_is_gone_resets_every_subscriber(db: Db) {
    let mut shared = Shared::new(db, true).await;
    let mut clients = [
        Client::connect(&shared.gateway.origin).await,
        Client::connect(&shared.gateway.origin).await,
    ];
    for client in &mut clients {
        client.subscribe("first").await;
        client.assert_shows("first", "causal row").await;
    }
    shared.link = None;
    for client in &mut clients {
        assert_eq!(client.message().await, reset("first"));
        client.subscribe("again").await;
        assert_eq!(client.message().await, reset("again"));
    }
    reaches("nothing serves nobody", || shared.live(), (0, 0, 0)).await;
}

/// A client that vanished without closing its connection.
pub async fn a_vanished_client_releases_its_shared_read(db: Db) {
    let shared = Shared::new(db, true).await;
    let link = Link::to(&shared.gateway).await;
    let mut client = Client::connect(&link.near.origin).await;
    client.subscribe("vanished").await;
    client.assert_shows("vanished", "causal row").await;
    assert_eq!(shared.live(), (1, 1, 1));
    link.cuts.send(Cut::Silent).unwrap();
    reaches("nothing serves nobody", || shared.live(), (0, 0, 0)).await;
}

pub async fn clients_with_and_without_differences_share_one_upstream_embedded(db: Db) {
    clients_with_and_without_differences_share_one_upstream(db, false).await;
}

pub async fn clients_with_and_without_differences_share_one_upstream_remote(db: Db) {
    clients_with_and_without_differences_share_one_upstream(db, true).await;
}

/// A reader of a shared read, and what it was sent.
struct Reader {
    client: Client,
    differences: bool,
    shown: Option<Value>,
}

impl Reader {
    async fn join(shared: &Shared, differences: bool) -> Self {
        Self::at(&shared.gateway, differences).await
    }

    async fn at(server: &Server, differences: bool) -> Self {
        let mut client = Client::connect(&server.origin).await;
        client.send(subscription("read", differences)).await;
        Self {
            client,
            differences,
            shown: None,
        }
    }

    /// The next frame as it was sent, and what it makes of the one before.
    async fn next(&mut self, title: &str) -> Value {
        let mut message = self.client.message().await;
        assert_eq!(message["type"], "next", "{message}");
        let sent = message["payload"].take();
        self.shown = follow(self.shown.as_ref(), sent.clone());
        let shown = self.shown.as_ref().expect("the next frame");
        assert_eq!(shown["data"]["causal_query_views"][0]["title"], title);
        sent
    }

    fn without_number(&self) -> Value {
        let mut shown = self.shown.clone().unwrap();
        let live = shown["extensions"]["distributed"]["live"].as_object_mut();
        let number = live.unwrap().remove("frame");
        assert_eq!(number.is_some(), self.differences);
        shown
    }
}

/// Some asked for differences, some did not, and some come when there was
/// already a change. The origin serves one subscription, and everybody holds
/// the same.
async fn clients_with_and_without_differences_share_one_upstream(db: Db, remote: bool) {
    let shared = Shared::new(db, remote).await;
    let mut readers = Vec::new();
    for differences in [true, false, true, false] {
        readers.push(Reader::join(&shared, differences).await);
    }
    for reader in &mut readers {
        reader.next("causal row").await;
    }
    let one = || {
        let counts = shared.delivery.live_counts();
        (counts.0, counts.2, shared.engine.live_subscriber_count())
    };
    assert_eq!(one(), (1, 1, 1), "groups, upstreams, origin subscriptions");
    shared.commit(2, "second").await;
    let mut sizes = [0, 0];
    for reader in &mut readers {
        let sent = reader.next("second").await;
        let difference = &sent["extensions"]["distributed"]["difference"];
        assert_eq!(difference.is_object(), reader.differences, "{sent}");
        sizes[usize::from(reader.differences)] = sent.to_string().len();
    }
    assert!(sizes[1] < sizes[0], "{sizes:?}");

    // They opened an upstream of their own, which is over once it is where the
    // shared one is.
    for differences in [true, false] {
        let mut late = Reader::join(&shared, differences).await;
        late.next("second").await;
        readers.push(late);
    }
    let shares = || (one().0, one().2, shared.delivery.live_counts().6);
    reaches("the late ones share the first upstream", shares, (1, 1, 2)).await;
    for (sequence, title) in [(3, "third"), (4, "fourth")] {
        shared.commit(sequence, title).await;
        let mut held = Vec::new();
        for reader in &mut readers {
            reader.next(title).await;
            held.push(reader.without_number());
        }
        assert!(held.iter().all(|shown| *shown == held[0]), "{held:?}");
    }
    assert_eq!(shared.delivery.live_counts().3, 0, "nobody was reset");
}

pub async fn a_difference_names_nobody_and_what_it_makes_names_the_user_embedded(db: Db) {
    a_difference_names_nobody_and_what_it_makes_names_the_user(db, false).await;
}

pub async fn a_difference_names_nobody_and_what_it_makes_names_the_user_remote(db: Db) {
    a_difference_names_nobody_and_what_it_makes_names_the_user(db, true).await;
}

/// A client that keeps rows has to know whose each frame is, and refuses a
/// difference that says more than what changed. Everybody on a subscription is
/// whom its first frame, which is complete, names.
async fn a_difference_names_nobody_and_what_it_makes_names_the_user(db: Db, remote: bool) {
    let shared = Shared::new(db, remote).await;
    let mut readers = vec![
        Reader::at(&shared.origin, true).await,
        Reader::join(&shared, true).await,
        Reader::join(&shared, false).await,
    ];
    for reader in &mut readers {
        let sent = reader.next("causal row").await;
        assert_eq!(distributed_envelope(&sent)["user"], "alice", "{sent}");
    }
    for sequence in 2..=5 {
        let title = format!("row {sequence}");
        shared.commit(sequence, &title).await;
        for reader in &mut readers {
            let sent = reader.next(&title).await;
            if reader.differences {
                let says = distributed_envelope(&sent).as_object().unwrap();
                assert_eq!(says.len(), 2, "{sent}");
                assert!(says.contains_key("protocolVersion") && says.contains_key("difference"));
            }
            let shown = reader.shown.as_ref().unwrap();
            assert_eq!(distributed_envelope(shown)["user"], "alice", "{shown}");
        }
    }
    shared.assert_never_reset();
}

/// A client that stops reading fills its queue. Its shared read goes on for
/// the others, and it is told to subscribe again, which starts complete.
pub async fn a_client_too_slow_for_its_shared_read_recovers_with_a_complete_frame(db: Db) {
    // The gateway may not take it for one that vanished: it answers no ping, and
    // once its socket is full it takes nothing while the commits below fill the
    // queue. That is as long as they take, all together.
    let shared = Shared::with_idle(db, true, HUNG * 100).await;
    let mut steady = Reader::join(&shared, true).await;
    steady.next("causal row").await;
    let mut slow = connect(&shared.gateway.origin).await;
    slow.send(text(subscription("read", true))).await.unwrap();
    reaches("both read", || shared.live().1, 2).await;
    // More than the queue, the sockets and everything between them hold.
    let large = "x".repeat(200_000);
    let mut sequence = 1;
    while shared.delivery.live_counts().3 == 0 {
        sequence += 1;
        assert!(sequence < 200, "a client that reads nothing is never reset");
        let title = format!("{sequence} {large}");
        shared.commit(sequence, &title).await;
        steady.next(&title).await;
    }
    drop(slow);
    reaches("only the other one is left", || shared.live().1, 1).await;
    let mut again = Reader::join(&shared, true).await;
    let title = steady.shown.as_ref().unwrap()["data"]["causal_query_views"][0]["title"].clone();
    let sent = again.next(title.as_str().unwrap()).await;
    assert_eq!(sent["extensions"]["distributed"]["live"]["frame"], 1);
    shared.commit(sequence + 1, "small again").await;
    for reader in [&mut steady, &mut again] {
        reader.next("small again").await;
    }
    assert_eq!(steady.without_number(), again.without_number());
}
