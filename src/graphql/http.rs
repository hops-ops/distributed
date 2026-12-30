//! Axum GraphQL router (POST /graphql, optional GraphiQL + websocket upgrade).

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_graphql::http::{GraphiQLSource, ALL_WEBSOCKET_PROTOCOLS};
use async_graphql::parser::types::OperationType;
use async_graphql::{Data, Executor, Request, Response as GqlResponse, ServerError};
use async_graphql_axum::{GraphQLProtocol, GraphQLRequest, GraphQLResponse, GraphQLWebSocket};
use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use futures_util::stream::BoxStream;

use crate::command_dispatch::SharedCommandHost;
use crate::microsvc::{Service, Session, MAX_HTTP_BODY_BYTES, USER_ID_KEY};

use super::engine::{GraphqlEngine, MutationRefusal};
use super::identity::{AuthError, IdentityConfig, ResolvedIdentity};
use crate::command_dispatch::VerifiedPrincipal;

/// The read buffer of a client's WebSocket: allocated when it connects, kept
/// while it is idle, and the most one read takes. Clients send pongs and short
/// operations; a longer message still arrives, up to the socket's maximum, in
/// a buffer that grows to its length. tungstenite's default is 128 KiB, for
/// every connection.
pub(crate) const WEBSOCKET_READ_BUFFER_BYTES: usize = 512;

/// DevHeaders baked into GraphiQL for local exploration (not production security).
const GRAPHIQL_DEV_USER: &str = "demo";
const GRAPHIQL_DEV_ROLE: &str = "user";

/// HTML for the GraphiQL IDE served on `GET /graphql` when GraphiQL is enabled.
///
/// Default identity headers (`x-roles: user`, `x-user-id: demo`) are injected
/// only for local exploration. Production services use `OidcBearer` (D6) —
/// these headers are **not** a security mechanism. GraphiQL is off under
/// production env policy (`graphiql_enabled_from_env`).
///
/// **Subscriptions:** GraphiQL runs them over WebSocket at `/graphql/ws`.
/// Browsers cannot set custom WS headers; identity is supplied via
/// `wsConnectionParams` → `connection_init`. Identity is never read from the
/// URL query string, in any mode.
pub fn graphiql_page() -> Html<String> {
    Html(
        GraphiQLSource::build()
            .endpoint("/graphql")
            .subscription_endpoint("/graphql/ws")
            .header("x-roles", GRAPHIQL_DEV_ROLE)
            .header(USER_ID_KEY, GRAPHIQL_DEV_USER)
            // Sent as connection_init payload for graphql-transport-ws.
            .ws_connection_param(USER_ID_KEY, GRAPHIQL_DEV_USER)
            .ws_connection_param("x-roles", GRAPHIQL_DEV_ROLE)
            .title("Distributed GraphQL")
            .finish(),
    )
}

/// Per-operation execution admission for a composed GraphQL surface. The
/// filter runs for HTTP and each WS operation, after ordinary authentication.
/// It may restrict the surface but never supplies identity or commit evidence.
pub type GraphqlOperationFilter = Arc<dyn Fn(&Request) -> Result<(), ServerError> + Send + Sync>;

/// Resource lease supplied only by the native gateway adapter.
pub struct GraphqlConnectionGuard {
    pub(crate) lifetime: std::time::Duration,
    pub(crate) _permit: tokio::sync::OwnedSemaphorePermit,
}

#[derive(Default)]
struct GraphqlWsOptions {
    filter: Option<GraphqlOperationFilter>,
    guard: Option<Arc<GraphqlConnectionGuard>>,
}

/// [`Executor`] for one WebSocket connection.
///
/// Operations run as the [`Session`] resolved at `connection_init`; until
/// then (and for a caller that supplies no session data) as `session`.
#[derive(Clone)]
pub struct GraphqlSessionExecutor {
    engine: Arc<GraphqlEngine>,
    session: Session,
    host: Option<SharedCommandHost>,
    filter: Option<GraphqlOperationFilter>,
    /// One permit per open subscription on this connection.
    live_queries: Arc<tokio::sync::Semaphore>,
}

impl GraphqlSessionExecutor {
    pub fn new(engine: Arc<GraphqlEngine>, session: Session) -> Self {
        let live_queries = engine.websocket_limits().max_live_queries;
        Self {
            engine,
            session,
            host: None,
            filter: None,
            live_queries: Arc::new(tokio::sync::Semaphore::new(live_queries)),
        }
    }
}

impl Executor for GraphqlSessionExecutor {
    async fn execute(&self, request: Request) -> GqlResponse {
        if let Some(Err(error)) = self.filter.as_ref().map(|filter| filter(&request)) {
            return GqlResponse::from_errors(vec![error]);
        }
        // Subscriptions must not go through execute() — that yields
        // "Subscription root not found". GraphiQL should use the WS path only.
        self.engine
            .execute(
                &self.session,
                request_with_context(request, None, self.host.as_ref().map(Arc::clone)),
            )
            .await
    }

    fn execute_stream(
        &self,
        request: Request,
        session_data: Option<Arc<Data>>,
    ) -> BoxStream<'static, GqlResponse> {
        use std::any::TypeId;
        if let Some(Err(error)) = self.filter.as_ref().map(|filter| filter(&request)) {
            return Box::pin(futures_util::stream::once(async move {
                GqlResponse::from_errors(vec![error])
            }));
        }
        let session = session_data
            .as_ref()
            .and_then(|d| d.get(&TypeId::of::<Session>()))
            .and_then(|b| b.downcast_ref::<Session>())
            .cloned()
            .unwrap_or_else(|| self.session.clone());
        let principal = session_data
            .as_ref()
            .and_then(|data| data.get(&TypeId::of::<VerifiedPrincipal>()))
            .and_then(|principal| principal.downcast_ref::<VerifiedPrincipal>())
            .cloned();
        let operation_type = match websocket_operation_type(&request) {
            Ok(operation_type) => operation_type,
            Err(message) => {
                return Box::pin(futures_util::stream::once(async move {
                    GqlResponse::from_errors(vec![ServerError::new(message, None)])
                }));
            }
        };
        let host = self.host.as_ref().map(Arc::clone);
        if operation_type == OperationType::Subscription {
            let Ok(permit) = Arc::clone(&self.live_queries).try_acquire_owned() else {
                return Box::pin(futures_util::stream::once(async {
                    GqlResponse::from_errors(vec![ServerError::new(
                        "too many live queries on this connection",
                        None,
                    )])
                }));
            };
            let stream = self
                .engine
                .execute_stream(&session, request_with_context(request, principal, host));
            // The permit is released when the client stops the subscription
            // or the connection ends, whichever drops the stream.
            return Box::pin(futures_util::StreamExt::map(stream, move |response| {
                let _held = &permit;
                response
            }));
        }

        let engine = Arc::clone(&self.engine);
        Box::pin(futures_util::stream::once(async move {
            engine
                .execute(&session, request_with_context(request, principal, host))
                .await
        }))
    }
}

fn websocket_operation_type(request: &Request) -> Result<OperationType, &'static str> {
    let document = async_graphql::parser::parse_query(&request.query)
        .map_err(|_| "invalid GraphQL document")?;
    let mut operations = document.operations.iter();
    if let Some(requested_name) = request.operation_name.as_deref() {
        return operations
            .find(|(name, _)| name.map(|name| name.as_str()) == Some(requested_name))
            .map(|(_, operation)| operation.node.ty)
            .ok_or("GraphQL operation name was not found");
    }

    let (_, operation) = operations
        .next()
        .ok_or("GraphQL document contains no operation")?;
    if operations.next().is_some() {
        return Err("GraphQL operation name is required for multi-operation documents");
    }
    Ok(operation.node.ty)
}

fn request_with_context(
    request: Request,
    principal: Option<VerifiedPrincipal>,
    host: Option<SharedCommandHost>,
) -> Request {
    let request = match principal {
        Some(principal) => request.data(principal),
        None => request,
    };
    match host {
        Some(host) => request.data(host),
        None => request,
    }
}

/// Standalone GraphQL router with its own body limit.
pub fn graphql_router(engine: Arc<GraphqlEngine>) -> Router {
    GraphqlHttpState {
        engine,
        host: None,
        filter: None,
    }
    .router(false)
}

/// GraphQL router that wait-dispatches through a local [`Service`], the
/// in-process command host. Request data holds it as a [`SharedCommandHost`].
pub fn graphql_router_with_service(engine: Arc<GraphqlEngine>, service: Arc<Service>) -> Router {
    service
        .validate_graphql_engine(&engine)
        .unwrap_or_else(|error| panic!("cannot serve GraphQL with this service: {error}"));
    graphql_router_with_host(engine, service)
}

/// GraphQL router that wait-dispatches through an explicit command host.
pub fn graphql_router_with_host(engine: Arc<GraphqlEngine>, host: SharedCommandHost) -> Router {
    graphql_router_composed(engine, Some(host), None)
}

/// Compose the existing HTTP and WS handlers with an operation filter. A
/// query-only executor can omit the command host entirely. Callers still own
/// schema construction; filters cannot hide fields from schema introspection.
pub fn graphql_router_composed(
    engine: Arc<GraphqlEngine>,
    host: Option<SharedCommandHost>,
    filter: Option<GraphqlOperationFilter>,
) -> Router {
    GraphqlHttpState {
        engine,
        host,
        filter,
    }
    .router(true)
}

#[derive(Clone)]
struct GraphqlHttpState {
    engine: Arc<GraphqlEngine>,
    host: Option<SharedCommandHost>,
    filter: Option<GraphqlOperationFilter>,
}

impl GraphqlHttpState {
    fn router(self, websocket: bool) -> Router {
        let graphiql = self.engine.graphiql_enabled();
        let mut router = Router::new().route(
            "/graphql",
            post(graphql_handler).get(move || async move {
                if graphiql {
                    graphiql_page().into_response()
                } else {
                    StatusCode::METHOD_NOT_ALLOWED.into_response()
                }
            }),
        );
        if websocket {
            router = router.route("/graphql/ws", get(graphql_ws_with_host));
        }
        router
            .layer(DefaultBodyLimit::max(MAX_HTTP_BODY_BYTES))
            .with_state(self)
    }
}

fn unauthorized_response() -> Response {
    (
        axum::http::StatusCode::UNAUTHORIZED,
        [("content-type", "application/json")],
        r#"{"errors":[{"message":"unauthorized","extensions":{"code":"UNAUTHENTICATED"}}]}"#,
    )
        .into_response()
}

impl IntoResponse for MutationRefusal {
    fn into_response(self) -> Response {
        let (status, code, message) = match self {
            Self::Reloading => (
                StatusCode::SERVICE_UNAVAILABLE,
                "APPLICATION_RELOADING",
                "application generation is reloading",
            ),
            Self::ClientUpdateRequired => (
                StatusCode::CONFLICT,
                "CLIENT_UPDATE_REQUIRED",
                "client update required",
            ),
        };
        let body =
            serde_json::json!({"errors": [{"message": message, "extensions": {"code": code}}]});
        (status, axum::Json(body)).into_response()
    }
}

async fn graphql_handler(
    State(state): State<GraphqlHttpState>,
    headers: HeaderMap,
    req: GraphQLRequest,
) -> Response {
    let mut request = req.into_inner();
    // Gateway-delivered WebSocket operations carry the original connection_init
    // and per-operation contract. The origin resolves the caller's authority.
    #[cfg(feature = "gateway")]
    let init = request
        .extensions
        .get("gatewayDelivery")
        .and_then(|value| serde_json::to_value(value).ok())
        .and_then(|value| value.get("connectionInit").cloned());
    #[cfg(not(feature = "gateway"))]
    let init = None;
    if let Some(reason) = state
        .engine
        .mutation_refusal(&mut request, init.is_none().then_some(&headers))
    {
        return reason.into_response();
    }
    let identity = match init {
        Some(init) => resolve_ws_identity(&state.engine, &headers, &init).await,
        None => state.engine.identity().resolve_identity(&headers).await,
    };
    let Ok(identity) = identity else {
        return unauthorized_response();
    };
    if let Some(Err(error)) = state.filter.as_ref().map(|filter| filter(&request)) {
        return GraphQLResponse::from(GqlResponse::from_errors(vec![error])).into_response();
    }
    let (session, principal) = identity.into_parts();
    let request = request_with_context(request, principal, state.host);
    let response = state.engine.execute_admitted(&session, request).await;
    GraphQLResponse::from(response).into_response()
}

/// Handler used when GraphQL is mounted on the microsvc router.
pub async fn microsvc_graphql_handler(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    req: GraphQLRequest,
) -> Response {
    let state = GraphqlHttpState {
        engine: service
            .graphql_engine()
            .expect("graphql route mounted without engine"),
        host: Some(service),
        filter: None,
    };
    graphql_handler(State(state), headers, req).await
}

/// `GET /graphql` — GraphiQL HTML when not a WebSocket upgrade.
pub async fn microsvc_graphql_get(State(service): State<Arc<Service>>) -> Response {
    let graphiql = service
        .graphql_engine()
        .map(|e| e.graphiql_enabled())
        .unwrap_or(false);
    if graphiql {
        graphiql_page().into_response()
    } else {
        StatusCode::METHOD_NOT_ALLOWED.into_response()
    }
}

/// WebSocket upgrade for GraphQL subscriptions (`graphql-ws` / `graphql-transport-ws`).
///
/// **Auth best practice (OIDC):** browsers cannot set `Authorization` on the WS
/// upgrade. Accept the upgrade, then require a Bearer access token in
/// `connection_init` (payload `authorization` / `accessToken` / nested
/// `headers.Authorization`). Validate with the same OidcBearer path as HTTP.
///
/// **Gateway:** the upgrade request must carry the gateway secret; the
/// `connection_init` payload is the client's and is ignored.
///
/// **DevHeaders (local):** identity from upgrade headers or GraphiQL
/// `wsConnectionParams` (`x-user-id` / `x-roles`). Empty clients remain
/// anonymous; the GraphiQL page sends its demo identity explicitly.
///
/// Every connection is bounded by the engine's [`WebsocketLimits`](super::WebsocketLimits).
pub async fn microsvc_graphql_ws(
    State(service): State<Arc<Service>>,
    headers: HeaderMap,
    protocol: GraphQLProtocol,
    guard: Option<axum::Extension<Arc<GraphqlConnectionGuard>>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let engine = match service.graphql_engine() {
        Some(e) => e,
        None => return StatusCode::NOT_FOUND.into_response(),
    };
    let host: SharedCommandHost = Arc::clone(&service) as SharedCommandHost;
    graphql_ws_upgrade(
        engine,
        Some(host),
        GraphqlWsOptions {
            filter: None,
            guard: guard.map(|guard| guard.0),
        },
        headers,
        protocol,
        upgrade,
    )
    .await
}

async fn graphql_ws_with_host(
    State(state): State<GraphqlHttpState>,
    headers: HeaderMap,
    protocol: GraphQLProtocol,
    guard: Option<axum::Extension<Arc<GraphqlConnectionGuard>>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    graphql_ws_upgrade(
        state.engine,
        state.host,
        GraphqlWsOptions {
            filter: state.filter,
            guard: guard.map(|guard| guard.0),
        },
        headers,
        protocol,
        upgrade,
    )
    .await
}

async fn graphql_ws_upgrade(
    engine: Arc<GraphqlEngine>,
    host: Option<SharedCommandHost>,
    options: GraphqlWsOptions,
    headers: HeaderMap,
    protocol: GraphQLProtocol,
    upgrade: WebSocketUpgrade,
) -> Response {
    // A gateway proves itself on the upgrade request, so refuse before
    // upgrading. The other modes authenticate at `connection_init`.
    if matches!(engine.identity_config(), IdentityConfig::Gateway(_))
        && engine.identity().resolve_identity(&headers).await.is_err()
    {
        return unauthorized_response();
    }
    let limits = engine.websocket_limits();
    let mut executor = GraphqlSessionExecutor::new(Arc::clone(&engine), Session::new());
    executor.host = host;
    executor.filter = options.filter;
    let guard = options.guard;
    upgrade
        .protocols(ALL_WEBSOCKET_PROTOCOLS)
        .read_buffer_size(WEBSOCKET_READ_BUFFER_BYTES)
        .on_upgrade(move |socket| {
            serve_graphql_ws(
                socket,
                protocol,
                executor,
                limits,
                guard,
                move |payload| async move {
                    let identity = resolve_ws_identity(&engine, &headers, &payload)
                        .await
                        .map_err(|AuthError::Unauthorized| GraphqlWsRefusal::Unauthorized)?;
                    let (session, principal) = identity.into_parts();
                    let expires_at = principal.as_ref().and_then(VerifiedPrincipal::expires_at);
                    let mut data = Data::default();
                    data.insert(session);
                    if let Some(principal) = principal {
                        data.insert(principal);
                    }
                    Ok(GraphqlWsAdmission { data, expires_at })
                },
            )
        })
        .into_response()
}

/// Why `connection_init` was refused. Each is closed with its own code, so a
/// client can tell a credential to renew from one that will never be
/// admitted and from an outage to outlast; async-graphql alone closes every
/// refusal 1002, which `graphql-transport-ws` reserves for protocol errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphqlWsRefusal {
    /// No credential, or one that is invalid or expired: 4401 `unauthorized`.
    /// A client renews its credential and connects again.
    Unauthorized,
    /// A valid credential without access: 4403 `forbidden`.
    Forbidden,
    /// The credential could not be checked now: 1013 `identity unavailable`.
    Unavailable,
}

impl GraphqlWsRefusal {
    fn close(self) -> (u16, &'static str) {
        match self {
            Self::Unauthorized => (4401, "unauthorized"),
            Self::Forbidden => (4403, "forbidden"),
            Self::Unavailable => (1013, "identity unavailable"),
        }
    }
}

/// An admitted `connection_init`: the connection data its operations run
/// with, and when its credential expires (the connection is then closed 4401
/// `token expired`).
pub struct GraphqlWsAdmission {
    pub data: Data,
    /// Unix seconds.
    pub expires_at: Option<u64>,
}

/// Serve one upgraded GraphQL WebSocket with `executor`, admitting its
/// `connection_init` with `admit`.
///
/// The connection is bounded by `limits` and by `guard`'s lifetime (hold the
/// guard of a native-gateway lease until this returns: it is dropped here),
/// closed 4401 `token expired` when the admitted credential expires, and a
/// refused `connection_init` is closed with the refusal's code.
pub fn serve_graphql_ws<E, A, F>(
    socket: axum::extract::ws::WebSocket,
    protocol: GraphQLProtocol,
    executor: E,
    limits: super::WebsocketLimits,
    guard: Option<Arc<GraphqlConnectionGuard>>,
    admit: A,
) -> impl std::future::Future<Output = ()> + Send
where
    E: Executor,
    A: FnOnce(serde_json::Value) -> F + Send + 'static,
    F: std::future::Future<Output = Result<GraphqlWsAdmission, GraphqlWsRefusal>> + Send + 'static,
{
    let limits = super::WebsocketLimits {
        max_lifetime: guard.as_ref().map_or(limits.max_lifetime, |guard| {
            guard.lifetime.min(limits.max_lifetime)
        }),
        ..limits
    };
    let (expiry, token_expiry) = tokio::sync::oneshot::channel();
    let refusal = Arc::new(std::sync::OnceLock::new());
    let refused = Arc::clone(&refusal);
    let (sink, stream) = futures_util::StreamExt::split(socket);
    let (outbound, queued) = futures_channel::mpsc::channel(16);
    let heartbeat = Heartbeat::new(limits.idle_timeout);
    let stream = heartbeat.listen(stream);
    let serve = GraphQLWebSocket::new_with_pair(outbound, stream, executor, protocol)
        .on_connection_init(move |payload| async move {
            match admit(payload).await {
                Ok(admission) => {
                    let _ = expiry.send(admission.expires_at);
                    Ok(admission.data)
                }
                Err(refusal) => {
                    // Recorded before async-graphql queues its close frame,
                    // which serve_bounded replaces with this refusal's.
                    let (_, reason) = refusal.close();
                    let _ = refused.set(refusal);
                    Err(async_graphql::Error::new(reason))
                }
            }
        })
        .serve();
    // This future lives as long as its connection, and a future keeps every
    // argument it was given for its whole life. So the socket is taken apart
    // before the future begins, and the session is boxed instead of copied
    // into each future that hands it on.
    serve_bounded(
        Box::pin(serve),
        sink,
        queued,
        heartbeat,
        token_expiry,
        refusal,
        limits,
        guard,
    )
}

/// Asks a WebSocket's peer, by pinging it, whether it is still there.
///
/// The peer is gone once it has left [`Self::PINGS`] pings in a row
/// unanswered, each given its share of the idle timeout. Pings are counted,
/// and not the time since the peer was heard: a process that was starved or
/// suspended for longer than the idle timeout asked nothing meanwhile, and its
/// peers have not failed to answer.
pub(crate) struct Heartbeat {
    ticks: tokio::time::Interval,
    unanswered: Arc<AtomicU32>,
}

impl Heartbeat {
    const PINGS: u32 = 3;

    pub(crate) fn new(idle_timeout: Duration) -> Self {
        let every = idle_timeout / Self::PINGS;
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        Self {
            ticks,
            unanswered: Arc::default(),
        }
    }

    /// The peer's messages, each of which, a pong too, answers every ping.
    pub(crate) fn listen<S: futures_util::Stream>(
        &self,
        messages: S,
    ) -> impl futures_util::Stream<Item = S::Item> {
        let unanswered = Arc::clone(&self.unanswered);
        futures_util::StreamExt::inspect(messages, move |_| {
            unanswered.store(0, Ordering::Relaxed);
        })
    }

    /// Wait until the peer is to be pinged; `false` when it is gone instead.
    pub(crate) async fn due(&mut self) -> bool {
        self.ticks.tick().await;
        self.unanswered.fetch_add(1, Ordering::Relaxed) < Self::PINGS
    }
}

/// Drive one WebSocket until the GraphQL session ends, the connection
/// lifetime or the authenticating token runs out, or the peer goes quiet.
///
/// GraphQL frames are relayed through `queued` so this loop owns the socket's
/// write half and can interleave WebSocket pings. A live query whose result
/// never changes writes nothing, so without the pings a vanished client would
/// keep its producers alive indefinitely.
#[expect(
    clippy::too_many_arguments,
    reason = "what one connection owns until it ends"
)]
async fn serve_bounded<S>(
    mut serve: impl std::future::Future<Output = ()> + Unpin,
    mut sink: S,
    mut queued: futures_channel::mpsc::Receiver<axum::extract::ws::Message>,
    mut heartbeat: Heartbeat,
    token_expiry: tokio::sync::oneshot::Receiver<Option<u64>>,
    refusal: Arc<std::sync::OnceLock<GraphqlWsRefusal>>,
    limits: super::WebsocketLimits,
    _guard: Option<Arc<GraphqlConnectionGuard>>,
) where
    S: futures_util::Sink<axum::extract::ws::Message> + Unpin,
{
    use axum::extract::ws::{CloseFrame, Message};
    use futures_util::{SinkExt, StreamExt};

    let token_expiry = async {
        match token_expiry.await {
            Ok(Some(expires_at)) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs());
                tokio::time::sleep(Duration::from_secs(expires_at.saturating_sub(now))).await;
            }
            // No expiring credential, or the connection ended before init.
            _ => std::future::pending().await,
        }
    };
    let idle_timeout = limits.idle_timeout;
    let lifetime = tokio::time::sleep(limits.max_lifetime);
    tokio::pin!(token_expiry, lifetime);

    // A send that cannot complete within the idle timeout is a dead peer too.
    let mut serving = true;
    let close = loop {
        let outgoing = tokio::select! {
            _ = &mut serve, if serving => {
                serving = false;
                continue;
            }
            message = queued.next() => match message {
                // The close of a refused `connection_init` carries the
                // refusal's code, not async-graphql's protocol-error 1002.
                Some(Message::Close(_)) if refusal.get().is_some() => {
                    break refusal.get().map(|refusal| refusal.close());
                }
                Some(message) => message,
                None => break None,
            },
            alive = heartbeat.due() => {
                if !alive {
                    break None;
                }
                Message::Ping(Default::default())
            }
            _ = &mut lifetime => break Some((1000, "connection lifetime reached")),
            _ = &mut token_expiry => break Some((4401, "token expired")),
        };
        if !matches!(
            tokio::time::timeout(idle_timeout, sink.send(outgoing)).await,
            Ok(Ok(()))
        ) {
            break None;
        }
    };
    if let Some((code, reason)) = close {
        let frame = Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        }));
        let _ = tokio::time::timeout(Duration::from_secs(1), sink.send(frame)).await;
    }
}

/// Resolve the identity of a WebSocket connection once `connection_init` has
/// arrived. `headers` are the upgrade request's.
pub(crate) async fn resolve_ws_identity(
    engine: &GraphqlEngine,
    headers: &HeaderMap,
    payload: &serde_json::Value,
) -> Result<ResolvedIdentity, AuthError> {
    let resolver = engine.identity();
    match resolver.config() {
        // Browsers cannot set `Authorization` on an upgrade, so the bearer
        // token travels in the init payload.
        IdentityConfig::OidcBearer(_) => {
            let mut headers = headers.clone();
            if let Some(bearer) = bearer_from_connection_init(payload)
                .and_then(|bearer| axum::http::HeaderValue::from_str(&bearer).ok())
            {
                headers.insert(axum::http::header::AUTHORIZATION, bearer);
            }
            resolver.resolve_identity(&headers).await
        }
        // Only what the gateway put on the upgrade is trusted; the payload
        // is written by the client.
        IdentityConfig::Gateway(_) => resolver.resolve_identity(headers).await,
        IdentityConfig::DevHeaders => {
            let (session, _) = resolver.resolve_identity(headers).await?.into_parts();
            Ok(ResolvedIdentity::unverified(
                dev_session_from_connection_init(session, payload),
            ))
        }
    }
}

/// Extract Bearer token from connection_init payload (several client conventions).
fn bearer_from_connection_init(payload: &serde_json::Value) -> Option<String> {
    let pick = |v: &serde_json::Value| -> Option<String> {
        let s = v.as_str()?.trim();
        if s.is_empty() {
            return None;
        }
        if s.get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("bearer "))
        {
            Some(s.to_string())
        } else {
            Some(format!("Bearer {s}"))
        }
    };
    if let Some(s) = payload
        .get("Authorization")
        .or_else(|| payload.get("authorization"))
        .and_then(pick)
    {
        return Some(s);
    }
    if let Some(s) = payload
        .get("accessToken")
        .or_else(|| payload.get("access_token"))
        .and_then(pick)
    {
        return Some(s);
    }
    if let Some(headers) = payload.get("headers").and_then(|h| h.as_object()) {
        if let Some(s) = headers
            .get("Authorization")
            .or_else(|| headers.get("authorization"))
            .and_then(pick)
        {
            return Some(s);
        }
    }
    None
}

/// DevHeaders only: merge GraphiQL `wsConnectionParams` into the session.
fn dev_session_from_connection_init(mut session: Session, payload: &serde_json::Value) -> Session {
    let apply = |session: &mut Session, key: &str, val: &str| {
        if key.eq_ignore_ascii_case(USER_ID_KEY) || key.eq_ignore_ascii_case("x-user-id") {
            session.set(USER_ID_KEY, val);
        } else if key.eq_ignore_ascii_case("x-roles") || key.eq_ignore_ascii_case("X-Roles") {
            session.set("x-roles", val);
        }
    };

    if let Some(obj) = payload.as_object() {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                apply(&mut session, k, s);
            }
        }
        if let Some(headers) = obj.get("headers").and_then(|h| h.as_object()) {
            for (k, v) in headers {
                if let Some(s) = v.as_str() {
                    apply(&mut session, k, s);
                }
            }
        }
    }

    session
}

#[cfg(test)]
mod heartbeat_tests {
    use super::*;
    use futures_util::StreamExt;

    const IDLE: Duration = Duration::from_secs(60);

    #[tokio::test(start_paused = true)]
    async fn a_peer_that_answers_no_ping_is_gone_after_the_idle_timeout() {
        let started = tokio::time::Instant::now();
        let mut heartbeat = Heartbeat::new(IDLE);
        while heartbeat.due().await {}
        assert!(started.elapsed() >= IDLE);
        assert!(started.elapsed() <= IDLE + IDLE / Heartbeat::PINGS);
    }

    #[tokio::test(start_paused = true)]
    async fn any_message_answers_every_ping() {
        let mut heartbeat = Heartbeat::new(IDLE);
        let mut messages = heartbeat.listen(futures_util::stream::repeat(()));
        for _ in 0..10 {
            assert!(heartbeat.due().await && heartbeat.due().await);
            messages.next().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_process_that_was_stopped_blames_no_peer_for_it() {
        let mut heartbeat = Heartbeat::new(IDLE);
        assert!(heartbeat.due().await);
        tokio::time::advance(IDLE * 100).await;
        assert!(
            heartbeat.due().await,
            "one ping came due, not three hundred"
        );
        let asked = tokio::time::Instant::now();
        assert!(heartbeat.due().await);
        assert_eq!(
            asked.elapsed(),
            IDLE / Heartbeat::PINGS,
            "with its full share of time"
        );
    }
}

#[cfg(test)]
mod connection_init_tests {
    use super::*;
    use serde_json::json;
    use std::any::TypeId;

    #[test]
    fn websocket_request_context_retains_command_host_not_service() {
        let service = Arc::new(Service::new());
        let host: SharedCommandHost = Arc::clone(&service) as SharedCommandHost;
        let request = request_with_context(
            Request::new("{ __typename }"),
            None,
            Some(Arc::clone(&host)),
        );
        assert!(request.data.get(&TypeId::of::<Arc<Service>>()).is_none());
        request
            .data
            .get(&TypeId::of::<SharedCommandHost>())
            .and_then(|host| host.downcast_ref::<SharedCommandHost>())
            .expect("command host request data");
    }

    #[test]
    fn websocket_operation_routing_is_explicit_and_unambiguous() {
        assert_eq!(
            websocket_operation_type(&Request::new("{ __typename }")),
            Ok(OperationType::Query)
        );
        assert_eq!(
            websocket_operation_type(&Request::new("mutation Named { __typename }")),
            Ok(OperationType::Mutation)
        );
        assert_eq!(
            websocket_operation_type(
                &Request::new("query Read { __typename } subscription Watch { __typename }")
                    .operation_name("Watch")
            ),
            Ok(OperationType::Subscription)
        );
        assert_eq!(
            websocket_operation_type(&Request::new(
                "query Read { __typename } mutation Write { __typename }"
            )),
            Err("GraphQL operation name is required for multi-operation documents")
        );
        assert_eq!(
            websocket_operation_type(
                &Request::new("query Read { __typename }").operation_name("Missing")
            ),
            Err("GraphQL operation name was not found")
        );
        assert_eq!(
            websocket_operation_type(&Request::new("not graphql")),
            Err("invalid GraphQL document")
        );
    }

    #[test]
    fn connection_init_sets_dev_headers() {
        let session = dev_session_from_connection_init(
            Session::new(),
            &json!({"x-user-id": "alice", "x-roles": "user"}),
        );
        assert_eq!(session.user_id(), Some("alice"));
        assert_eq!(session.get("x-roles"), Some("user"));
    }

    #[test]
    fn connection_init_nested_headers() {
        let session = dev_session_from_connection_init(
            Session::new(),
            &json!({"headers": {"x-user-id": "bob", "x-roles": "admin"}}),
        );
        assert_eq!(session.user_id(), Some("bob"));
        assert_eq!(session.get("x-roles"), Some("admin"));
    }

    #[test]
    fn empty_init_remains_anonymous_in_dev() {
        let session = dev_session_from_connection_init(Session::new(), &json!({}));
        assert_eq!(session.user_id(), None);
        assert!(session.roles().is_empty());
    }

    #[test]
    fn bearer_from_connection_init_shapes() {
        assert_eq!(
            bearer_from_connection_init(&json!({"authorization": "Bearer abc"})).as_deref(),
            Some("Bearer abc")
        );
        assert_eq!(
            bearer_from_connection_init(&json!({"accessToken": "tok"})).as_deref(),
            Some("Bearer tok")
        );
        assert_eq!(
            bearer_from_connection_init(&json!({"headers": {"Authorization": "Bearer z"}}))
                .as_deref(),
            Some("Bearer z")
        );
        assert!(bearer_from_connection_init(&json!({})).is_none());
    }

    #[test]
    fn bearer_from_connection_init_accepts_non_ascii_authorization() {
        assert_eq!(
            bearer_from_connection_init(&json!({"authorization": "éééé"})).as_deref(),
            Some("Bearer éééé")
        );
    }

    #[test]
    fn bearer_from_connection_init_accepts_non_ascii_access_token() {
        assert_eq!(
            bearer_from_connection_init(&json!({"access_token": "éééé"})).as_deref(),
            Some("Bearer éééé")
        );
    }
}
