use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::*;
use crate::clock::{Clock, ManualClock};
use crate::read_model::InMemoryReadModelStore;
use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use crate::table::{
    ColumnType, ExpectedVersion, PrimaryKey, RowKey, RowValue, RowValues, RowWriteMode,
    TableColumn, TableKind, TableMutation, TableRowMutation, TableSchema,
};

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
