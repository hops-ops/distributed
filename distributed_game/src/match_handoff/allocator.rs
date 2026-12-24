//! Pluggable match allocation: Agones, Fly Machines, local processes and an
//! in-memory allocator for tests.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::facts::BoxFuture;

use super::instance::{FleetTier, MatchId};

/// Annotation that keeps the full allocation attempt key on the provider object.
const ATTEMPT_ANNOTATION: &str = "distributed.game/attempt-id";
/// Annotation that keeps the raw match id when the label had to be rewritten.
const MATCH_ANNOTATION: &str = "distributed.game/match-id";

/// Label-safe lookup key for `attempt_id`. Kubernetes label values cannot
/// contain `:` and are capped at 63 characters, so the label is a hash and
/// the full attempt stays in [`ATTEMPT_ANNOTATION`].
fn attempt_label(attempt_id: &str) -> String {
    let digest = Sha256::digest(attempt_id.as_bytes());
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn is_k8s_label_value(raw: &str) -> bool {
    if raw.is_empty() || raw.len() > 63 {
        return false;
    }
    let bytes = raw.as_bytes();
    let alnum = |b: u8| b.is_ascii_alphanumeric();
    alnum(bytes[0])
        && alnum(bytes[bytes.len() - 1])
        && bytes
            .iter()
            .all(|b| alnum(*b) || matches!(*b, b'-' | b'_' | b'.'))
}

fn k8s_label_value(raw: &str) -> String {
    if is_k8s_label_value(raw) {
        raw.to_string()
    } else {
        attempt_label(raw)
    }
}

/// Serializes allocation of one attempt on this allocator instance.
#[derive(Clone, Debug, Default)]
struct AttemptLocks {
    gates: Arc<Mutex<HashMap<String, Arc<AttemptGate>>>>,
}

#[derive(Debug, Default)]
struct AttemptGate {
    held: AtomicBool,
    waiters: Mutex<Vec<std::task::Waker>>,
}

struct AttemptGuard {
    gate: Arc<AttemptGate>,
}

impl AttemptGuard {
    fn release_and_reclaim(mut self, locks: &AttemptLocks, attempt_id: &str) {
        self.gate.held.store(false, Ordering::SeqCst);
        let waiters = std::mem::take(&mut *self.gate.waiters.lock().expect("attempt waiters"));
        let idle = waiters.is_empty();
        for waiter in waiters {
            waiter.wake();
        }
        if idle {
            locks.reclaim(attempt_id, &self.gate);
        }
        self.gate = Arc::new(AttemptGate::default());
    }
}

impl Drop for AttemptGuard {
    fn drop(&mut self) {
        if self.gate.held.swap(false, Ordering::SeqCst) {
            let waiters = std::mem::take(&mut *self.gate.waiters.lock().expect("attempt waiters"));
            for waiter in waiters {
                waiter.wake();
            }
        }
    }
}

struct AttemptLock<'a> {
    locks: &'a AttemptLocks,
    attempt_id: String,
}

impl Future for AttemptLock<'_> {
    type Output = AttemptGuard;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let gate = {
            let mut gates = self.locks.gates.lock().expect("attempt locks");
            gates
                .entry(self.attempt_id.clone())
                .or_insert_with(|| Arc::new(AttemptGate::default()))
                .clone()
        };
        if gate
            .held
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return Poll::Ready(AttemptGuard { gate });
        }
        gate.waiters
            .lock()
            .expect("attempt waiters")
            .push(cx.waker().clone());
        if gate
            .held
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            Poll::Ready(AttemptGuard { gate })
        } else {
            Poll::Pending
        }
    }
}

impl AttemptLocks {
    fn acquire(&self, attempt_id: &str) -> AttemptLock<'_> {
        AttemptLock {
            locks: self,
            attempt_id: attempt_id.to_string(),
        }
    }

    fn reclaim(&self, attempt_id: &str, gate: &Arc<AttemptGate>) {
        let mut gates = self.gates.lock().expect("attempt locks");
        let Some(current) = gates.get(attempt_id) else {
            return;
        };
        if !Arc::ptr_eq(current, gate) {
            return;
        }
        let waiting = !gate.waiters.lock().expect("attempt waiters").is_empty();
        if gate.held.load(Ordering::SeqCst) || waiting {
            return;
        }
        // Map + this guard. A waiter clones the gate while holding the map
        // lock, so a count of 2 means nobody else can still be waiting.
        if Arc::strong_count(current) == 2 {
            gates.remove(attempt_id);
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.gates.lock().expect("attempt locks").len()
    }
}

/// Where a match server is reachable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocatedEndpoint {
    /// Provider allocation / machine / process id.
    pub allocation_id: String,
    /// Host name or IP.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Transport protocol (`udp`, `tcp`, `ws`).
    pub protocol: String,
    /// Region the server was allocated in.
    pub region: String,
    /// Fleet the server came from.
    pub fleet_tier: FleetTier,
}

/// Request to allocate one match server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocationRequest {
    /// Match being allocated.
    pub match_id: MatchId,
    /// Fleet tier.
    pub fleet_tier: FleetTier,
    /// Preferred region (empty = allocator default).
    pub region: String,
    /// Extra labels / metadata for the provider.
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// Idempotent attempt key (`{match_id}:{generation}`). Retries with the
    /// same key must return the same allocation.
    #[serde(default)]
    pub attempt_id: String,
}

/// Why allocation or release failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllocatorError(pub String);

impl fmt::Display for AllocatorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "match allocator: {}", self.0)
    }
}

impl std::error::Error for AllocatorError {}

/// Allocates and releases match servers.
pub trait MatchAllocator: Send + Sync + 'static {
    /// Allocate a server for `request`.
    fn allocate<'a>(
        &'a self,
        request: AllocationRequest,
    ) -> BoxFuture<'a, Result<AllocatedEndpoint, AllocatorError>>;

    /// Release a previous allocation.
    fn release<'a>(&'a self, allocation_id: &'a str) -> BoxFuture<'a, Result<(), AllocatorError>>;
}

/// Winner recorded for one allocation attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedWinner {
    /// Attempt this winner belongs to.
    pub attempt_id: String,
    /// Winning allocation.
    pub endpoint: AllocatedEndpoint,
    /// Version after the write that stored this winner. `0` means none.
    pub version: u64,
}

/// Durable winner of an allocation attempt.
///
/// [`claim`](Self::claim) is an expected-version write: the first writer
/// stores its endpoint, and a later writer with a stale version receives
/// the winner already stored. Allocators must claim before returning an
/// endpoint, and must reconcile duplicates against that winner.
pub trait AllocationWinnerStore: Send + Sync + 'static {
    /// Current winner and version for `attempt_id`. Version `0` means none.
    fn load<'a>(
        &'a self,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<(u64, Option<AllocatedEndpoint>), AllocatorError>>;

    /// Store `endpoint` when `expected_version` is still current.
    fn claim<'a>(
        &'a self,
        attempt_id: &'a str,
        endpoint: AllocatedEndpoint,
        expected_version: u64,
    ) -> BoxFuture<'a, Result<RecordedWinner, AllocatorError>>;
}

/// Process-local winner store. Share one instance across allocators that
/// must agree on the winner.
#[derive(Debug, Default)]
pub struct InMemoryWinnerStore {
    winners: Mutex<HashMap<String, RecordedWinner>>,
}

impl InMemoryWinnerStore {
    /// Empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl AllocationWinnerStore for InMemoryWinnerStore {
    fn load<'a>(
        &'a self,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<(u64, Option<AllocatedEndpoint>), AllocatorError>> {
        let winners = self.winners.lock().expect("winners");
        let found = winners.get(attempt_id).cloned();
        Box::pin(async move {
            Ok(match found {
                Some(winner) => (winner.version, Some(winner.endpoint)),
                None => (0, None),
            })
        })
    }

    fn claim<'a>(
        &'a self,
        attempt_id: &'a str,
        endpoint: AllocatedEndpoint,
        expected_version: u64,
    ) -> BoxFuture<'a, Result<RecordedWinner, AllocatorError>> {
        let mut winners = self.winners.lock().expect("winners");
        let winner = if let Some(existing) = winners.get(attempt_id) {
            existing.clone()
        } else if expected_version == 0 {
            let winner = RecordedWinner {
                attempt_id: attempt_id.to_string(),
                endpoint,
                version: 1,
            };
            winners.insert(attempt_id.to_string(), winner.clone());
            winner
        } else {
            return Box::pin(async {
                Err(AllocatorError(
                    "allocation winner version changed before the claim".into(),
                ))
            });
        };
        Box::pin(async move { Ok(winner) })
    }
}

async fn claim_winner(
    store: &dyn AllocationWinnerStore,
    attempt_id: &str,
    candidate: AllocatedEndpoint,
) -> Result<AllocatedEndpoint, AllocatorError> {
    if attempt_id.is_empty() {
        return Ok(candidate);
    }
    let (version, existing) = store.load(attempt_id).await?;
    if let Some(endpoint) = existing {
        return Ok(endpoint);
    }
    let claimed = store.claim(attempt_id, candidate, version).await?;
    Ok(claimed.endpoint)
}

/// JSON HTTP used by Agones and Fly adapters (injectable in tests).
pub trait JsonHttpClient: Send + Sync + 'static {
    /// POST JSON; returns status and parsed body (empty object if no body).
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        body: &'a Value,
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>>;

    /// GET JSON; returns status and parsed body (empty object if no body).
    fn get_json<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>>;

    /// DELETE; returns status.
    fn delete<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<u16, AllocatorError>>;
}

/// In-memory HTTP double: records calls and returns canned responses.
#[derive(Debug, Default)]
pub struct MemoryHttpClient {
    inner: Mutex<MemoryHttpState>,
}

#[derive(Debug, Default)]
struct MemoryHttpState {
    posts: Vec<(String, Value)>,
    gets: Vec<String>,
    deletes: Vec<String>,
    post_status: u16,
    post_body: Value,
    get_status: u16,
    get_body: Value,
    delete_status: u16,
}

impl MemoryHttpClient {
    /// Client that answers every POST with `status` / `body` and every
    /// DELETE with `delete_status`.
    pub fn new(post_status: u16, post_body: Value, delete_status: u16) -> Self {
        Self {
            inner: Mutex::new(MemoryHttpState {
                posts: Vec::new(),
                gets: Vec::new(),
                deletes: Vec::new(),
                post_status,
                post_body,
                get_status: 200,
                get_body: json!({ "items": [] }),
                delete_status,
            }),
        }
    }

    /// Recorded POST `(url, body)` pairs.
    pub fn posts(&self) -> Vec<(String, Value)> {
        self.inner.lock().expect("http").posts.clone()
    }

    /// Recorded DELETE urls.
    pub fn deletes(&self) -> Vec<String> {
        self.inner.lock().expect("http").deletes.clone()
    }

    /// Recorded GET urls.
    pub fn gets(&self) -> Vec<String> {
        self.inner.lock().expect("http").gets.clone()
    }
}

impl JsonHttpClient for MemoryHttpClient {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        _headers: &'a [(String, String)],
        body: &'a Value,
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
        let mut state = self.inner.lock().expect("http");
        state.posts.push((url.to_string(), body.clone()));
        let status = if state.post_status == 0 {
            200
        } else {
            state.post_status
        };
        let body = state.post_body.clone();
        Box::pin(async move { Ok((status, body)) })
    }

    fn get_json<'a>(
        &'a self,
        url: &'a str,
        _headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
        let mut state = self.inner.lock().expect("http");
        state.gets.push(url.to_string());
        let status = if state.get_status == 0 {
            200
        } else {
            state.get_status
        };
        let body = state.get_body.clone();
        Box::pin(async move { Ok((status, body)) })
    }

    fn delete<'a>(
        &'a self,
        url: &'a str,
        _headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<u16, AllocatorError>> {
        let mut state = self.inner.lock().expect("http");
        state.deletes.push(url.to_string());
        let status = if state.delete_status == 0 {
            200
        } else {
            state.delete_status
        };
        Box::pin(async move { Ok(status) })
    }
}

/// Native `reqwest` JSON client (`match-alloc` feature).
#[cfg(all(feature = "match-alloc", not(target_arch = "wasm32")))]
#[derive(Clone)]
pub struct ReqwestJsonClient {
    client: reqwest::Client,
}

#[cfg(all(feature = "match-alloc", not(target_arch = "wasm32")))]
impl Default for ReqwestJsonClient {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(feature = "match-alloc", not(target_arch = "wasm32")))]
impl ReqwestJsonClient {
    /// Client with redirects disabled.
    pub fn new() -> Self {
        Self {
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
        }
    }
}

#[cfg(all(feature = "match-alloc", not(target_arch = "wasm32")))]
impl JsonHttpClient for ReqwestJsonClient {
    fn post_json<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        body: &'a Value,
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
        Box::pin(async move {
            let mut request = self.client.post(url).json(body);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let response = request
                .send()
                .await
                .map_err(|e| AllocatorError(e.to_string()))?;
            let status = response.status().as_u16();
            let body = response.json::<Value>().await.unwrap_or(Value::Null);
            Ok((status, body))
        })
    }

    fn get_json<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
        Box::pin(async move {
            let mut request = self.client.get(url);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let response = request
                .send()
                .await
                .map_err(|e| AllocatorError(e.to_string()))?;
            let status = response.status().as_u16();
            let body = response.json::<Value>().await.unwrap_or(Value::Null);
            Ok((status, body))
        })
    }

    fn delete<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
    ) -> BoxFuture<'a, Result<u16, AllocatorError>> {
        Box::pin(async move {
            let mut request = self.client.delete(url);
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let response = request
                .send()
                .await
                .map_err(|e| AllocatorError(e.to_string()))?;
            Ok(response.status().as_u16())
        })
    }
}

/// Deterministic allocator: loopback endpoints, no I/O.
#[derive(Debug)]
pub struct InMemoryAllocator {
    region: String,
    next_port: AtomicU16,
    live: Mutex<HashMap<String, AllocatedEndpoint>>,
    by_attempt: Mutex<HashMap<String, String>>,
}

impl Default for InMemoryAllocator {
    fn default() -> Self {
        Self::new("local")
    }
}

impl InMemoryAllocator {
    /// Allocator that tags endpoints with `region`.
    pub fn new(region: impl Into<String>) -> Self {
        Self {
            region: region.into(),
            next_port: AtomicU16::new(30_000),
            live: Mutex::new(HashMap::new()),
            by_attempt: Mutex::new(HashMap::new()),
        }
    }

    /// Live allocations.
    pub fn live(&self) -> Vec<AllocatedEndpoint> {
        self.live.lock().expect("live").values().cloned().collect()
    }
}

impl MatchAllocator for InMemoryAllocator {
    fn allocate<'a>(
        &'a self,
        request: AllocationRequest,
    ) -> BoxFuture<'a, Result<AllocatedEndpoint, AllocatorError>> {
        // Hold the attempt map across lookup and insert so two concurrent
        // callers with the same attempt id cannot both miss and allocate.
        let mut attempts = self.by_attempt.lock().expect("attempts");
        if !request.attempt_id.is_empty() {
            if let Some(existing_id) = attempts.get(&request.attempt_id).cloned() {
                if let Some(endpoint) = self.live.lock().expect("live").get(&existing_id).cloned() {
                    return Box::pin(async move { Ok(endpoint) });
                }
            }
        }
        let port = self.next_port.fetch_add(1, Ordering::Relaxed);
        let region = if request.region.is_empty() {
            self.region.clone()
        } else {
            request.region.clone()
        };
        let endpoint = AllocatedEndpoint {
            allocation_id: format!("mem-{}-{port}", request.match_id),
            host: "127.0.0.1".into(),
            port,
            protocol: "udp".into(),
            region,
            fleet_tier: request.fleet_tier,
        };
        self.live
            .lock()
            .expect("live")
            .insert(endpoint.allocation_id.clone(), endpoint.clone());
        if !request.attempt_id.is_empty() {
            attempts.insert(request.attempt_id.clone(), endpoint.allocation_id.clone());
        }
        Box::pin(async move { Ok(endpoint) })
    }

    fn release<'a>(&'a self, allocation_id: &'a str) -> BoxFuture<'a, Result<(), AllocatorError>> {
        let mut attempts = self.by_attempt.lock().expect("attempts");
        let removed = self.live.lock().expect("live").remove(allocation_id);
        if removed.is_some() {
            attempts.retain(|_, id| id != allocation_id);
        }
        Box::pin(async move {
            match removed {
                Some(_) => Ok(()),
                None => Err(AllocatorError(format!(
                    "unknown allocation {allocation_id}"
                ))),
            }
        })
    }
}

/// Local loopback allocator for dev/CI. Optionally records a command line
/// per allocation; it does not require a real game binary.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub struct LocalProcessAllocator {
    inner: InMemoryAllocator,
    command: Option<String>,
    spawned: Mutex<HashMap<String, String>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Default for LocalProcessAllocator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl LocalProcessAllocator {
    /// Loopback allocator with no process spawn.
    pub fn new() -> Self {
        Self {
            inner: InMemoryAllocator::new("local"),
            command: None,
            spawned: Mutex::new(HashMap::new()),
        }
    }

    /// Record `command` (for example a game-server binary) against each
    /// allocation. The process is not spawned here: CI stays hermetic, and
    /// a driver can read [`Self::command_for`] to launch it.
    pub fn with_command(command: impl Into<String>) -> Self {
        Self {
            inner: InMemoryAllocator::new("local"),
            command: Some(command.into()),
            spawned: Mutex::new(HashMap::new()),
        }
    }

    /// Command recorded for `allocation_id`, if any.
    pub fn command_for(&self, allocation_id: &str) -> Option<String> {
        self.spawned
            .lock()
            .expect("spawned")
            .get(allocation_id)
            .cloned()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl MatchAllocator for LocalProcessAllocator {
    fn allocate<'a>(
        &'a self,
        request: AllocationRequest,
    ) -> BoxFuture<'a, Result<AllocatedEndpoint, AllocatorError>> {
        Box::pin(async move {
            let endpoint = self.inner.allocate(request).await?;
            if let Some(command) = &self.command {
                self.spawned.lock().expect("spawned").insert(
                    endpoint.allocation_id.clone(),
                    format!("{command} --port {}", endpoint.port),
                );
            }
            Ok(endpoint)
        })
    }

    fn release<'a>(&'a self, allocation_id: &'a str) -> BoxFuture<'a, Result<(), AllocatorError>> {
        self.spawned.lock().expect("spawned").remove(allocation_id);
        self.inner.release(allocation_id)
    }
}

/// Agones allocation settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgonesConfig {
    /// Kubernetes / Agones allocation API root (no trailing slash).
    pub endpoint: String,
    /// Namespace of the `GameServerAllocation`.
    pub namespace: String,
    /// Default region label written onto the allocation.
    pub region: String,
    /// Optional bearer token.
    pub auth_token: Option<String>,
    /// Label selector for [`FleetTier::SpotStandard`].
    pub spot_selector: BTreeMap<String, String>,
    /// Label selector for [`FleetTier::OnDemandRanked`].
    pub ranked_selector: BTreeMap<String, String>,
}

impl AgonesConfig {
    /// Defaults: fleet labels `agones.dev/fleet` = `spot-standard` /
    /// `on-demand-ranked`, region label `region`.
    pub fn new(
        endpoint: impl Into<String>,
        namespace: impl Into<String>,
        region: impl Into<String>,
    ) -> Self {
        let mut spot = BTreeMap::new();
        spot.insert("agones.dev/fleet".into(), "spot-standard".into());
        let mut ranked = BTreeMap::new();
        ranked.insert("agones.dev/fleet".into(), "on-demand-ranked".into());
        Self {
            endpoint: endpoint.into().trim_end_matches('/').to_string(),
            namespace: namespace.into(),
            region: region.into(),
            auth_token: None,
            spot_selector: spot,
            ranked_selector: ranked,
        }
    }

    /// Attach a bearer token.
    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        self.auth_token = Some(token.into());
        self
    }

    /// URL of the namespaced allocation collection.
    pub fn allocation_url(&self) -> String {
        format!(
            "{}/apis/allocation.agones.dev/v1/namespaces/{}/gameserverallocations",
            self.endpoint, self.namespace
        )
    }

    fn selector(&self, tier: FleetTier) -> &BTreeMap<String, String> {
        match tier {
            FleetTier::SpotStandard => &self.spot_selector,
            FleetTier::OnDemandRanked => &self.ranked_selector,
        }
    }
}

/// Builds and parses Agones `GameServerAllocation` (`allocation.agones.dev/v1`).
#[derive(Clone)]
pub struct AgonesAllocator<C> {
    config: AgonesConfig,
    client: C,
    attempt_locks: AttemptLocks,
    winners: Arc<dyn AllocationWinnerStore>,
}

impl<C> AgonesAllocator<C> {
    /// Allocator with `config` and HTTP `client`.
    pub fn new(config: AgonesConfig, client: C) -> Self {
        Self {
            config,
            client,
            attempt_locks: AttemptLocks::default(),
            winners: Arc::new(InMemoryWinnerStore::new()),
        }
    }

    /// Use a shared winner store so replicas agree on the recorded server.
    pub fn with_winner_store(mut self, winners: Arc<dyn AllocationWinnerStore>) -> Self {
        self.winners = winners;
        self
    }

    /// Config.
    pub fn config(&self) -> &AgonesConfig {
        &self.config
    }

    /// `GameServerAllocation` body for `request`.
    pub fn allocation_body(&self, request: &AllocationRequest) -> Value {
        let mut match_labels = self.config.selector(request.fleet_tier).clone();
        let region = if request.region.is_empty() {
            self.config.region.clone()
        } else {
            request.region.clone()
        };
        if !region.is_empty() {
            match_labels
                .entry("region".into())
                .or_insert_with(|| region.clone());
        }
        let mut labels = BTreeMap::new();
        for (key, value) in &request.labels {
            labels.insert(key.clone(), k8s_label_value(value));
        }
        let match_id = request.match_id.to_string();
        labels.insert("match-id".into(), k8s_label_value(&match_id));
        labels.insert(
            "fleet-tier".into(),
            k8s_label_value(request.fleet_tier.as_str()),
        );
        let mut annotations: BTreeMap<String, String> = BTreeMap::new();
        if labels.get("match-id") != Some(&match_id) {
            annotations.insert(MATCH_ANNOTATION.into(), match_id);
        }
        if !request.attempt_id.is_empty() {
            labels.insert("attempt-id".into(), attempt_label(&request.attempt_id));
            annotations.insert(ATTEMPT_ANNOTATION.into(), request.attempt_id.clone());
        }
        json!({
            "apiVersion": "allocation.agones.dev/v1",
            "kind": "GameServerAllocation",
            "metadata": {
                "namespace": self.config.namespace,
            },
            "spec": {
                "selectors": [{ "matchLabels": match_labels }],
                "metadata": { "labels": labels, "annotations": annotations },
            }
        })
    }

    /// URL listing GameServers already stamped with this attempt.
    pub fn gameserver_list_url(&self, attempt_id: &str) -> String {
        format!(
            "{}/apis/agones.dev/v1/namespaces/{}/gameservers?labelSelector=attempt-id%3D{}",
            self.config.endpoint,
            self.config.namespace,
            attempt_label(attempt_id)
        )
    }

    /// Parse an allocated `GameServerAllocation` response.
    pub fn parse_allocation(
        &self,
        request: &AllocationRequest,
        body: &Value,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let status = body
            .get("status")
            .ok_or_else(|| AllocatorError("agones response missing status".into()))?;
        let state = status.get("state").and_then(Value::as_str).unwrap_or("");
        if state != "Allocated" {
            return Err(AllocatorError(format!(
                "agones allocation state {state:?}, expected Allocated"
            )));
        }
        let host = status
            .get("address")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AllocatorError("agones allocation missing address".into()))?;
        let port = status
            .get("ports")
            .and_then(Value::as_array)
            .and_then(|ports| ports.first())
            .and_then(|p| p.get("port"))
            .and_then(Value::as_u64)
            .ok_or_else(|| AllocatorError("agones allocation missing port".into()))?;
        if port > u16::MAX as u64 {
            return Err(AllocatorError("agones port out of range".into()));
        }
        let allocation_id = status
            .get("gameServerName")
            .and_then(Value::as_str)
            .or_else(|| {
                body.get("metadata")
                    .and_then(|m| m.get("name"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AllocatorError("agones allocation missing gameServerName".into()))?;
        let region = if request.region.is_empty() {
            self.config.region.clone()
        } else {
            request.region.clone()
        };
        Ok(AllocatedEndpoint {
            allocation_id: allocation_id.to_string(),
            host: host.to_string(),
            port: port as u16,
            protocol: "udp".into(),
            region,
            fleet_tier: request.fleet_tier,
        })
    }

    fn parse_gameserver(
        &self,
        request: &AllocationRequest,
        body: &Value,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let name = body
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AllocatorError("agones gameserver missing name".into()))?;
        let mut allocation = body.clone();
        if let Some(status) = allocation.get_mut("status") {
            if status.get("gameServerName").is_none() {
                status["gameServerName"] = Value::String(name.to_string());
            }
        }
        self.parse_allocation(request, &allocation)
    }

    fn headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![("content-type".into(), "application/json".into())];
        if let Some(token) = &self.config.auth_token {
            headers.push(("authorization".into(), format!("Bearer {token}")));
        }
        headers
    }
}

impl<C: JsonHttpClient> AgonesAllocator<C> {
    async fn candidates(
        &self,
        request: &AllocationRequest,
    ) -> Result<Vec<AllocatedEndpoint>, AllocatorError> {
        if request.attempt_id.is_empty() {
            return Ok(Vec::new());
        }
        let url = self.gameserver_list_url(&request.attempt_id);
        let headers = self.headers();
        let (status, body) = self.client.get_json(&url, &headers).await?;
        if !(200..300).contains(&status) {
            return Err(AllocatorError(format!("agones list HTTP {status}: {body}")));
        }
        let mut found = Vec::new();
        if let Some(items) = body.get("items").and_then(Value::as_array) {
            for item in items {
                let annotated = item
                    .pointer("/metadata/annotations")
                    .and_then(|annotations| annotations.get(ATTEMPT_ANNOTATION))
                    .and_then(Value::as_str);
                if annotated != Some(request.attempt_id.as_str()) {
                    continue;
                }
                let state = item
                    .pointer("/status/state")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if state != "Allocated" {
                    continue;
                }
                found.push(self.parse_gameserver(request, item)?);
            }
        }
        Ok(found)
    }

    async fn keep_winner(
        &self,
        request: &AllocationRequest,
        winner: &AllocatedEndpoint,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let found = self.candidates(request).await?;
        for extra in &found {
            if extra.allocation_id != winner.allocation_id {
                self.release_gameserver(&extra.allocation_id).await?;
            }
        }
        Ok(found
            .into_iter()
            .find(|endpoint| endpoint.allocation_id == winner.allocation_id)
            .unwrap_or_else(|| winner.clone()))
    }

    async fn allocate_claimed(
        &self,
        request: &AllocationRequest,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let mut candidates = self.candidates(request).await?;
        if candidates.is_empty() {
            let url = self.config.allocation_url();
            let body = self.allocation_body(request);
            let headers = self.headers();
            match self.client.post_json(&url, &headers, &body).await {
                Ok((status, response)) if (200..300).contains(&status) => {
                    candidates = self.candidates(request).await?;
                    if candidates.is_empty() {
                        candidates.push(self.parse_allocation(request, &response)?);
                    }
                }
                Ok((status, response)) => {
                    candidates = self.candidates(request).await?;
                    if candidates.is_empty() {
                        return Err(AllocatorError(format!(
                            "agones allocate HTTP {status}: {response}"
                        )));
                    }
                }
                Err(error) => {
                    candidates = self.candidates(request).await?;
                    if candidates.is_empty() {
                        return Err(error);
                    }
                }
            }
        }
        let candidate = candidates
            .first()
            .cloned()
            .ok_or_else(|| AllocatorError("agones allocation produced no server".into()))?;
        let winner = claim_winner(self.winners.as_ref(), &request.attempt_id, candidate).await?;
        self.keep_winner(request, &winner).await
    }

    async fn release_gameserver(&self, allocation_id: &str) -> Result<(), AllocatorError> {
        // Agones returns the GameServer to Ready by deleting the
        // allocation is not a thing; the GameServer itself is deleted
        // or the SDK `Shutdown`s. We DELETE the GameServer resource.
        let url = format!(
            "{}/apis/agones.dev/v1/namespaces/{}/gameservers/{allocation_id}",
            self.config.endpoint, self.config.namespace
        );
        let headers = self.headers();
        let status = self.client.delete(&url, &headers).await?;
        if status == 404 || (200..300).contains(&status) {
            Ok(())
        } else {
            Err(AllocatorError(format!("agones release HTTP {status}")))
        }
    }
}

impl<C: JsonHttpClient> MatchAllocator for AgonesAllocator<C> {
    fn allocate<'a>(
        &'a self,
        request: AllocationRequest,
    ) -> BoxFuture<'a, Result<AllocatedEndpoint, AllocatorError>> {
        Box::pin(async move {
            let guard = if request.attempt_id.is_empty() {
                None
            } else {
                Some(self.attempt_locks.acquire(&request.attempt_id).await)
            };
            let result = self.allocate_claimed(&request).await;
            if let Some(guard) = guard {
                guard.release_and_reclaim(&self.attempt_locks, &request.attempt_id);
            }
            result
        })
    }

    fn release<'a>(&'a self, allocation_id: &'a str) -> BoxFuture<'a, Result<(), AllocatorError>> {
        Box::pin(async move { self.release_gameserver(allocation_id).await })
    }
}

/// Fly Machines allocation settings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlyMachinesConfig {
    /// API root (`https://api.machines.dev`).
    pub api_base: String,
    /// Fly app name.
    pub app: String,
    /// API token.
    pub token: String,
    /// Machine image.
    pub image: String,
    /// Default region.
    pub region: String,
    /// Guest env.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Internal port the game listens on.
    pub internal_port: u16,
    /// Public hostname pattern; `{app}` is replaced. Empty = `{app}.fly.dev`.
    #[serde(default)]
    pub public_host: String,
}

impl FlyMachinesConfig {
    /// Config with default API base and public host.
    pub fn new(
        app: impl Into<String>,
        token: impl Into<String>,
        image: impl Into<String>,
        region: impl Into<String>,
        internal_port: u16,
    ) -> Self {
        Self {
            api_base: "https://api.machines.dev".into(),
            app: app.into(),
            token: token.into(),
            image: image.into(),
            region: region.into(),
            env: BTreeMap::new(),
            internal_port,
            public_host: String::new(),
        }
    }

    /// Override the API root (tests).
    pub fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_string();
        self
    }

    /// Create-machine URL.
    pub fn create_url(&self) -> String {
        format!("{}/v1/apps/{}/machines", self.api_base, self.app)
    }

    /// List-machines URL.
    pub fn list_url(&self) -> String {
        self.create_url()
    }

    /// Delete-machine URL.
    pub fn delete_url(&self, machine_id: &str) -> String {
        format!(
            "{}/v1/apps/{}/machines/{machine_id}",
            self.api_base, self.app
        )
    }

    fn host(&self) -> String {
        if self.public_host.is_empty() {
            format!("{}.fly.dev", self.app)
        } else {
            self.public_host.replace("{app}", &self.app)
        }
    }
}

/// Builds and parses Fly Machines create/delete requests.
#[derive(Clone)]
pub struct FlyMachinesAllocator<C> {
    config: FlyMachinesConfig,
    client: C,
    attempt_locks: AttemptLocks,
    winners: Arc<dyn AllocationWinnerStore>,
}

impl<C> FlyMachinesAllocator<C> {
    /// Allocator with `config` and HTTP `client`.
    pub fn new(config: FlyMachinesConfig, client: C) -> Self {
        Self {
            config,
            client,
            attempt_locks: AttemptLocks::default(),
            winners: Arc::new(InMemoryWinnerStore::new()),
        }
    }

    /// Use a shared winner store so replicas agree on the recorded server.
    pub fn with_winner_store(mut self, winners: Arc<dyn AllocationWinnerStore>) -> Self {
        self.winners = winners;
        self
    }

    /// Config.
    pub fn config(&self) -> &FlyMachinesConfig {
        &self.config
    }

    /// `POST /v1/apps/{app}/machines` body.
    pub fn create_body(&self, request: &AllocationRequest) -> Value {
        let region = if request.region.is_empty() {
            self.config.region.clone()
        } else {
            request.region.clone()
        };
        let mut env = self.config.env.clone();
        env.insert("MATCH_ID".into(), request.match_id.to_string());
        env.insert("FLEET_TIER".into(), request.fleet_tier.as_str().into());
        if !request.attempt_id.is_empty() {
            env.insert("ALLOCATION_ATTEMPT".into(), request.attempt_id.clone());
        }
        for (k, v) in &request.labels {
            env.insert(k.clone(), v.clone());
        }
        json!({
            "name": if request.attempt_id.is_empty() {
                format!("match-{}", request.match_id)
            } else {
                format!("match-{}", request.attempt_id.replace(':', "-"))
            },
            "region": region,
            "config": {
                "image": self.config.image,
                "env": env,
                "guest": { "fleet_tier": request.fleet_tier.as_str() },
                "services": [{
                    "protocol": "udp",
                    "internal_port": self.config.internal_port,
                    "ports": [{ "port": self.config.internal_port }]
                }],
                "auto_destroy": true,
                "restart": { "policy": "no" }
            }
        })
    }

    /// Parse a created machine.
    pub fn parse_machine(
        &self,
        request: &AllocationRequest,
        body: &Value,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let allocation_id = body
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AllocatorError("fly machine response missing id".into()))?;
        let region = body
            .get("region")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if request.region.is_empty() {
                    self.config.region.clone()
                } else {
                    request.region.clone()
                }
            });
        let port = body
            .pointer("/config/services/0/internal_port")
            .and_then(Value::as_u64)
            .unwrap_or(self.config.internal_port as u64);
        if port > u16::MAX as u64 {
            return Err(AllocatorError("fly port out of range".into()));
        }
        Ok(AllocatedEndpoint {
            allocation_id: allocation_id.to_string(),
            host: self.config.host(),
            port: port as u16,
            protocol: "udp".into(),
            region,
            fleet_tier: request.fleet_tier,
        })
    }

    fn headers(&self) -> Vec<(String, String)> {
        vec![
            ("content-type".into(), "application/json".into()),
            (
                "authorization".into(),
                format!("Bearer {}", self.config.token),
            ),
        ]
    }
}

impl<C: JsonHttpClient> FlyMachinesAllocator<C> {
    async fn candidates(
        &self,
        request: &AllocationRequest,
    ) -> Result<Vec<AllocatedEndpoint>, AllocatorError> {
        if request.attempt_id.is_empty() {
            return Ok(Vec::new());
        }
        let url = self.config.list_url();
        let headers = self.headers();
        let (status, body) = self.client.get_json(&url, &headers).await?;
        if !(200..300).contains(&status) {
            return Err(AllocatorError(format!("fly list HTTP {status}: {body}")));
        }
        let mut found = Vec::new();
        if let Some(machines) = body.as_array() {
            for machine in machines {
                let attempt = machine
                    .pointer("/config/env/ALLOCATION_ATTEMPT")
                    .and_then(Value::as_str);
                if attempt != Some(request.attempt_id.as_str()) {
                    continue;
                }
                let state = machine.get("state").and_then(Value::as_str).unwrap_or("");
                if matches!(state, "destroyed" | "destroying") {
                    continue;
                }
                found.push(self.parse_machine(request, machine)?);
            }
        }
        Ok(found)
    }

    async fn keep_winner(
        &self,
        request: &AllocationRequest,
        winner: &AllocatedEndpoint,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let found = self.candidates(request).await?;
        for extra in &found {
            if extra.allocation_id != winner.allocation_id {
                self.release_machine(&extra.allocation_id).await?;
            }
        }
        Ok(found
            .into_iter()
            .find(|endpoint| endpoint.allocation_id == winner.allocation_id)
            .unwrap_or_else(|| winner.clone()))
    }

    async fn allocate_claimed(
        &self,
        request: &AllocationRequest,
    ) -> Result<AllocatedEndpoint, AllocatorError> {
        let mut candidates = self.candidates(request).await?;
        if candidates.is_empty() {
            let url = self.config.create_url();
            let body = self.create_body(request);
            let headers = self.headers();
            match self.client.post_json(&url, &headers, &body).await {
                Ok((status, response)) if (200..300).contains(&status) => {
                    candidates = self.candidates(request).await?;
                    if candidates.is_empty() {
                        candidates.push(self.parse_machine(request, &response)?);
                    }
                }
                Ok((status, response)) => {
                    candidates = self.candidates(request).await?;
                    if candidates.is_empty() {
                        return Err(AllocatorError(format!(
                            "fly allocate HTTP {status}: {response}"
                        )));
                    }
                }
                Err(error) => {
                    candidates = self.candidates(request).await?;
                    if candidates.is_empty() {
                        return Err(error);
                    }
                }
            }
        }
        let candidate = candidates
            .first()
            .cloned()
            .ok_or_else(|| AllocatorError("fly allocation produced no server".into()))?;
        let winner = claim_winner(self.winners.as_ref(), &request.attempt_id, candidate).await?;
        self.keep_winner(request, &winner).await
    }

    async fn release_machine(&self, allocation_id: &str) -> Result<(), AllocatorError> {
        let url = self.config.delete_url(allocation_id);
        let headers = self.headers();
        let status = self.client.delete(&url, &headers).await?;
        if status == 404 || (200..300).contains(&status) {
            Ok(())
        } else {
            Err(AllocatorError(format!("fly release HTTP {status}")))
        }
    }
}

impl<C: JsonHttpClient> MatchAllocator for FlyMachinesAllocator<C> {
    fn allocate<'a>(
        &'a self,
        request: AllocationRequest,
    ) -> BoxFuture<'a, Result<AllocatedEndpoint, AllocatorError>> {
        Box::pin(async move {
            let guard = if request.attempt_id.is_empty() {
                None
            } else {
                Some(self.attempt_locks.acquire(&request.attempt_id).await)
            };
            let result = self.allocate_claimed(&request).await;
            if let Some(guard) = guard {
                guard.release_and_reclaim(&self.attempt_locks, &request.attempt_id);
            }
            result
        })
    }

    fn release<'a>(&'a self, allocation_id: &'a str) -> BoxFuture<'a, Result<(), AllocatorError>> {
        Box::pin(async move { self.release_machine(allocation_id).await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    fn request(tier: FleetTier) -> AllocationRequest {
        AllocationRequest {
            match_id: MatchId::new("m-1"),
            fleet_tier: tier,
            region: "iad".into(),
            labels: BTreeMap::new(),
            attempt_id: String::new(),
        }
    }

    #[test]
    fn in_memory_allocator_hands_out_loopback_and_releases() {
        let allocator = InMemoryAllocator::new("local");
        let first = block(allocator.allocate(request(FleetTier::SpotStandard))).unwrap();
        let second = block(allocator.allocate(request(FleetTier::OnDemandRanked))).unwrap();
        assert_eq!(first.host, "127.0.0.1");
        assert_ne!(first.port, second.port);
        assert_eq!(first.fleet_tier, FleetTier::SpotStandard);
        assert_eq!(second.fleet_tier, FleetTier::OnDemandRanked);
        block(allocator.release(&first.allocation_id)).unwrap();
        assert!(block(allocator.release(&first.allocation_id)).is_err());
        assert_eq!(allocator.live().len(), 1);
    }

    #[test]
    fn in_memory_allocator_reuses_the_same_attempt() {
        let allocator = InMemoryAllocator::new("local");
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = "m-1:2".into();
        let first = block(allocator.allocate(req.clone())).unwrap();
        let again = block(allocator.allocate(req)).unwrap();
        assert_eq!(first, again);
        assert_eq!(allocator.live().len(), 1);
    }

    #[test]
    fn concurrent_allocates_with_the_same_attempt_share_one_server() {
        let allocator = std::sync::Arc::new(InMemoryAllocator::new("local"));
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = "m-1:2".into();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let allocator = allocator.clone();
                let req = req.clone();
                std::thread::spawn(move || block(allocator.allocate(req)).unwrap())
            })
            .collect();
        let endpoints: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(endpoints.iter().all(|endpoint| endpoint == &endpoints[0]));
        assert_eq!(allocator.live().len(), 1);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn local_process_allocator_records_loopback_command() {
        let allocator = LocalProcessAllocator::with_command("game-server");
        let endpoint = block(allocator.allocate(request(FleetTier::SpotStandard))).unwrap();
        assert_eq!(endpoint.host, "127.0.0.1");
        assert_eq!(endpoint.region, "iad");
        let command = allocator.command_for(&endpoint.allocation_id).unwrap();
        assert!(command.contains(&endpoint.port.to_string()));
        block(allocator.release(&endpoint.allocation_id)).unwrap();
        assert!(allocator.command_for(&endpoint.allocation_id).is_none());
    }

    #[test]
    fn agones_allocation_body_uses_a_label_safe_attempt_from_allocation_attempt_id() {
        use crate::match_handoff::allocation_attempt_id;

        let allocator = AgonesAllocator::new(
            AgonesConfig::new("https://k8s.example", "games", "iad"),
            MemoryHttpClient::default(),
        );
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = allocation_attempt_id(&MatchId::new("m-1"), 2);
        assert_eq!(req.attempt_id, "m-1:2");
        let body = allocator.allocation_body(&req);
        let label = body["spec"]["metadata"]["labels"]["attempt-id"]
            .as_str()
            .expect("attempt label");
        assert!(is_k8s_label_value(label), "{label}");
        assert!(!label.contains(':'));
        assert!(label.len() <= 63);
        assert_eq!(
            body["spec"]["metadata"]["annotations"][ATTEMPT_ANNOTATION],
            "m-1:2"
        );
        assert_ne!(label, "m-1:2");
    }

    #[test]
    fn agones_builds_fleet_selectors_and_parses_allocated_status() {
        let config =
            AgonesConfig::new("https://k8s.example", "games", "us-east").with_auth_token("token");
        let allocator = AgonesAllocator::new(config, MemoryHttpClient::default());
        let body = allocator.allocation_body(&request(FleetTier::SpotStandard));
        assert_eq!(body["apiVersion"], "allocation.agones.dev/v1");
        assert_eq!(body["kind"], "GameServerAllocation");
        assert_eq!(
            body["spec"]["selectors"][0]["matchLabels"]["agones.dev/fleet"],
            "spot-standard"
        );
        assert_eq!(body["spec"]["selectors"][0]["matchLabels"]["region"], "iad");
        let ranked = allocator.allocation_body(&request(FleetTier::OnDemandRanked));
        assert_eq!(
            ranked["spec"]["selectors"][0]["matchLabels"]["agones.dev/fleet"],
            "on-demand-ranked"
        );
        assert_eq!(
            allocator.config().allocation_url(),
            "https://k8s.example/apis/allocation.agones.dev/v1/namespaces/games/gameserverallocations"
        );

        let parsed = allocator
            .parse_allocation(
                &request(FleetTier::SpotStandard),
                &json!({
                    "status": {
                        "state": "Allocated",
                        "gameServerName": "spot-abc",
                        "address": "10.0.0.8",
                        "ports": [{ "name": "default", "port": 7654 }]
                    }
                }),
            )
            .unwrap();
        assert_eq!(parsed.allocation_id, "spot-abc");
        assert_eq!(parsed.host, "10.0.0.8");
        assert_eq!(parsed.port, 7654);
        assert!(allocator
            .parse_allocation(
                &request(FleetTier::SpotStandard),
                &json!({ "status": { "state": "UnAllocated" } })
            )
            .is_err());
    }

    #[test]
    fn agones_allocate_and_release_talk_to_the_http_client() {
        let client = MemoryHttpClient::new(
            201,
            json!({
                "status": {
                    "state": "Allocated",
                    "gameServerName": "gs-1",
                    "address": "1.2.3.4",
                    "ports": [{ "port": 7000 }]
                }
            }),
            200,
        );
        let allocator = AgonesAllocator::new(
            AgonesConfig::new("https://k8s.example", "games", "iad"),
            client,
        );
        let endpoint = block(allocator.allocate(request(FleetTier::OnDemandRanked))).unwrap();
        assert_eq!(endpoint.allocation_id, "gs-1");
        let posts = allocator.client.posts();
        assert_eq!(posts.len(), 1);
        assert!(posts[0].0.contains("gameserverallocations"));
        assert_eq!(
            posts[0].1["spec"]["selectors"][0]["matchLabels"]["agones.dev/fleet"],
            "on-demand-ranked"
        );
        block(allocator.release("gs-1")).unwrap();
        assert_eq!(
            allocator.client.deletes(),
            vec!["https://k8s.example/apis/agones.dev/v1/namespaces/games/gameservers/gs-1"]
        );
    }

    #[test]
    fn fly_builds_create_body_and_parses_machine() {
        let config = FlyMachinesConfig::new("matches", "fly-token", "game:latest", "iad", 9000)
            .with_api_base("https://api.machines.dev");
        let allocator = FlyMachinesAllocator::new(config, MemoryHttpClient::default());
        let body = allocator.create_body(&request(FleetTier::SpotStandard));
        assert_eq!(body["region"], "iad");
        assert_eq!(body["config"]["image"], "game:latest");
        assert_eq!(body["config"]["env"]["MATCH_ID"], "m-1");
        assert_eq!(body["config"]["env"]["FLEET_TIER"], "spot_standard");
        assert_eq!(body["config"]["services"][0]["internal_port"], 9000);
        assert_eq!(
            allocator.config().create_url(),
            "https://api.machines.dev/v1/apps/matches/machines"
        );
        let parsed = allocator
            .parse_machine(
                &request(FleetTier::SpotStandard),
                &json!({ "id": "machine-1", "region": "iad" }),
            )
            .unwrap();
        assert_eq!(parsed.allocation_id, "machine-1");
        assert_eq!(parsed.host, "matches.fly.dev");
        assert_eq!(parsed.port, 9000);
    }

    #[test]
    fn fly_allocate_and_release_talk_to_the_http_client() {
        let client = MemoryHttpClient::new(200, json!({ "id": "m-99", "region": "ord" }), 200);
        let allocator = FlyMachinesAllocator::new(
            FlyMachinesConfig::new("matches", "tok", "img", "iad", 7777)
                .with_api_base("https://fly.example"),
            client,
        );
        let endpoint = block(allocator.allocate(request(FleetTier::OnDemandRanked))).unwrap();
        assert_eq!(endpoint.allocation_id, "m-99");
        assert_eq!(endpoint.region, "ord");
        let posts = allocator.client.posts();
        assert_eq!(posts[0].0, "https://fly.example/v1/apps/matches/machines");
        block(allocator.release("m-99")).unwrap();
        assert_eq!(
            allocator.client.deletes(),
            vec!["https://fly.example/v1/apps/matches/machines/m-99"]
        );
    }

    struct LoseFirstAgones {
        servers: Mutex<Vec<Value>>,
        posts: Mutex<u32>,
    }

    impl JsonHttpClient for LoseFirstAgones {
        fn post_json<'a>(
            &'a self,
            _url: &'a str,
            _headers: &'a [(String, String)],
            body: &'a Value,
        ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
            let attempt = body["spec"]["metadata"]["annotations"][ATTEMPT_ANNOTATION]
                .as_str()
                .unwrap_or("")
                .to_string();
            let label = body["spec"]["metadata"]["labels"]["attempt-id"]
                .as_str()
                .unwrap_or("")
                .to_string();
            self.servers.lock().expect("servers").push(json!({
                "metadata": {
                    "name": "gs-lost",
                    "labels": { "attempt-id": label },
                    "annotations": { ATTEMPT_ANNOTATION: attempt },
                },
                "status": {
                    "state": "Allocated",
                    "address": "10.0.0.9",
                    "ports": [{ "port": 7777 }]
                }
            }));
            *self.posts.lock().expect("posts") += 1;
            Box::pin(async { Err(AllocatorError("lost response".into())) })
        }

        fn get_json<'a>(
            &'a self,
            _url: &'a str,
            _headers: &'a [(String, String)],
        ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
            let items = self.servers.lock().expect("servers").clone();
            Box::pin(async move { Ok((200, json!({ "items": items }))) })
        }

        fn delete<'a>(
            &'a self,
            _url: &'a str,
            _headers: &'a [(String, String)],
        ) -> BoxFuture<'a, Result<u16, AllocatorError>> {
            Box::pin(async { Ok(200) })
        }
    }

    #[test]
    fn agones_lost_allocation_response_returns_the_same_gameserver() {
        use crate::match_handoff::allocation_attempt_id;

        let client = LoseFirstAgones {
            servers: Mutex::new(Vec::new()),
            posts: Mutex::new(0),
        };
        let allocator = AgonesAllocator::new(
            AgonesConfig::new("https://k8s.example", "games", "iad"),
            client,
        );
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = allocation_attempt_id(&MatchId::new("m-1"), 2);
        let first = block(allocator.allocate(req.clone())).unwrap();
        let again = block(allocator.allocate(req)).unwrap();
        assert_eq!(first.allocation_id, "gs-lost");
        assert_eq!(again, first);
        assert_eq!(*allocator.client.posts.lock().expect("posts"), 1);
        assert_eq!(allocator.client.servers.lock().expect("servers").len(), 1);
    }

    struct OverlapAgones {
        servers: Mutex<Vec<Value>>,
        posts: std::sync::atomic::AtomicUsize,
    }

    impl JsonHttpClient for OverlapAgones {
        fn post_json<'a>(
            &'a self,
            _url: &'a str,
            _headers: &'a [(String, String)],
            body: &'a Value,
        ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
            let attempt = body["spec"]["metadata"]["annotations"][ATTEMPT_ANNOTATION]
                .as_str()
                .unwrap_or("")
                .to_string();
            let label = body["spec"]["metadata"]["labels"]["attempt-id"]
                .as_str()
                .unwrap_or("")
                .to_string();
            let n = self.posts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let name = format!("gs-{n}");
            Box::pin(async move {
                let server = json!({
                    "metadata": {
                        "name": name,
                        "labels": { "attempt-id": label },
                        "annotations": { ATTEMPT_ANNOTATION: attempt },
                    },
                    "status": {
                        "state": "Allocated",
                        "gameServerName": name,
                        "address": "10.0.0.9",
                        "ports": [{ "port": 7777 }]
                    }
                });
                self.servers.lock().expect("servers").push(server.clone());
                Ok((201, server))
            })
        }

        fn get_json<'a>(
            &'a self,
            _url: &'a str,
            _headers: &'a [(String, String)],
        ) -> BoxFuture<'a, Result<(u16, Value), AllocatorError>> {
            let items = self.servers.lock().expect("servers").clone();
            Box::pin(async move { Ok((200, json!({ "items": items }))) })
        }

        fn delete<'a>(
            &'a self,
            url: &'a str,
            _headers: &'a [(String, String)],
        ) -> BoxFuture<'a, Result<u16, AllocatorError>> {
            let name = url.rsplit('/').next().unwrap_or("").to_string();
            let mut servers = self.servers.lock().expect("servers");
            let before = servers.len();
            servers.retain(|server| server["metadata"]["name"].as_str() != Some(name.as_str()));
            let status = if servers.len() == before { 404 } else { 200 };
            Box::pin(async move { Ok(status) })
        }
    }

    #[test]
    fn overlapping_agones_allocates_keep_one_gameserver() {
        use crate::match_handoff::allocation_attempt_id;

        let allocator = std::sync::Arc::new(AgonesAllocator::new(
            AgonesConfig::new("https://k8s.example", "games", "iad"),
            OverlapAgones {
                servers: Mutex::new(Vec::new()),
                posts: std::sync::atomic::AtomicUsize::new(0),
            },
        ));
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = allocation_attempt_id(&MatchId::new("m-1"), 2);
        let left = {
            let allocator = allocator.clone();
            let req = req.clone();
            std::thread::spawn(move || block(allocator.allocate(req)).unwrap())
        };
        let right = {
            let allocator = allocator.clone();
            std::thread::spawn(move || block(allocator.allocate(req)).unwrap())
        };
        let first = left.join().unwrap();
        let second = right.join().unwrap();
        assert_eq!(first.allocation_id, second.allocation_id);
        assert_eq!(
            allocator
                .client
                .posts
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert_eq!(allocator.client.servers.lock().expect("servers").len(), 1);
        assert_eq!(
            allocator.client.servers.lock().expect("servers")[0]["metadata"]["name"],
            first.allocation_id
        );
    }

    #[test]
    fn agones_allocate_reconciles_duplicate_servers_for_one_attempt() {
        use crate::match_handoff::allocation_attempt_id;

        let attempt = allocation_attempt_id(&MatchId::new("m-1"), 2);
        let label = attempt_label(&attempt);
        let client = OverlapAgones {
            servers: Mutex::new(vec![
                json!({
                    "metadata": {
                        "name": "gs-b",
                        "labels": { "attempt-id": label },
                        "annotations": { ATTEMPT_ANNOTATION: attempt },
                    },
                    "status": {
                        "state": "Allocated",
                        "address": "10.0.0.2",
                        "ports": [{ "port": 7002 }]
                    }
                }),
                json!({
                    "metadata": {
                        "name": "gs-a",
                        "labels": { "attempt-id": label },
                        "annotations": { ATTEMPT_ANNOTATION: attempt },
                    },
                    "status": {
                        "state": "Allocated",
                        "address": "10.0.0.1",
                        "ports": [{ "port": 7001 }]
                    }
                }),
            ]),
            posts: std::sync::atomic::AtomicUsize::new(0),
        };
        let allocator = AgonesAllocator::new(
            AgonesConfig::new("https://k8s.example", "games", "iad"),
            client,
        );
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = attempt;
        let endpoint = block(allocator.allocate(req)).unwrap();
        assert_eq!(endpoint.allocation_id, "gs-b");
        assert_eq!(
            allocator
                .client
                .posts
                .load(std::sync::atomic::Ordering::SeqCst),
            0
        );
        assert_eq!(allocator.client.servers.lock().expect("servers").len(), 1);
        assert_eq!(
            allocator.client.servers.lock().expect("servers")[0]["metadata"]["name"],
            "gs-b"
        );
    }

    #[test]
    fn late_agones_server_does_not_replace_the_recorded_winner() {
        use crate::match_handoff::allocation_attempt_id;

        let attempt = allocation_attempt_id(&MatchId::new("m-1"), 2);
        let label = attempt_label(&attempt);
        let client = OverlapAgones {
            servers: Mutex::new(vec![json!({
                "metadata": {
                    "name": "gs-b",
                    "labels": { "attempt-id": label },
                    "annotations": { ATTEMPT_ANNOTATION: attempt },
                },
                "status": {
                    "state": "Allocated",
                    "address": "10.0.0.2",
                    "ports": [{ "port": 7002 }]
                }
            })]),
            posts: std::sync::atomic::AtomicUsize::new(0),
        };
        let allocator = AgonesAllocator::new(
            AgonesConfig::new("https://k8s.example", "games", "iad"),
            client,
        );
        let mut req = request(FleetTier::SpotStandard);
        req.attempt_id = attempt.clone();
        let first = block(allocator.allocate(req.clone())).unwrap();
        assert_eq!(first.allocation_id, "gs-b");

        allocator
            .client
            .servers
            .lock()
            .expect("servers")
            .push(json!({
                "metadata": {
                    "name": "gs-a",
                    "labels": { "attempt-id": label },
                    "annotations": { ATTEMPT_ANNOTATION: attempt },
                },
                "status": {
                    "state": "Allocated",
                    "address": "10.0.0.1",
                    "ports": [{ "port": 7001 }]
                }
            }));
        let again = block(allocator.allocate(req)).unwrap();
        assert_eq!(again.allocation_id, "gs-b");
        let names: Vec<_> = allocator
            .client
            .servers
            .lock()
            .expect("servers")
            .iter()
            .map(|server| server["metadata"]["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, vec!["gs-b".to_string()]);
    }

    #[tokio::test]
    async fn idle_attempt_locks_are_reclaimed() {
        let locks = AttemptLocks::default();
        {
            let guard = locks.acquire("m-1:2").await;
            assert_eq!(locks.len(), 1);
            guard.release_and_reclaim(&locks, "m-1:2");
        }
        assert_eq!(locks.len(), 0);
    }
}
