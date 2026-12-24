//! Application analytics on the running e2e-ui service.
//!
//! The host mounts a local recording sink. These cases use the same wiring:
//! authenticated command, command-id replay, denied request, duplicate domain
//! occurrence, exact allowlisted keys, and a failed sink that must not fail
//! the command, the projection, or a later read.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use distributed::analytics::{AnalyticsEvent, AnalyticsSink, AnalyticsSinkError, AnalyticsSource};
use distributed::bus::{
    Bus, BusConsumer, InMemoryBus, Message, MessageKind, MessageRouter, RunOptions,
    SubscriptionPlan,
};
use distributed::microsvc::{serve, SqlStores, SqliteStores};
use e2e_service::analytics::{
    app_config, spawn_forwarder, start, start_with, CUSTOM_PROPERTY_ALLOWLIST,
};
use e2e_service::{build_graphql_engine, build_service, read_models};
use e2e_suite::{
    graphql, graphql_raw, new_command_id, offline_oidc_identity, todos_complete, wait_ready,
};

const TITLE: &str = "allowlist-secret-title";

const COMMAND_FRAMEWORK_KEYS: &[&str] = &[
    "aggregate_type",
    "aggregate_id",
    "outcome",
    "error_kind",
    "latency_ms",
    "command",
    "command_id",
    "idempotency_key",
    "replayed",
    "source",
    "correlation_id",
];

const EVENT_FRAMEWORK_KEYS: &[&str] = &[
    "aggregate_type",
    "aggregate_id",
    "outcome",
    "source",
    "domain_event",
    "message_id",
    "occurrence_id",
    "idempotency_key",
    "correlation_id",
];

struct App {
    base: String,
    analytics: e2e_service::analytics::LocalAnalytics,
    bus: InMemoryBus,
    captured: Arc<Mutex<Option<Message>>>,
}

struct CaptureCreated(Arc<Mutex<Option<Message>>>);

impl MessageRouter for CaptureCreated {
    fn handles(&self, kind: MessageKind, name: &str) -> bool {
        kind == MessageKind::Event && name == "todo.created"
    }

    fn subscription_plan(&self) -> SubscriptionPlan {
        SubscriptionPlan {
            commands: Vec::new(),
            events: vec!["todo.created".into()],
        }
    }

    async fn dispatch(&self, message: &Message) -> Result<(), distributed::bus::TransportError> {
        *self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(message.clone());
        Ok(())
    }
}

struct FailingSink;

#[async_trait]
impl AnalyticsSink for FailingSink {
    async fn send_batch(&self, _events: &[AnalyticsEvent]) -> Result<(), AnalyticsSinkError> {
        Err(AnalyticsSinkError::new("analytics sink unavailable"))
    }
}

async fn boot(
    analytics_client: distributed::analytics::AnalyticsClient,
) -> (String, InMemoryBus, Arc<Mutex<Option<Message>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let bind = addr.to_string();
    let base = format!("http://{bind}");

    let stores = SqliteStores::connect("sqlite::memory:")
        .await
        .expect("stores");
    stores
        .bootstrap_read_models(read_models().catalog())
        .await
        .expect("bootstrap");
    let bus = InMemoryBus::new();
    spawn_forwarder(bus.clone(), analytics_client.clone());

    let captured = Arc::new(Mutex::new(None));
    let capture = Arc::new(CaptureCreated(Arc::clone(&captured)));
    let capture_bus = bus.clone();
    tokio::spawn(async move {
        let _ = capture_bus.subscribe(capture, RunOptions::default()).await;
    });

    let change_rx = stores.read_model_changes();
    let service = build_service(&stores)
        .with_bus(bus.clone())
        .with_analytics(analytics_client);
    let gql = build_graphql_engine(
        stores.graphql_pool(),
        &service,
        offline_oidc_identity(),
        Some(change_rx),
    )
    .expect("gql");
    let service = Arc::new(service.try_with_graphql(gql).expect("bind gql"));

    let consumer_stores = stores.clone();
    let bus_c = bus.clone();
    tokio::spawn(async move {
        loop {
            let service = build_service(&consumer_stores).with_bus(bus_c.clone());
            if service.run(RunOptions::until_idle()).await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });

    let svc = Arc::clone(&service);
    let bind_c = bind.clone();
    tokio::spawn(async move {
        let _ = serve(svc, &bind_c).await;
    });
    assert!(
        wait_ready(&base, Duration::from_secs(10)).await,
        "in-process todo service not ready at {base}"
    );
    (base, bus, captured)
}

async fn boot_recording() -> App {
    let analytics = start();
    let (base, bus, captured) = boot(analytics.client.clone()).await;
    App {
        base,
        analytics,
        bus,
        captured,
    }
}

async fn create_with_id(
    base: &str,
    command_id: &str,
    todo_id: &str,
    title: &str,
    user: &str,
) -> Result<serde_json::Value, String> {
    let doc = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{ todo_id: "{todo_id}", title: "{title}" }}) {{
            todo_id owner_id title status
          }}
        }}"#
    );
    e2e_suite::mutate(base, "todos_create", &doc, user, "user").await
}

async fn poll_todo(base: &str, user: &str, todo_id: &str) -> Option<serde_json::Value> {
    for _ in 0..100 {
        if let Ok(value) = graphql(
            base,
            "{ todos { todo_id owner_id title status } }",
            user,
            "user",
        )
        .await
        {
            if let Some(rows) = value["data"]["todos"].as_array() {
                if let Some(row) = rows.iter().find(|row| row["todo_id"] == todo_id) {
                    return Some(row.clone());
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    None
}

async fn wait_events(
    client: &distributed::analytics::AnalyticsClient,
    sink: &distributed::analytics::InMemoryAnalyticsSink,
    ready: impl Fn(&[AnalyticsEvent]) -> bool,
) -> Vec<AnalyticsEvent> {
    for _ in 0..100 {
        client.flush().await;
        let events = sink.events();
        if ready(&events) {
            return events;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    sink.events()
}

fn custom_keys(event: &AnalyticsEvent, framework: &[&str]) -> BTreeSet<String> {
    event
        .properties
        .keys()
        .filter(|key| !framework.iter().any(|known| known == key))
        .cloned()
        .collect()
}

fn command_events<'a>(events: &'a [AnalyticsEvent], command_id: &str) -> Vec<&'a AnalyticsEvent> {
    events
        .iter()
        .filter(|event| {
            event.source == AnalyticsSource::Command
                && event
                    .properties
                    .get("command_id")
                    .and_then(|value| value.as_str())
                    == Some(command_id)
        })
        .collect()
}

#[tokio::test]
async fn authenticated_replay_denial_and_duplicate_occurrence_keep_one_business_effect() {
    let app = boot_recording().await;
    let todo_id = format!("analytics-{}", uuid::Uuid::now_v7());
    let command_id = new_command_id();

    create_with_id(&app.base, &command_id, &todo_id, TITLE, "alice")
        .await
        .expect("authenticated todo.create");
    create_with_id(&app.base, &command_id, &todo_id, TITLE, "alice")
        .await
        .expect("replay of the same command id");

    let denied = todos_complete(&app.base, &todo_id, "bob", "user").await;
    assert!(denied.is_err(), "bob must not complete alice's todo");

    let row = poll_todo(&app.base, "alice", &todo_id)
        .await
        .expect("projected todo");
    assert_eq!(row["title"], TITLE);
    assert_eq!(row["status"], "open");
    assert_eq!(row["owner_id"], "alice");

    let events = wait_events(&app.analytics.client, &app.analytics.sink, |events| {
        command_events(events, &command_id).len() >= 2
            && events.iter().any(|event| {
                event.source == AnalyticsSource::DomainEvent
                    && event
                        .properties
                        .get("domain_event")
                        .and_then(|value| value.as_str())
                        == Some("todo.created")
            })
            && events.iter().any(|event| {
                event.source == AnalyticsSource::Command
                    && event
                        .properties
                        .get("command")
                        .and_then(|value| value.as_str())
                        == Some("todo.complete")
                    && event
                        .properties
                        .get("outcome")
                        .and_then(|value| value.as_str())
                        == Some("error")
            })
    })
    .await;

    let attempts = command_events(&events, &command_id);
    assert_eq!(attempts.len(), 2, "one execution and one receipt replay");
    assert_eq!(attempts[0].distinct_id, "alice");
    assert_eq!(attempts[0].properties["outcome"], "ok");
    assert_eq!(attempts[0].properties["replayed"], false);
    assert_eq!(attempts[1].properties["replayed"], true);
    assert_eq!(attempts[0].properties["idempotency_key"], command_id);
    assert_eq!(attempts[1].properties["idempotency_key"], command_id);
    assert!(custom_keys(attempts[0], COMMAND_FRAMEWORK_KEYS).is_empty());
    assert!(custom_keys(attempts[1], COMMAND_FRAMEWORK_KEYS).is_empty());

    let created: Vec<_> = events
        .iter()
        .filter(|event| {
            event.source == AnalyticsSource::DomainEvent
                && event
                    .properties
                    .get("domain_event")
                    .and_then(|value| value.as_str())
                    == Some("todo.created")
        })
        .collect();
    assert_eq!(created.len(), 1, "replay must not publish a second create");
    let occurrence_id = created[0].properties["occurrence_id"]
        .as_str()
        .expect("occurrence id")
        .to_string();
    assert_eq!(created[0].properties["idempotency_key"], occurrence_id);
    assert_eq!(created[0].properties["status"], "open");
    assert_eq!(
        custom_keys(created[0], EVENT_FRAMEWORK_KEYS),
        BTreeSet::from(["status".to_string()])
    );
    assert_eq!(CUSTOM_PROPERTY_ALLOWLIST, ["status"]);

    let original = app
        .captured
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .expect("captured todo.created occurrence");
    // The in-memory bus treats a repeated message id as the same log entry.
    // A broker redelivery is a second delivery of the same occurrence, so
    // publish that occurrence again under a new transport id.
    let redelivery = original.clone().with_id(format!(
        "{}-redelivery",
        original.id().unwrap_or("todo.created")
    ));
    app.bus
        .publish_message(redelivery)
        .await
        .expect("redeliver occurrence");

    let events = wait_events(&app.analytics.client, &app.analytics.sink, |events| {
        events
            .iter()
            .filter(|event| {
                event.source == AnalyticsSource::DomainEvent
                    && event
                        .properties
                        .get("occurrence_id")
                        .and_then(|value| value.as_str())
                        == Some(occurrence_id.as_str())
            })
            .count()
            >= 2
    })
    .await;
    let duplicates: Vec<_> = events
        .iter()
        .filter(|event| {
            event.source == AnalyticsSource::DomainEvent
                && event
                    .properties
                    .get("occurrence_id")
                    .and_then(|value| value.as_str())
                    == Some(occurrence_id.as_str())
        })
        .collect();
    assert_eq!(duplicates.len(), 2);
    assert_eq!(duplicates[0].properties["idempotency_key"], occurrence_id);
    assert_eq!(duplicates[1].properties["idempotency_key"], occurrence_id);

    let rows = graphql(
        &app.base,
        "{ todos { todo_id title status } }",
        "alice",
        "user",
    )
    .await
    .expect("reconnect read");
    let matches = rows["data"]["todos"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["todo_id"] == todo_id)
        .count();
    assert_eq!(
        matches, 1,
        "duplicate delivery must not create a second todo"
    );

    for event in &events {
        let json = event.to_json().to_string();
        assert!(
            !json.contains(TITLE),
            "excluded title reached the sink: {json}"
        );
        assert!(event.properties.get("title").is_none());
        assert!(event.properties.get("owner_id").is_none());
        assert!(event.properties.get("payload").is_none());
    }

    let unauthenticated = graphql_raw(
        &app.base,
        &format!(
            r#"mutation {{ todos_create(commandId: "{}", input: {{ todo_id: "nope", title: "{TITLE}" }}) {{ todo_id }} }}"#,
            new_command_id()
        ),
    )
    .await
    .expect("unauthenticated probe");
    assert!(
        unauthenticated.0 == 401
            || unauthenticated.0 == 400
            || unauthenticated
                .1
                .get("errors")
                .and_then(|errors| errors.as_array())
                .is_some_and(|errors| !errors.is_empty()),
        "unauthenticated create must be denied: {unauthenticated:?}"
    );

    app.analytics.client.shutdown().await;
}

#[tokio::test]
async fn failed_analytics_sink_still_commits_projects_and_reads_after_reconnect() {
    let client = start_with(app_config(), Arc::new(FailingSink));
    let (base, _bus, _captured) = boot(client.clone()).await;
    let todo_id = format!("analytics-fail-{}", uuid::Uuid::now_v7());
    let command_id = new_command_id();
    create_with_id(&base, &command_id, &todo_id, TITLE, "alice")
        .await
        .expect("command succeeds when the analytics sink fails");

    let row = poll_todo(&base, "alice", &todo_id)
        .await
        .expect("projection still lands");
    assert_eq!(row["status"], "open");
    assert_eq!(row["title"], TITLE);

    client.flush().await;
    assert!(
        client.failed() > 0,
        "failed sink must be counted, failed={}",
        client.failed()
    );

    let again = graphql(&base, "{ todos { todo_id title status } }", "alice", "user")
        .await
        .expect("read after reconnect");
    let found = again["data"]["todos"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["todo_id"] == todo_id && row["status"] == "open");
    assert!(found, "reconnect read still sees the projected todo");
    client.shutdown().await;
}
