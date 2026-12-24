//! Unit tests for command capture, filters, queue drops, the bus forwarder and sinks.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::client::{FailingSink, GatedSink, NotifyingSink};
use super::*;
use crate::bus::{Bus, BusConsumer, InMemoryBus, Message, MessageKind, MessageRouter, RunOptions};
use crate::command::{typed_command, PreparedCommand, Succeeded};
use crate::command_dispatch::VerifiedPrincipal;
use crate::microsvc::{CausalCommandContext, HandlerError, Routes, Service, Session, USER_ID_KEY};
use crate::{AggregateBuilder, InMemoryRepository};

#[derive(Deserialize, crate::command::CommandInput)]
struct CreateSecret {
    id: String,
    title: String,
    password: String,
}

#[derive(Deserialize, crate::command::CommandInput)]
struct PingInput {
    id: String,
    #[allow(dead_code)]
    password: Option<String>,
    #[allow(dead_code)]
    title: Option<String>,
    #[allow(dead_code)]
    outcome: Option<String>,
    #[allow(dead_code)]
    command_id: Option<String>,
    #[allow(dead_code)]
    latency_ms: Option<u64>,
}

#[derive(Serialize, crate::command::CommandOutput)]
struct PingOutput {
    id: String,
}

async fn ping(
    _ctx: &CausalCommandContext<'_, ()>,
    input: PingInput,
) -> Result<PreparedCommand<Succeeded<PingOutput>>, HandlerError> {
    if input.id == "fail" {
        return Err(HandlerError::Rejected("nope".into()));
    }
    Ok(PreparedCommand::prepare(PingOutput { id: input.id }).unwrap())
}

fn ping_service(client: AnalyticsClient) -> Service {
    let repository = InMemoryRepository::new();
    Service::new()
        .named("analytics-tests")
        .with_analytics(client)
        .routes(
            Routes::for_stores(repository.clone(), repository)
                .typed_command(
                    typed_command::<PingInput, Succeeded<PingOutput>>("todo.ping").roles(["user"]),
                )
                .handle(ping),
        )
}

fn principal() -> VerifiedPrincipal {
    VerifiedPrincipal::internal("alice").unwrap()
}

fn session_alice() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "alice");
    session.set(crate::microsvc::ROLE_KEY, "user");
    session.set("x-org-id", "acme");
    session.set("correlation_id", "corr-1");
    session
}

async fn dispatch(
    service: &Service,
    id: &str,
    input: serde_json::Value,
    session: Session,
) -> Result<serde_json::Value, crate::microsvc::CausalDispatchError> {
    service
        .dispatch_causal("todo.ping", id, input, session, principal())
        .await
}

fn command_id(n: u8) -> String {
    format!("0190a000-0000-7000-8000-0000000000{n:02}")
}

#[tokio::test]
async fn command_ok_records_session_identity_and_latency() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .flush_interval(Duration::from_millis(20)),
        Arc::new(sink.clone()),
    );
    let service = ping_service(client.clone());
    dispatch(
        &service,
        &command_id(1),
        json!({ "id": "t1", "title": "hello" }),
        session_alice(),
    )
    .await
    .expect("ping succeeds");
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1, "one command event");
    let event = &events[0];
    assert_eq!(event.event_name, "command.todo.ping");
    assert_eq!(event.distinct_id, "alice");
    assert_eq!(event.group_id.as_deref(), Some("acme"));
    assert_eq!(event.org_id.as_deref(), Some("acme"));
    assert_eq!(event.source, AnalyticsSource::Command);
    assert_eq!(event.properties["outcome"], "ok");
    assert_eq!(event.properties["aggregate_type"], "todo");
    assert_eq!(event.properties["aggregate_id"], "t1");
    assert_eq!(event.properties["correlation_id"], "corr-1");
    assert!(event.properties["latency_ms"].as_u64().is_some());
    client.shutdown().await;
}

#[tokio::test]
async fn command_error_records_error_kind_and_still_returns_the_handler_error() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(sink.clone()),
    );
    let service = ping_service(client.clone());
    let error = dispatch(
        &service,
        &command_id(2),
        json!({ "id": "fail" }),
        session_alice(),
    )
    .await
    .expect_err("handler rejects");
    assert_eq!(error.code(), "REJECTED");
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].properties["outcome"], "error");
    assert_eq!(events[0].properties["error_kind"], "REJECTED");
    client.shutdown().await;
}

#[tokio::test]
async fn anonymous_session_uses_anonymous_distinct_id() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(sink.clone()),
    );
    // Direct capture: typed dispatch requires a session subject, so identity
    // fallback is asserted on the middleware rather than through the ledger.
    let middleware = AnalyticsCommandMiddleware::new(client.clone());
    let capture = middleware
        .begin(
            "todo.ping",
            &command_id(3),
            &json!({ "id": "t1" }),
            &Session::new(),
        )
        .expect("command is captured");
    capture.finish(&Err(crate::microsvc::CausalDispatchError::Unauthorized));
    client.flush().await;
    assert_eq!(sink.events()[0].distinct_id, "anonymous");
    client.shutdown().await;
}

#[tokio::test]
async fn payload_secrets_are_redacted_when_capture_payload_is_on() {
    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.capture_payload = true;
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let service = ping_service(client.clone());
    dispatch(
        &service,
        &command_id(4),
        json!({ "id": "t1", "password": "hunter2", "title": "ok" }),
        session_alice(),
    )
    .await
    .unwrap();
    client.flush().await;
    let payload = &sink.events()[0].properties["payload"];
    assert_eq!(payload["password"], "[redacted]");
    assert_eq!(payload["title"], "ok");
    client.shutdown().await;
}

#[tokio::test]
async fn excluded_commands_are_not_recorded() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .exclude_commands(["todo.ping"]),
        Arc::new(sink.clone()),
    );
    let service = ping_service(client.clone());
    dispatch(
        &service,
        &command_id(5),
        json!({ "id": "t1" }),
        session_alice(),
    )
    .await
    .unwrap();
    client.flush().await;
    assert!(sink.is_empty());
    client.shutdown().await;
}

#[tokio::test]
async fn include_list_skips_commands_that_are_not_named() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .include_commands(["other.command"]),
        Arc::new(sink.clone()),
    );
    let service = ping_service(client.clone());
    dispatch(
        &service,
        &command_id(6),
        json!({ "id": "t1" }),
        session_alice(),
    )
    .await
    .unwrap();
    client.flush().await;
    assert!(sink.is_empty());
    client.shutdown().await;
}

#[tokio::test]
async fn full_queue_drops_without_blocking_record() {
    let started = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let sink = GatedSink {
        started: Arc::clone(&started),
        release: Arc::clone(&release),
    };
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .max_queue_size(1)
            .flush_interval(Duration::from_secs(30)),
        Arc::new(sink),
    );
    let event = AnalyticsEvent {
        event_name: "command.todo.ping".into(),
        distinct_id: "alice".into(),
        group_id: None,
        org_id: None,
        timestamp: "2024-01-01T00:00:00.000Z".into(),
        properties: serde_json::Map::new(),
        source: AnalyticsSource::Command,
    };
    client.record(event.clone());
    started.notified().await;
    // Worker is blocked in the sink; fill the bounded channel, then overflow.
    client.record(event.clone());
    for _ in 0..8 {
        client.record(event.clone());
    }
    assert!(
        client.dropped() > 0,
        "overflow must drop rather than wait, dropped={}",
        client.dropped()
    );
    release.add_permits(8);
    client.shutdown().await;
}

#[tokio::test]
async fn sink_failure_does_not_fail_the_command() {
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(FailingSink),
    );
    let service = ping_service(client.clone());
    dispatch(
        &service,
        &command_id(7),
        json!({ "id": "t1" }),
        session_alice(),
    )
    .await
    .expect("command succeeds even when the sink is down");
    client.flush().await;
    assert!(client.failed() > 0);
    client.shutdown().await;
}

#[tokio::test]
async fn bus_forwarder_maps_domain_events_and_redacts_payload_fields() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(sink.clone()),
    );
    let forwarder = AnalyticsBusForwarder::new(
        client.clone(),
        vec![EventMapping::new("todo.created")
            .named("todo_created")
            .distinct_id_from("owner_id")
            .group_id_from("org_id")
            .properties(["title", "password"])],
    );
    assert!(forwarder.handles(MessageKind::Event, "todo.created"));
    assert!(!forwarder.handles(MessageKind::Event, "todo.deleted"));
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        serde_json::to_vec(&json!({
            "id": "t1",
            "owner_id": "bob",
            "org_id": "acme",
            "title": "milk",
            "password": "secret"
        }))
        .unwrap(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_name, "todo_created");
    assert_eq!(events[0].distinct_id, "bob");
    assert_eq!(events[0].org_id.as_deref(), Some("acme"));
    assert_eq!(events[0].source, AnalyticsSource::DomainEvent);
    assert_eq!(events[0].properties["title"], "milk");
    assert_eq!(events[0].properties["password"], "[redacted]");
    assert_eq!(events[0].properties["aggregate_id"], "t1");
    client.shutdown().await;
}

#[tokio::test]
async fn mapped_raw_event_properties_intersect_the_client_allowlist() {
    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.custom_property_allowlist = Some(vec!["status".into()]);
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let forwarder = AnalyticsBusForwarder::new(
        client.clone(),
        vec![EventMapping::new("todo.created").properties(["title", "password", "status"])],
    );
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        serde_json::to_vec(&json!({
            "id": "t1",
            "title": "milk",
            "password": "secret",
            "status": "open"
        }))
        .unwrap(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].properties["status"], "open");
    assert!(events[0].properties.get("title").is_none());
    assert!(events[0].properties.get("password").is_none());
    client.shutdown().await;
}

#[tokio::test]
async fn mapping_without_properties_copies_the_client_allowlist() {
    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.custom_property_allowlist = Some(vec!["title".into()]);
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let forwarder =
        AnalyticsBusForwarder::new(client.clone(), vec![EventMapping::new("todo.created")]);
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        serde_json::to_vec(&json!({
            "id": "t1",
            "title": "milk",
            "password": "secret"
        }))
        .unwrap(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].properties["title"], "milk");
    assert!(events[0].properties.get("password").is_none());
    client.shutdown().await;
}

#[tokio::test]
async fn mapping_without_properties_or_allowlist_copies_no_custom_fields() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(sink.clone()),
    );
    let forwarder =
        AnalyticsBusForwarder::new(client.clone(), vec![EventMapping::new("todo.created")]);
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        serde_json::to_vec(&json!({ "id": "t1", "title": "milk" })).unwrap(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1);
    assert!(events[0].properties.get("title").is_none());
    client.shutdown().await;
}

#[tokio::test]
async fn excluded_domain_events_are_not_forwarded() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .exclude_events(["todo.created"]),
        Arc::new(sink.clone()),
    );
    let forwarder =
        AnalyticsBusForwarder::new(client.clone(), vec![EventMapping::new("todo.created")]);
    assert!(!forwarder.handles(MessageKind::Event, "todo.created"));
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        br#"{"id":"t1"}"#.to_vec(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    assert!(sink.is_empty());
    client.shutdown().await;
}

#[tokio::test]
async fn posthog_and_webhook_sinks_post_serialized_batches() {
    use axum::extract::State;
    use axum::http::HeaderMap;
    use axum::routing::post;
    use axum::{Json, Router};
    use tokio::sync::Mutex;

    #[derive(Clone, Default)]
    struct Captured {
        body: Arc<Mutex<Option<serde_json::Value>>>,
        authorization: Arc<Mutex<Option<String>>>,
    }

    async fn capture(
        State(state): State<Captured>,
        headers: HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> &'static str {
        *state.body.lock().await = Some(body);
        *state.authorization.lock().await = headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        "ok"
    }

    let posthog_state = Captured::default();
    let webhook_state = Captured::default();
    let app = Router::new()
        .route("/batch/", post(capture))
        .with_state(posthog_state.clone())
        .merge(
            Router::new()
                .route("/hook", post(capture))
                .with_state(webhook_state.clone()),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let event = AnalyticsEvent {
        event_name: "command.todo.ping".into(),
        distinct_id: "alice".into(),
        group_id: Some("acme".into()),
        org_id: Some("acme".into()),
        timestamp: "2024-01-01T00:00:00.000Z".into(),
        properties: {
            let mut properties = serde_json::Map::new();
            properties.insert("outcome".into(), json!("ok"));
            properties
        },
        source: AnalyticsSource::Command,
    };

    let posthog = PostHogSink::new(format!("http://{addr}"), "phc_test");
    posthog
        .send_batch(std::slice::from_ref(&event))
        .await
        .unwrap();
    let body = posthog_state.body.lock().await.clone().unwrap();
    assert_eq!(body["api_key"], "phc_test");
    assert_eq!(body["batch"][0]["event"], "command.todo.ping");
    assert_eq!(body["batch"][0]["distinct_id"], "alice");

    let webhook = WebhookAnalyticsSink::new(format!("http://{addr}/hook")).with_bearer("tok");
    webhook.send_batch(&[event]).await.unwrap();
    let body = webhook_state.body.lock().await.clone().unwrap();
    assert_eq!(body["batch"][0]["event_name"], "command.todo.ping");
    assert_eq!(
        webhook_state.authorization.lock().await.as_deref(),
        Some("Bearer tok")
    );
}

#[tokio::test]
async fn last_client_drop_flushes_buffered_events() {
    let sink = NotifyingSink::new();
    {
        let client = AnalyticsClient::start(
            AnalyticsConfig::default()
                .batch_size(10)
                .flush_interval(Duration::from_secs(30)),
            Arc::new(sink.clone()),
        );
        client.record(AnalyticsEvent {
            event_name: "command.todo.ping".into(),
            distinct_id: "alice".into(),
            group_id: None,
            org_id: None,
            timestamp: "2024-01-01T00:00:00.000Z".into(),
            properties: serde_json::Map::new(),
            source: AnalyticsSource::Command,
        });
    }
    sink.wait_for_events().await;
    assert_eq!(sink.events().len(), 1);
}

#[test]
fn empty_forwarder_mappings_are_rejected() {
    let client = AnalyticsClient::start(
        AnalyticsConfig::default(),
        Arc::new(InMemoryAnalyticsSink::new()),
    );
    match AnalyticsBusForwarder::try_new(client, Vec::new()) {
        Ok(_) => panic!("empty mappings must be rejected"),
        Err(error) => assert!(
            error.to_string().contains("at least one event mapping"),
            "{error}"
        ),
    }
}

#[test]
fn prefix_include_filters_subscription_to_concrete_mapping_names() {
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().include_events(["todo.*"]),
        Arc::new(InMemoryAnalyticsSink::new()),
    );
    let forwarder = AnalyticsBusForwarder::new(
        client,
        vec![
            EventMapping::new("todo.created"),
            EventMapping::new("order.created"),
        ],
    );
    assert_eq!(
        forwarder.subscription_plan().events,
        vec!["todo.created".to_string()]
    );
}

#[tokio::test]
async fn in_memory_bus_subscribe_delivers_mapped_events() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default()
            .batch_size(1)
            .include_events(["todo.*"]),
        Arc::new(sink.clone()),
    );
    let bus = InMemoryBus::new();
    bus.publish("todo.created", br#"{"id":"t1","title":"milk"}"#.to_vec())
        .await
        .unwrap();
    bus.publish("order.created", br#"{"id":"o1"}"#.to_vec())
        .await
        .unwrap();
    let forwarder = Arc::new(AnalyticsBusForwarder::new(
        client.clone(),
        vec![
            EventMapping::new("todo.created").properties(["title"]),
            EventMapping::new("order.created"),
        ],
    ));
    bus.subscribe(forwarder, RunOptions::until_idle())
        .await
        .unwrap();
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 1, "prefix filter keeps only todo.created");
    assert_eq!(events[0].event_name, "todo.created");
    assert_eq!(events[0].properties["title"], "milk");
    client.shutdown().await;
}

#[tokio::test]
async fn reserved_custom_properties_do_not_overwrite_framework_fields() {
    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.custom_property_allowlist = Some(vec![
        "title".into(),
        "outcome".into(),
        "command_id".into(),
        "latency_ms".into(),
    ]);
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let service = ping_service(client.clone());
    dispatch(
        &service,
        &command_id(8),
        json!({
            "id": "t1",
            "title": "hello",
            "outcome": "spoofed",
            "command_id": "spoofed",
            "latency_ms": 99999
        }),
        session_alice(),
    )
    .await
    .unwrap();
    client.flush().await;
    let properties = &sink.events()[0].properties;
    assert_eq!(properties["title"], "hello");
    assert_eq!(properties["outcome"], "ok");
    assert_eq!(properties["command_id"], command_id(8));
    assert_ne!(properties["latency_ms"], 99999);
    client.shutdown().await;
}

#[tokio::test]
async fn reserved_mapping_properties_do_not_overwrite_forwarder_fields() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(sink.clone()),
    );
    let forwarder = AnalyticsBusForwarder::new(
        client.clone(),
        vec![EventMapping::new("todo.created").properties(["title", "outcome", "source"])],
    );
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        serde_json::to_vec(&json!({
            "id": "t1",
            "title": "milk",
            "outcome": "spoofed",
            "source": "spoofed"
        }))
        .unwrap(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    let properties = &sink.events()[0].properties;
    assert_eq!(properties["title"], "milk");
    assert_eq!(properties["outcome"], "ok");
    assert_eq!(properties["source"], "domain_event");
    client.shutdown().await;
}

#[tokio::test]
async fn command_receipt_replay_is_marked_and_keeps_the_command_id_key() {
    let sink = InMemoryAnalyticsSink::new();
    let client = AnalyticsClient::start(
        AnalyticsConfig::default().batch_size(1),
        Arc::new(sink.clone()),
    );
    let service = ping_service(client.clone());
    let id = command_id(9);
    dispatch(&service, &id, json!({ "id": "t1" }), session_alice())
        .await
        .unwrap();
    dispatch(&service, &id, json!({ "id": "t1" }), session_alice())
        .await
        .unwrap();
    client.flush().await;
    let events = sink.events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].properties["replayed"], false);
    assert_eq!(events[1].properties["replayed"], true);
    assert_eq!(events[0].properties["idempotency_key"], id);
    assert_eq!(events[1].properties["idempotency_key"], id);
    client.shutdown().await;
}

#[tokio::test]
async fn occurrence_envelope_maps_decoded_body_and_redacts_nested_secrets() {
    use crate::outbox_worker::OutboxStore;

    #[derive(
        Clone, Debug, PartialEq, Eq, Serialize, Deserialize, crate::domain_event::DomainState,
    )]
    #[domain_state(version = 1)]
    struct SecretTodoState {
        id: String,
        title: String,
        password: String,
    }

    #[derive(Default, crate::Snapshot)]
    struct SecretTodo {
        entity: crate::Entity,
        title: String,
        password: String,
    }

    impl From<&SecretTodo> for SecretTodoState {
        fn from(todo: &SecretTodo) -> Self {
            Self {
                id: todo.entity.id().to_string(),
                title: todo.title.clone(),
                password: todo.password.clone(),
            }
        }
    }

    #[crate::sourced(
        entity,
        aggregate_type = "secret_todo",
        domain_state = SecretTodoState
    )]
    impl SecretTodo {
        #[event("secret_todo.created", version = 1, domain)]
        fn create(&mut self, id: String, title: String, password: String) {
            self.entity.set_id(id);
            self.title = title;
            self.password = password;
        }
    }

    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.capture_payload = true;
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let repo = InMemoryRepository::new();
    let service = Service::new().named("analytics-occurrence").routes(
        Routes::new()
            .with_repo(repo.clone().aggregate::<SecretTodo>())
            .typed_command(
                typed_command::<CreateSecret, Succeeded<PingOutput>>("secret_todo.create")
                    .roles(["user"]),
            )
            .handle(
                |context: &CausalCommandContext<'_, SecretTodo>, input: CreateSecret| {
                    let result = (|| {
                        let mut todo = context.create();
                        todo.create(input.id.clone(), input.title, input.password)?;
                        context
                            .publish_events()
                            .commit(todo)?
                            .succeeded(PingOutput { id: input.id })
                    })();
                    async move { result }
                },
            ),
    );
    service
        .dispatch_causal(
            "secret_todo.create",
            &command_id(10),
            json!({ "id": "t1", "title": "milk", "password": "hunter2" }),
            session_alice(),
            principal(),
        )
        .await
        .unwrap();
    let pending = repo.outbox_store().pending(10).await.unwrap();
    assert_eq!(pending.len(), 1);
    let occurrence = pending[0].domain_event_occurrence().unwrap();

    let bus = InMemoryBus::new();
    bus.publish_message(
        Message::new(
            occurrence.descriptor().name.to_string(),
            MessageKind::Event,
            pending[0].payload.clone(),
        )
        .with_id(occurrence.id().to_string()),
    )
    .await
    .unwrap();
    let forwarder = Arc::new(AnalyticsBusForwarder::new(
        client.clone(),
        vec![EventMapping::new("secret_todo.created").properties(["title", "password"])],
    ));
    bus.subscribe(forwarder, RunOptions::until_idle())
        .await
        .unwrap();
    client.flush().await;
    let events: Vec<_> = sink
        .events()
        .into_iter()
        .filter(|event| event.source == AnalyticsSource::DomainEvent)
        .collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].properties["title"], "milk");
    assert_eq!(events[0].properties["password"], "[redacted]");
    assert_eq!(events[0].properties["payload"]["password"], "[redacted]");
    assert_eq!(events[0].properties["payload"]["title"], "milk");
    assert_eq!(events[0].properties["occurrence_id"], occurrence.id());
    assert_eq!(events[0].properties["idempotency_key"], occurrence.id());
    assert_eq!(events[0].properties["aggregate_id"], "t1");
    assert_eq!(events[0].properties["aggregate_type"], "secret_todo");
    assert!(
        !events[0].to_json().to_string().contains("hunter2"),
        "secret must not reach the sink: {}",
        events[0].to_json()
    );
    client.shutdown().await;
}

#[tokio::test]
async fn occurrence_mapping_properties_intersect_the_client_allowlist() {
    use crate::outbox_worker::OutboxStore;

    #[derive(
        Clone, Debug, PartialEq, Eq, Serialize, Deserialize, crate::domain_event::DomainState,
    )]
    #[domain_state(version = 1)]
    struct AllowlistTodoState {
        id: String,
        title: String,
        password: String,
        status: String,
    }

    #[derive(Default, crate::Snapshot)]
    struct AllowlistTodo {
        entity: crate::Entity,
        title: String,
        password: String,
        status: String,
    }

    impl From<&AllowlistTodo> for AllowlistTodoState {
        fn from(todo: &AllowlistTodo) -> Self {
            Self {
                id: todo.entity.id().to_string(),
                title: todo.title.clone(),
                password: todo.password.clone(),
                status: todo.status.clone(),
            }
        }
    }

    #[crate::sourced(
        entity,
        aggregate_type = "allowlist_todo",
        domain_state = AllowlistTodoState
    )]
    impl AllowlistTodo {
        #[event("allowlist_todo.created", version = 1, domain)]
        fn create(&mut self, id: String, title: String, password: String, status: String) {
            self.entity.set_id(id);
            self.title = title;
            self.password = password;
            self.status = status;
        }
    }

    #[derive(Deserialize, crate::command::CommandInput)]
    struct CreateAllowlistTodo {
        id: String,
        title: String,
        password: String,
        status: String,
    }

    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.custom_property_allowlist = Some(vec!["status".into()]);
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let repo = InMemoryRepository::new();
    let service = Service::new().named("analytics-allowlist").routes(
        Routes::new()
            .with_repo(repo.clone().aggregate::<AllowlistTodo>())
            .typed_command(
                typed_command::<CreateAllowlistTodo, Succeeded<PingOutput>>(
                    "allowlist_todo.create",
                )
                .roles(["user"]),
            )
            .handle(
                |context: &CausalCommandContext<'_, AllowlistTodo>, input: CreateAllowlistTodo| {
                    let result = (|| {
                        let mut todo = context.create();
                        todo.create(input.id.clone(), input.title, input.password, input.status)?;
                        context
                            .publish_events()
                            .commit(todo)?
                            .succeeded(PingOutput { id: input.id })
                    })();
                    async move { result }
                },
            ),
    );
    service
        .dispatch_causal(
            "allowlist_todo.create",
            &command_id(11),
            json!({
                "id": "t1",
                "title": "milk",
                "password": "hunter2",
                "status": "open"
            }),
            session_alice(),
            principal(),
        )
        .await
        .unwrap();
    let pending = repo.outbox_store().pending(10).await.unwrap();
    assert_eq!(pending.len(), 1);
    let occurrence = pending[0].domain_event_occurrence().unwrap();

    let bus = InMemoryBus::new();
    bus.publish_message(
        Message::new(
            occurrence.descriptor().name.to_string(),
            MessageKind::Event,
            pending[0].payload.clone(),
        )
        .with_id(occurrence.id().to_string()),
    )
    .await
    .unwrap();
    let forwarder = Arc::new(AnalyticsBusForwarder::new(
        client.clone(),
        vec![
            EventMapping::new("allowlist_todo.created").properties(["title", "password", "status"])
        ],
    ));
    bus.subscribe(forwarder, RunOptions::until_idle())
        .await
        .unwrap();
    client.flush().await;
    let events: Vec<_> = sink
        .events()
        .into_iter()
        .filter(|event| event.source == AnalyticsSource::DomainEvent)
        .collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].properties["status"], "open");
    assert!(events[0].properties.get("title").is_none());
    assert!(events[0].properties.get("password").is_none());
    assert!(
        !events[0].to_json().to_string().contains("hunter2"),
        "secret must not reach the sink: {}",
        events[0].to_json()
    );
    client.shutdown().await;
}

#[tokio::test]
async fn invalid_occurrence_envelope_is_not_forwarded() {
    let sink = InMemoryAnalyticsSink::new();
    let mut config = AnalyticsConfig::default().batch_size(1);
    config.capture_payload = true;
    let client = AnalyticsClient::start(config, Arc::new(sink.clone()));
    let forwarder =
        AnalyticsBusForwarder::new(client.clone(), vec![EventMapping::new("todo.created")]);
    let message = Message::new(
        "todo.created",
        MessageKind::Event,
        br#"{"occurrence_version":1,"body":"c2VjcmV0","password":"hunter2"}"#.to_vec(),
    );
    forwarder.dispatch(&message).await.unwrap();
    client.flush().await;
    assert!(sink.is_empty());
    client.shutdown().await;
}
