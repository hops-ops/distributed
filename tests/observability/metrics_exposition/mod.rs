//! Prometheus exposition integration tests.
//!
//! Drives real traffic through an HTTP service and the outbox dispatcher so
//! every framework metric family (info gauge, counters, histogram, backlog
//! gauges) is populated, then scrapes `GET /metrics` over a real ephemeral
//! server and validates the exposition:
//!
//! - in-process assertions on content type and family presence (always run);
//! - `promtool check metrics` on the scraped body (skips when `PROMTOOL` is
//!   unset), which is the compatibility gate against real Prometheus.
//!
//! The metrics registry is process-global, so everything runs in one test to
//! keep the scraped snapshot deterministic.

use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use distributed::bus::Message;
use distributed::bus::{MessagePublisher, TransportError};
use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc;
use distributed::microsvc::{CausalCommandContext, HandlerError, Routes, Service};
use distributed::outbox::OutboxMessage;
use distributed::outbox_worker::OutboxDispatcher;
use distributed::{CommitBatch, InMemoryRepository, TransactionalCommit};
use serde_json::json;

use common::env as env_support;

#[derive(Debug, serde::Deserialize, distributed::command::CommandInput)]
struct CreateOrder {
    #[allow(dead_code)] // the request shape; the handler ignores it
    id: String,
}

#[derive(Debug, serde::Serialize, distributed::command::CommandOutput)]
struct OrderCreated {
    ok: bool,
}

/// Publisher that fails ids containing "poison" and accepts the rest.
struct SelectivePublisher {
    published: Mutex<Vec<String>>,
}

impl MessagePublisher for SelectivePublisher {
    async fn publish(&self, message: Message) -> Result<(), TransportError> {
        let id = message.id().unwrap_or_default().to_string();
        if id.contains("poison") {
            return Err(TransportError::retryable("selective publish failure"));
        }
        self.published.lock().unwrap().push(id);
        Ok(())
    }
}

async fn spawn_http_service(name: &str) -> String {
    let ledger = InMemoryRepository::new();
    let service = Arc::new(
        Service::new()
            .named(name)
            .with_http_command_routes()
            .routes(
                Routes::for_stores(ledger.clone(), ledger)
                    .typed_command(typed_command::<CreateOrder, Succeeded<OrderCreated>>(
                        "orders.create",
                    ))
                    .handle(
                        |_ctx: &CausalCommandContext<'_, ()>, _input: CreateOrder| async move {
                            PreparedCommand::prepare(OrderCreated { ok: true })
                                .map_err(|error| HandlerError::Other(Box::new(error)))
                        },
                    ),
            ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = microsvc::router(service);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

/// Stage outbox rows through a commit and drain them through the dispatcher so
/// `distributed_outbox_messages_total` and the backlog gauges are populated.
async fn drive_outbox(service_name: &str) {
    let repo = InMemoryRepository::new();
    let mut batch = CommitBatch::empty();
    for id in ["evt-ok-1", "evt-ok-2", "evt-poison"] {
        batch
            .outbox_messages
            .push(OutboxMessage::create(id, "orders.created", b"{}".to_vec()).unwrap());
    }
    repo.commit_batch(batch).await.unwrap();

    let dispatcher = OutboxDispatcher::new(
        repo.outbox_store(),
        SelectivePublisher {
            published: Mutex::new(Vec::new()),
        },
        "metrics-exposition:test",
        Duration::from_secs(60),
        3,
    )
    .with_service(service_name);

    let outcome = dispatcher.dispatch_batch(10).await.unwrap();
    assert_eq!(outcome.published, 2);
    assert_eq!(outcome.released, 1);
}

#[tokio::test]
async fn exposition_covers_framework_families_and_passes_promtool() {
    let base = spawn_http_service("orders-exposition").await;
    let client = reqwest::Client::new();

    // Successful dispatches populate the counter and duration histogram.
    for attempt in 1..=2 {
        let resp = client
            .post(format!("{base}/orders.create"))
            // The identity a trusted proxy injects.
            .header("x-user-id", "user-1")
            .json(&json!({
                "commandId": format!("0190a000-0000-7000-8000-00000000000{attempt}"),
                "input": { "id": "o-1" },
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 200);
    }
    // An unknown command populates the failure status bucket.
    let resp = client
        .post(format!("{base}/orders.unknown"))
        .header("x-user-id", "user-1")
        .json(&json!({ "commandId": "0190a000-0000-7000-8000-000000000003", "input": {} }))
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 200);

    for (method, path, expected) in [
        (reqwest::Method::GET, "health", 200),
        (reqwest::Method::POST, "health", 405),
        (reqwest::Method::POST, "secret-raw?query=private", 415),
        (reqwest::Method::GET, "secret-raw/path", 404),
        (reqwest::Method::GET, "metrics", 200),
    ] {
        assert_eq!(
            client
                .request(method, format!("{base}/{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            expected
        );
    }
    use distributed::bus::{Bus, InMemoryBus, MessageKind};
    use distributed::outbox_worker::BusPublisher;
    let bus = Arc::new(InMemoryBus::new());
    bus.send("sensitive-command", vec![]).await.unwrap();
    bus.publish("sensitive-event", vec![]).await.unwrap();
    bus.publish("", vec![]).await.unwrap_err();
    for kind in [MessageKind::Command, MessageKind::Event] {
        BusPublisher::new(bus.clone())
            .publish(Message::new("outbox-only", kind, vec![]))
            .await
            .unwrap();
    }
    drive_outbox("orders-exposition").await;

    let scrape = client.get(format!("{base}/metrics")).send().await.unwrap();
    assert_eq!(scrape.status(), 200);
    let content_type = scrape
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert!(
        content_type.starts_with("text/plain; version=0.0.4"),
        "scrape content type must be Prometheus text exposition: {content_type}"
    );

    let body = scrape.text().await.unwrap();
    assert!(!body.contains("secret-raw"));
    assert!(!body.contains("sensitive-"));
    for family in [
        r#"distributed_outbox_claim_duration_seconds_count{service="orders-exposition",source="batch",outcome="claimed"} 1"#,
        r#"distributed_outbox_publish_duration_seconds_count{service="orders-exposition",attempt_bucket="1",outcome="published"} 2"#,
        r#"distributed_outbox_publish_duration_seconds_count{service="orders-exposition",attempt_bucket="1",outcome="retryable"} 1"#,
        r#"distributed_outbox_message_age_seconds_count{service="orders-exposition",attempt_bucket="1"} 3"#,
        r#"distributed_transport_publish_total{transport="in_memory",message_kind="command",outcome="published"} 1"#,
        r#"distributed_transport_publish_duration_seconds_count{transport="in_memory",message_kind="event",outcome="published"} 1"#,
        r#"distributed_transport_publish_failures_total{transport="in_memory",message_kind="event",failure_class="permanent"} 1"#,
        r#"distributed_http_server_requests_total{service="orders-exposition",method="POST",route="/{command}",status_code="200"} 2"#,
        r#"distributed_http_server_request_duration_seconds_count{service="orders-exposition",method="POST",route="/{command}",status_code="415"} 1"#,
        r#"route="/health",status_code="405"} 1"#,
        r#"route="unmatched",status_code="404"} 1"#,
        r#"route="/metrics",status_code="200"} 1"#,
        "distributed_service_info{service=\"orders-exposition\"",
        "distributed_microsvc_dispatch_total{service=\"orders-exposition\"",
        "distributed_microsvc_dispatch_duration_seconds_bucket{service=\"orders-exposition\"",
        "distributed_microsvc_dispatch_duration_seconds_sum{service=\"orders-exposition\"",
        "distributed_microsvc_dispatch_duration_seconds_count{service=\"orders-exposition\"",
        "distributed_outbox_messages_total{service=\"orders-exposition\",outcome=\"published\"} 2",
        "distributed_outbox_messages_total{service=\"orders-exposition\",outcome=\"released\"} 1",
        "distributed_outbox_pending_messages{service=\"orders-exposition\"} 1",
        "distributed_outbox_oldest_pending_age_seconds{service=\"orders-exposition\"}",
    ] {
        assert!(
            body.contains(family),
            "scrape must contain `{family}`:\n{body}"
        );
    }

    promtool_check(&body);
}

/// Pipe the scraped exposition through `promtool check metrics`. This is the
/// real compatibility gate: it applies Prometheus's own parser and lint rules
/// (HELP/TYPE consistency, histogram bucket ordering, label escaping).
fn promtool_check(body: &str) {
    let Some(promtool) = env_support::require_service("PROMTOOL", "promtool exposition lint")
    else {
        return;
    };

    let mut child = Command::new(&promtool)
        .args(["check", "metrics"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn promtool");
    child
        .stdin
        .take()
        .expect("promtool stdin")
        .write_all(body.as_bytes())
        .expect("write exposition to promtool");
    let output = child.wait_with_output().expect("promtool exit");
    assert!(
        output.status.success(),
        "promtool check metrics failed:\nstdout: {}\nstderr: {}\nexposition:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        body
    );
}
