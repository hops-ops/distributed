//! Live todo and chat fan-out for the e2e-ui playground.
//!
//! The hub subscribes to the application bus and the HTTP routes sit on the
//! same listener as GraphQL. Behind the public gateway, verified identity is
//! copied onto the Session headers the broadcaster already authorizes.

use std::sync::Arc;

use axum::extract::Request;
use axum::http::HeaderValue;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use distributed::broadcast::BroadcastHub;
use distributed::bus::{BusConsumer, RunOptions};
use distributed::gateway::RequestContext;
use distributed::microsvc::{ROLE_KEY, USER_ID_KEY};

/// Hub routes for the playground's domain events.
pub fn hub() -> Arc<BroadcastHub> {
    Arc::new(
        BroadcastHub::builder()
            .consumer_group("e2e-ui-broadcast")
            .route("todo.created", "public:todos")
            .route("todo.created", "user:{owner_id}")
            .route("todo.completed", "public:todos")
            .route("todo.completed", "user:{owner_id}")
            .route("todo.renamed", "public:todos")
            .route("todo.renamed", "user:{owner_id}")
            .route("chat_message.posted", "public:chat")
            .build(),
    )
}

/// Subscribe `hub` to `bus` until the process stops.
pub fn spawn_subscriber<B>(bus: B, hub: Arc<BroadcastHub>)
where
    B: BusConsumer + Send + 'static,
{
    tokio::spawn(async move {
        if let Err(error) = bus.subscribe(hub, RunOptions::default()).await {
            eprintln!("e2e-ui broadcast subscriber stopped: {error}");
        }
    });
}

/// Broadcast routes, with gateway identity copied into Session headers.
pub fn router(hub: Arc<BroadcastHub>) -> Router {
    distributed::broadcast::router(hub).layer(middleware::from_fn(inject_gateway_identity))
}

async fn inject_gateway_identity(mut request: Request, next: Next) -> Response {
    if let Some(context) = request.extensions().get::<RequestContext>().cloned() {
        if let Some(identity) = context.identity() {
            if let Ok(value) = HeaderValue::from_str(identity.subject()) {
                request.headers_mut().insert(USER_ID_KEY, value);
            }
            let roles = identity.roles().join(",");
            if let Ok(value) = HeaderValue::from_str(&roles) {
                request.headers_mut().insert(ROLE_KEY, value);
            }
        }
    }
    next.run(request).await
}
