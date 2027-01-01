//! Two tenants at one origin, told apart by nothing but the claim that a row
//! policy reads: they share a user id, no verified principal separates them,
//! the role may not read the policy's column, and the policy spells the claim
//! with capitals, which no HTTP header keeps.
use super::*;
use axum::body::{to_bytes, Body};
use axum::extract::{Request as HttpRequest, State};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use distributed::gateway::{
    delivery::{FlightLimits, LiveLimits, SnapshotLimits},
    native::*,
    AuthError, BackendCredential, Binding, BindingKind, DeliveryCapabilities, GatewayConfig,
    GraphqlCapabilities, GraphqlExecutor, Identity, RequestContext, Route, RoutePath,
};
use distributed::graphql::{claim, delivery::GatewayVersionStore};
use tokio::sync::Semaphore;

const QUERY: &str = "query Mine { causal_query_views { id } }";
const LIVE: &str = "subscription Mine { causal_query_views { id } }";
const SHARED: &str = r#"query Shared { documents(where: {shares: {id: {_neq: ""}}}) { id } }"#;

/// Every user may read every document. No projector writes the shares, so that
/// an answer depends on them does not stop the gateway from keeping it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "documents", primary_key = ["id"])]
struct Document {
    id: String,
    #[readmodel(has_many = "Share", foreign_key = "document_id")]
    shares: Vec<Share>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "document_shares", primary_key = ["id"])]
struct Share {
    id: String,
    document_id: String,
    tenant: String,
}

fn documents() -> SurfaceProjector {
    SurfaceProjector::new("project_documents")
        .facts([FACT_NAME])
        .models(["Document"])
}

/// Project one document and share it with `tenant`.
async fn share_document(repository: &Db, id: &str, tenant: &str) {
    let bus = InMemoryBus::new();
    let fact = ItemChanged {
        id: id.into(),
        ..Default::default()
    };
    repository.seed::<Document>([]).await;
    bus.publish_message(fact_message("documents", 1, "share".into(), &fact))
        .await
        .unwrap();
    with_repository!(repository, repository => {
        let routes = Routes::new()
            .with_read_model_store(repository.clone())
            .causal_projector::<ItemChanged>(documents())
            .model::<Document>()
            .handle(|context: CausalProjectorContext, fact: ItemChanged| async move {
                let document = Document { id: fact.id, shares: vec![] };
                context.project(&document).await?;
                Ok::<(), HandlerError>(())
            });
        Service::new()
            .named(SERVICE_ID)
            .routes(routes)
            .with_bus(bus)
            .run(RunOptions::until_idle())
            .await
            .unwrap();
    });
    repository
        .seed([Share {
            id: "share".into(),
            document_id: id.into(),
            tenant: tenant.into(),
        }])
        .await;
}

struct Tenants {
    fixture: ProtocolFixture,
    engine: Arc<GraphqlEngine>,
    origin: Server,
    /// One permit for each shared result the origin may execute.
    executions: Arc<Semaphore>,
}

/// The proxy in front of the origin: it turns a tenant's token into claims.
async fn authenticate(
    State(executions): State<Arc<Semaphore>>,
    request: HttpRequest,
    next: Next,
) -> Response {
    let (mut head, body) = request.into_parts();
    let token = head.headers.remove("authorization").unwrap();
    let tenant = token.to_str().unwrap().trim_start_matches("Bearer ");
    for (name, value) in [
        ("x-proxy-secret", "secret"),
        ("x-user-id", "shared"),
        ("x-roles", "user"),
        ("x-tenant", tenant),
    ] {
        head.headers.insert(name, value.parse().unwrap());
    }
    if head.headers.contains_key("upgrade") {
        return next.run(HttpRequest::from_parts(head, body)).await;
    }
    let body = to_bytes(body, usize::MAX).await.unwrap();
    let request: Value = serde_json::from_slice(&body).unwrap();
    if request["extensions"]["gatewayDelivery"]["action"] == "snapshot" {
        executions.acquire().await.unwrap().forget();
    }
    let answer = next
        .run(HttpRequest::from_parts(head, Body::from(body)))
        .await;
    let answer = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
    let mut answer: Value = serde_json::from_slice(&answer).unwrap();
    // A starved machine may hold a result for longer than a session is admitted.
    if let Some(expiry) = answer.pointer_mut("/extensions/gatewayDelivery/admission/expiresAt") {
        *expiry = json!(u64::MAX);
    }
    axum::Json(answer).into_response()
}

impl Tenants {
    async fn new(db: Db) -> Self {
        let fixture = protocol_fixture_before_the_first_write(db, 10).await;
        share_document(&fixture.repository, "for-b", "tenant-b").await;
        let tables = ["causal_query_views", "documents", "document_shares"];
        let versions = GatewayVersionStore::install(
            &fixture.repository.graphql_pool(),
            "tenants",
            tables.map(String::from),
        )
        .await
        .unwrap();
        let engine = Arc::new(
            GraphqlEngine::builder(fixture.repository.pool())
                .identity(IdentityConfig::gateway("x-proxy-secret", "secret").unwrap())
                .service_id(SERVICE_ID)
                .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
                .roles(&["user"])
                .model::<CausalQueryView>(
                    ModelPermissions::new().grant(
                        "user",
                        read()
                            .columns(["id"])
                            .rows(col("title").eq(claim("X-Tenant"))),
                    ),
                )
                .model::<Document>(ModelPermissions::new().grant("user", read().all_columns()))
                .model::<Share>(
                    ModelPermissions::new().grant(
                        "user",
                        read()
                            .columns(["id", "document_id"])
                            .rows(col("tenant").eq(claim("X-Tenant"))),
                    ),
                )
                .client_projectors([projector(), documents()])
                .change_stream(fixture.repository.read_model_changes())
                .gateway_versions(versions)
                .statement_timeout(HUNG)
                .build()
                .unwrap(),
        );
        let executions = Arc::new(Semaphore::new(0));
        let origin = serve(
            distributed::graphql::http::graphql_router_composed(engine.clone(), None, None)
                .layer(from_fn_with_state(executions.clone(), authenticate)),
        )
        .await;
        let tenants = Self {
            fixture,
            engine,
            origin,
            executions,
        };
        tenants.commit(1, "of-a", "tenant-a").await;
        tenants.commit(2, "of-b", "tenant-b").await;
        tenants
    }

    async fn commit(&self, sequence: u64, id: &str, tenant: &str) {
        let ProtocolFixture {
            repository, bus, ..
        } = &self.fixture;
        project_item_with_id(repository, bus, sequence, id, tenant).await;
    }

    async fn gateway(&self, delivery: NativeDeliveryOptions) -> (Server, Arc<NativeDelivery>) {
        gateway(&self.origin, delivery).await
    }

    fn live(&self, tenant: &str, request: Request) -> BoxStream<'static, async_graphql::Response> {
        let mut session = user_session();
        session.set("x-user-id", "shared");
        session.set("x-tenant", tenant);
        self.engine.execute_stream(&session, request)
    }
}

/// A gateway before `origin` that passes each client's token on, with `delivery`.
pub(crate) async fn gateway(
    origin: &Server,
    delivery: NativeDeliveryOptions,
) -> (Server, Arc<NativeDelivery>) {
    let capabilities = GraphqlCapabilities {
        queries: true,
        live: true,
        ..Default::default()
    };
    let config = GatewayConfig {
        bindings: vec![Binding::new(
            "api",
            BindingKind::Graphql {
                executor: GraphqlExecutor::Remote {
                    origin: origin.origin.clone(),
                },
                capabilities,
                delivery: DeliveryCapabilities {
                    snapshots: delivery.snapshots.is_some(),
                    coalescing: delivery.coalescing.is_some(),
                    live_sharing: delivery.live.is_some(),
                },
                schema_extensions: vec![],
            },
        )],
        routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "api")],
    }
    .build()
    .unwrap();
    let delivery = Arc::new(NativeDelivery::new(delivery).unwrap());
    let auth = NativeAuth::new(|credentials| async move {
        let token = credentials.authorization.ok_or(AuthError::Unauthorized)?;
        let token = token.trim_start_matches("Bearer ").to_owned();
        let shared = Identity::verified("proxy", "shared", vec!["user".into()], u64::MAX);
        RequestContext::from_provider(
            Some(shared.unwrap()),
            "v1",
            BackendCredential::Bearer(token),
        )
        .map_err(|_| AuthError::Unavailable)
    });
    let binding = GraphqlBinding::Remote(RemoteGraphql::default());
    let binding = NativeBinding::GraphqlWithDelivery(binding, delivery.clone());
    let gateway =
        NativeGateway::new(config, patient_gateway(), [("api".into(), binding)], auth).unwrap();
    (serve(gateway.router()).await, delivery)
}

/// The ids of the rows in one answer or frame.
fn ids(answer: &Value) -> Vec<&str> {
    assert!(answer.get("errors").is_none(), "{answer}");
    let mut roots = answer["data"].as_object().unwrap().values();
    let rows = roots.next().unwrap().as_array().unwrap();
    let mut ids: Vec<_> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    ids.sort_unstable();
    ids
}

async fn ask(gateway: &Server, tenant: &str, query: &str) -> Value {
    let response = reqwest::Client::new()
        .post(format!("{}/graphql", gateway.origin))
        .bearer_auth(tenant)
        .json(&json!({"query": query}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 200);
    response.json().await.unwrap()
}

pub async fn an_answer_kept_for_one_tenant_is_not_given_to_another(db: Db) {
    let tenants = Tenants::new(db).await;
    tenants.executions.add_permits(100);
    let (gateway, delivery) = tenants
        .gateway(NativeDeliveryOptions {
            snapshots: Some(SnapshotLimits::default()),
            ..Default::default()
        })
        .await;
    // Nothing is shared with the first tenant. That answer is kept.
    let nothing: [&str; 0] = [];
    assert_eq!(ids(&ask(&gateway, "tenant-a", SHARED).await), nothing);
    let executed = tenants.executions.available_permits();
    assert_eq!(ids(&ask(&gateway, "tenant-a", SHARED).await), nothing);
    assert_eq!(tenants.executions.available_permits(), executed);
    assert_eq!(delivery.metrics().1, 0, "nothing bypassed the cache");

    assert_eq!(ids(&ask(&gateway, "tenant-b", SHARED).await), ["for-b"]);
}

pub async fn two_tenants_who_ask_at_once_do_not_share_the_answer(db: Db) {
    let tenants = Tenants::new(db).await;
    let (gateway, delivery) = tenants
        .gateway(NativeDeliveryOptions {
            coalescing: Some(FlightLimits {
                deadline_ms: HUNG.as_millis() as u64,
                ..Default::default()
            }),
            ..Default::default()
        })
        .await;
    let (a, b, ()) = tokio::join!(
        ask(&gateway, "tenant-a", QUERY),
        ask(&gateway, "tenant-b", QUERY),
        async {
            let waiting = || delivery.flight_counts().1;
            reaches("both tenants wait for a result", waiting, 2).await;
            tenants.executions.add_permits(2);
        }
    );
    assert_eq!((ids(&a), ids(&b)), (vec!["of-a"], vec!["of-b"]));
}

pub async fn two_tenants_do_not_share_a_live_read_of_the_gateway(db: Db) {
    let tenants = Tenants::new(db).await;
    let (gateway, _) = tenants
        .gateway(NativeDeliveryOptions {
            live: Some(LiveLimits::default()),
            ..Default::default()
        })
        .await;
    let mut a = subscribe(&gateway, "tenant-a", false).await;
    assert_eq!(ids(&frame(&mut a).await), ["of-a"]);
    let mut b = subscribe(&gateway, "tenant-b", false).await;
    assert_eq!(ids(&frame(&mut b).await), ["of-b"]);
    tenants.commit(3, "new-of-a", "tenant-a").await;
    assert_eq!(ids(&frame(&mut a).await), ["new-of-a", "of-a"]);
    // The first frame that reaches the other tenant is of its own commit.
    tenants.commit(4, "new-of-b", "tenant-b").await;
    assert_eq!(ids(&frame(&mut b).await), ["new-of-b", "of-b"]);
}

/// A client of a tenant, and the last complete frame it was sent or put
/// together.
struct Client {
    tenant: &'static str,
    differences: bool,
    socket: Socket,
    shown: Option<Value>,
}

/// Each tenant has clients that ask for differences and that do not. Nothing
/// that one of them is sent names a row of the other tenant, and the numbers
/// of its frames do not count that tenant's commits.
pub async fn no_frame_or_difference_of_one_tenant_reaches_another(db: Db) {
    let tenants = Tenants::new(db).await;
    let (gateway, delivery) = tenants
        .gateway(NativeDeliveryOptions {
            live: Some(LiveLimits::default()),
            ..Default::default()
        })
        .await;
    let mut clients = Vec::new();
    for (tenant, first) in [("tenant-a", "of-a"), ("tenant-b", "of-b")] {
        for differences in [true, false, true] {
            let mut socket = subscribe(&gateway, tenant, differences).await;
            let shown = frame(&mut socket).await;
            assert_eq!(ids(&shown), [first]);
            clients.push(Client {
                tenant,
                differences,
                socket,
                shown: Some(shown),
            });
        }
    }
    let scope = |client: &Client| {
        let shown = client.shown.as_ref().unwrap();
        shown["extensions"]["distributed"]["cacheScope"].clone()
    };
    assert_ne!(scope(&clients[0]), scope(&clients[3]));
    let upstreams = tenants.engine.live_subscriber_count();
    assert_eq!(
        (delivery.live_counts().0, upstreams),
        (2, 2),
        "one upstream for each tenant, whatever its clients ask for"
    );
    // A tenant's clients read on only after commits of the other one, whose
    // frames would come first if they went astray.
    for (sequence, tenant) in [
        (3, "tenant-b"),
        (4, "tenant-b"),
        (5, "tenant-a"),
        (6, "tenant-a"),
    ] {
        let id = format!("{sequence}-of-{tenant}");
        tenants.commit(sequence, &id, tenant).await;
        for client in clients.iter_mut().filter(|client| client.tenant == tenant) {
            let sent = frame(&mut client.socket).await;
            let difference = &sent["extensions"]["distributed"]["difference"];
            assert_eq!(difference.is_object(), client.differences, "{sent}");
            let text = sent.to_string();
            assert!(text.contains(&id), "{tenant} was sent {text}");
            let other = ["tenant-a", "tenant-b"][usize::from(tenant == "tenant-a")];
            assert!(!text.contains(other), "{tenant} was sent {text}");
            client.shown = follow(client.shown.as_ref(), sent);
            assert!(client.shown.is_some(), "not the next frame: {text}");
        }
    }
    for client in &clients {
        let own = if client.tenant == "tenant-a" {
            ["5-of-tenant-a", "6-of-tenant-a", "of-a"]
        } else {
            ["3-of-tenant-b", "4-of-tenant-b", "of-b"]
        };
        let shown = client.shown.as_ref().unwrap();
        assert_eq!(ids(shown), own);
        // The first frame, and one for each commit of its own tenant.
        let number = shown["extensions"]["distributed"]["live"]["frame"].as_u64();
        assert_eq!(number, client.differences.then_some(3));
    }
}

async fn subscribe(gateway: &Server, tenant: &str, differences: bool) -> Socket {
    let mut request = format!("{}/graphql/ws", gateway.origin.replace("http:", "ws:"))
        .into_client_request()
        .unwrap();
    for (name, value) in [
        ("sec-websocket-protocol", "graphql-transport-ws"),
        ("authorization", &format!("Bearer {tenant}")),
    ] {
        request.headers_mut().insert(name, value.parse().unwrap());
    }
    let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    for message in [
        json!({"type": "connection_init"}),
        json!({"id": "1", "type": "subscribe", "payload": {
            "query": LIVE, "extensions": {"distributed": {"differences": differences}},
        }}),
    ] {
        let message = WsMessage::Text(message.to_string().into());
        socket.send(message).await.unwrap();
    }
    socket
}

/// The next result on a socket.
async fn frame(socket: &mut Socket) -> Value {
    tokio::time::timeout(HUNG, async {
        loop {
            let message = socket.next().await.unwrap().unwrap();
            let WsMessage::Text(text) = message else {
                assert!(!message.is_close(), "{message:?}");
                continue;
            };
            let mut message: Value = serde_json::from_str(&text).unwrap();
            match message["type"].as_str().unwrap() {
                "connection_ack" | "ping" => {}
                "next" => return message["payload"].take(),
                _ => panic!("{message}"),
            }
        }
    })
    .await
    .expect("a frame")
}

/// Two people of each tenant, one of whom follows differences. The two share a
/// read, and nothing of it reaches the other tenant: no frame, no difference
/// and no token.
pub async fn a_commit_of_one_tenant_reaches_no_live_read_of_another(db: Db) {
    let tenants = Tenants::new(db).await;
    let mut people = ["tenant-a", "tenant-b"].map(|tenant| {
        [asking_for_differences(LIVE), Request::new(LIVE)]
            .map(|request| (tenants.live(tenant, request), None::<Value>))
    });
    let mut sent = [Vec::new(), Vec::new()];
    // The first frame that reaches the other tenant is of its own commit.
    for (sequence, tenant, id, expected) in [
        (0, 0, "", vec!["of-a"]),
        (0, 1, "", vec!["of-b"]),
        (3, 0, "new-of-a", vec!["new-of-a", "of-a"]),
        (4, 1, "new-of-b", vec!["new-of-b", "of-b"]),
    ] {
        if sequence > 0 {
            tenants
                .commit(sequence, id, ["tenant-a", "tenant-b"][tenant])
                .await;
        }
        for (person, (stream, shown)) in people[tenant].iter_mut().enumerate() {
            let frame = next_wire_frame(stream).await;
            sent[tenant].extend(shared_reads::tokens(&frame));
            let difference = distributed_envelope(&frame).get("difference");
            assert_eq!(difference.is_some(), sequence > 0 && person == 0);
            *shown = distributed::graphql::follow(shown.as_ref(), frame);
            assert_eq!(ids(shown.as_ref().unwrap()), expected);
        }
    }
    assert_eq!(tenants.engine.live_producer_count(), 2, "one for a tenant");
    let [a, b] = sent;
    assert!(!a.is_empty() && !b.is_empty());
    assert!(a.iter().all(|token| !b.contains(token)));
}
