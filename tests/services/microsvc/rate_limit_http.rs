//! HTTP rate-limit rejection is a different trust boundary from the
//! in-process dispatch check: the command router must answer 429 with
//! `Retry-After` and must not run the handler.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use distributed::command::PreparedCommand;
use distributed::microsvc::{self, CausalCommandContext, HandlerError, Routes, Service};
use distributed::rate_limit::{InMemoryRateLimiter, Quota, RateLimitPolicy};
use distributed::{AggregateBuilder, InMemoryRepository, Queueable};
use serde_json::json;

use crate::microsvc::commands::command_id;
use crate::microsvc::handlers;
use crate::microsvc::models::counter::Counter;

static HANDLER_RUNS: AtomicUsize = AtomicUsize::new(0);

async fn counting_create(
    ctx: &CausalCommandContext<'_, Counter>,
    input: handlers::counter_create::Input,
) -> Result<
    PreparedCommand<distributed::command::Succeeded<handlers::counter_create::Output>>,
    HandlerError,
> {
    HANDLER_RUNS.fetch_add(1, Ordering::SeqCst);
    handlers::counter_create::handle(ctx, input).await
}

async fn start_server(service: Arc<Service>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = microsvc::router(service);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn http_rate_limit_rejects_before_handler_and_sets_retry_after() {
    HANDLER_RUNS.store(0, Ordering::SeqCst);
    let service = Arc::new(
        Service::new()
            .named("counters")
            .with_http_command_routes()
            .with_rate_limit(InMemoryRateLimiter::new(RateLimitPolicy::per_principal(
                Quota::per_window(1, Duration::from_secs(60)),
            )))
            .routes(
                Routes::new()
                    .with_repo(InMemoryRepository::new().queued().aggregate::<Counter>())
                    .typed_command(handlers::counter_create::command())
                    .handle(counting_create),
            ),
    );
    let base = start_server(service).await;
    let client = reqwest::Client::new();

    let first = client
        .post(format!("{base}/counter.initialize"))
        .header("x-user-id", "alice")
        .header("x-roles", handlers::USER_ROLE)
        .json(&json!({ "commandId": command_id(), "input": { "id": "c-alice" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(first.status(), 200);
    assert_eq!(HANDLER_RUNS.load(Ordering::SeqCst), 1);

    let denied = client
        .post(format!("{base}/counter.initialize"))
        .header("x-user-id", "alice")
        .header("x-roles", handlers::USER_ROLE)
        .json(&json!({ "commandId": command_id(), "input": { "id": "c-alice-2" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 429);
    assert!(denied.headers().get("retry-after").is_some());
    assert_eq!(denied.headers().get("ratelimit-remaining").unwrap(), "0");
    let body: serde_json::Value = denied.json().await.unwrap();
    assert_eq!(body["code"], "RATE_LIMITED");
    assert_eq!(
        HANDLER_RUNS.load(Ordering::SeqCst),
        1,
        "handler must not run for a rate-limited HTTP request"
    );

    let bob = client
        .post(format!("{base}/counter.initialize"))
        .header("x-user-id", "bob")
        .header("x-roles", handlers::USER_ROLE)
        .json(&json!({ "commandId": command_id(), "input": { "id": "c-bob" } }))
        .send()
        .await
        .unwrap();
    assert_eq!(bob.status(), 200);
    assert_eq!(HANDLER_RUNS.load(Ordering::SeqCst), 2);
}
