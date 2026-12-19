use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::*;
use crate::clock::{Clock, ManualClock};
use crate::read_model::{InMemoryReadModelStore, ReadModelLoadGraph, ReadModelScanPage};
use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use crate::table::{
    ColumnType, ExpectedVersion, PrimaryKey, RelationshipDef, RelationshipKind, RowKey, RowValue,
    RowValues, RowWriteMode, TableColumn, TableKind, TableMutation, TableRowMutation, TableSchema,
    TableStoreError,
};
use tokio::sync::Notify;

fn schema() -> &'static TableSchema {
    static SCHEMA: std::sync::LazyLock<TableSchema> = std::sync::LazyLock::new(|| TableSchema {
        model_name: "CacheRow".into(),
        table_name: "cache_rows".into(),
        columns: vec![TableColumn::new("id", "id", ColumnType::Text)],
        primary_key: PrimaryKey::new(["id"]),
        version_column: None,
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    });
    &SCHEMA
}

fn key(id: &str) -> RowKey {
    RowKey::new([("id", RowValue::String(id.into()))])
}

fn load_request(id: &str) -> ReadModelLoadRequest {
    ReadModelLoadRequest {
        schema: schema().clone(),
        key: key(id),
        includes: Vec::new(),
    }
}

fn upsert(id: &str) -> TableWritePlan {
    let mut values = RowValues::new();
    values.insert("id", RowValue::String(id.into()));
    TableWritePlan::new(vec![TableMutation::UpsertRow(TableRowMutation {
        schema: schema(),
        key: key(id),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })])
}

fn cached(
    clock: ManualClock,
    ttl: Duration,
    capacity: usize,
) -> CachedReadModelStore<InMemoryReadModelStore> {
    CachedReadModelStore::with_clock(
        InMemoryReadModelStore::new(),
        CacheConfig { ttl, capacity },
        Arc::new(clock) as Arc<dyn Clock>,
    )
}

#[tokio::test]
async fn load_miss_then_hit() {
    let store = cached(
        ManualClock::new(SystemTime::UNIX_EPOCH),
        Duration::from_secs(30),
        8,
    );
    store.commit_write_plan(upsert("row-1")).await.unwrap();

    let first = store.load_graph(load_request("row-1")).await.unwrap();
    assert!(first.root.is_some());
    assert_eq!(store.stats().misses, 1);
    assert_eq!(store.stats().hits, 0);

    let second = store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(second, first);
    assert_eq!(store.stats().hits, 1);
}

#[tokio::test]
async fn ttl_expiry_is_a_miss() {
    let clock = ManualClock::new(SystemTime::UNIX_EPOCH);
    let store = cached(clock.clone(), Duration::from_secs(5), 8);
    store.commit_write_plan(upsert("row-1")).await.unwrap();
    store.load_graph(load_request("row-1")).await.unwrap();
    store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(store.stats().hits, 1);

    clock.advance(Duration::from_secs(5));
    store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(store.stats().hits, 1);
    assert!(store.stats().misses >= 2);
    assert!(store.stats().evictions >= 1);
}

#[tokio::test]
async fn write_plan_commit_invalidates_the_cached_row() {
    let store = cached(
        ManualClock::new(SystemTime::UNIX_EPOCH),
        Duration::from_secs(30),
        8,
    );
    store.commit_write_plan(upsert("row-1")).await.unwrap();
    let first = store.load_graph(load_request("row-1")).await.unwrap();
    let first_version = first.root.as_ref().unwrap().version;

    store.commit_write_plan(upsert("row-1")).await.unwrap();
    assert!(store.stats().invalidations >= 1);

    let second = store.load_graph(load_request("row-1")).await.unwrap();
    let second_version = second.root.as_ref().unwrap().version;
    assert!(
        second_version > first_version,
        "stale cached version {first_version} after commit, got {second_version}"
    );
}

#[tokio::test]
async fn event_invalidation_drops_the_bound_entity() {
    let store = cached(
        ManualClock::new(SystemTime::UNIX_EPOCH),
        Duration::from_secs(30),
        8,
    );
    store.commit_write_plan(upsert("row-1")).await.unwrap();
    store.load_graph(load_request("row-1")).await.unwrap();
    store.cache().bind_event("cache.updated", "cache_rows");
    store
        .cache()
        .invalidate_event("cache.updated", &key_fingerprint(&key("row-1")));
    let hits_before = store.stats().hits;
    store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(store.stats().hits, hits_before);
}

#[tokio::test]
async fn capacity_evicts_the_least_recently_used_entry() {
    let store = cached(
        ManualClock::new(SystemTime::UNIX_EPOCH),
        Duration::from_secs(30),
        1,
    );
    store.commit_write_plan(upsert("row-1")).await.unwrap();
    store.commit_write_plan(upsert("row-2")).await.unwrap();
    store.load_graph(load_request("row-1")).await.unwrap();
    store.load_graph(load_request("row-2")).await.unwrap();
    assert!(store.stats().evictions >= 1);
    let hits_before = store.stats().hits;
    store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(
        store.stats().hits,
        hits_before,
        "row-1 should have been evicted"
    );
}

#[derive(Clone)]
struct PausingStore {
    inner: InMemoryReadModelStore,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    pause_once: Arc<std::sync::atomic::AtomicBool>,
}

impl ReadModelWritePlanStore for PausingStore {
    fn commit_write_plan(
        &self,
        plan: TableWritePlan,
    ) -> impl Future<Output = Result<(), TableStoreError>> + Send + '_ {
        self.inner.commit_write_plan(plan)
    }
}

impl RelationalReadModelQueryStore for PausingStore {
    fn scan_read_model(
        &self,
        request: ReadModelScanRequest,
    ) -> impl Future<Output = Result<ReadModelScanPage, TableStoreError>> + Send + '_ {
        self.inner.scan_read_model(request)
    }

    fn load_graph(
        &self,
        request: ReadModelLoadRequest,
    ) -> impl Future<Output = Result<ReadModelLoadGraph, TableStoreError>> + Send + '_ {
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        let pause_once = Arc::clone(&self.pause_once);
        let inner = self.inner.clone();
        async move {
            let graph = inner.load_graph(request).await?;
            if pause_once.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let released = release.notified();
                entered.notify_one();
                released.await;
            }
            Ok(graph)
        }
    }
}

#[tokio::test]
async fn overlapping_read_does_not_reinsert_a_pre_write_value() {
    let inner = InMemoryReadModelStore::new();
    inner.commit_write_plan(upsert("row-1")).await.unwrap();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let store = CachedReadModelStore::with_clock(
        PausingStore {
            inner,
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            pause_once: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        },
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 8,
        },
        Arc::new(ManualClock::new(SystemTime::UNIX_EPOCH)) as Arc<dyn Clock>,
    );

    let entered_wait = entered.notified();
    let reader = store.clone();
    let read = tokio::spawn(async move { reader.load_graph(load_request("row-1")).await.unwrap() });
    entered_wait.await;
    store.commit_write_plan(upsert("row-1")).await.unwrap();
    release.notify_one();
    let stale = read.await.unwrap();
    assert_eq!(stale.root.as_ref().unwrap().version, 1);

    let fresh = store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(
        fresh.root.as_ref().unwrap().version,
        2,
        "a miss that overlapped the write must not cache the pre-write row"
    );
}

fn parent_schema() -> &'static TableSchema {
    static SCHEMA: std::sync::LazyLock<TableSchema> = std::sync::LazyLock::new(|| TableSchema {
        model_name: "ParentRow".into(),
        table_name: "parent_rows".into(),
        columns: vec![TableColumn::new("id", "id", ColumnType::Text)],
        primary_key: PrimaryKey::new(["id"]),
        version_column: None,
        indexes: Vec::new(),
        relationships: vec![RelationshipDef {
            references: None,
            field_name: "children".into(),
            kind: RelationshipKind::HasMany,
            target_model: "ChildRow".into(),
            foreign_key: Some("parent_id".into()),
            through: None,
            target_foreign_key: None,
        }],
        kind: TableKind::ReadModel,
    });
    &SCHEMA
}

fn child_schema() -> &'static TableSchema {
    static SCHEMA: std::sync::LazyLock<TableSchema> = std::sync::LazyLock::new(|| TableSchema {
        model_name: "ChildRow".into(),
        table_name: "child_rows".into(),
        columns: vec![
            TableColumn::new("id", "id", ColumnType::Text),
            TableColumn::new("parent_id", "parent_id", ColumnType::Text),
        ],
        primary_key: PrimaryKey::new(["id"]),
        version_column: None,
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    });
    &SCHEMA
}

fn parent_upsert(id: &str) -> TableMutation {
    let mut values = RowValues::new();
    values.insert("id", RowValue::String(id.into()));
    TableMutation::UpsertRow(TableRowMutation {
        schema: parent_schema(),
        key: key(id),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

fn child_upsert(id: &str, parent_id: &str) -> TableMutation {
    let mut values = RowValues::new();
    values.insert("id", RowValue::String(id.into()));
    values.insert("parent_id", RowValue::String(parent_id.into()));
    TableMutation::UpsertRow(TableRowMutation {
        schema: child_schema(),
        key: key(id),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

#[tokio::test]
async fn child_write_invalidates_parent_loads_that_included_it() {
    let inner = InMemoryReadModelStore::new();
    inner
        .register_read_model_schema(parent_schema().clone())
        .unwrap();
    inner
        .register_read_model_schema(child_schema().clone())
        .unwrap();
    let store = CachedReadModelStore::with_clock(
        inner,
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 8,
        },
        Arc::new(ManualClock::new(SystemTime::UNIX_EPOCH)) as Arc<dyn Clock>,
    );
    store
        .commit_write_plan(TableWritePlan::new(vec![
            parent_upsert("p1"),
            child_upsert("c1", "p1"),
        ]))
        .await
        .unwrap();

    let request = ReadModelLoadRequest {
        schema: parent_schema().clone(),
        key: key("p1"),
        includes: vec!["children".into()],
    };
    let first = store.load_graph(request.clone()).await.unwrap();
    assert_eq!(first.includes["children"].rows[0].version, 1);
    store.load_graph(request.clone()).await.unwrap();
    assert_eq!(store.stats().hits, 1);

    store
        .commit_write_plan(TableWritePlan::new(vec![child_upsert("c1", "p1")]))
        .await
        .unwrap();
    let second = store.load_graph(request).await.unwrap();
    assert_eq!(
        second.includes["children"].rows[0].version, 2,
        "parent graph must not keep the pre-write child row"
    );
}
