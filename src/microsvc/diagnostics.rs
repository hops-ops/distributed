//! Bounded diagnostics for a single service on an explicitly private router.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::http::{header::CACHE_CONTROL, HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::{Json, Router};
use serde_json::{json, Value};

use super::Service;
use crate::failure::Failure;
use crate::outbox_worker::{OutboxBacklogStats, OutboxStore};

const HISTORY: usize = 16;
const NAMES: usize = 32;
const MAX_NAME_BYTES: usize = 96;
const TTL: Duration = Duration::from_secs(1);

#[derive(Default)]
struct History {
    records: VecDeque<(u64, Failure)>,
    evicted: u64,
}

#[derive(Default)]
pub(super) struct RecentFailures(Mutex<History>);

fn timestamp() -> u64 {
    crate::time::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl RecentFailures {
    pub(super) fn push(&self, failure: Failure) {
        let mut history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if history.records.len() == HISTORY {
            history.records.pop_front();
            history.evicted = history.evicted.saturating_add(1);
        }
        history.records.push_back((timestamp(), failure));
    }
    fn snapshot(&self) -> Value {
        let history = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let records = history
            .records
            .iter()
            .rev()
            .map(|(at, failure)| json!({"at_ms":at,"failure":failure}))
            .collect::<Vec<_>>();
        json!({"records":records,"evicted":history.evicted,"capacity":HISTORY})
    }
}

fn inventory(names: Vec<&str>) -> Value {
    let listed: Vec<_> = names
        .iter()
        .filter(|name| name.len() <= MAX_NAME_BYTES)
        .take(NAMES)
        .collect();
    json!({"names":listed,"omitted":names.len()-listed.len()})
}

type Backlog =
    dyn Fn() -> futures_util::future::BoxFuture<'static, Option<OutboxBacklogStats>> + Send + Sync;

/// Private diagnostics for one service instance. Constructing this value
/// enables retention of the last 16 classified service failures. No raw
/// error, message ID, payload, metadata or projection record is retained.
pub struct Diagnostics {
    service: Arc<Service>,
    backlog: Option<Box<Backlog>>,
    cache: tokio::sync::Mutex<Option<(Instant, Value)>>,
}

impl Diagnostics {
    /// Start collecting failures on this instance, even when another service
    /// in the same process has the same name.
    pub fn new(service: Arc<Service>) -> Self {
        service.recent_failures.get_or_init(Default::default);
        Self {
            service,
            backlog: None,
            cache: Default::default(),
        }
    }

    /// Include the pending count from this service's outbox store.
    pub fn with_outbox<S: OutboxStore + 'static>(mut self, store: S) -> Self {
        let store = Arc::new(store);
        self.backlog = Some(Box::new(move || {
            let store = Arc::clone(&store);
            Box::pin(async move { store.backlog_stats().await.ok() })
        }));
        self.cache = Default::default();
        self
    }

    /// Build a private, versioned snapshot. Concurrent requests share one
    /// refresh. A failed or slow store read leaves the snapshot partial.
    pub async fn snapshot(&self) -> Value {
        let mut cache = self.cache.lock().await;
        if let Some((at, body)) = &*cache {
            let age = at.elapsed();
            if age < TTL {
                let mut result = body.clone();
                result["age_ms"] = json!(age.as_millis() as u64);
                return result;
            }
        }
        let health = self.service.health().await;
        let pending = match &self.backlog {
            Some(read) => tokio::time::timeout(Duration::from_millis(500), read())
                .await
                .ok()
                .flatten()
                .map(|stats| stats.pending),
            None => None,
        };
        let stopped = health.stopped_projections.as_ref().map(Vec::len);
        let name = self.service.name();
        let body = json!({
            "schema_version":1, "generated_at_ms":timestamp(), "age_ms":0,
            "partial":stopped.is_none() || (self.backlog.is_some() && pending.is_none()),
            "service":{"name":name.filter(|n|n.len()<=MAX_NAME_BYTES),
                "name_omitted":name.is_some_and(|n|n.len()>MAX_NAME_BYTES),
                "commands":inventory(self.service.command_names()),"events":inventory(self.service.event_names())},
            "health":{"status":health.status(),"stopped_projections":stopped,
                "mutations_open":self.service.lifecycle().mutations_open()},
            "features":{"metrics":cfg!(feature="metrics"),"otel":cfg!(feature="otel"),"failure_logs":true},
            "outbox":{"configured":self.backlog.is_some(),"pending":pending},
            "recent_failures":self.service.recent_failures.get().map(RecentFailures::snapshot)
        });
        *cache = Some((Instant::now(), body.clone()));
        body
    }

    /// Serve only `GET /_distributed/diagnostics`. Supply an application
    /// authorization check and keep this router on a private listener.
    /// The check runs on every request, including cache hits.
    pub fn router(self, authorize: impl Fn(&HeaderMap) -> bool + Send + Sync + 'static) -> Router {
        let diagnostics = Arc::new(self);
        let authorize = Arc::new(authorize);
        Router::new().route(
            "/_distributed/diagnostics",
            axum::routing::get(move |headers: HeaderMap| {
                let allowed = authorize(&headers);
                let diagnostics = Arc::clone(&diagnostics);
                async move {
                    let response = if allowed {
                        Json(diagnostics.snapshot().await).into_response()
                    } else {
                        StatusCode::UNAUTHORIZED.into_response()
                    };
                    ([(CACHE_CONTROL, "no-store")], response)
                }
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::{Message, MessageKind};
    use tower::ServiceExt as _;

    #[tokio::test]
    async fn private_route_checks_access_before_serving_cached_data() {
        let service = Arc::new(Service::new().named("orders"));
        let request = || axum::http::Request::get("/_distributed/diagnostics");
        let empty = || axum::body::Body::empty();
        let ordinary = crate::microsvc::router(Arc::clone(&service));
        assert_eq!(
            ordinary
                .oneshot(request().body(empty()).unwrap())
                .await
                .unwrap()
                .status(),
            404
        );
        let app = Diagnostics::new(Arc::clone(&service))
            .with_outbox(crate::InMemoryRepository::new().outbox_store())
            .router(|h| h.get("authorization").is_some_and(|v| v == "test-only"));
        for authorized in [false, true, false] {
            let mut req = request();
            if authorized {
                req = req.header("authorization", "test-only");
            }
            let response = app
                .clone()
                .oneshot(req.body(empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.headers()["cache-control"], "no-store");
            if authorized {
                assert_eq!(response.status(), 200);
                let bytes = axum::body::to_bytes(response.into_body(), 65536)
                    .await
                    .unwrap();
                let body: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(body["outbox"]["pending"], 0);
                assert_eq!(body["health"]["status"], "ok");
                assert_eq!(body["partial"], false);
                assert!(!body.to_string().contains("test-only"));
            } else {
                assert_eq!(response.status(), 401);
            }
        }
    }

    #[tokio::test]
    async fn history_is_capped_and_isolated_even_for_same_named_services() {
        let service = Arc::new(Service::new().named("orders"));
        let first = Diagnostics::new(Arc::clone(&service));
        let second = Diagnostics::new(Arc::new(Service::new().named("orders")));
        let msg = Message::new("secret-name", MessageKind::Event, b"secret".to_vec())
            .with_metadata("authorization", "secret");
        for _ in 0..HISTORY + 2 {
            service.dispatch_message(&msg).await.unwrap_err();
        }
        let body = first.snapshot().await;
        assert_eq!(
            body["recent_failures"]["records"].as_array().unwrap().len(),
            HISTORY
        );
        assert_eq!(body["recent_failures"]["evicted"], 2);
        assert!(!body.to_string().contains("secret"));
        assert_eq!(
            second.snapshot().await["recent_failures"]["records"],
            json!([])
        );
        service.dispatch_message(&msg).await.unwrap_err();
        assert_eq!(first.snapshot().await["recent_failures"]["evicted"], 2);
        first.cache.lock().await.as_mut().unwrap().0 -= TTL;
        assert_eq!(first.snapshot().await["recent_failures"]["evicted"], 3);
    }

    #[tokio::test]
    async fn failed_backlog_read_is_partial_and_inventory_is_bounded() {
        let mut diagnostics = Diagnostics::new(Arc::new(Service::new()));
        diagnostics.backlog = Some(Box::new(|| Box::pin(async { None })));
        let body = diagnostics.snapshot().await;
        assert_eq!(body["partial"], true);
        assert!(body["outbox"]["pending"].is_null());
        let long = "x".repeat(MAX_NAME_BYTES + 1);
        let mut names = vec![long.as_str()];
        names.extend(vec!["cmd"; NAMES + 1]);
        let list = inventory(names);
        assert_eq!(list["omitted"], 2);
        assert!(!list.to_string().contains(&long));
    }
}
