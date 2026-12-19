//! Event-invalidated cache in front of a read-model store.
//!
//! [`CachedReadModelStore`] wraps any [`ReadModelWritePlanStore`] +
//! [`RelationalReadModelQueryStore`]. Loads and scans are served from a
//! bounded TTL/LRU cache. A successful [`ReadModelWritePlanBuilder::commit`]
//! through the wrapper invalidates every key the write plan touched, so a
//! later read cannot observe the pre-commit row. Callers that write through
//! another path (a causal projector, a rebuild) invalidate explicitly with
//! [`ReadModelCache::invalidate_event`] or [`ReadModelCache::invalidate_table`].
#![expect(
    clippy::manual_async_fn,
    reason = "async trait impls return impl Future + Send to preserve public Send bounds"
)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use super::{ReadModelLoadGraph, ReadModelLoadRequest, ReadModelScanPage, ReadModelScanRequest};
use crate::clock::{Clock, SystemClock};
use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use crate::table::{key_fingerprint, TableMutation, TableStoreError, TableWritePlan};

/// TTL and capacity for a [`ReadModelCache`].
#[derive(Clone, Debug)]
pub struct CacheConfig {
    /// How long a cached load or scan stays fresh.
    pub ttl: Duration,
    /// Maximum number of cached entries. The least-recently used entry is
    /// evicted when a new one would exceed this.
    pub capacity: usize,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            ttl: Duration::from_secs(30),
            capacity: 1024,
        }
    }
}

/// Snapshot of cache counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Loads and scans served from the cache.
    pub hits: u64,
    /// Loads and scans that missed or had expired.
    pub misses: u64,
    /// Entries dropped because a write, event, or explicit hook invalidated them.
    pub invalidations: u64,
    /// Entries dropped because the cache was at capacity or a TTL expired on read.
    pub evictions: u64,
}

#[derive(Default)]
struct Counters {
    hits: AtomicU64,
    misses: AtomicU64,
    invalidations: AtomicU64,
    evictions: AtomicU64,
}

impl Counters {
    fn snapshot(&self) -> CacheStats {
        CacheStats {
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            invalidations: self.invalidations.load(Ordering::Relaxed),
            evictions: self.evictions.load(Ordering::Relaxed),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum CacheKey {
    Load {
        table: String,
        key: String,
        includes: String,
    },
    Scan {
        table: String,
        fingerprint: String,
    },
}

impl CacheKey {
    fn table(&self) -> &str {
        match self {
            Self::Load { table, .. } | Self::Scan { table, .. } => table,
        }
    }
}

#[derive(Clone)]
enum CacheValue {
    Load(ReadModelLoadGraph),
    Scan(Box<ReadModelScanPage>),
}

struct CacheEntry {
    value: CacheValue,
    expires_at: SystemTime,
}

struct CacheInner {
    entries: HashMap<CacheKey, CacheEntry>,
    order: VecDeque<CacheKey>,
    /// Event type → table whose rows that event updates.
    event_tables: HashMap<String, String>,
}

/// Shared cache state. Clone to share invalidation between a query wrapper
/// and a projector that writes through another store.
#[derive(Clone)]
pub struct ReadModelCache {
    config: CacheConfig,
    clock: Arc<dyn Clock>,
    inner: Arc<Mutex<CacheInner>>,
    counters: Arc<Counters>,
}

impl ReadModelCache {
    /// An empty cache with `config`.
    pub fn new(config: CacheConfig) -> Self {
        Self::with_clock(config, Arc::new(SystemClock))
    }

    /// Drive TTL from `clock`.
    pub fn with_clock(config: CacheConfig, clock: Arc<dyn Clock>) -> Self {
        Self {
            config,
            clock,
            inner: Arc::new(Mutex::new(CacheInner {
                entries: HashMap::new(),
                order: VecDeque::new(),
                event_tables: HashMap::new(),
            })),
            counters: Arc::new(Counters::default()),
        }
    }

    /// Current hit / miss / invalidation / eviction counters.
    pub fn stats(&self) -> CacheStats {
        self.counters.snapshot()
    }

    /// Remember that `event_type` updates rows of `table`. Later
    /// [`invalidate_event`](Self::invalidate_event) calls drop that entity
    /// and every scan of the table.
    pub fn bind_event(&self, event_type: impl Into<String>, table: impl Into<String>) {
        self.lock()
            .event_tables
            .insert(event_type.into(), table.into());
    }

    /// Drop cached loads of `table`/`entity_key` and every scan of `table`.
    pub fn invalidate_entity(&self, table: &str, entity_key: &str) {
        self.invalidate_matching(|key| match key {
            CacheKey::Load { table: t, key, .. } => t == table && key == entity_key,
            CacheKey::Scan { table: t, .. } => t == table,
        });
    }

    /// Drop every cached load and scan of `table`.
    pub fn invalidate_table(&self, table: &str) {
        self.invalidate_matching(|key| key.table() == table);
    }

    /// Invalidate using a binding registered with [`bind_event`](Self::bind_event).
    /// Unknown event types invalidate nothing.
    pub fn invalidate_event(&self, event_type: &str, entity_key: &str) {
        let table = self.lock().event_tables.get(event_type).cloned();
        if let Some(table) = table {
            self.invalidate_entity(&table, entity_key);
        }
    }

    /// Drop every entry that `plan` writes, plus scans of those tables.
    pub fn invalidate_write_plan(&self, plan: &TableWritePlan) {
        let mut tables = HashSet::new();
        let mut entities = Vec::new();
        for mutation in &plan.mutations {
            tables.insert(mutation.table_name().to_string());
            entities.push((
                mutation.table_name().to_string(),
                mutation_key_fingerprint(mutation),
            ));
        }
        self.invalidate_matching(|key| match key {
            CacheKey::Load { table, key, .. } => {
                entities.iter().any(|(t, k)| t == table && k == key)
            }
            CacheKey::Scan { table, .. } => tables.contains(table),
        });
    }

    /// Drop every cached entry.
    pub fn invalidate_all(&self) {
        let mut inner = self.lock();
        let dropped = inner.entries.len() as u64;
        inner.entries.clear();
        inner.order.clear();
        if dropped > 0 {
            self.counters
                .invalidations
                .fetch_add(dropped, Ordering::Relaxed);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CacheInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn invalidate_matching(&self, predicate: impl Fn(&CacheKey) -> bool) {
        let mut inner = self.lock();
        let before = inner.entries.len();
        inner.entries.retain(|key, _| !predicate(key));
        let remaining: HashSet<CacheKey> = inner.entries.keys().cloned().collect();
        inner.order.retain(|key| remaining.contains(key));
        let dropped = before.saturating_sub(inner.entries.len()) as u64;
        if dropped > 0 {
            self.counters
                .invalidations
                .fetch_add(dropped, Ordering::Relaxed);
        }
    }

    fn get_load(&self, key: &CacheKey) -> Option<ReadModelLoadGraph> {
        match self.get(key) {
            Some(CacheValue::Load(graph)) => Some(graph),
            _ => None,
        }
    }

    fn get_scan(&self, key: &CacheKey) -> Option<ReadModelScanPage> {
        match self.get(key) {
            Some(CacheValue::Scan(page)) => Some(*page),
            _ => None,
        }
    }

    fn get(&self, key: &CacheKey) -> Option<CacheValue> {
        let now = self.clock.now();
        let mut inner = self.lock();
        let expired = inner
            .entries
            .get(key)
            .is_some_and(|entry| entry.expires_at <= now);
        if expired {
            inner.entries.remove(key);
            inner.order.retain(|existing| existing != key);
            self.counters.evictions.fetch_add(1, Ordering::Relaxed);
            self.counters.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        if let Some(entry) = inner.entries.get(key) {
            let value = entry.value.clone();
            touch(&mut inner.order, key);
            self.counters.hits.fetch_add(1, Ordering::Relaxed);
            Some(value)
        } else {
            self.counters.misses.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    fn insert(&self, key: CacheKey, value: CacheValue) {
        if self.config.capacity == 0 {
            return;
        }
        let expires_at = self
            .clock
            .now()
            .checked_add(self.config.ttl)
            .unwrap_or(self.clock.now());
        let mut inner = self.lock();
        if inner.entries.contains_key(&key) {
            inner
                .entries
                .insert(key.clone(), CacheEntry { value, expires_at });
            touch(&mut inner.order, &key);
            return;
        }
        while inner.entries.len() >= self.config.capacity {
            if let Some(oldest) = inner.order.pop_front() {
                if inner.entries.remove(&oldest).is_some() {
                    self.counters.evictions.fetch_add(1, Ordering::Relaxed);
                }
            } else {
                break;
            }
        }
        inner.order.push_back(key.clone());
        inner.entries.insert(key, CacheEntry { value, expires_at });
    }
}

fn touch(order: &mut VecDeque<CacheKey>, key: &CacheKey) {
    if let Some(index) = order.iter().position(|existing| existing == key) {
        order.remove(index);
    }
    order.push_back(key.clone());
}

fn mutation_key_fingerprint(mutation: &TableMutation) -> String {
    // `lock_key` is `{table}:{fingerprint}`.
    mutation
        .lock_key()
        .split_once(':')
        .map(|(_, key)| key.to_string())
        .unwrap_or_else(|| mutation.lock_key())
}

fn load_cache_key(request: &ReadModelLoadRequest) -> CacheKey {
    let mut includes = request.includes.clone();
    includes.sort();
    CacheKey::Load {
        table: request.schema.table_name.clone(),
        key: key_fingerprint(&request.key),
        includes: includes.join(","),
    }
}

fn scan_cache_key(request: &ReadModelScanRequest) -> CacheKey {
    let mut fingerprint = String::new();
    for (column, value) in request.equals.iter() {
        fingerprint.push_str(column);
        fingerprint.push('=');
        fingerprint.push_str(&format!("{value:?}"));
        fingerprint.push(';');
    }
    fingerprint.push_str("after=");
    fingerprint.push_str(request.after().unwrap_or(""));
    fingerprint.push_str(";limit=");
    fingerprint.push_str(&request.limit.to_string());
    CacheKey::Scan {
        table: request.schema.table_name.clone(),
        fingerprint,
    }
}

/// [`ReadModelWritePlanStore`] + [`RelationalReadModelQueryStore`] wrapper
/// with TTL, LRU eviction, and write-plan invalidation.
#[derive(Clone)]
pub struct CachedReadModelStore<S> {
    inner: S,
    cache: ReadModelCache,
}

impl<S> CachedReadModelStore<S> {
    /// Wrap `inner` with a fresh cache.
    pub fn new(inner: S, config: CacheConfig) -> Self {
        Self {
            inner,
            cache: ReadModelCache::new(config),
        }
    }

    /// Wrap `inner` with an existing shared [`ReadModelCache`].
    pub fn with_cache(inner: S, cache: ReadModelCache) -> Self {
        Self { inner, cache }
    }

    /// Drive TTL from `clock`.
    pub fn with_clock(inner: S, config: CacheConfig, clock: Arc<dyn Clock>) -> Self {
        Self {
            inner,
            cache: ReadModelCache::with_clock(config, clock),
        }
    }

    /// The wrapped store.
    pub fn inner(&self) -> &S {
        &self.inner
    }

    /// Shared cache handle (stats, event bindings, explicit invalidation).
    pub fn cache(&self) -> &ReadModelCache {
        &self.cache
    }

    /// Cache counters.
    pub fn stats(&self) -> CacheStats {
        self.cache.stats()
    }
}

impl<S> ReadModelWritePlanStore for CachedReadModelStore<S>
where
    S: ReadModelWritePlanStore,
{
    fn commit_write_plan(
        &self,
        plan: TableWritePlan,
    ) -> impl Future<Output = Result<(), TableStoreError>> + Send + '_ {
        async move {
            self.inner.commit_write_plan(plan.clone()).await?;
            self.cache.invalidate_write_plan(&plan);
            Ok(())
        }
    }
}

impl<S> RelationalReadModelQueryStore for CachedReadModelStore<S>
where
    S: RelationalReadModelQueryStore,
{
    fn scan_read_model(
        &self,
        request: ReadModelScanRequest,
    ) -> impl Future<Output = Result<ReadModelScanPage, TableStoreError>> + Send + '_ {
        async move {
            let key = scan_cache_key(&request);
            if let Some(page) = self.cache.get_scan(&key) {
                return Ok(page);
            }
            let page = self.inner.scan_read_model(request).await?;
            self.cache
                .insert(key, CacheValue::Scan(Box::new(page.clone())));
            Ok(page)
        }
    }

    fn load_graph(
        &self,
        request: ReadModelLoadRequest,
    ) -> impl Future<Output = Result<ReadModelLoadGraph, TableStoreError>> + Send + '_ {
        async move {
            let key = load_cache_key(&request);
            if let Some(graph) = self.cache.get_load(&key) {
                return Ok(graph);
            }
            let graph = self.inner.load_graph(request).await?;
            self.cache.insert(key, CacheValue::Load(graph.clone()));
            Ok(graph)
        }
    }
}

#[cfg(test)]
mod tests;
