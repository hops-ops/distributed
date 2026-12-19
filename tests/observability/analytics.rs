//! HTTP command routes record analytics when the service has a client.
//!
//! Library unit tests own redaction, filters, the queue and sink payloads.
//! This scenario is the HTTP trust boundary: `POST /{command}` through
//! `microsvc::router` must capture Session identity from request headers.

use std::sync::Arc;
use std::time::Duration;

use distributed::analytics::{
    AnalyticsClient, AnalyticsConfig, AnalyticsSource, InMemoryAnalyticsSink,
};
use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{self, CausalCommandContext, HandlerError, Routes, Service};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, distributed::command::CommandInput)]
struct CreateInput {
    id: String,
}

#[derive(Serialize, distributed::command::CommandOutput)]
struct Created {
    id: String,
}

async fn create(
    _ctx: &CausalCommandContext<'_, ()>,
    input: CreateInput,
) -> Result<PreparedCommand<Succeeded<Created>>, HandlerError> {
    Ok(PreparedCommand::prepare(Created { id: input.id }).unwrap())
}

#[tokio::test]
async fn http_command_route_records_session_user_and_ok_outcome() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .flush_interval(Duration::from_millis(20)),
        Arc::new(sink.clone()),
    );
    let repository = distributed::InMemoryRepository::new();
    let service = Arc::new(
        Service::new()
            .named("analytics-http")
            .with_analytics(client.clone())
            .with_http_command_routes()
            .routes(
                Routes::for_stores(repository.clone(), repository)
                    .typed_command(
                        typed_command::<CreateInput, Succeeded<Created>>("todo.create")
                            .roles(["user"]),
                    )
                    .handle(create),
            ),
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = microsvc::router(service);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let response = reqwest::Client::new()
        .post(format!("http://{addr}/todo.create"))
        .header("x-user-id", "alice")
        .header("x-roles", "user")
        .header("x-org-id", "acme")
        .json(&json!({
            "commandId": "0190a000-0000-7000-8000-000000000099",
            "input": { "id": "t1" }
        }))
        .send()
        .await
        .unwrap();
    assert!(
        response.status().is_success(),
        "command HTTP status {}",
        response.status()
    );

    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1, "HTTP command records one analytics event");
    assert_eq!(events[0].event_name, "command.todo.create");
    assert_eq!(events[0].distinct_id, "alice");
    assert_eq!(events[0].org_id.as_deref(), Some("acme"));
    assert_eq!(events[0].source, AnalyticsSource::Command);
    assert_eq!(events[0].properties["outcome"], "ok");
    client.shutdown().await;
}
