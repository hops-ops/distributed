//! A review of the difference frames that a gateway relays: what each client
//! holds, next to what the same document answers as a query through the same
//! gateway, while upstreams are harmed, credentials expire, and clients come,
//! leave and use an id again. [`behind`] says which gateway.
use super::*;
use crate::graphql_live_oracle::Rng;
use axum::extract::Request as HttpRequest;
use axum::middleware::{from_fn, Next};
use base64::engine::general_purpose::URL_SAFE;
use distributed::gateway::delivery::LiveLimits;
use distributed::graphql::{claim, delivery::GatewayVersionStore};
use distributed::read_model::RelationalReadModel;
use futures_util::stream::SplitSink;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

mod behind;
mod partial;
pub(crate) mod relay;
use behind::{is_worker, limits, Counts, Gateway};
pub use partial::*;
use relay::{difference, number, unix_time, Harm, Relay};

const TENANTS: [&str; 2] = ["tenant-a", "tenant-b"];

/// The bodies of the documents, each a query and a live query.
const NOTES: &str = "{ notes(order_by: [{ id: asc }]) { id text mood shelf { id name } } }";
const DOCUMENTS: [&str; 3] = [
    NOTES,
    "{ notes(order_by: [{ text: asc }], limit: 3) { id text mood } }",
    "{ shelves(order_by: [{ id: asc }]) { id name } }",
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "notes", primary_key = ["id"])]
struct Note {
    id: String,
    tenant: String,
    text: String,
    /// JSON `null` in it is an error in every answer that has the row.
    #[readmodel(jsonb)]
    mood: Value,
    shelf_id: String,
    #[readmodel(belongs_to = "Shelf", foreign_key = "shelf_id")]
    shelf: Option<Shelf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "shelves", primary_key = ["id"])]
struct Shelf {
    id: String,
    name: String,
}

/// One row as a commit leaves it, or not at all.
#[derive(Clone, Debug, Default, Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "gateway_review.changed", version = 1)]
struct Changed {
    id: String,
    note: Option<[String; 3]>,
    shelf: Option<String>,
}

fn shelving() -> SurfaceProjector {
    SurfaceProjector::new("project_notes")
        .facts(["gateway_review.changed"])
        .models(["Note", "Shelf"])
}

async fn project<M>(context: &CausalProjectorContext, row: &M) -> Result<(), HandlerError>
where
    M: RelationalReadModel + Clone + Send + Sync + 'static,
{
    match context.tombstone_revision::<M>(row.primary_key()?).await? {
        Some(tombstone) => context.recreate(row, &tombstone)?,
        None => context.project(row).await?,
    };
    Ok(())
}

struct Rig {
    db: Db,
    bus: InMemoryBus,
    commits: u64,
    notes: BTreeSet<String>,
    engine: Arc<GraphqlEngine>,
    relay: Relay,
    gateway: Gateway,
    origin: Server,
}

/// What a client's token says, which the proxy before the origin makes headers.
type Claims = BTreeMap<&'static str, String>;

fn token(claims: &Claims) -> String {
    URL_SAFE.encode(serde_json::to_vec(claims).unwrap())
}

/// Everything, of whichever tenant.
fn reader() -> Claims {
    [("x-roles", "reader".into()), ("x-user-id", "r".into())].into()
}

fn member(tenant: &str) -> Claims {
    // The same user id in each tenant.
    let mut claims = guest(tenant);
    claims.insert("x-user-id", "shared".into());
    claims
}

/// A member without a user id.
fn guest(tenant: &str) -> Claims {
    [("x-roles", "member".into()), ("x-tenant", tenant.into())].into()
}

/// An origin whose proxy makes headers of what a client's token says.
async fn behind_a_proxy(engine: Arc<GraphqlEngine>) -> Server {
    let authenticate = async |mut request: HttpRequest, next: Next| {
        let headers = request.headers_mut();
        let token = headers.remove("authorization").expect("a token");
        let token = token.to_str().unwrap().trim_start_matches("Bearer ");
        let claims: BTreeMap<String, String> =
            serde_json::from_slice(&URL_SAFE.decode(token).unwrap()).unwrap();
        for (name, value) in claims {
            let name: axum::http::HeaderName = name.parse().unwrap();
            headers.insert(name, value.parse().unwrap());
        }
        headers.insert("x-proxy-secret", "secret".parse().unwrap());
        next.run(request).await
    };
    let router = distributed::graphql::http::graphql_router_composed(engine, None, None);
    serve(router.layer(from_fn(authenticate))).await
}

impl Rig {
    async fn new(db: Db, limits: LiveLimits) -> Self {
        let db = db.with_projection_change_retention(ProjectionChangeRetention::new(1000).unwrap());
        db.create_tables([Note::schema(), Shelf::schema()]).await;
        let versions = GatewayVersionStore::install(
            &db.graphql_pool(),
            "gateway-review",
            ["notes".into(), "shelves".into()],
        )
        .await
        .unwrap();
        let everything = || read().all_columns();
        let engine = GraphqlEngine::builder(db.pool())
            .identity(IdentityConfig::gateway("x-proxy-secret", "secret").unwrap())
            .service_id(SERVICE_ID)
            .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
            .roles(&["reader", "member"])
            .model::<Note>(
                ModelPermissions::new().grant("reader", everything()).grant(
                    "member",
                    read()
                        .columns(["id", "text", "mood", "shelf_id"])
                        // No HTTP header keeps these capitals.
                        .rows(col("tenant").eq(claim("X-Tenant"))),
                ),
            )
            .model::<Shelf>(
                ModelPermissions::new()
                    .grant("reader", everything())
                    .grant("member", everything()),
            )
            .client_projectors([shelving()])
            .change_stream(db.read_model_changes())
            .gateway_versions(versions)
            .statement_timeout(HUNG)
            .build()
            .unwrap();
        let engine = Arc::new(engine);
        let origin = behind_a_proxy(engine.clone()).await;
        let relay = Relay::before(&origin).await;
        let gateway = Gateway::before(&relay.server, limits).await;
        let mut rig = Self {
            db,
            bus: InMemoryBus::new(),
            commits: 0,
            notes: BTreeSet::new(),
            engine,
            relay,
            gateway,
            origin,
        };
        rig.shelf("s0", "first").await;
        rig
    }

    async fn commit(&mut self, fact: Changed) {
        self.commits += 1;
        let command = format!("command-{}", self.commits);
        let message = fact_message("gateway-review", self.commits, command, &fact);
        self.bus.publish_message(message).await.unwrap();
        with_repository!(&self.db, repository => {
            let routes = Routes::new()
                .with_read_model_store(repository.clone())
                .causal_projector::<Changed>(shelving())
                .model::<Note>()
                .model::<Shelf>()
                .handle(|context: CausalProjectorContext, fact: Changed| async move {
                    let id = fact.id;
                    if let Some(name) = fact.shelf {
                        project(&context, &Shelf { id, name }).await?;
                    } else if let Some([tenant, text, shelf_id]) = fact.note {
                        let mood = json!(0);
                        let note = Note { id, tenant, text, mood, shelf_id, shelf: None };
                        project(&context, &note).await?;
                    } else {
                        let key = distributed::table::RowKey::new([(
                            "id",
                            distributed::table::RowValue::String(id),
                        )]);
                        let note = context.load::<Note>(key.clone()).await?.expect("a note");
                        context.delete::<Note>(key, &note.revision)?;
                    }
                    Ok::<(), HandlerError>(())
                });
            Service::new()
                .named(SERVICE_ID)
                .routes(routes)
                .with_bus(self.bus.clone())
                .run(RunOptions::until_idle())
                .await
                .unwrap();
        });
    }

    async fn shelf(&mut self, id: &str, name: &str) {
        let shelf = Some(name.into());
        let id = id.into();
        self.commit(Changed {
            id,
            shelf,
            ..Default::default()
        })
        .await;
    }

    /// Its text says whose it is.
    async fn note(&mut self, id: &str, tenant: &str, text: &str, shelf: &str) {
        let note = Some([tenant.into(), format!("{text} of-{tenant}"), shelf.into()]);
        self.notes.insert(id.into());
        let id = id.into();
        self.commit(Changed {
            id,
            note,
            ..Default::default()
        })
        .await;
    }

    /// Another writer gives a note a mood, which no projector knows of: what
    /// proves the row stays as it was.
    async fn mood(&self, id: &str, mood: &str) {
        self.db
            .execute(format!(
                "UPDATE notes SET mood = '{mood}' WHERE id = '{id}'"
            ))
            .await;
        let change = distributed::read_model::ReadModelChange::new(["notes"]);
        self.db.publish_read_model_change(change);
    }

    async fn remove(&mut self, id: &str) {
        if self.notes.remove(id) {
            let id = id.into();
            self.commit(Changed {
                id,
                ..Default::default()
            })
            .await;
        }
    }

    async fn ask(&self, claims: &Claims, document: &str) -> Value {
        let answer = reqwest::Client::new()
            .post(format!("{}/graphql", self.gateway.origin))
            .bearer_auth(token(claims))
            .json(&json!({"query": format!("query {document}")}))
            .send()
            .await
            .unwrap();
        answer.json().await.unwrap()
    }

    async fn counts(&self) -> Counts {
        self.gateway.counts().await
    }

    /// Wait until `read` gives `expected`.
    async fn reaches<T>(&self, what: &str, read: impl Fn(Counts) -> T, expected: T)
    where
        T: PartialEq + std::fmt::Debug,
    {
        let end = tokio::time::Instant::now() + HUNG;
        loop {
            let now = read(self.counts().await);
            if now == expected {
                return;
            }
            let hung = tokio::time::Instant::now() > end;
            assert!(!hung, "{what}: {now:?}, not {expected:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// What an answer says of the rows: its data, its errors but for where in the
/// document, and the evidence of each row in it, in whichever order. Positions
/// and what was replayed are left out.
fn says(answer: &Value) -> (Value, Value, Vec<String>, Vec<String>) {
    let protocol = &answer["extensions"]["distributed"];
    let records = protocol["snapshot"]["records"].as_array().unwrap();
    let shown = records.iter().filter(|record| record.get("path").is_some());
    let mut records: Vec<_> = shown.map(Value::to_string).collect();
    records.sort();
    let errors = answer["errors"].as_array().into_iter().flatten();
    let mut errors: Vec<_> = errors
        .map(|error| format!("{} {}", error["path"], error["message"]))
        .collect();
    errors.sort();
    (
        answer["data"].clone(),
        protocol["cacheScope"].clone(),
        records,
        errors,
    )
}

/// One live query of a client.
#[derive(Debug)]
struct Read {
    document: &'static str,
    differences: bool,
    frames: u64,
    shown: Option<Value>,
}

#[derive(Debug, Default)]
struct Seen {
    frames: usize,
    differences: usize,
    /// What ended a read that its client did not leave, and what it was told.
    ended: BTreeMap<String, usize>,
    lost_sockets: usize,
    /// Reads that were opened again where the one before had come to.
    resumed: usize,
    /// A frame that says what the client was already shown, though it did not
    /// subscribe again.
    nothing_new: usize,
    /// Answers in which a field failed.
    failed: usize,
}

/// A socket and the live queries on it.
struct Peer {
    claims: Claims,
    address: String,
    sink: SplitSink<Socket, WsMessage>,
    messages: mpsc::UnboundedReceiver<Value>,
    reads_on: watch::Sender<bool>,
    _reader: JoinSet<()>,
    reads: BTreeMap<String, Read>,
    /// Left by this client, and perhaps not yet by the gateway.
    left: BTreeSet<String>,
    ids: u64,
    seen: Seen,
}

fn text(message: Value) -> WsMessage {
    WsMessage::Text(message.to_string().into())
}

async fn socket(
    address: &str,
    claims: &Claims,
) -> (
    SplitSink<Socket, WsMessage>,
    mpsc::UnboundedReceiver<Value>,
    watch::Sender<bool>,
    JoinSet<()>,
) {
    let mut request = format!("{}/graphql/ws", address.replace("http:", "ws:"))
        .into_client_request()
        .unwrap();
    for (name, value) in [
        ("sec-websocket-protocol", "graphql-transport-ws"),
        ("authorization", &format!("Bearer {}", token(claims))),
    ] {
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    socket
        .send(text(json!({"type": "connection_init"})))
        .await
        .unwrap();
    let (sink, mut stream) = socket.split();
    let (said, messages) = mpsc::unbounded_channel();
    let (reads_on, mut may_read) = watch::channel(true);
    let mut reader = JoinSet::new();
    reader.spawn(async move {
        loop {
            if may_read.wait_for(|may| *may).await.is_err() {
                return;
            }
            match stream.next().await {
                Some(Ok(WsMessage::Text(text))) => {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    if message["type"] != "connection_ack" {
                        let _ = said.send(message);
                    }
                }
                Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_))) => {}
                end => {
                    let _ = said.send(json!({"type": format!("the socket ended: {end:?}")}));
                    return;
                }
            }
        }
    });
    (sink, messages, reads_on, reader)
}

impl Peer {
    async fn connect(address: &str, claims: Claims) -> Self {
        let (sink, messages, reads_on, reader) = socket(address, &claims).await;
        Self {
            claims,
            address: address.into(),
            sink,
            messages,
            reads_on,
            _reader: reader,
            reads: BTreeMap::new(),
            left: BTreeSet::new(),
            ids: 0,
            seen: Seen::default(),
        }
    }

    async fn say(&mut self, message: Value) {
        // A socket that is gone says so to the reader.
        let _ = self.sink.send(text(message)).await;
    }

    async fn subscribe_as(&mut self, id: String, document: &'static str, differences: bool) {
        self.open(id, document, differences, None).await;
    }

    /// Read on after `read`, mostly from the positions that it had reached, as
    /// the replica does.
    async fn again(&mut self, id: String, read: Read, differences: bool) {
        let shown = read.shown.as_ref().filter(|_| self.ids % 4 != 0);
        let cursors = shown
            .map(|shown| shown["extensions"]["distributed"]["live"]["cursors"].clone())
            .filter(|cursors| {
                cursors
                    .as_array()
                    .is_some_and(|cursors| !cursors.is_empty())
            });
        self.seen.resumed += usize::from(cursors.is_some());
        self.open(id, read.document, differences, cursors).await;
    }

    async fn open(
        &mut self,
        id: String,
        document: &'static str,
        differences: bool,
        resume: Option<Value>,
    ) {
        let mut payload = json!({"query": format!("subscription {document}")});
        if differences {
            payload["extensions"]["distributed"]["differences"] = json!(true);
        }
        if let Some(cursors) = resume {
            payload["extensions"]["distributed"]["resume"] = json!({"cursors": cursors});
        }
        self.say(json!({"id": id, "type": "subscribe", "payload": payload}))
            .await;
        let read = Read {
            document,
            differences,
            frames: 0,
            shown: None,
        };
        assert!(self.reads.insert(id, read).is_none());
    }

    fn id(&self) -> String {
        format!("read \"{}\" \\ \u{e9}\n", self.ids)
    }

    async fn subscribe(&mut self, document: &'static str, differences: bool) -> String {
        self.ids += 1;
        let id = self.id();
        self.subscribe_as(id.clone(), document, differences).await;
        id
    }

    /// Leave a read. Its id is free once the gateway has answered the ping.
    async fn leave(&mut self, id: &str) -> Read {
        let read = self.reads.remove(id).unwrap();
        self.left.insert(id.into());
        self.say(json!({"id": id, "type": "complete"})).await;
        self.say(json!({"type": "ping"})).await;
        read
    }

    async fn hear(&mut self, message: Value) {
        let id = message["id"].as_str().unwrap_or_default().to_owned();
        match message["type"].as_str().unwrap() {
            "pong" => self.left.clear(),
            // A Worker asks for more frames so.
            "ping" => {
                let pong = json!({"type": "pong", "payload": message["payload"]});
                self.say(pong).await;
            }
            "next" => {
                let Some(read) = self.reads.get_mut(&id) else {
                    assert!(self.left.contains(&id), "of a read that is over: {message}");
                    return;
                };
                read.hear(&message["payload"], &self.claims, &mut self.seen);
            }
            "error" => {
                if self.reads.contains_key(&id) {
                    let code = message["payload"][0]["message"].as_str().unwrap();
                    assert!(
                        ["LIVE_RESET_REQUIRED", "AUTH_EXPIRED"].contains(&code),
                        "{message}"
                    );
                    *self.seen.ended.entry(code.into()).or_default() += 1;
                    let read = self.reads.remove(&id).unwrap();
                    // As before, or under another id.
                    self.ids += 1;
                    let id = if self.ids % 2 == 0 { id } else { self.id() };
                    let differences = read.differences;
                    self.again(id, read, differences).await;
                } else {
                    assert!(self.left.contains(&id), "of a read that is over: {message}");
                }
            }
            end if end.starts_with("the socket ended") => {
                self.seen.lost_sockets += 1;
                self.connect_again().await;
            }
            _ => panic!("{message}"),
        }
    }

    async fn connect_again(&mut self) {
        let (sink, messages, reads_on, reader) = socket(&self.address, &self.claims).await;
        (self.sink, self.messages) = (sink, messages);
        (self.reads_on, self._reader) = (reads_on, reader);
        self.left.clear();
        for (id, read) in std::mem::take(&mut self.reads) {
            let differences = read.differences;
            self.again(id, read, differences).await;
        }
    }

    /// Hear what was said until now.
    async fn listen(&mut self) {
        while let Ok(message) = self.messages.try_recv() {
            self.hear(message).await;
        }
    }

    /// The next message that is not about the connection.
    async fn message(&mut self) -> Value {
        loop {
            let message = tokio::time::timeout(HUNG, self.messages.recv());
            let message = message.await.expect("a message").unwrap();
            if message["type"] != "ping" {
                return message;
            }
            self.hear(message).await;
        }
    }

    /// The payload of the next frame of the only read.
    async fn next(&mut self) -> Value {
        let message = self.message().await;
        assert_eq!(message["type"], "next", "{message}");
        self.hear(message.clone()).await;
        message["payload"].clone()
    }
}

impl Read {
    fn hear(&mut self, payload: &Value, claims: &Claims, seen: &mut Seen) {
        let failed = |frame: &Value| frame.get("errors").is_some();
        let complete = difference(payload).is_none();
        assert!(complete || !failed(payload), "{payload}");
        assert!(complete || !self.shown.as_ref().is_some_and(failed));
        seen.failed += usize::from(failed(payload));
        if let Some(tenant) = claims.get("x-tenant") {
            let other = TENANTS.iter().find(|other| **other != tenant).unwrap();
            let sent = payload.to_string();
            assert!(!sent.contains(other), "{tenant} was sent {sent}");
        }
        self.frames += 1;
        let shown = follow(self.shown.as_ref(), payload.clone());
        let shown = shown.unwrap_or_else(|| {
            panic!(
                "frame {} does not follow\nwas {:?}\nsent {payload}",
                self.frames, self.shown
            )
        });
        let expected = self.differences.then_some(self.frames);
        assert_eq!(number(payload), expected, "{payload}");
        if !self.differences {
            assert_eq!(&shown, payload);
        }
        let scope = |frame: &Value| frame["extensions"]["distributed"]["cacheScope"].clone();
        if let Some(last) = &self.shown {
            assert_eq!(scope(last), scope(&shown));
            let without_number = |frame: &Value| {
                let mut frame = frame.clone();
                let live = &mut frame["extensions"]["distributed"]["live"];
                live.as_object_mut().unwrap().remove("frame");
                (says(&frame), live_position(&frame))
            };
            seen.nothing_new += usize::from(without_number(last) == without_number(&shown));
        }
        seen.frames += 1;
        seen.differences += usize::from(difference(payload).is_some());
        self.shown = Some(shown);
    }
}

fn live_position(frame: &Value) -> [Value; 2] {
    let snapshot = &frame["extensions"]["distributed"]["snapshot"];
    [
        snapshot["indexes"].clone(),
        snapshot["observations"].clone(),
    ]
}

/// Wait until every client holds what a query says, for each of its reads.
async fn settle(rig: &Rig, peers: &mut [Peer], what: &str) {
    let mut answers: BTreeMap<(String, &str), _> = BTreeMap::new();
    for peer in &*peers {
        for read in peer.reads.values() {
            let key = (token(&peer.claims), read.document);
            if let std::collections::btree_map::Entry::Vacant(entry) = answers.entry(key) {
                entry.insert(says(&rig.ask(&peer.claims, read.document).await));
            }
        }
    }
    let end = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        let mut behind = None;
        for peer in &mut *peers {
            peer.listen().await;
            for (id, read) in &peer.reads {
                let answer = &answers[&(token(&peer.claims), read.document)];
                if read.shown.as_ref().map(says).as_ref() != Some(answer) {
                    behind = Some(format!(
                        "{id} of {:?}: {read:?}\nnot {answer:?}",
                        peer.claims
                    ));
                }
            }
        }
        let Some(behind) = behind else { return };
        assert!(
            tokio::time::Instant::now() < end,
            "{what}: {behind}\n{:?}",
            rig.counts().await
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Clients of every kind at the reads of a few, for as long as a seed says,
/// before an origin whose frames are harmed on the way. After each step every
/// one of them holds what a query says, and nobody was sent what does not
/// follow, or anything of another tenant.
pub async fn every_client_holds_what_a_query_says(db: Db) {
    walk(db, false).await;
}

/// The same while a value of a row, now and then, is one that no answer can
/// show: then an answer has errors for as long as that stays so, and often says
/// afterwards what it said before.
pub async fn every_client_holds_what_a_query_says_when_fields_fail(db: Db) {
    walk(db, true).await;
}

async fn walk(db: Db, fails: bool) {
    let seeds = std::env::var("GATEWAY_REVIEW_SEED").map(|seed| vec![seed.parse().unwrap()]);
    let first = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let first = first.unwrap().as_micros() as u64;
    let seed = seeds.map_or(first, |seeds| seeds[0]);
    eprintln!("GATEWAY_REVIEW_SEED={seed}");
    let mut rng = Rng::new(seed);
    let steps = std::env::var("GATEWAY_REVIEW_STEPS").map_or(25, |steps| steps.parse().unwrap());
    // With a short history late clients open their own upstream. Where few can
    // be open, or shared by few, the others read alone.
    let alone = rng.chance(25);
    // Some answers are above the smaller limit, and those are read alone too.
    let small = *Rng::new(seed ^ 3).pick(&[false, false, true]);
    let usual = limits();
    let limits = LiveLimits {
        frame_bytes: if small { 3_000 } else { usual.frame_bytes },
        history_frames: *rng.pick(&[1, 2, 8]),
        groups: if alone { 2 } else { usual.groups },
        consumers: if alone { 2 } else { usual.consumers },
        ..usual
    };
    let mut rig = Rig::new(db, limits).await;
    let mut harms = Rng::new(seed ^ 1);
    // Who reads alone sees all that its own upstream does.
    let harm = if alone || small {
        0
    } else {
        *rng.pick(&[0, 10, 30])
    };
    rig.relay.choose(move |payload| {
        // A first frame that is lost resets everybody, so that is rarer.
        let percent = if difference(payload).is_some() {
            harm
        } else {
            harm / 10
        };
        if payload.pointer("/extensions/distributed").is_none() || !harms.chance(percent) {
            let late = harm > 0 && number(payload).is_some() && harms.chance(10);
            return if late { Harm::Late } else { Harm::Pass };
        }
        // Nobody can tell that a frame without a number is missing.
        if number(payload).is_none() {
            return harms.pick(&[Harm::Cut, Harm::Fail]).clone();
        }
        let all = [
            Harm::Lose,
            Harm::Repeat,
            Harm::Misplace,
            Harm::Renumber,
            Harm::Cut,
            Harm::Fail,
            Harm::PassThenMisfit,
        ];
        harms.pick(&all).clone()
    });
    let mut expiries = Rng::new(seed ^ 2);
    let expire = *rng.pick(&[0, 0, 25]);
    rig.relay.admit_for(move || {
        expiries
            .chance(expire)
            .then(|| 3 + expiries.below(4) as u64)
    });

    // Only who sees every row has positions to resume from.
    let kinds = [
        reader(),
        reader(),
        reader(),
        member(TENANTS[0]),
        member(TENANTS[1]),
        guest(TENANTS[0]),
    ];
    let mut peers: Vec<Peer> = Vec::new();
    for n in 0..6 {
        let shelf = format!("s{}", rng.below(3));
        if n < 3 {
            rig.shelf(&format!("s{n}"), "named").await;
        }
        rig.note(&format!("n{n}"), TENANTS[n % 2], "first", &shelf)
            .await;
    }
    let mut left = Seen::default();
    for step in 0..steps {
        let mut did = Vec::new();
        if fails && rng.chance(60) {
            for _ in 0..1 + rng.below(2) {
                let id = format!("n{}", rng.below(8));
                let mood = *rng.pick(&["null", "null", "0", "1"]);
                rig.mood(&id, mood).await;
                did.push(format!("{id} is {mood}"));
            }
        }
        for _ in 0..1 + rng.below(4) {
            match rng.below(14) {
                0..=2 if peers.len() < 8 => {
                    let mut peer =
                        Peer::connect(&rig.gateway.origin, rng.pick(&kinds).clone()).await;
                    for _ in 0..1 + rng.below(3) {
                        let differences = rng.chance(65);
                        peer.subscribe(rng.pick(&DOCUMENTS), differences).await;
                    }
                    did.push(format!("join {:?} {:?}", peer.claims, peer.reads.len()));
                    peers.push(peer);
                }
                // Another read, perhaps of what this client already reads.
                3 if !peers.is_empty() => {
                    let at = rng.below(peers.len());
                    let differences = rng.chance(65);
                    peers[at].subscribe(rng.pick(&DOCUMENTS), differences).await;
                    did.push(format!("{at} reads more"));
                }
                4 if !peers.is_empty() => {
                    let at = rng.below(peers.len());
                    let peer = &mut peers[at];
                    peer.listen().await;
                    let ids: Vec<_> = peer.reads.keys().cloned().collect();
                    let id = rng.pick(&ids).clone();
                    let read = peer.leave(&id).await;
                    // The same id again, once it is free, or another at once.
                    if rng.chance(50) {
                        while peer.left.contains(&id) {
                            let message = tokio::time::timeout(HUNG, peer.messages.recv());
                            let message = message.await.unwrap().unwrap();
                            peer.hear(message).await;
                        }
                        // The socket may have been lost, and all of it with it.
                        if !peer.reads.contains_key(&id) {
                            peer.again(id, read, rng.chance(65)).await;
                        }
                    } else {
                        peer.subscribe(read.document, rng.chance(65)).await;
                    }
                    did.push(format!("{at} reads again"));
                }
                5 if peers.len() > 2 => {
                    let peer = peers.remove(rng.below(peers.len()));
                    left.frames += peer.seen.frames;
                    left.differences += peer.seen.differences;
                    left.nothing_new += peer.seen.nothing_new;
                    left.resumed += peer.seen.resumed;
                    left.failed += peer.seen.failed;
                    did.push("one is gone".into());
                }
                6 if !peers.is_empty() => {
                    let at = rng.below(peers.len());
                    peers[at].connect_again().await;
                    did.push(format!("{at} connects again"));
                }
                7 => {
                    let id = format!("s{}", rng.below(3));
                    rig.shelf(&id, &format!("name {step}")).await;
                    did.push(format!("shelf {id}"));
                }
                8 => {
                    let id = format!("n{}", rng.below(8));
                    rig.remove(&id).await;
                    did.push(format!("remove {id}"));
                }
                _ => {
                    // A burst, faster than a client gets its frames.
                    for n in 0..1 + rng.below(4) {
                        let id = format!("n{}", rng.below(8));
                        let (tenant, shelf) = (rng.pick(&TENANTS), rng.below(3));
                        let text = format!("{} {step}.{n}", rng.below(5));
                        rig.note(&id, tenant, &text, &format!("s{shelf}")).await;
                        did.push(format!("note {id} {tenant} {text}"));
                    }
                }
            }
            if rng.chance(30) {
                tokio::time::sleep(Duration::from_millis(rng.below(120) as u64)).await;
            }
        }
        settle(
            &rig,
            &mut peers,
            &format!("seed {seed} step {step}: {did:?}"),
        )
        .await;
    }
    let mut ended: BTreeMap<String, usize> = BTreeMap::new();
    let (mut lost, mut resumed) = (0, left.resumed);
    for peer in &peers {
        left.frames += peer.seen.frames;
        left.differences += peer.seen.differences;
        left.nothing_new += peer.seen.nothing_new;
        left.failed += peer.seen.failed;
        lost += peer.seen.lost_sockets;
        resumed += peer.seen.resumed;
        for (code, count) in &peer.seen.ended {
            *ended.entry(code.clone()).or_default() += count;
        }
    }
    println!(
        "seed {seed}: harm {harm}% expiry {expire}% alone {alone} small {small}: {} frames, {} differences, {} with errors, {} said nothing new, \
         {} upstreams, {} harmed, {:?} ended, {resumed} resumed, {lost} sockets lost, counts {:?}",
        left.frames,
        left.differences,
        left.failed,
        left.nothing_new,
        rig.relay.opened(),
        rig.relay.harmed(),
        ended,
        rig.counts().await,
    );
    if harm == 0 && expire == 0 {
        assert!(
            rig.counts().await.3 == 0 || small,
            "seed {seed}: a reset, and nothing was harmed"
        );
        assert_eq!(left.nothing_new, 0, "seed {seed}");
    }
}

/// What three clients of one read are sent when one difference of its upstream
/// is harmed: nothing that does not follow, and what they miss at once.
pub async fn what_does_not_fit_is_seen_by_nobody(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    rig.note("n0", TENANTS[0], "first", "s0").await;
    let mut peers = Vec::new();
    for (claims, differences) in [
        (reader(), true),
        (reader(), false),
        (member(TENANTS[0]), true),
        (member(TENANTS[0]), false),
    ] {
        let mut peer = Peer::connect(&rig.gateway.origin, claims).await;
        peer.subscribe(NOTES, differences).await;
        peers.push(peer);
    }
    settle(&rig, &mut peers, "at first").await;
    for harm in [
        Harm::Lose,
        Harm::Repeat,
        Harm::Misplace,
        Harm::Renumber,
        Harm::PassThenMisfit,
    ] {
        let before: Vec<_> = peers.iter().map(|peer| peer.seen.frames).collect();
        let (opened, resets) = (rig.relay.opened(), rig.counts().await.3);
        // One difference of each of the two upstreams.
        let mut left = 2;
        let once = harm.clone();
        rig.relay.choose(move |payload| {
            if left == 0 || difference(payload).is_none() {
                return Harm::Pass;
            }
            left -= 1;
            once.clone()
        });
        rig.note("n0", TENANTS[0], &format!("{harm:?}"), "s0").await;
        settle(&rig, &mut peers, &format!("{harm:?}")).await;
        reaches("both are opened again", || rig.relay.opened() - opened, 2).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        settle(&rig, &mut peers, &format!("after {harm:?}")).await;
        let frames: Vec<_> = (peers.iter().zip(&before))
            .map(|(peer, before)| peer.seen.frames - before)
            .collect();
        println!("{harm:?}: frames {frames:?}");
        assert_eq!(rig.counts().await.3, resets, "{harm:?} resets a client");
        // And the next one is a difference again.
        rig.note("n0", TENANTS[0], &format!("after {harm:?}"), "s0")
            .await;
        let differences: Vec<_> = peers.iter().map(|peer| peer.seen.differences).collect();
        settle(&rig, &mut peers, &format!("next after {harm:?}")).await;
        for (peer, before) in peers.iter().zip(differences) {
            let asked = peer.reads.values().all(|read| read.differences);
            assert_eq!(
                peer.seen.differences - before,
                usize::from(asked),
                "{harm:?}"
            );
        }
    }
}

/// A client whose queue filled up is told to subscribe again. What it reads
/// before that, everything that the gateway had already sent it, follows.
pub async fn a_slow_client_reads_what_it_was_sent_and_then_starts_again(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    let mut steady = Peer::connect(&rig.gateway.origin, reader()).await;
    steady.subscribe(NOTES, true).await;
    steady.subscribe(NOTES, false).await;
    let mut slow = Vec::new();
    for differences in [true, false, true] {
        let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
        peer.subscribe(NOTES, differences).await;
        slow.push(peer);
    }
    rig.note("n0", TENANTS[0], "small", "s0").await;
    settle(&rig, &mut slow, "before").await;
    for peer in &slow {
        peer.reads_on.send_replace(false);
    }
    let large = "x".repeat(limits().frame_bytes / 7);
    let mut commits = 0;
    while rig.counts().await.3 < 3 {
        commits += 1;
        assert!(commits < 200, "nobody is reset: {:?}", rig.counts().await);
        rig.note("n0", TENANTS[0], &format!("{commits} {large}"), "s0")
            .await;
        settle(&rig, std::slice::from_mut(&mut steady), "steady").await;
    }
    let held: Vec<_> = slow.iter().map(|peer| peer.seen.frames).collect();
    for peer in &slow {
        peer.reads_on.send_replace(true);
    }
    settle(&rig, &mut slow, "after").await;
    rig.note("n0", TENANTS[0], "small again", "s0").await;
    settle(&rig, &mut slow, "again").await;
    for (peer, held) in slow.iter().zip(held) {
        println!(
            "read {} frames more, {:?}, after {commits} commits",
            peer.seen.frames - held,
            peer.seen
        );
        assert!(
            peer.seen.frames > held + 1,
            "it read nothing of its backlog"
        );
    }
    assert_eq!(steady.seen.lost_sockets, 0);
}

/// An origin whose differences never fit, as one that speaks a newer protocol
/// might. The replica asks for complete frames after two (`js/src/replica`),
/// so that a live query goes on. A gateway that opens the upstream again each
/// time does so for as long as anybody reads.
pub async fn an_upstream_that_never_fits_is_not_opened_for_ever(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    // Every difference is wrong: each commit then opens the upstream again.
    rig.relay.choose(|payload| match difference(payload) {
        Some(_) => Harm::Misplace,
        None => Harm::Pass,
    });
    let mut peers = [Peer::connect(&rig.gateway.origin, reader()).await];
    peers[0].subscribe(NOTES, false).await;
    settle(&rig, &mut peers, "at first").await;
    for n in 0..5 {
        rig.note("n0", TENANTS[0], &format!("{n}"), "s0").await;
        settle(&rig, &mut peers, "a difference that is wrong").await;
    }
    println!("{} upstreams for 5 commits", rig.relay.opened());
    drop(peers);
    rig.reaches("nobody reads", |counts| counts.0, 0).await;
    let before = rig.relay.opened();
    // One comes right after each first frame of an upstream that was asked for
    // differences, which numbers its frames.
    rig.relay.choose(|payload| match number(payload) {
        Some(_) => Harm::PassThenMisfit,
        None => Harm::Pass,
    });
    let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
    peer.subscribe(NOTES, false).await;
    peer.next().await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    peer.listen().await;
    let opened = rig.relay.opened() - before;
    println!(
        "{opened} upstreams in 3 s for one client that was sent {} frames, and no commit",
        peer.seen.frames
    );
    assert!(opened < 20, "{opened} upstreams in 3 s, and no commit");
}

/// Whether a frame that says it is of someone else, or that something failed,
/// is refused however it is sent. A complete one resets the client. A difference
/// is one that does not fit: the upstream is opened again, and the client is sent
/// the complete frame that it then starts with.
pub async fn what_a_difference_says_of_itself_is_checked_as_in_a_complete_frame(db: Db) {
    let foreign: [(&str, Value); 4] = [
        ("/extensions/distributed/cacheScope", json!("someone-else")),
        (
            "/extensions/distributed/receipt",
            json!({"id": "a command's"}),
        ),
        ("/extensions/distributed/protocolVersion", json!(2)),
        ("/errors", json!([{"message": "failed"}])),
    ];
    let mut rig = Rig::new(db, limits()).await;
    // So that the next commit is sent as a difference.
    rig.note("n0", TENANTS[0], "first", "s0").await;
    let mut passed = Vec::new();
    for as_difference in [false, true] {
        for (place, value) in &foreign {
            let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
            peer.subscribe(NOTES, true).await;
            peer.next().await;
            let (parent, member) = place.rsplit_once('/').unwrap();
            let (parent, member, value) = (parent.to_owned(), member.to_owned(), value.clone());
            let foreign_value = value.clone();
            let mut complete = peer.reads.values().next().unwrap().shown.clone().unwrap();
            complete["extensions"]["distributed"]["live"]["frame"] = json!(2);
            rig.relay.choose(move |payload| {
                let Some(_) = difference(payload) else {
                    return Harm::Pass;
                };
                let mut said = if as_difference {
                    payload.clone()
                } else {
                    complete.clone()
                };
                said.pointer_mut(&parent).unwrap()[member.as_str()] = value.clone();
                Harm::Say(said)
            });
            let text = format!("{as_difference} {member}", member = place);
            rig.note("n0", TENANTS[0], &text, "s0").await;
            let message = peer.message().await;
            println!("difference: {as_difference}, {place}: {}", message["type"]);
            let handed_on = message["payload"].pointer(place) == Some(&foreign_value);
            if *place == "/errors" && !as_difference {
                // An answer in which a field failed is one all the same.
                assert!(handed_on, "{message}");
                assert!(difference(&message["payload"]).is_none(), "{message}");
            } else if handed_on {
                passed.push((as_difference, *place, message["payload"].to_string()));
            } else if as_difference {
                peer.hear(message).await;
                assert_eq!(peer.seen.differences, 0);
                settle(&rig, std::slice::from_mut(&mut peer), place).await;
            } else {
                assert_eq!(message["type"], "error", "{message}");
            }
            drop(peer);
            rig.relay.choose(|_| Harm::Pass);
            rig.reaches("nobody reads", |counts| counts.0, 0).await;
        }
    }
    assert!(passed.is_empty(), "sent on to a client: {passed:#?}");
}

/// A read whose answer grew above `frame_bytes` cannot be shared. Its client is
/// reset once, and then has an upstream of its own for as long as it reads: the
/// origin still answers it.
pub async fn a_read_above_the_limit_is_still_answered(db: Db) {
    let limits = LiveLimits {
        frame_bytes: 20_000,
        ..limits()
    };
    let mut rig = Rig::new(db, limits).await;
    let mut peers = Vec::new();
    for differences in [true, false, true] {
        let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
        peer.subscribe(NOTES, differences).await;
        peers.push(peer);
    }
    settle(&rig, &mut peers, "small").await;
    assert_eq!((rig.counts().await.0, rig.relay.opened()), (1, 1));
    let large = "x".repeat(20_000);
    rig.note("n0", TENANTS[0], &large, "s0").await;
    settle(&rig, &mut peers, "large").await;
    // Nothing is shared, and nobody is reset for reading on.
    let alone = |counts: Counts| (counts.0, rig.engine.live_subscriber_count());
    rig.reaches("each reads alone", alone, (0, 3)).await;
    for n in 0..3 {
        rig.note("n0", TENANTS[0], &format!("{n} {large}"), "s0")
            .await;
        settle(&rig, &mut peers, "still large").await;
    }
    let reset = BTreeMap::from([("LIVE_RESET_REQUIRED".to_owned(), 1)]);
    for peer in &peers {
        assert_eq!(peer.seen.ended, reset);
        let asked = peer.reads.values().all(|read| read.differences);
        assert_eq!(peer.seen.differences > 0, asked);
    }
    assert_eq!(rig.counts().await.3, 3);
    // Whoever subscribes when it is small again shares it.
    rig.note("n0", TENANTS[0], "small", "s0").await;
    settle(&rig, &mut peers, "small again").await;
    for peer in &mut peers {
        peer.connect_again().await;
    }
    settle(&rig, &mut peers, "shared again").await;
    let shared = |counts: Counts| (counts.0, counts.1);
    rig.reaches("one upstream for all", shared, (1, 3)).await;
}

/// What a client that does not ask is sent, next to what the origin sends one.
/// Rows with one shelf, which each of them shows.
pub async fn a_client_that_does_not_ask_is_sent_what_the_origin_sends(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    for n in 0..12 {
        let tenant = TENANTS[usize::from(n > 9)];
        rig.note(&format!("n{n}"), tenant, "first", "s0").await;
    }
    let mut unlike = Vec::new();
    for claims in [reader(), member(TENANTS[0])] {
        let mut peers = Vec::new();
        for origin in [&rig.gateway.origin, &rig.origin.origin] {
            let mut peer = Peer::connect(origin, claims.clone()).await;
            peer.subscribe(NOTES, false).await;
            peer.next().await;
            peers.push(peer);
        }
        for step in 0..5 {
            match step {
                0 => rig.note("n3", TENANTS[0], "changed", "s0").await,
                1 => rig.shelf("s0", &format!("renamed for {claims:?}")).await,
                2 => rig.remove("n5").await,
                3 => rig.note("n5", TENANTS[0], "again", "s0").await,
                _ => rig.note("n4", TENANTS[1], "elsewhere", "s0").await,
            }
            let through = peers[0].next().await;
            let mut direct = peers[1].next().await;
            // The origin's subscriptions have one operation, so all is equal.
            if through != direct {
                let sorted = |frame: &mut Value| {
                    let records = &mut frame["extensions"]["distributed"]["snapshot"]["records"];
                    let records = records.as_array_mut().unwrap();
                    records.sort_by_key(Value::to_string);
                };
                let mut same_order = through.clone();
                sorted(&mut same_order);
                sorted(&mut direct);
                assert_eq!(same_order, direct, "more than the order of records");
                unlike.push((claims["x-roles"].clone(), step));
            }
        }
        rig.note("n4", TENANTS[0], "back", "s0").await;
    }
    println!("records in another order: {unlike:?}");
}

/// The first client's credential ends while nothing happens. The other keeps
/// the read, whose upstream is opened again and says what it already shows.
pub async fn an_upstream_opened_again_says_nothing_to_a_client_that_knows(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    for n in 0..4 {
        rig.note(&format!("n{n}"), TENANTS[0], "first", "s0").await;
    }
    let mut nothing_new = Vec::new();
    for claims in [member(TENANTS[0]), reader()] {
        let mut lives = [Some(4), Some(1000)].into_iter();
        rig.relay.admit_for(move || lives.next().flatten());
        let mut short = Peer::connect(&rig.gateway.origin, claims.clone()).await;
        short.subscribe(NOTES, false).await;
        short.next().await;
        let mut long = Peer::connect(&rig.gateway.origin, claims.clone()).await;
        long.subscribe(NOTES, false).await;
        long.next().await;
        let opened = rig.relay.opened();
        println!("{:?} before", rig.counts().await);
        rig.shelf("s0", &format!("renamed {}", claims["x-roles"]))
            .await;
        long.next().await;
        reaches(
            "the upstream is opened again",
            || rig.relay.opened() > opened,
            true,
        )
        .await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        long.listen().await;
        println!(
            "{:?}: {} frames that said nothing new, {:?}",
            claims["x-roles"],
            long.seen.nothing_new,
            rig.counts().await
        );
        nothing_new.push((claims["x-roles"].clone(), long.seen.nothing_new));
        drop((short, long));
        rig.reaches("nobody reads", |counts| counts.0, 0).await;
    }
    assert!(
        nothing_new.iter().all(|(_, frames)| *frames == 0),
        "{nothing_new:?}"
    );
}

/// The credential that opened the upstream ends, and the origin, whose clock
/// this is, ends the upstream before the gateway does. That is no failure: who
/// is still admitted reads on.
pub async fn an_origin_that_ends_an_expired_upstream_resets_nobody_else(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    let mut lives = [Some(3), Some(1000)].into_iter();
    rig.relay.admit_for(move || lives.next().flatten());
    let mut peers = Vec::new();
    let mut ends = Vec::new();
    for differences in [false, true] {
        let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
        peer.subscribe(NOTES, differences).await;
        peer.next().await;
        ends.push(rig.relay.acts.admitted_until.load(Ordering::SeqCst));
        peers.push(peer);
    }
    assert_eq!(rig.relay.opened(), 1);
    while unix_time() < ends[0] {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    rig.relay.acts.cut.notify_waiters();
    rig.note("n0", TENANTS[0], "after", "s0").await;
    settle(&rig, &mut peers[1..], "after").await;
    assert!(peers[1].seen.ended.is_empty(), "{:?}", peers[1].seen);
    assert_eq!(rig.relay.opened(), 2);
}

/// `complete` and `subscribe` in one breath, with the id that was just used,
/// while frames are on their way. A frame of the read before can still come,
/// as with any server; the first of the new one is complete, and all after it
/// follow.
pub async fn an_id_used_again_at_once_starts_complete(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    rig.note("n0", TENANTS[0], "first", "s0").await;
    let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
    peer.subscribe_as("one".into(), NOTES, true).await;
    peer.next().await;
    let (mut stale, mut stale_differences) = (0, 0);
    for round in 0..40 {
        rig.note("n0", TENANTS[0], &format!("{round}"), "s0").await;
        // At the moment at which its frame may be anywhere on the way.
        // The origin waits 100 ms for more commits.
        tokio::time::sleep(Duration::from_micros(98_000 + 1_500 * (round % 20))).await;
        peer.reads.remove("one");
        let complete = json!({"id": "one", "type": "complete"});
        peer.say(complete).await;
        peer.subscribe_as("one".into(), NOTES, true).await;
        loop {
            let message = peer.message().await;
            let payload = &message["payload"];
            if number(payload) == Some(1) && difference(payload).is_none() {
                peer.hear(message).await;
                break;
            }
            stale += 1;
            stale_differences += usize::from(difference(payload).is_some());
        }
        settle(
            &rig,
            std::slice::from_mut(&mut peer),
            &format!("round {round}"),
        )
        .await;
    }
    println!("{stale} frames of the read before, {stale_differences} of them differences");
    assert_eq!(rig.engine.live_subscriber_count(), 1);
}

/// An id is free when the gateway answered a ping that came after its
/// `complete`. Whatever is said of it from then on is of the operation that
/// uses it next, which here is one of another document.
pub async fn a_finished_operation_says_nothing_to_the_next_one(db: Db) {
    const ROUNDS: u64 = 30;
    const READS: usize = 20;
    let mut rig = Rig::new(db, limits()).await;
    // It takes a while to write this as JSON.
    let large = "x".repeat(limits().frame_bytes / 4);
    rig.note("n0", TENANTS[0], &large, "s0").await;
    let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
    let ids: Vec<_> = (0..READS).map(|n| format!("read {n}")).collect();
    let (passed, mut passes) = watch::channel(());
    rig.relay.choose(move |payload| {
        if difference(payload).is_some() {
            passed.send_replace(());
        }
        Harm::Pass
    });
    async fn left(peer: &mut Peer) {
        while !peer.left.is_empty() {
            let message = tokio::time::timeout(HUNG, peer.messages.recv()).await;
            peer.hear(message.expect("a pong").unwrap()).await;
        }
    }
    let mut wrong = Vec::new();
    for round in 0..ROUNDS {
        for id in &ids {
            peer.subscribe_as(id.clone(), NOTES, false).await;
        }
        settle(&rig, std::slice::from_mut(&mut peer), "at first").await;
        passes.mark_unchanged();
        rig.note("n0", TENANTS[0], &format!("{round} {large}"), "s0")
            .await;
        // At the moment at which its frame may be anywhere in the gateway.
        let passing = tokio::time::timeout(HUNG, passes.changed()).await;
        passing.expect("a difference").unwrap();
        tokio::time::sleep(Duration::from_millis(round)).await;
        for id in &ids {
            peer.reads.remove(id).unwrap();
            peer.say(json!({"id": id, "type": "complete"})).await;
        }
        peer.left.extend(ids.iter().cloned());
        peer.say(json!({"type": "ping"})).await;
        left(&mut peer).await;
        let shelves = json!({"query": format!("subscription {}", DOCUMENTS[2])});
        for id in &ids {
            peer.say(json!({"id": id, "type": "subscribe", "payload": shelves}))
                .await;
        }
        let mut waits: BTreeSet<_> = ids.iter().cloned().collect();
        while !waits.is_empty() {
            let message = peer.message().await;
            let data = message["payload"]["data"].as_object();
            if !data.is_some_and(|data| data.contains_key("shelves")) {
                let fields = data.map(|data| data.keys().cloned().collect::<Vec<_>>());
                wrong.push((round, message["type"].clone(), fields));
            }
            waits.remove(message["id"].as_str().unwrap());
        }
        for id in &ids {
            peer.say(json!({"id": id, "type": "complete"})).await;
        }
        peer.left.extend(ids.iter().cloned());
        peer.say(json!({"type": "ping"})).await;
        left(&mut peer).await;
    }
    assert!(
        wrong.is_empty(),
        "of {} reads, {} were sent what another operation reads: {wrong:?}",
        ROUNDS * READS as u64,
        wrong.len()
    );
}

/// Sixteen ids that are left and used again all the time, mostly in one breath,
/// while frames and credits are on their way. What each answer is called says
/// which use of its id it is for.
pub async fn ids_used_again_all_the_time_mix_nothing_up(db: Db) {
    let seed = std::env::var("GATEWAY_REVIEW_SEED").map(|seed| seed.parse().unwrap());
    let seed = seed.unwrap_or(unix_time() * 1000 + u64::from(std::process::id()) % 1000);
    eprintln!("GATEWAY_REVIEW_SEED={seed}");
    let steps = std::env::var("GATEWAY_REVIEW_STEPS").map_or(600, |steps| steps.parse().unwrap());
    let mut rng = Rng::new(seed);
    let mut rig = Rig::new(db, limits()).await;
    let large = "x".repeat(limits().frame_bytes / 8);
    rig.note("n0", TENANTS[0], &large, "s0").await;
    let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
    // Of each id: the use that is open, whether that was answered, and the
    // last one that is over as the gateway has confirmed.
    let mut uses = [(0_u64, false, 0_u64); 16];
    let (mut frames, mut late, mut wrong) = (0, 0, Vec::new());
    let mut hear = async |peer: &mut Peer, uses: &mut [(u64, bool, u64); 16], message: Value| {
        let at = message["id"]
            .as_str()
            .map(|id| id.parse::<usize>().unwrap());
        match message["type"].as_str().unwrap() {
            "ping" => {
                let pong = json!({"type": "pong", "payload": message["payload"]});
                peer.say(pong).await;
            }
            "pong" => {
                let over = message["payload"]["over"].as_array().unwrap();
                let over = [0, 1].map(|at| over[at].as_u64().unwrap());
                uses[over[0] as usize].2 = over[1];
            }
            "next" => {
                let data = message["payload"]["data"].as_object().unwrap();
                let of: u64 = data.keys().next().unwrap()[1..].parse().unwrap();
                let (open, answered, over) = &mut uses[at.unwrap()];
                frames += 1;
                late += usize::from(of < *open);
                *answered |= of == *open;
                if of <= *over {
                    wrong.push((at, of, *over));
                }
            }
            _ => wrong.push((at, 0, 0)),
        }
    };
    for step in 0..steps {
        let at = rng.below(uses.len());
        let (open, answered, _) = &mut uses[at];
        if *open > 0 {
            peer.say(json!({"id": at.to_string(), "type": "complete"}))
                .await;
            peer.say(json!({"type": "ping", "payload": {"over": [at, *open]}}))
                .await;
        }
        (*open, *answered) = (*open + 1, false);
        let query = format!("subscription {{ u{open}: notes {{ id text }} }}");
        let payload = json!({"query": query});
        peer.say(json!({"id": at.to_string(), "type": "subscribe", "payload": payload}))
            .await;
        if step % 10 == 0 {
            rig.note("n0", TENANTS[0], &format!("{step} {large}"), "s0")
                .await;
        }
        tokio::time::sleep(Duration::from_micros(rng.below(12_000) as u64)).await;
        while let Ok(message) = peer.messages.try_recv() {
            hear(&mut peer, &mut uses, message).await;
        }
    }
    while uses
        .iter()
        .any(|(open, answered, _)| *open > 0 && !answered)
    {
        let message = tokio::time::timeout(HUNG, peer.messages.recv()).await;
        let message = message.unwrap_or_else(|_| panic!("seed {seed}: not answered: {uses:?}"));
        hear(&mut peer, &mut uses, message.unwrap()).await;
    }
    println!("{frames} frames, {late} of them of the use before, {wrong:?}");
    assert!(wrong.is_empty(), "seed {seed}: {wrong:?}");
}

/// A client sends all of this at once: of each id a live query that is refused,
/// that it is done with it, and one that is not refused. What the gateway says of
/// the first is not said of the second, which is answered, and goes on.
pub async fn a_refused_operation_says_nothing_of_the_next_one(db: Db) {
    // A Worker takes no more messages at once than its queue holds.
    let ids = if is_worker() { 10 } else { 100 };
    let mut rig = Rig::new(db, limits()).await;
    rig.note("n0", TENANTS[0], "first", "s0").await;
    let mut wrong = Vec::new();
    for round in 0..5 {
        let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
        for id in 0..ids {
            let id = id.to_string();
            let good = json!({"query": format!("subscription {NOTES}")});
            for message in [
                json!({"id": id, "type": "subscribe", "payload": {"query": "subscription {"}}),
                json!({"id": id, "type": "complete"}),
                json!({"id": id, "type": "subscribe", "payload": good}),
            ] {
                peer.sink.feed(text(message)).await.unwrap();
            }
        }
        peer.sink.flush().await.unwrap();
        let mut answered = BTreeSet::new();
        // Of each id, whether what it is told now is of the one not refused.
        let mut refused = BTreeMap::new();
        while answered.len() < ids {
            let message = tokio::time::timeout(Duration::from_secs(10), peer.messages.recv());
            let Ok(message) = message.await else { break };
            let message = message.unwrap();
            let id = message["id"].as_str().unwrap_or_default().to_owned();
            match message["type"].as_str().unwrap() {
                "ping" => {
                    let pong = json!({"type": "pong", "payload": message["payload"]});
                    peer.say(pong).await;
                }
                "next" if message["payload"]["data"].is_object() => {
                    answered.insert(id);
                }
                "next" | "error" | "complete" => *refused.entry(id).or_insert(0) += 1,
                _ => panic!("{message}"),
            }
        }
        let silent = ids - answered.len();
        println!(
            "round {round}: {silent} of {ids} are not answered, {} were told of a refusal",
            refused.len()
        );
        if silent > 0 {
            wrong.push((round, silent));
        }
    }
    assert!(wrong.is_empty(), "round, never answered: {wrong:?}");
}

/// An answer that fails for a moment, and is then what it was before: nobody
/// goes on showing the failure, or is told of somebody else's. Who comes while it
/// lasts, or comes back to where it was, sees it end as well.
pub async fn an_answer_that_failed_for_a_moment_is_shown_again(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    for (id, tenant) in [("n0", 0), ("n1", 1)] {
        rig.note(id, TENANTS[tenant], "first", "s0").await;
    }
    let mut peers = Vec::new();
    for claims in [reader(), member(TENANTS[0]), member(TENANTS[1])] {
        for differences in [true, false] {
            let mut peer = Peer::connect(&rig.gateway.origin, claims.clone()).await;
            peer.subscribe(NOTES, differences).await;
            peers.push(peer);
        }
    }
    settle(&rig, &mut peers, "at first").await;
    for round in 0..3 {
        let before: Vec<_> = peers.iter().map(|peer| peer.seen.failed).collect();
        rig.mood("n0", "null").await;
        settle(&rig, &mut peers, "one fails").await;
        for (peer, before) in peers.iter().zip(before) {
            let other = peer
                .claims
                .get("x-tenant")
                .is_some_and(|it| it == TENANTS[1]);
            let more = usize::from(!other);
            assert_eq!(peer.seen.failed - before, more, "{:?}", peer.claims);
        }
        // Two come now, one of them from before the failure.
        for differences in [true, false] {
            let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
            let id = peer.subscribe(NOTES, differences).await;
            peers.push(peer);
            settle(&rig, &mut peers, "one came").await;
            let peer = peers.last_mut().unwrap();
            let read = peer.leave(&id).await;
            peer.again("again".into(), read, differences).await;
        }
        settle(&rig, &mut peers, "two came").await;
        rig.mood("n0", "0").await;
        settle(&rig, &mut peers, "it is well again").await;
        let differences = |peer: &Peer| peer.seen.differences;
        let before: Vec<_> = peers.iter().map(differences).collect();
        rig.note("n0", TENANTS[0], &format!("{round}"), "s0").await;
        settle(&rig, &mut peers, "a commit").await;
        for (peer, before) in peers.iter().zip(before) {
            let follows = peer.reads.values().all(|read| read.differences);
            let other = peer
                .claims
                .get("x-tenant")
                .is_some_and(|it| it == TENANTS[1]);
            let more = differences(peer) - before;
            assert_eq!(more, usize::from(follows && !other), "{:?}", peer.claims);
        }
    }
    assert!(peers.iter().all(|peer| peer.seen.ended.is_empty()));
    assert_eq!(rig.counts().await.3, 0, "resets");
}

/// A live query of 55 KB that was open for a while, and then clients that come
/// one after the other while nothing changes. Each has read all that it was
/// sent, and they share one upstream: the next commit reaches them all.
/// `GATEWAY_REVIEW_CLIENTS` says how many come.
pub async fn clients_that_come_to_a_quiet_read_are_not_reset(db: Db) {
    let clients =
        std::env::var("GATEWAY_REVIEW_CLIENTS").map_or(200, |clients| clients.parse().unwrap());
    let limits = LiveLimits {
        groups: 4,
        consumers: 1024,
        frame_bytes: 64 << 10,
        ..limits()
    };
    let mut rig = Rig::new(db, limits).await;
    let text = "x".repeat(55_000);
    let mut steady = Peer::connect(&rig.gateway.origin, reader()).await;
    steady.subscribe(NOTES, false).await;
    for n in 0..12 {
        rig.note("n0", TENANTS[0], &format!("{n} {text}"), "s0")
            .await;
        settle(&rig, std::slice::from_mut(&mut steady), "steady").await;
    }
    // The next frame of each read of a client, or what it is told instead.
    async fn next(peer: &mut Peer, reads: usize) -> BTreeMap<String, usize> {
        let mut said = BTreeMap::new();
        while said.values().sum::<usize>() < reads {
            let message = tokio::time::timeout(HUNG, peer.messages.recv()).await;
            let message = message.expect("a message").unwrap();
            if message["type"] == "ping" {
                peer.say(json!({"type": "pong", "payload": message["payload"]}))
                    .await;
            } else {
                *said.entry(message["type"].to_string()).or_default() += 1;
            }
        }
        said
    }
    let mut peers = Vec::new();
    for _ in 0..clients / 50 {
        let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
        for n in 0..50 {
            let differences = json!({"distributed": {"differences": true}});
            let query = format!("subscription {NOTES}");
            let payload = json!({"query": query, "extensions": differences});
            peer.say(json!({"id": n.to_string(), "type": "subscribe", "payload": payload}))
                .await;
            next(&mut peer, 1).await;
        }
        peers.push(peer);
    }
    // And the last of them gave its credit.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let counts = rig.counts().await;
    println!("{counts:?} before the commit");
    rig.note("n0", TENANTS[0], &format!("last {text}"), "s0")
        .await;
    let mut said: BTreeMap<String, usize> = BTreeMap::new();
    for peer in &mut peers {
        for (kind, times) in next(peer, 50).await {
            *said.entry(kind).or_default() += times;
        }
    }
    let after = rig.counts().await;
    println!("{said:?}, {after:?} after it");
    assert_eq!(
        (counts.0, counts.1),
        (1, clients + 1),
        "who shares one read"
    );
    assert_eq!(after.3, 0, "resets");
}

/// A Worker has 128 MiB for everything, and the configuration is refused when
/// what live sharing holds can be above 16. A client that does not give the
/// credit for its frame is waited for, and all of them for the same one.
pub async fn a_frame_that_nobody_acknowledges_is_held_once(db: Db) {
    if !is_worker() {
        return;
    }
    const CLIENTS: u64 = 600;
    let limits = LiveLimits {
        groups: 4,
        consumers: 1024,
        frame_bytes: 64 << 10,
        ..limits()
    };
    let mut rig = Rig::new(db, limits).await;
    let text = "x".repeat(55_000);
    rig.note("n0", TENANTS[0], &text, "s0").await;
    let mut took = Vec::new();
    for gives_credit in [true, false] {
        let before = rig.gateway.memory().await;
        let mut peers = Vec::new();
        for _ in 0..CLIENTS / 50 {
            let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
            for _ in 0..50 {
                peer.subscribe(NOTES, false).await;
                // One frame at a time, or its socket holds too many.
                let message = tokio::time::timeout(HUNG, peer.messages.recv()).await;
                assert_eq!(message.expect("a frame").unwrap()["type"], "next");
                let message = tokio::time::timeout(HUNG, peer.messages.recv()).await;
                let ping = message.expect("a ping").unwrap();
                assert_eq!(ping["type"], "ping");
                if gives_credit {
                    peer.hear(ping).await;
                }
            }
            peers.push(peer);
        }
        let counts = rig.counts().await;
        assert_eq!((counts.0, counts.1), (1, CLIENTS as usize));
        let after = rig.gateway.memory().await;
        println!("credit {gives_credit}: {before} bytes before, {after} after");
        took.push(after - before);
        drop(peers);
        rig.reaches("nobody reads", |counts| counts.0, 0).await;
    }
    let budget = 16 << 20;
    assert!(
        took[1] < took[0] + budget,
        "{CLIENTS} clients of one frame of {} bytes that give no credit took {} bytes",
        text.len(),
        took[1]
    );
}

/// The frames that wait for a client may not fill a Worker either, where all of
/// them together have 16 MiB here: a payload, that as text and what changed. When
/// there is no room for another one, also a client that read each at once is reset.
/// The queue of the one that gives no credit is not full by then.
pub async fn a_worker_holds_no_more_frames_than_it_has_room_for(db: Db) {
    if !is_worker() {
        return;
    }
    const QUEUE: usize = 28;
    let limits = LiveLimits {
        groups: 1,
        queue_frames: QUEUE,
        frame_bytes: 256 << 10,
        ..limits()
    };
    let mut rig = Rig::new(db, limits).await;
    let text = "x".repeat(220_000);
    let fit = (16 << 20) / (3 * text.len());
    rig.note("n0", TENANTS[0], &text, "s0").await;
    let mut slow = Peer::connect(&rig.gateway.origin, reader()).await;
    slow.subscribe(NOTES, false).await;
    let mut steady = Peer::connect(&rig.gateway.origin, reader()).await;
    steady.subscribe(NOTES, true).await;
    rig.reaches("they share a read", |counts| (counts.0, counts.1), (1, 2))
        .await;
    let mut frames = 0;
    loop {
        settle(&rig, std::slice::from_mut(&mut steady), "steady").await;
        if !steady.seen.ended.is_empty() {
            break;
        }
        frames += 1;
        assert!(frames < QUEUE, "{frames} frames of {} bytes", text.len());
        rig.note("n0", TENANTS[0], &format!("{frames} {text}"), "s0")
            .await;
    }
    println!("{frames} frames, and there is room for {fit}");
    assert!(frames + 3 > fit, "reset after {frames} of {fit} frames");
}

/// The gateway shares a read by the versions of its tables. While the origin
/// cannot read those, sharing is what is lost: who subscribes or asks is
/// answered as without a gateway.
pub async fn a_read_whose_versions_cannot_be_read_is_not_shared(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    rig.note("n0", TENANTS[0], "first", "s0").await;
    let mut peers = Vec::new();
    for differences in [true, false] {
        peers.push(Peer::connect(&rig.gateway.origin, reader()).await);
        let peer = peers.last_mut().unwrap();
        peer.subscribe(NOTES, differences).await;
    }
    settle(&rig, &mut peers, "before").await;
    let shared = |counts: Counts| (counts.0, counts.1);
    assert_eq!(shared(rig.counts().await), (1, 2));

    let versions = ["distributed_gateway_versions", "versions_elsewhere"];
    let moved = |from, to| rig.db.execute(format!("ALTER TABLE {from} RENAME TO {to}"));
    moved(versions[0], versions[1]).await;
    for differences in [true, false] {
        peers.push(Peer::connect(&rig.gateway.origin, reader()).await);
        let peer = peers.last_mut().unwrap();
        peer.subscribe(NOTES, differences).await;
    }
    settle(&rig, &mut peers, "without the versions").await;
    assert_eq!(shared(rig.counts().await), (1, 2), "who came is alone");

    moved(versions[1], versions[0]).await;
    rig.note("n0", TENANTS[0], "second", "s0").await;
    settle(&rig, &mut peers, "what comes after it").await;
    for peer in &peers {
        assert!(peer.seen.ended.is_empty(), "{:?}", peer.seen);
    }
    let mut next = Peer::connect(&rig.gateway.origin, reader()).await;
    next.subscribe(NOTES, true).await;
    settle(&rig, std::slice::from_mut(&mut next), "after it").await;
    assert_eq!(shared(rig.counts().await), (1, 3));
}

/// A session has one scope, and one tenant, whichever way it takes through the
/// gateway: both go by the email and the organization that the proxy before the
/// origin makes headers of. Where one of them is missing on one way, the client
/// begins anew with every other answer.
pub async fn a_session_has_one_scope_over_http_and_over_its_socket(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    rig.note("n0", TENANTS[0], "first", "s0").await;
    let named = |answer: &Value| {
        let protocol = &answer["extensions"]["distributed"];
        ["cacheScope", "user", "tenant"].map(|name| protocol[name].clone())
    };
    let mut claims = member(TENANTS[0]);
    let mut sessions = vec![named(&rig.ask(&claims, NOTES).await)];
    for (name, value) in [
        ("x-email", "shared@example.com"),
        ("x-org-id", "north"),
        ("x-org-id", "south"),
    ] {
        claims.insert(name, value.into());
        let session = named(&rig.ask(&claims, NOTES).await);
        assert_eq!(session[1], "shared");
        assert_eq!(session[2].is_string(), name == "x-org-id", "{session:?}");
        for differences in [false, true] {
            let mut peer = Peer::connect(&rig.gateway.origin, claims.clone()).await;
            peer.subscribe(NOTES, differences).await;
            assert_eq!(named(&peer.next().await), session, "{claims:?}");
        }
        // So the test would notice if one of the two were lost.
        assert!(sessions.iter().all(|other| other[0] != session[0]));
        sessions.push(session);
    }
}

/// What stands before an origin answers for it while it is gone. That is no
/// answer to whoever subscribes then, who is told to come back.
pub async fn an_origin_that_is_gone_refuses_nobody(db: Db) {
    let mut rig = Rig::new(db, limits()).await;
    rig.note("n0", TENANTS[0], "first", "s0").await;
    for instead in [
        (502, "<html>"),
        (503, r#"{"message":"no healthy upstream"}"#),
        (503, r#"{"errors":[{"message":"no healthy upstream"}]}"#),
        (429, r#"{"message":"later"}"#),
    ] {
        rig.relay.answer(Some(instead));
        let mut peer = Peer::connect(&rig.gateway.origin, reader()).await;
        peer.subscribe(NOTES, true).await;
        let message = tokio::time::timeout(HUNG, peer.messages.recv()).await;
        let message = message.expect("a message").unwrap();
        let ends = (&message["type"], &message["payload"][0]["message"]);
        let reset = (&json!("error"), &json!("LIVE_RESET_REQUIRED"));
        assert_eq!(ends, reset, "{instead:?}: {message}");
        rig.relay.answer(None);
        peer.hear(message).await;
        settle(&rig, std::slice::from_mut(&mut peer), "it is back").await;
    }
}

/// The same where the gateway has more than one thread, as it does when it is
/// deployed: what it does for an upstream, for each of its clients and for
/// their sockets then really happens at once.
mod threads {
    use super::*;

    macro_rules! on_threads {
        ($($(#[$meta:meta])* $case:ident),* $(,)?) => {
            $($(#[$meta])*
            #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
            async fn $case() {
                super::$case(Db::sqlite().await).await;
            })*
        };
    }
    on_threads! {
        every_client_holds_what_a_query_says,
        every_client_holds_what_a_query_says_when_fields_fail,
        an_answer_that_failed_for_a_moment_is_shown_again,
        a_refused_operation_says_nothing_of_the_next_one,
        what_does_not_fit_is_seen_by_nobody,
        a_slow_client_reads_what_it_was_sent_and_then_starts_again,
        a_client_that_does_not_ask_is_sent_what_the_origin_sends,
        an_id_used_again_at_once_starts_complete,
        an_upstream_that_never_fits_is_not_opened_for_ever,
        what_a_difference_says_of_itself_is_checked_as_in_a_complete_frame,
        an_upstream_opened_again_says_nothing_to_a_client_that_knows,
        an_origin_that_ends_an_expired_upstream_resets_nobody_else,
        a_read_above_the_limit_is_still_answered,
        clients_that_come_to_a_quiet_read_are_not_reset,
        an_answer_with_errors_is_handed_on,
        a_finished_operation_says_nothing_to_the_next_one,
        ids_used_again_all_the_time_mix_nothing_up,
    }
}
