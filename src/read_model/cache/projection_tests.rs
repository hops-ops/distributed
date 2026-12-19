//! Cache invalidation on the modeled `aggregate_snapshot` commit path.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use super::{CacheConfig, CachedReadModelStore};
use crate::domain_event::{DomainEventContract, DomainEventDescriptor, DomainEventEnvelope};
use crate::domain_event::{DomainEventOccurrence, DomainState};
use crate::projection::executor::prepare_portable_projection;
use crate::projection::lower::{EventualOnly, ProjectionDescriptor};
use crate::projection_protocol::{
    InputOrder, ProjectionCommitBatch, ProjectionCommitResult, ProjectionProtocolError,
    ProjectionProtocolStore, ProjectionScopeCodec, ProjectionWorkspace, ProjectorTopologyId,
    TrustedProjectionInput,
};
use crate::read_model::{ReadModelLoadGraph, ReadModelLoadRequest, RelationalReadModel};
use crate::repository::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use crate::table::{RowKey, RowValue, TableStoreError, TableWritePlan};
use crate::InMemoryRepository;

#[derive(
    Clone, Debug, serde::Serialize, serde::Deserialize, DomainState, crate::read_model::ReadModel,
)]
#[domain_state(version = 1)]
#[readmodel(table = "cache_snapshot_rows", primary_key = ["id"])]
struct CacheSnapshotRow {
    id: String,
    title: String,
}
type CacheSnapshotRows = CacheSnapshotRow;

struct Changed;
impl DomainEventContract for Changed {
    const EVENT_NAME: &'static str = "cache.snapshot.changed";
    const EVENT_VERSION: u64 = 1;
    fn descriptor() -> DomainEventDescriptor {
        DomainEventDescriptor::state::<CacheSnapshotRow>("cache.snapshot.changed", 1)
    }
}

#[allow(non_snake_case)]
fn SaveCacheSnapshot() -> crate::mutation::Mutation<()> {
    crate::mutation_file!("tests/fixtures/cache_snapshot_save.graphql")
}

crate::projection! {
    const SNAPSHOTS: ProjectionDescriptor<EventualOnly> = {
        name: "cache-snapshot-test",
        version: 1,
        model: CacheSnapshotRow,
        source: aggregate_snapshot,
        on { events: [Changed], mutation: SaveCacheSnapshot, input: { row: body }, },
    };
}

fn event(id: &str, sequence: u64, title: &str) -> DomainEventOccurrence {
    let mut occurrence = DomainEventOccurrence::capture(
        Changed::descriptor(),
        DomainEventEnvelope {
            aggregate_type: "cache-snapshot-item".into(),
            aggregate_id: id.into(),
            aggregate_sequence: sequence,
            publication_ordinal: 0,
            occurred_at: std::time::UNIX_EPOCH,
            metadata: Default::default(),
        },
        &CacheSnapshotRow {
            id: id.into(),
            title: title.into(),
        },
    )
    .unwrap();
    occurrence.overwrite_causation_id(&format!("cause-{id}-{sequence}"));
    occurrence
}

fn load_request(id: &str) -> ReadModelLoadRequest {
    ReadModelLoadRequest {
        schema: CacheSnapshotRow::schema().clone(),
        key: RowKey::new([("id", RowValue::String(id.into()))]),
        includes: Vec::new(),
    }
}

fn title(graph: &ReadModelLoadGraph) -> String {
    graph
        .root
        .as_ref()
        .expect("cached snapshot row")
        .data
        .get_serde("title")
        .unwrap()
}

struct Harness {
    codec: Arc<ProjectionScopeCodec>,
}

impl Harness {
    async fn new(store: &impl ProjectionProtocolStore) -> Self {
        let topology = ProjectorTopologyId::new(1, "cache-snapshot-test", [0x8e; 32]).unwrap();
        let codec = Arc::new(
            ProjectionScopeCodec::with_models(
                topology.clone(),
                [("CacheSnapshotRow", CacheSnapshotRow::schema())],
            )
            .unwrap(),
        );
        store
            .register_projection_models(
                &topology,
                &[crate::projection_protocol::ProjectionModelOwnership::new(
                    "CacheSnapshotRow",
                    "cache_snapshot_rows",
                )
                .unwrap()],
            )
            .await
            .unwrap();
        Self { codec }
    }

    async fn apply(
        &self,
        store: &impl ProjectionProtocolStore,
        occurrence: &DomainEventOccurrence,
    ) -> ProjectionCommitResult {
        store
            .commit_projection(self.prepare(store, occurrence).await.unwrap())
            .await
            .unwrap()
    }

    async fn prepare(
        &self,
        store: &impl ProjectionProtocolStore,
        occurrence: &DomainEventOccurrence,
    ) -> Result<ProjectionCommitBatch, ProjectionProtocolError> {
        let partition = self.codec.encode_partition(None).unwrap();
        let causation_id = occurrence.causation_id().unwrap();
        let input = TrustedProjectionInput::mint(
            self.codec.topology().clone(),
            partition,
            Some(crate::projection_protocol::StreamVersion::from_occurrence(occurrence).unwrap()),
            crate::projection_protocol::ProjectionInputFingerprint::of_input(
                &occurrence.canonical_bytes().unwrap(),
                causation_id,
            ),
            occurrence.id(),
            causation_id,
            crate::projection_protocol::ProjectionGeneration::initial(),
        )
        .unwrap();
        let mut workspace = ProjectionWorkspace::new(self.codec.clone(), None, input)
            .unwrap()
            .with_order(InputOrder::Snapshot);
        let lowered = SNAPSHOTS
            .server_executor()
            .unwrap()
            .plan(occurrence)
            .unwrap();
        let prepared = prepare_portable_projection(&workspace, lowered)?;
        let snapshots = store
            .projection_execution_snapshot_batch(prepared.snapshot_request())
            .await?;
        prepared.stage(&mut workspace, snapshots)?;
        workspace.into_batch()
    }
}

fn cached(inner: InMemoryRepository) -> CachedReadModelStore<InMemoryRepository> {
    CachedReadModelStore::new(
        inner,
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 8,
        },
    )
}

#[tokio::test]
async fn aggregate_snapshot_commit_invalidates_a_cached_read_graph() {
    let store = cached(InMemoryRepository::new());
    let harness = Harness::new(&store).await;
    harness.apply(&store, &event("row-1", 1, "old")).await;

    let first = store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(title(&first), "old");
    store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(store.stats().hits, 1);

    harness.apply(&store, &event("row-1", 2, "new")).await;
    let second = store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(
        title(&second),
        "new",
        "a modeled snapshot commit through the wrapper must drop the cached graph"
    );
}

#[derive(Clone)]
struct PausingRepository {
    inner: InMemoryRepository,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    pause_once: Arc<AtomicBool>,
}

impl ReadModelWritePlanStore for PausingRepository {
    fn commit_write_plan(
        &self,
        plan: TableWritePlan,
    ) -> impl Future<Output = Result<(), TableStoreError>> + Send + '_ {
        self.inner.commit_write_plan(plan)
    }
}

impl RelationalReadModelQueryStore for PausingRepository {
    fn scan_read_model(
        &self,
        request: crate::read_model::ReadModelScanRequest,
    ) -> impl Future<Output = Result<crate::read_model::ReadModelScanPage, TableStoreError>> + Send + '_
    {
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
            if pause_once.swap(false, Ordering::SeqCst) {
                let released = release.notified();
                entered.notify_one();
                released.await;
            }
            Ok(graph)
        }
    }
}

impl ProjectionProtocolStore for PausingRepository {
    fn projection_rebuild_records<'a>(
        &'a self,
        context: &'a crate::projection::rebuild::RebuildContext,
    ) -> impl Future<
        Output = Result<
            Vec<crate::projection_protocol::ProjectionRecordMetadata>,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.projection_rebuild_records(context)
    }

    fn commit_projection_rebuild(
        &self,
        plan: crate::projection::rebuild::SnapshotProjectionRebuildPlan,
    ) -> impl Future<Output = Result<usize, ProjectionProtocolError>> + Send + '_ {
        self.inner.commit_projection_rebuild(plan)
    }

    fn register_projection_models<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        ownership: &'a [crate::projection_protocol::ProjectionModelOwnership],
    ) -> impl Future<Output = Result<(), ProjectionProtocolError>> + Send + 'a {
        self.inner.register_projection_models(topology, ownership)
    }

    fn commit_projection(
        &self,
        batch: ProjectionCommitBatch,
    ) -> impl Future<Output = Result<ProjectionCommitResult, ProjectionProtocolError>> + Send + '_
    {
        self.inner.commit_projection(batch)
    }

    fn record_projection_failure(
        &self,
        batch: crate::projection_protocol::ProjectionFailureBatch,
    ) -> impl Future<
        Output = Result<crate::projection_protocol::ProjectionFailure, ProjectionProtocolError>,
    > + Send
           + '_ {
        self.inner.record_projection_failure(batch)
    }

    fn projection_input_disposition<'a>(
        &'a self,
        input: &'a TrustedProjectionInput,
    ) -> impl Future<
        Output = Result<
            crate::projection_protocol::ProjectionInputDisposition,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.projection_input_disposition(input)
    }

    fn projection_query_snapshot<'a>(
        &'a self,
        request: &'a crate::projection_protocol::ProjectionQuerySnapshotRequest,
    ) -> impl Future<
        Output = Result<
            crate::projection_protocol::ProjectionQuerySnapshot,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.projection_query_snapshot(request)
    }

    fn projection_execution_snapshot_batch<'a>(
        &'a self,
        request: &'a crate::projection_protocol::ProjectionExecutionSnapshotBatchRequest,
    ) -> impl Future<
        Output = Result<
            crate::projection_protocol::ProjectionExecutionSnapshotBatch,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.projection_execution_snapshot_batch(request)
    }

    fn projection_causation_evidence<'a>(
        &'a self,
        request: &'a crate::projection_protocol::ProjectionCausationEvidenceRequest,
    ) -> impl Future<
        Output = Result<
            crate::projection_protocol::ProjectionCausationEvidenceBatch,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.projection_causation_evidence(request)
    }

    fn projection_partition_runtime_state<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a crate::projection_protocol::PartitionId,
    ) -> impl Future<
        Output = Result<
            Option<crate::projection_protocol::ProjectionPartitionRuntimeState>,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner
            .projection_partition_runtime_state(topology, partition)
    }

    fn repair_projection<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a crate::projection_protocol::PartitionId,
        failure_id: &'a str,
    ) -> impl Future<
        Output = Result<crate::projection_protocol::ProjectionGeneration, ProjectionProtocolError>,
    > + Send
           + 'a {
        self.inner
            .repair_projection(topology, partition, failure_id)
    }

    fn discard_projection_input<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a crate::projection_protocol::PartitionId,
        failure_id: &'a str,
    ) -> impl Future<
        Output = Result<crate::projection_protocol::ProjectionFailure, ProjectionProtocolError>,
    > + Send
           + 'a {
        self.inner
            .discard_projection_input(topology, partition, failure_id)
    }

    fn projection_failure<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a crate::projection_protocol::PartitionId,
        failure_id: &'a str,
    ) -> impl Future<
        Output = Result<
            Option<crate::projection_protocol::ProjectionFailure>,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner
            .projection_failure(topology, partition, failure_id)
    }

    fn projection_failure_location<'a>(
        &'a self,
        failure_id: &'a str,
    ) -> impl Future<
        Output = Result<
            Option<crate::projection_protocol::ProjectionFailureLocation>,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.projection_failure_location(failure_id)
    }

    fn stopped_projection_failures<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
    ) -> impl Future<
        Output = Result<
            Vec<crate::projection_protocol::StoppedProjectionFailure>,
            ProjectionProtocolError,
        >,
    > + Send
           + 'a {
        self.inner.stopped_projection_failures(topology)
    }
}

#[tokio::test]
async fn in_flight_load_does_not_recache_a_graph_after_aggregate_snapshot_commit() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let inner = InMemoryRepository::new();
    let store = CachedReadModelStore::new(
        PausingRepository {
            inner,
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            pause_once: Arc::new(AtomicBool::new(true)),
        },
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 8,
        },
    );
    let harness = Harness::new(&store).await;
    harness.apply(&store, &event("row-1", 1, "old")).await;

    let entered_wait = entered.notified();
    let reader = store.clone();
    let read = tokio::spawn(async move { reader.load_graph(load_request("row-1")).await.unwrap() });
    entered_wait.await;
    harness.apply(&store, &event("row-1", 2, "new")).await;
    release.notify_one();
    let stale = read.await.unwrap();
    assert_eq!(title(&stale), "old");

    let fresh = store.load_graph(load_request("row-1")).await.unwrap();
    assert_eq!(
        title(&fresh),
        "new",
        "an in-flight load must not recache the pre-commit snapshot graph"
    );
}
