//! OTLP export end-to-end test against a real OpenTelemetry Collector.
//!
//! The `otel` feature deliberately does not install a tracer or exporter — the
//! service binary owns that wiring. This test plays the service binary's role:
//! it builds a real OTLP pipeline (`opentelemetry-otlp` over HTTP/protobuf,
//! batch processor), dispatches a message carrying a W3C `traceparent` through
//! a `Service`, and asserts the collector received the framework's
//! `distributed.microsvc.dispatch` span with:
//!
//! - the trace id from the incoming `traceparent` (context extraction), and
//! - `parentSpanId` equal to the incoming parent span id (span parenting).
//!
//! The test is live (`#[ignore = "live: ..."]`): it runs only under
//! `--ignored` and fails unless both env vars are set (see
//! `.github/workflows/integration-observability.yaml` for the collector
//! container setup):
//!
//! - `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` — e.g. `http://localhost:4318/v1/traces`
//! - `OTEL_COLLECTOR_TRACES_FILE` — host path of the collector's file-exporter
//!   output (`/out/traces.json` in the container)

use std::sync::Arc;
use std::time::{Duration, Instant};

use distributed::bus::{Message, MessageKind};
use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{CausalCommandContext, HandlerError, Routes, Service, TRANSPORT_ROLE};
use distributed::InMemoryRepository;
use opentelemetry::propagation::{Extractor, TextMapPropagator as _};
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::WithExportConfig as _;
use serde_json::Value;

#[derive(Debug, serde::Deserialize, distributed::command::CommandInput)]
struct CreateOrder {
    #[allow(dead_code)] // the payload shape; the handler ignores it
    id: String,
}

#[derive(Debug, serde::Serialize, distributed::command::CommandOutput)]
struct OrderCreated {
    ok: bool,
}
use tracing::Instrument as _;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;
use tracing_subscriber::layer::SubscriberExt as _;

use common::env as env_support;

/// The parent span id we inject; the exported framework span must be its child.
const REMOTE_PARENT_SPAN_ID: &str = "00f067aa0ba902b7";

#[tokio::test]
#[ignore = "live: needs an OpenTelemetry Collector (OTEL_EXPORTER_OTLP_TRACES_ENDPOINT, OTEL_COLLECTOR_TRACES_FILE)"]
async fn dispatch_span_reaches_collector_with_propagated_parent() {
    let endpoint = env_support::require_live(
        "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
        "otel collector export test",
    );
    let traces_file =
        env_support::require_live("OTEL_COLLECTOR_TRACES_FILE", "otel collector export test");

    // A fresh trace id per run so stale collector output can never satisfy the
    // assertion.
    let trace_id = fresh_trace_id();
    let traceparent = format!("00-{trace_id}-{REMOTE_PARENT_SPAN_ID}-01");

    // The exporter pipeline a service binary would install.
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_endpoint(endpoint)
        .build()
        .expect("build OTLP span exporter");
    let provider = opentelemetry_sdk::trace::SdkTracerProvider::builder()
        .with_batch_exporter(exporter)
        .build();
    let tracer = provider.tracer("otel-export-test");
    let subscriber =
        tracing_subscriber::registry().with(tracing_opentelemetry::layer().with_tracer(tracer));
    let _guard = tracing::subscriber::set_default(subscriber);

    let ledger = InMemoryRepository::new();
    let service = Arc::new(
        Service::new()
            .named("otel-export")
            .with_http_command_routes()
            .routes(
                // A bus-delivered command: it declares the transport role.
                Routes::for_stores(ledger.clone(), ledger)
                    .typed_command(
                        typed_command::<CreateOrder, Succeeded<OrderCreated>>("orders.create")
                            .roles([TRANSPORT_ROLE, "staff"]),
                    )
                    .handle(
                        |_ctx: &CausalCommandContext<'_, ()>, _input: CreateOrder| async move {
                            PreparedCommand::prepare(OrderCreated { ok: true })
                                .map_err(|error| HandlerError::Other(Box::new(error)))
                        },
                    ),
            ),
    );
    let message = Message::new(
        "orders.create",
        MessageKind::Command,
        br#"{"id":"o-1"}"#.to_vec(),
    )
    .with_id("evt-otel-1")
    .with_metadata("traceparent", &traceparent);

    service
        .dispatch_message(&message)
        .await
        .expect("dispatch succeeds");

    let nested_trace_id = fresh_trace_id();
    let nested_traceparent = format!("00-{nested_trace_id}-{REMOTE_PARENT_SPAN_ID}-01");
    let outer_span = tracing::info_span!("test.outer");
    let parent_context = opentelemetry_sdk::propagation::TraceContextPropagator::new().extract(
        &TraceparentExtractor {
            traceparent: &nested_traceparent,
        },
    );
    let _ = outer_span.set_parent(parent_context);
    let store = InMemoryRepository::new().outbox_store();
    let publisher = distributed::outbox_worker::BusPublisher::new(Arc::new(
        distributed::bus::InMemoryBus::new(),
    ));
    distributed::outbox_worker::OutboxDispatcher::new(
        store,
        publisher,
        "worker",
        Duration::from_secs(60),
        3,
    )
    .dispatch_batch(5)
    .instrument(outer_span.clone())
    .await
    .unwrap();
    let nested_message = Message::new(
        "orders.create",
        MessageKind::Command,
        br#"{"id":"o-2"}"#.to_vec(),
    )
    .with_id("evt-otel-nested")
    .with_metadata("traceparent", &nested_traceparent);
    service
        .dispatch_message(&nested_message)
        .instrument(outer_span)
        .await
        .expect("nested dispatch succeeds");

    use tower::ServiceExt as _;
    let http_trace = fresh_trace_id();
    let request = axum::http::Request::post("/orders.create?secret=private")
        .header(
            "traceparent",
            format!("00-{http_trace}-{REMOTE_PARENT_SPAN_ID}-01"),
        )
        .header("x-user-id", "test")
        .header("x-roles", "staff")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(
            r#"{"commandId":"0190a000-0000-7000-8000-000000000004","input":{"id":"o-2"}}"#,
        ))
        .unwrap();
    let response = distributed::microsvc::router(service)
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    use distributed::bus::{Bus, InMemoryBus};
    InMemoryBus::new().send_message(message).await.unwrap();
    provider.force_flush().expect("flush spans to collector");
    provider.shutdown().expect("shutdown provider");

    let producer = poll_for_span(
        &traces_file,
        &trace_id,
        "distributed.transport.publish",
        Duration::from_secs(20),
    );
    assert_eq!(producer["parentSpanId"], REMOTE_PARENT_SPAN_ID);
    let http = poll_for_span(
        &traces_file,
        &http_trace,
        "POST /{command}",
        Duration::from_secs(20),
    );
    assert_eq!(http["parentSpanId"], REMOTE_PARENT_SPAN_ID);
    assert!(!http.to_string().contains("private"));
    let child = poll_for_span(
        &traces_file,
        &http_trace,
        "distributed.microsvc.dispatch",
        Duration::from_secs(20),
    );
    assert_eq!(child["parentSpanId"], http["spanId"]);
    let span = poll_for_span(
        &traces_file,
        &trace_id,
        "distributed.microsvc.dispatch",
        Duration::from_secs(20),
    );
    assert_eq!(
        span["parentSpanId"].as_str(),
        Some(REMOTE_PARENT_SPAN_ID),
        "dispatch span must be parented to the incoming traceparent: {span}"
    );

    let outer_span = poll_for_span(
        &traces_file,
        &nested_trace_id,
        "test.outer",
        Duration::from_secs(20),
    );
    let claim = poll_for_span(
        &traces_file,
        &nested_trace_id,
        "distributed.outbox.claim",
        Duration::from_secs(20),
    );
    assert_eq!(claim["parentSpanId"], outer_span["spanId"]);
    assert!(claim
        .to_string()
        .contains("distributed.outbox.claim.claimed"));
    let nested_dispatch_span = poll_for_span(
        &traces_file,
        &nested_trace_id,
        "distributed.microsvc.dispatch",
        Duration::from_secs(20),
    );
    assert_eq!(
        outer_span["parentSpanId"].as_str(),
        Some(REMOTE_PARENT_SPAN_ID),
        "outer span must keep the incoming traceparent as its parent: {outer_span}"
    );
    assert_eq!(
        nested_dispatch_span["parentSpanId"].as_str(),
        outer_span["spanId"].as_str(),
        "dispatch span must preserve the active local span hierarchy: {nested_dispatch_span}"
    );
}

/// Poll the collector's file-exporter output until the framework dispatch span
/// for `trace_id` appears, and return it.
fn poll_for_span(path: &str, trace_id: &str, span_name: &str, timeout: Duration) -> Value {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(contents) = std::fs::read_to_string(path) {
            for line in contents.lines() {
                let Ok(batch) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                if let Some(span) = find_span(&batch, trace_id, span_name) {
                    return span;
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "collector never exported span {span_name} for trace {trace_id}; \
             file {path} contents:\n{}",
            std::fs::read_to_string(path).unwrap_or_else(|e| format!("<unreadable: {e}>"))
        );
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn find_span(batch: &Value, trace_id: &str, span_name: &str) -> Option<Value> {
    for resource_spans in batch["resourceSpans"].as_array()? {
        let Some(scope_spans) = resource_spans["scopeSpans"].as_array() else {
            continue;
        };
        for scope_span in scope_spans {
            let Some(spans) = scope_span["spans"].as_array() else {
                continue;
            };
            for span in spans {
                if span["traceId"].as_str() == Some(trace_id)
                    && span["name"].as_str() == Some(span_name)
                {
                    return Some(span.clone());
                }
            }
        }
    }
    None
}

/// A random, non-zero W3C trace id, so concurrent test processes and earlier
/// runs against the same collector never share one.
fn fresh_trace_id() -> String {
    format!("{:032x}", rand::random::<u128>() | 1)
}

struct TraceparentExtractor<'a> {
    traceparent: &'a str,
}

impl Extractor for TraceparentExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        key.eq_ignore_ascii_case("traceparent")
            .then_some(self.traceparent)
    }

    fn keys(&self) -> Vec<&str> {
        vec!["traceparent"]
    }
}
