//! Same modeled execution proof across memory, SQLite and PostgreSQL.
use std::sync::Arc;

use crate::domain_event::DomainEventContract;
use crate::domain_event::{DomainEventDescriptor, DomainEventEnvelope, DomainEventOccurrence};
use crate::projection::executor::prepare_portable_projection;
use crate::projection::lower::{EventualOnly, ProjectionDescriptor};
use crate::projection_protocol::*;
use crate::read_model::RelationalReadModel;
use crate::table::{RowKey, RowValue};

#[derive(
    Clone,
    Debug,
    serde::Serialize,
    serde::Deserialize,
    crate::domain_event::DomainState,
    crate::read_model::ReadModel,
)]
#[domain_state(version = 1)]
#[readmodel(table = "source_snapshot_rows", primary_key = ["id"])]
struct SnapshotRow {
    id: String,
    title: String,
}
type SourceSnapshotRows = SnapshotRow;

#[derive(serde::Serialize)]
struct ExternalRow {
    id: String,
    title: String,
}
impl crate::domain_event::DomainEvent for ExternalRow {
    const DESCRIPTOR: DomainEventDescriptor = DomainEventDescriptor {
        name: std::borrow::Cow::Borrowed("external.ledger.changed"),
        version: 1,
        body: crate::domain_event::DomainEventBodyDescriptor::distributed_json(
            crate::domain_event::DomainEventBodyKind::Event,
            "ExternalRow",
            1,
            "external-row-v1",
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
        ),
    };
}
impl DomainEventContract for ExternalRow {
    const EVENT_NAME: &'static str = "external.ledger.changed";
    const EVENT_VERSION: u64 = 1;
    fn descriptor() -> DomainEventDescriptor {
        <Self as crate::domain_event::DomainEvent>::DESCRIPTOR.clone()
    }
}
crate::projection! {
    const EXTERNAL_SNAPSHOTS: ProjectionDescriptor<EventualOnly> = {
        name: "external-rebuild-test", version: 1, model: SnapshotRow,
        source: external_snapshot,
        on { events: [ExternalRow], mutation: SaveSnapshot, input: { row: body }, },
    };
}
fn external_row(stream: &str, key: &str, position: u64, title: &str) -> DomainEventOccurrence {
    DomainEventOccurrence::capture_external(
        crate::domain_event::ExternalEventSource {
            producer: "external.ledger".into(),
            stream: stream.into(),
            position,
            key: key.into(),
            variant: None,
        },
        std::time::UNIX_EPOCH,
        Default::default(),
        &ExternalRow {
            id: key.into(),
            title: title.into(),
        },
    )
    .unwrap()
}

struct Changed;
impl DomainEventContract for Changed {
    const EVENT_NAME: &'static str = "snapshot.changed";
    const EVENT_VERSION: u64 = 1;
    fn descriptor() -> DomainEventDescriptor {
        DomainEventDescriptor::state::<SnapshotRow>("snapshot.changed", 1)
    }
}
struct Removed;
impl DomainEventContract for Removed {
    const EVENT_NAME: &'static str = "snapshot.removed";
    const EVENT_VERSION: u64 = 1;
    fn descriptor() -> DomainEventDescriptor {
        DomainEventDescriptor::state::<SnapshotRow>("snapshot.removed", 1)
    }
}
#[allow(non_snake_case)]
fn SaveSnapshot() -> crate::mutation::Mutation<()> {
    crate::mutation_file!("tests/fixtures/source_snapshot_save.graphql")
}
#[allow(non_snake_case)]
fn DeleteSnapshot() -> crate::mutation::Mutation<()> {
    crate::mutation_file!("tests/fixtures/source_snapshot_delete.graphql")
}
crate::projection! {
    const SNAPSHOTS: ProjectionDescriptor<EventualOnly> = {
        name: "source-snapshot-test",
        version: 1,
        model: SnapshotRow,
        source: aggregate_snapshot,
        on { events: [Changed], mutation: SaveSnapshot, input: { row: body }, },
        on { events: [Removed], mutation: DeleteSnapshot, input: { id: aggregate_id }, },
    };
}

fn event(id: &str, sequence: u64, title: &str, delete: bool) -> DomainEventOccurrence {
    occurrence(id, sequence, 0, id, title, delete)
}

fn occurrence(
    id: &str,
    sequence: u64,
    ordinal: u32,
    row_id: &str,
    title: &str,
    delete: bool,
) -> DomainEventOccurrence {
    let mut occurrence = DomainEventOccurrence::capture(
        if delete {
            Removed::descriptor()
        } else {
            Changed::descriptor()
        },
        DomainEventEnvelope {
            aggregate_type: "snapshot-item".into(),
            aggregate_id: id.into(),
            aggregate_sequence: sequence,
            publication_ordinal: ordinal,
            occurred_at: std::time::UNIX_EPOCH,
            metadata: Default::default(),
        },
        &SnapshotRow {
            id: row_id.into(),
            title: title.into(),
        },
    )
    .unwrap();
    occurrence.overwrite_causation_id(&format!("cause-{id}-{sequence}"));
    occurrence
}

/// A whole row as of its parent's version, derived from an aggregate's event.
#[derive(serde::Serialize, crate::domain_event::DomainEvent)]
#[domain_event(name = "snapshot.row_derived", version = 1)]
struct RowDerived {
    id: String,
    title: String,
}
/// A row's removal as of its parent's version: a fact, not an absence.
#[derive(serde::Serialize, crate::domain_event::DomainEvent)]
#[domain_event(name = "snapshot.row_removal_derived", version = 1)]
struct RowRemovalDerived {
    id: String,
}
#[allow(non_snake_case)]
fn DeleteDerivedSnapshot() -> crate::mutation::Mutation<()> {
    crate::mutation_file!("tests/fixtures/source_snapshot_delete_derived.graphql")
}
crate::projection! {
    const DERIVED_SNAPSHOTS: ProjectionDescriptor<EventualOnly> = {
        name: "derived-source-snapshot-test",
        version: 1,
        model: SnapshotRow,
        source: aggregate_snapshot,
        on { events: [RowDerived], mutation: SaveSnapshot, input: { row: body }, },
        on { events: [RowRemovalDerived], mutation: DeleteDerivedSnapshot, input: { row: body }, },
    };
}

/// The fact the deriver makes for `row` from the `parent` aggregate's event
/// at `sequence`: the row's whole state, or its removal.
fn derived(sequence: u64, row: &str, title: Option<&str>) -> DomainEventOccurrence {
    let parent = occurrence("parent", sequence, 0, "parent", "parent", false);
    match title {
        Some(title) => parent.derive(
            "row-deriver",
            row,
            &RowDerived {
                id: row.into(),
                title: title.into(),
            },
        ),
        None => parent.derive("row-deriver", row, &RowRemovalDerived { id: row.into() }),
    }
    .unwrap()
}

struct Harness {
    codec: Arc<ProjectionScopeCodec>,
}
impl Harness {
    async fn new(store: &impl ProjectionProtocolStore) -> Self {
        let topology = ProjectorTopologyId::new(1, "source-snapshot-test", [0x8e; 32]).unwrap();
        let codec = Arc::new(
            ProjectionScopeCodec::with_models(
                topology.clone(),
                [("SnapshotRow", SnapshotRow::schema())],
            )
            .unwrap(),
        );
        store
            .register_projection_models(
                &topology,
                &[ProjectionModelOwnership::new("SnapshotRow", "source_snapshot_rows").unwrap()],
            )
            .await
            .unwrap();
        Self { codec }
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
            Some(StreamVersion::from_occurrence(occurrence).unwrap()),
            ProjectionInputFingerprint::of_input(
                &occurrence.canonical_bytes().unwrap(),
                causation_id,
            ),
            occurrence.id(),
            causation_id,
            ProjectionGeneration::initial(),
        )
        .unwrap();
        let mut workspace = ProjectionWorkspace::new(self.codec.clone(), None, input)
            .unwrap()
            .with_order(InputOrder::Snapshot);
        let program = if occurrence.derivation().is_some() {
            DERIVED_SNAPSHOTS
        } else {
            SNAPSHOTS
        };
        let lowered = program.server_executor().unwrap().plan(occurrence).unwrap();
        let prepared = prepare_portable_projection(&workspace, lowered)?;
        let snapshots = store
            .projection_execution_snapshot_batch(prepared.snapshot_request())
            .await?;
        prepared.stage(&mut workspace, snapshots)?;
        workspace.into_batch()
    }

    async fn apply(
        &self,
        store: &impl ProjectionProtocolStore,
        occurrence: &DomainEventOccurrence,
    ) -> Result<ProjectionCommitResult, ProjectionProtocolError> {
        store
            .commit_projection(self.prepare(store, occurrence).await?)
            .await
    }

    async fn title(&self, store: &impl ProjectionProtocolStore, id: &str) -> Option<String> {
        self.read(store, id)
            .await
            .row
            .map(|row| row.get_serde::<String>("title").unwrap())
    }

    async fn read(
        &self,
        store: &impl ProjectionProtocolStore,
        id: &str,
    ) -> ProjectionQuerySnapshot {
        store
            .projection_query_snapshot(
                &ProjectionQuerySnapshotRequest::new(
                    &self.codec,
                    None,
                    "SnapshotRow",
                    RowKey::new([("id", RowValue::String(id.into()))]),
                )
                .unwrap(),
            )
            .await
            .unwrap()
    }
}

async fn matrix(store: &impl ProjectionProtocolStore) {
    let h = Harness::new(store).await;
    let first = h.apply(store, &event("a", 3, "new", false)).await.unwrap();
    assert_eq!(first.records.len(), 1);
    for sequence in [2, 1] {
        let stale = h
            .apply(store, &event("a", sequence, "old", false))
            .await
            .unwrap();
        assert!(
            stale.records.is_empty(),
            "stale source must not allocate a row revision"
        );
        let observations: Vec<_> = stale
            .changes
            .iter()
            .filter(|change| change.kind == ProjectionChangeKind::Observation)
            .collect();
        assert_eq!(
            observations.len(),
            1,
            "stale causation must observe current state"
        );
        assert_eq!(
            observations[0].revision,
            Some(first.records[0].revision.clone())
        );
    }
    let snapshot = h.read(store, "a").await;
    assert_eq!(
        snapshot.row.unwrap().get_serde::<String>("title").unwrap(),
        "new"
    );
    assert_eq!(snapshot.record.unwrap().revision, first.records[0].revision);

    // Deletion before every earlier write must still establish a durable fence.
    h.apply(store, &event("b", 5, "", true)).await.unwrap();
    h.apply(store, &event("b", 1, "late create", false))
        .await
        .unwrap();
    let deleted = h.read(store, "b").await;
    assert!(deleted.row.is_none());
    assert!(deleted.record.unwrap().tombstone);
    // A newer snapshot explicitly recreates the row; stale deletion cannot undo it.
    h.apply(store, &event("b", 6, "recreated", false))
        .await
        .unwrap();
    h.apply(store, &event("b", 4, "", true)).await.unwrap();
    let recreated = h.read(store, "b").await;
    assert_eq!(
        recreated.row.unwrap().get_serde::<String>("title").unwrap(),
        "recreated"
    );
    assert_eq!(recreated.record.unwrap().revision.incarnation(), 2);
    // Repeated newer deletions advance the fence even while the row is absent.
    h.apply(store, &event("b", 7, "", true)).await.unwrap();
    h.apply(store, &event("b", 9, "", true)).await.unwrap();
    h.apply(store, &event("b", 8, "delayed recreate", false))
        .await
        .unwrap();
    assert!(h.read(store, "b").await.row.is_none());

    // Occurrence IDs alone do not authenticate the body at an equal version.
    assert!(h
        .prepare(store, &event("a", 3, "conflict", false))
        .await
        .is_err());
    // Another occurrence at the row's version (another event of the same
    // aggregate commit position) is superseded: the first arrival wins, the
    // row and its revision stay, and the input is received.
    let current = h.read(store, "a").await.record.unwrap().revision;
    let sibling = h.apply(store, &event("a", 3, "", true)).await.unwrap();
    assert_eq!(sibling.outcome, ProjectionCommitOutcome::Applied);
    assert!(sibling.records.is_empty(), "nothing is written");
    let snapshot = h.read(store, "a").await;
    assert_eq!(snapshot.record.unwrap().revision, current);
    assert_eq!(
        snapshot.row.unwrap().get_serde::<String>("title").unwrap(),
        "new"
    );
    assert_eq!(
        h.apply(store, &event("a", 3, "", true))
            .await
            .unwrap()
            .outcome,
        ProjectionCommitOutcome::Duplicate
    );
    // A late input may write only what its own version fences. An unfenced
    // write staged beside it (here, another row's) would land out of order,
    // so the whole batch is refused and nothing is written.
    let mut late = h
        .prepare(store, &occurrence("a", 1, 1, "a", "older", false))
        .await
        .unwrap();
    let mut stray = h
        .prepare(store, &event("stray", 1, "unfenced", false))
        .await
        .unwrap();
    stray.mutations[0].source_snapshot = None;
    late.mutations.extend(stray.mutations);
    let refused = store.commit_projection(late).await;
    assert!(
        matches!(
            refused,
            Err(ProjectionProtocolError::OutOfOrderInput { .. })
        ),
        "{:?}",
        refused.map(|result| result.outcome)
    );
    assert!(h.read(store, "stray").await.row.is_none());
    // A different stream cannot overwrite another aggregate's row.
    assert!(h
        .prepare(
            store,
            &occurrence("intruder", 99, 0, "a", "takeover", false)
        )
        .await
        .is_err());
    // Different aggregates with equal sequence have independent clocks.
    h.apply(store, &event("c", 1, "independent", false))
        .await
        .unwrap();
    assert!(h.read(store, "c").await.row.is_some());

    // Exact occurrence replay is a transport duplicate, not a second mutation.
    let e = event("a", 4, "latest", false);
    h.apply(store, &e).await.unwrap();
    let replay = h.apply(store, &e).await.unwrap();
    assert_eq!(replay.outcome, ProjectionCommitOutcome::Duplicate);
    assert!(replay.records.is_empty());

    // A stale-read observer cannot falsely confirm a row changed by a concurrent commit.
    h.apply(store, &event("race", 3, "initial", false))
        .await
        .unwrap();
    let stale = h
        .prepare(store, &event("race", 2, "old", false))
        .await
        .unwrap();
    h.apply(store, &event("race", 5, "racing", false))
        .await
        .unwrap();
    assert!(matches!(
        store.commit_projection(stale).await,
        Err(ProjectionProtocolError::RecordRevisionConflict { .. })
    ));

    // Multiple publications in one aggregate commit share a causation but have
    // an ordered publication ordinal. Late confirmation is still idempotent.
    h.apply(
        store,
        &occurrence("ordinal", 1, 1, "ordinal", "second", false),
    )
    .await
    .unwrap();
    h.apply(
        store,
        &occurrence("ordinal", 1, 0, "ordinal", "first", false),
    )
    .await
    .unwrap();
    assert_eq!(
        h.read(store, "ordinal")
            .await
            .row
            .unwrap()
            .get_serde::<String>("title")
            .unwrap(),
        "second"
    );

    // Even a lower-level writer cannot clear an existing source fence.
    let mut unfenced = h
        .prepare(store, &event("a", 6, "unsafe", false))
        .await
        .unwrap();
    unfenced.mutations[0].source_snapshot = None;
    assert!(matches!(
        store.commit_projection(unfenced).await,
        Err(ProjectionProtocolError::InvalidBatch(_))
    ));
    assert_eq!(
        h.read(store, "a")
            .await
            .row
            .unwrap()
            .get_serde::<String>("title")
            .unwrap(),
        "latest"
    );

    // Migration does not invent a source version for old read-model rows.
    let mut unversioned = h
        .prepare(store, &event("unversioned", 1, "old schema", false))
        .await
        .unwrap();
    unversioned.mutations[0].source_snapshot = None;
    store.commit_projection(unversioned).await.unwrap();
    assert!(h
        .prepare(store, &event("unversioned", 2, "new schema", false))
        .await
        .is_err());
}

/// A snapshot program fed by facts derived from one aggregate's events. Each
/// fact is a whole-row write fenced on its parent's version, per row: a fact
/// late against the stream's head still writes a row no newer fact has
/// written, and one late against its row is superseded, with the same proof
/// (an observation of the current revision and a receipt) a late event gets.
async fn derived_matrix(store: &impl ProjectionProtocolStore) {
    let h = Harness::new(store).await;

    // Parent 5's facts for two rows, with parent 6's fact for a third
    // between them. After parent 6 the stream's head is 6, so the second of
    // parent 5's facts is late against it, but no newer fact holds its row:
    // every fact is written.
    let mut written = Vec::new();
    for (sequence, row) in [(5, "dy"), (6, "dz"), (5, "dx")] {
        let title = if sequence == 5 { "five" } else { "six" };
        let applied = h
            .apply(store, &derived(sequence, row, Some(title)))
            .await
            .unwrap();
        assert_eq!(applied.outcome, ProjectionCommitOutcome::Applied);
        assert_eq!(applied.records.len(), 1, "{row} is written");
        written.push(applied);
    }
    // `dx` holds parent 5's fact: parent 4's is superseded.
    let late = h
        .apply(store, &derived(4, "dx", Some("four")))
        .await
        .unwrap();
    assert_eq!(late.outcome, ProjectionCommitOutcome::Applied);
    assert!(late.records.is_empty(), "a superseded fact writes nothing");
    let observed: Vec<_> = late
        .changes
        .iter()
        .filter(|change| change.kind == ProjectionChangeKind::Observation)
        .collect();
    assert_eq!(observed.len(), 1, "it observes the row that supersedes it");
    assert_eq!(
        observed[0].revision,
        Some(written[2].records[0].revision.clone())
    );
    for (row, title) in [("dx", "five"), ("dy", "five"), ("dz", "six")] {
        assert_eq!(h.title(store, row).await.as_deref(), Some(title));
    }

    // Each fact again: received, a duplicate, the superseded one included.
    for (sequence, row, title) in [
        (6, "dz", "six"),
        (5, "dy", "five"),
        (5, "dx", "five"),
        (4, "dx", "four"),
    ] {
        let again = h
            .apply(store, &derived(sequence, row, Some(title)))
            .await
            .unwrap();
        assert_eq!(again.outcome, ProjectionCommitOutcome::Duplicate);
        assert!(again.records.is_empty() && again.changes.is_empty());
    }

    // Another fact of parent 5 for `dx`: at the row's version, the first to
    // arrive keeps the row. Different content here breaks the deriver's
    // promise; the projection stays as the first fact left it.
    let current = h.read(store, "dx").await.record.unwrap().revision;
    let sibling = h
        .apply(
            store,
            &occurrence("parent", 5, 0, "parent", "parent", false)
                .derive(
                    "row-deriver",
                    "dx-again",
                    &RowDerived {
                        id: "dx".into(),
                        title: "five, again".into(),
                    },
                )
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sibling.outcome, ProjectionCommitOutcome::Applied);
    assert!(sibling.records.is_empty());
    assert_eq!(h.read(store, "dx").await.record.unwrap().revision, current);
    assert_eq!(h.title(store, "dx").await.as_deref(), Some("five"));

    // A removal is a fact: it leaves a tombstone at its version, and a late
    // fact for the row cannot resurrect it.
    h.apply(store, &derived(7, "dy", None)).await.unwrap();
    let resurrect = h
        .apply(store, &derived(6, "dy", Some("resurrected")))
        .await
        .unwrap();
    assert!(resurrect.records.is_empty());
    let removed = h.read(store, "dy").await;
    assert!(removed.row.is_none());
    assert!(removed.record.unwrap().tombstone);
    // A newer fact recreates it.
    h.apply(store, &derived(8, "dy", Some("eight")))
        .await
        .unwrap();
    assert_eq!(h.title(store, "dy").await.as_deref(), Some("eight"));

    // A row a derived fact holds belongs to its parent's stream: another
    // aggregate's fact cannot take it over.
    assert!(h
        .prepare(
            store,
            &occurrence("intruder", 99, 0, "intruder", "", false)
                .derive(
                    "row-deriver",
                    "dx",
                    &RowDerived {
                        id: "dx".into(),
                        title: "takeover".into(),
                    },
                )
                .unwrap()
        )
        .await
        .is_err());
}

#[tokio::test]
async fn source_snapshots_memory_reordering_and_atomic_confirmation() {
    let store = crate::InMemoryRepository::new();
    matrix(&store).await;
    derived_matrix(&store).await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn source_snapshots_sqlite_reordering_and_restart() {
    use crate::table::TableSchemaRegistry;
    let path = std::env::temp_dir().join(format!(
        "distributed-source-snapshots-{}.sqlite",
        uuid::Uuid::now_v7()
    ));
    let url = format!("sqlite:{}?mode=rwc", path.display());
    let store = crate::SqliteRepository::connect_and_migrate(&url)
        .await
        .unwrap();
    let mut registry = TableSchemaRegistry::new();
    registry
        .register_schema(SnapshotRow::schema().clone())
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    matrix(&store).await;
    derived_matrix(&store).await;
    store.pool().close().await;
    let restarted = crate::SqliteRepository::connect_and_migrate(&url)
        .await
        .unwrap();
    let h = Harness::new(&restarted).await;
    h.apply(&restarted, &event("b", 2, "after restart", false))
        .await
        .unwrap();
    assert!(h.read(&restarted, "b").await.row.is_none());
    restarted.pool().close().await;
    std::fs::remove_file(path).unwrap();
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn source_snapshots_postgres_reordering_and_restart() {
    let Some((_schema, url)) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
        "DISTRIBUTED_SNAPSHOT_TEST_POSTGRES_URL",
        "Postgres source snapshot test",
        "source_snapshots",
    )
    .await
    else {
        return;
    };
    let store = crate::PostgresRepository::connect_and_migrate(&url)
        .await
        .unwrap();
    let mut registry = crate::table::TableSchemaRegistry::new();
    registry
        .register_schema(SnapshotRow::schema().clone())
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    matrix(&store).await;
    derived_matrix(&store).await;
    store.pool().close().await;
    let restarted = crate::PostgresRepository::connect_and_migrate(&url)
        .await
        .unwrap();
    let h = Harness::new(&restarted).await;
    h.apply(&restarted, &event("b", 2, "after restart", false))
        .await
        .unwrap();
    assert!(h.read(&restarted, "b").await.row.is_none());
}

#[test]
fn source_snapshots_policy_is_explicit_hashed_and_rejects_delta_programs() {
    use crate::projection::{
        MutationKind as Kind, ProjectionArm, ProjectionOperation, ProjectionPartition,
        ProjectionProgram, SourceOrdering,
    };
    let snapshots = SNAPSHOTS.program().unwrap();
    let ordered = ProjectionProgram::try_new(
        snapshots.name(),
        snapshots.version(),
        ProjectionPartition::Unit,
        snapshots.arms().to_vec(),
    )
    .unwrap();
    assert!(snapshots.source_snapshots());
    assert!(!ordered.source_snapshots());
    assert_ne!(snapshots.id(), ordered.id());
    let arm = &snapshots.arms()[0];
    let op = &arm.operations()[0];
    for kind in [Kind::Insert, Kind::Patch, Kind::UpsertPatch, Kind::Recreate] {
        let operation = ProjectionOperation::try_new(
            op.operation_id(),
            0,
            kind,
            op.target().clone(),
            op.key().to_vec(),
            op.fields().to_vec(),
            vec![],
            vec![],
        )
        .unwrap();
        let arm =
            ProjectionArm::try_new(arm.arm_id(), arm.selector().clone(), vec![operation]).unwrap();
        let program =
            ProjectionProgram::try_new("delta", 1, ProjectionPartition::Unit, vec![arm]).unwrap();
        assert!(
            program
                .with_source_ordering(SourceOrdering::AggregateSnapshot)
                .is_err(),
            "{kind:?} cannot silently become a snapshot"
        );
    }
    let partitioned = ProjectionProgram::try_new(
        "partitioned",
        1,
        ProjectionPartition::Expression(op.key()[0].expression().clone()),
        snapshots.arms().to_vec(),
    )
    .unwrap();
    assert!(partitioned
        .with_source_ordering(SourceOrdering::AggregateSnapshot)
        .is_err());
}

#[test]
fn source_snapshots_reject_direct_materialization() {
    use crate::projection::placement::*;
    let result = ProjectionBinding::materialize_direct(
        DirectProjectionPlacement::new(&SNAPSHOTS),
        ProjectionSourceBinding::try_new("snapshot-domain", "ordered-domain-events", 1).unwrap(),
        ProjectionOwner::try_new("snapshot-direct").unwrap(),
        "distributed-projection-partition",
        1,
        vec![ProjectionOutput::try_new(
            "SnapshotRow",
            "source_snapshot_rows",
            SnapshotRow::schema().clone(),
        )
        .unwrap()],
        vec![],
        None,
    );
    assert!(matches!(
        result,
        Err(ProjectionTopologyError::DirectIneligible { .. })
    ));
}

fn rebuild_projector() -> crate::graphql::SurfaceProjector {
    crate::projection::LocalProjectionMounts::builder("snapshot-test", "events")
        .eventual(SNAPSHOTS)
        .build()
        .unwrap()
        .projector(SNAPSHOTS)
}

async fn rebuild_matrix(store: &impl ProjectionProtocolInspect) {
    let projector = rebuild_projector();
    let (_, binding) = projector.modeled[0].raw().unwrap();
    let physical = binding.physical_topology().unwrap();
    let compiled = CompiledProjectionTopology::from_modeled_binding(
        ProjectorTopologyId::new(physical.version(), physical.name(), physical.digest()).unwrap(),
        binding
            .outputs()
            .iter()
            .map(|o| (o.model(), o.storage(), o.schema())),
    )
    .unwrap();
    store
        .register_projection_models(compiled.topology(), compiled.ownership())
        .await
        .unwrap();
    let h = Harness {
        codec: compiled.codec(),
    };
    let first = event("a", 1, "old", false);
    let second = event("a", 2, "new", false);
    let removed = event("a", 3, "deleted", true);
    let mut old = h.prepare(store, &first).await.unwrap();
    old.mutations[0].source_snapshot = None;
    let applied = store.commit_projection(old).await.unwrap();
    let receipt = applied.change.unwrap();
    let original = h.read(store, "a").await;

    // Neither a missing record nor a suffix masquerading as full history passes.
    for history in [
        vec![],
        vec![second.clone()],
        vec![first.clone(), removed.clone()],
    ] {
        assert!(projector
            .begin_snapshot_rebuild(store)
            .await
            .unwrap()
            .from_complete_history(&history)
            .is_err());
    }
    let mut conflicting = second.clone();
    conflicting.overwrite_causation_id("another-cause");
    assert!(projector
        .begin_snapshot_rebuild(store)
        .await
        .unwrap()
        .from_complete_history(&[first.clone(), second.clone(), conflicting])
        .is_err());
    assert_eq!(h.read(store, "a").await.record, original.record);

    let rebuild = projector.begin_snapshot_rebuild(store).await.unwrap();
    // Reverse delivery and exact duplicate occurrences are deterministic.
    let plan = rebuild
        .from_complete_history(&[second.clone(), first.clone(), second.clone()])
        .unwrap();
    assert_eq!(plan.record_count(), 1);
    assert_eq!(plan.apply(store).await.unwrap(), 1);
    let row = h.read(store, "a").await;
    assert_eq!(
        row.row.unwrap().get("title"),
        Some(&RowValue::String("new".into()))
    );
    assert!(row.record.unwrap().source_snapshot.is_some());
    // The receipt survives the rebuild; no domain event was republished.
    let replayed = h.apply(store, &first).await.unwrap();
    assert_eq!(replayed.outcome, ProjectionCommitOutcome::Duplicate);
    assert_eq!(replayed.change, Some(receipt));
    assert!(replayed.changes.is_empty());
    h.apply(store, &removed).await.unwrap();

    // Exact inventory CAS rejects modifications made after begin, including inserts.
    let pending = projector
        .begin_snapshot_rebuild(store)
        .await
        .unwrap()
        .from_complete_history(&[first.clone(), second.clone(), removed.clone()])
        .unwrap();
    let other = event("b", 1, "other", false);
    h.apply(store, &other).await.unwrap();
    assert!(pending.apply(store).await.is_err());
    assert!(h.read(store, "a").await.row.is_none());
    // Missing the stored tombstone occurrence cannot resurrect it.
    assert!(projector
        .begin_snapshot_rebuild(store)
        .await
        .unwrap()
        .from_complete_history(&[first.clone(), second.clone(), other.clone()])
        .is_err());
    let recreated = event("a", 4, "recreated", false);
    let history = [first, second, removed, other, recreated.clone()];
    projector
        .begin_snapshot_rebuild(store)
        .await
        .unwrap()
        .from_complete_history(&history)
        .unwrap()
        .apply(store)
        .await
        .unwrap();
    let restored = h.read(store, "a").await;
    assert_eq!(restored.record.unwrap().revision.incarnation(), 2);
    assert_eq!(
        restored.row.unwrap().get("title"),
        Some(&RowValue::String("recreated".into()))
    );
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn rebuild_rollback(store: &impl ProjectionProtocolStore) {
    let projector = rebuild_projector();
    let before = projector.begin_snapshot_rebuild(store).await.unwrap();
    let h = Harness {
        codec: before.context.compiled.codec(),
    };
    let original_a = h.read(store, "a").await;
    let original_b = h.read(store, "b").await;
    let history = [
        event("a", 1, "old", false),
        event("a", 2, "new", false),
        event("a", 3, "deleted", true),
        event("a", 4, "recreated", false),
        event("a", 5, "valid first write", false),
        event("b", 1, "other", false),
        event("b", 2, "reject me", false),
    ];
    let error = before
        .from_complete_history(&history)
        .unwrap()
        .apply(store)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("rebuild_test_reject"), "{error}");
    let after_a = h.read(store, "a").await;
    let after_b = h.read(store, "b").await;
    assert_eq!(after_a.row, original_a.row);
    assert_eq!(after_b.row, original_b.row);
    assert_eq!(after_a.record, original_a.record);
    assert_eq!(after_b.record, original_b.record);
}

#[tokio::test]
async fn snapshot_rebuild_memory() {
    rebuild_matrix(&crate::InMemoryRepository::new()).await;
}

#[tokio::test]
async fn snapshot_rebuild_original_private_log_coverage() {
    use crate::projection::rebuild::AggregateRebuildCoverage;
    let identity = crate::repository::StreamIdentity::new("snapshot-item", "a").unwrap();
    let first = event("a", 1, "old", false);
    let third = event("a", 3, "current", false);
    let history = [first.clone(), third.clone()];
    let mut records = Vec::new();
    for (sequence, name) in [
        (1, "snapshot.changed"),
        (2, "snapshot.private"),
        (3, "snapshot.changed"),
    ] {
        let mut record = crate::EventRecord::new(name, vec![sequence as u8], sequence);
        record
            .metadata
            .insert("causation_id".into(), format!("cause-a-{sequence}"));
        records.push(record);
    }
    let private = [("snapshot.private", 1)];
    let witness =
        AggregateRebuildCoverage::from_retained_stream(&identity, 3, &records, &private, &history)
            .unwrap();
    assert_eq!(
        witness.source_digest(),
        AggregateRebuildCoverage::from_retained_stream(&identity, 3, &records, &private, &history)
            .unwrap()
            .source_digest()
    );
    let store = crate::InMemoryRepository::new();
    // This also exercises the original complete-prefix path and registers the
    // physical owner; retain its existing rows/tombstone source versions.
    rebuild_matrix(&store).await;
    let projector = rebuild_projector();
    let fresh_store = crate::InMemoryRepository::new();
    let (_, binding) = projector.modeled[0].raw().unwrap();
    let physical = binding.physical_topology().unwrap();
    let compiled = CompiledProjectionTopology::from_modeled_binding(
        ProjectorTopologyId::new(physical.version(), physical.name(), physical.digest()).unwrap(),
        binding
            .outputs()
            .iter()
            .map(|output| (output.model(), output.storage(), output.schema())),
    )
    .unwrap();
    fresh_store
        .register_projection_models(compiled.topology(), compiled.ownership())
        .await
        .unwrap();
    assert!(projector
        .begin_snapshot_rebuild(&fresh_store)
        .await
        .unwrap()
        .from_complete_history(&history)
        .is_err());
    let plan = projector
        .begin_snapshot_rebuild(&fresh_store)
        .await
        .unwrap()
        .from_complete_history_with_coverage(&history, &[witness.clone()])
        .unwrap();
    assert_eq!(plan.apply(&fresh_store).await.unwrap(), 1);
    let read = projector
        .begin_snapshot_rebuild(&fresh_store)
        .await
        .unwrap();
    let harness = Harness {
        codec: read.context.compiled.codec(),
    };
    assert_eq!(
        harness
            .read(&fresh_store, "a")
            .await
            .row
            .unwrap()
            .get("title"),
        Some(&RowValue::String("current".into()))
    );

    for altered in [
        vec![first.clone()],
        vec![first.clone(), event("a", 3, "altered", false)],
        vec![
            first.clone(),
            third.clone(),
            event("a", 4, "unwitnessed", false),
        ],
    ] {
        assert!(projector
            .begin_snapshot_rebuild(&fresh_store)
            .await
            .unwrap()
            .from_complete_history_with_coverage(&altered, &[witness.clone()])
            .is_err());
    }
    // A witness for this stream cannot cover a missing prefix in another.
    let mut mixed = history.to_vec();
    mixed.push(event("other", 2, "missing prefix", false));
    mixed.push(external_row("ledger", "external", 901, "sparse"));
    assert!(projector
        .begin_snapshot_rebuild(&fresh_store)
        .await
        .unwrap()
        .from_complete_history_with_coverage(&mixed, &[witness])
        .is_err());
    let bad = |head,
               records: &[crate::EventRecord],
               private: &[(&str, u64)],
               history: &[DomainEventOccurrence]| {
        assert!(AggregateRebuildCoverage::from_retained_stream(
            &identity, head, records, private, history
        )
        .is_err());
    };
    bad(4, &records, &private, &history); // independently captured head, truncated export
    bad(3, &records[..2], &private, &history);
    bad(3, &records, &[], &history); // absence never declares a record private
    bad(3, &records, &[("snapshot.private", 2)], &history);
    bad(3, &records, &private, &[third]); // missing required publication
    let mut multiple = history.to_vec();
    multiple.push(occurrence("a", 3, 1, "a", "second publication", false));
    bad(3, &records, &private, &multiple);
    let duplicate = [history[0].clone(), history[0].clone(), history[1].clone()];
    assert!(AggregateRebuildCoverage::from_retained_stream(
        &identity, 3, &records, &private, &duplicate
    )
    .is_ok());
    bad(
        3,
        &records,
        &[("snapshot.changed", 1), ("snapshot.private", 1)],
        &history,
    );
    for index in [0, 2] {
        let mut changed = records.clone();
        changed[index].event_name = "different.public.contract".into();
        bad(3, &changed, &private, &history);
        changed = records.clone();
        changed[index].event_version += 1;
        bad(3, &changed, &private, &history);
        changed = records.clone();
        changed[index]
            .metadata
            .insert("causation_id".into(), "different-command".into());
        bad(3, &changed, &private, &history);
    }
    let other = crate::repository::StreamIdentity::new("snapshot-item", "wrong").unwrap();
    assert!(AggregateRebuildCoverage::from_retained_stream(
        &other, 3, &records, &private, &history
    )
    .is_err());
    let mut reordered = records.clone();
    reordered.swap(0, 1);
    bad(3, &reordered, &private, &history);
}

/// Register `projector`'s models in `store` under its physical topology, and
/// a harness writing that topology as the projector would.
async fn register(
    store: &impl ProjectionProtocolStore,
    projector: &crate::graphql::SurfaceProjector,
) -> Harness {
    let (_, binding) = projector.modeled[0].raw().unwrap();
    let physical = binding.physical_topology().unwrap();
    let compiled = CompiledProjectionTopology::from_modeled_binding(
        ProjectorTopologyId::new(physical.version(), physical.name(), physical.digest()).unwrap(),
        binding
            .outputs()
            .iter()
            .map(|output| (output.model(), output.storage(), output.schema())),
    )
    .unwrap();
    store
        .register_projection_models(compiled.topology(), compiled.ownership())
        .await
        .unwrap();
    Harness {
        codec: compiled.codec(),
    }
}

/// A snapshot program fed by derived facts rebuilds from a history of them
/// like one fed by external facts: no sequence prefix can be checked (a
/// parent may derive nothing), so the caller vouches the history is complete;
/// every existing row must still be covered, its stored fact present and not
/// newer than the history's. The rebuilt rows fence later deliveries.
#[tokio::test]
async fn snapshot_rebuild_from_derived_facts() {
    let store = crate::InMemoryRepository::new();
    let projector = crate::projection::LocalProjectionMounts::builder("derived-test", "events")
        .eventual(DERIVED_SNAPSHOTS)
        .build()
        .unwrap()
        .projector(DERIVED_SNAPSHOTS);
    let h = register(&store, &projector).await;
    let five_x = derived(5, "dx", Some("five"));
    let five_y = derived(5, "dy", Some("five"));
    let six_x = derived(6, "dx", Some("six"));
    let removed_y = derived(7, "dy", None);
    // The parents themselves are in the archive too; this program ignores them.
    let parent = occurrence("parent", 6, 0, "parent", "parent", false);
    let history = [
        removed_y.clone(),
        six_x.clone(),
        parent,
        five_y.clone(),
        five_x.clone(),
        six_x.clone(),
    ];
    let plan = projector
        .begin_snapshot_rebuild(&store)
        .await
        .unwrap()
        .from_complete_history(&history)
        .unwrap();
    assert_eq!(plan.record_count(), 2, "dx's row and dy's tombstone");
    plan.apply(&store).await.unwrap();
    assert_eq!(h.title(&store, "dx").await.as_deref(), Some("six"));
    let tombstone = h.read(&store, "dy").await;
    assert!(tombstone.row.is_none() && tombstone.record.unwrap().tombstone);

    // Delivered after the rebuild, an older fact is superseded by the row.
    let late = h.apply(&store, &five_x).await.unwrap();
    assert!(late.records.is_empty());
    assert_eq!(h.title(&store, "dx").await.as_deref(), Some("six"));

    // A history without a stored row's fact, or ending before it, fails
    // closed: the rebuild never takes a row back.
    for partial in [vec![five_x.clone(), five_y.clone()], vec![six_x, five_y]] {
        assert!(projector
            .begin_snapshot_rebuild(&store)
            .await
            .unwrap()
            .from_complete_history(&partial)
            .is_err());
    }
    assert_eq!(h.title(&store, "dx").await.as_deref(), Some("six"));
}

#[tokio::test]
async fn snapshot_rebuild_external_sparse_members_and_mixed_origins() {
    let store = crate::InMemoryRepository::new();
    let projector = crate::projection::LocalProjectionMounts::builder("external-test", "events")
        .eventual(EXTERNAL_SNAPSHOTS)
        .build()
        .unwrap()
        .projector(EXTERNAL_SNAPSHOTS);
    register(&store, &projector).await;
    let capture = projector.begin_snapshot_rebuild(&store).await.unwrap();
    let a = external_row("ledger-a", "a", 7, "old");
    let b = external_row("ledger-a", "b", 7, "same transaction, different member");
    let newer = external_row("ledger-a", "a", 42, "new");
    let aggregate = event("aggregate", 1, "unrelated", false);
    let derived = aggregate
        .derive(
            "ledger-indexer",
            "summary",
            &ExternalRow {
                id: "derived".into(),
                title: "not a snapshot".into(),
            },
        )
        .unwrap();
    // A fact derived from an aggregate's event is not an external fact: an
    // external snapshot program refuses it, as it refuses its parent.
    assert!(projector
        .begin_snapshot_rebuild(&store)
        .await
        .unwrap()
        .from_complete_history(&[a.clone(), derived.clone()])
        .is_err());
    let history = [
        newer.clone(),
        b.clone(),
        a.clone(),
        aggregate.clone(),
        a.clone(),
    ];
    let plan = capture.from_complete_history(&history).unwrap();
    assert_eq!(plan.record_count(), 2);
    assert_eq!(plan.apply(&store).await.unwrap(), 2);
    let read = projector.begin_snapshot_rebuild(&store).await.unwrap();
    assert!(
        read.from_complete_history(&[a.clone(), b.clone()]).is_err(),
        "stored newer source evidence cannot disappear"
    );
    for conflict in [
        external_row("ledger-a", "a", 42, "altered"),
        external_row("other-ledger", "a", 43, "new"),
    ] {
        let mut changed = history.to_vec();
        changed.push(conflict);
        assert!(projector
            .begin_snapshot_rebuild(&store)
            .await
            .unwrap()
            .from_complete_history(&changed)
            .is_err());
    }
    // An aggregate projector ignores unrelated external facts and derived
    // events, but still requires its own complete aggregate prefix.
    let aggregate_store = crate::InMemoryRepository::new();
    let aggregate_projector = rebuild_projector();
    register(&aggregate_store, &aggregate_projector).await;
    let mixed = [aggregate.clone(), a, b, newer, derived];
    assert_eq!(
        aggregate_projector
            .begin_snapshot_rebuild(&aggregate_store)
            .await
            .unwrap()
            .from_complete_history(&mixed)
            .unwrap()
            .record_count(),
        1
    );
    assert!(aggregate_projector
        .begin_snapshot_rebuild(&aggregate_store)
        .await
        .unwrap()
        .from_complete_history(&[
            event("aggregate", 2, "missing prefix", false),
            external_row("ledger", "c", 100, "unrelated")
        ])
        .is_err());
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn snapshot_rebuild_sqlite() {
    let store = crate::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    let mut registry = crate::table::TableSchemaRegistry::new();
    registry
        .register_schema(SnapshotRow::schema().clone())
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    rebuild_matrix(&store).await;
    sqlx::query("CREATE TRIGGER rebuild_test_reject BEFORE UPDATE ON source_snapshot_rows WHEN NEW.title = 'reject me' BEGIN SELECT RAISE(ABORT, 'rebuild_test_reject'); END")
        .execute(store.pool()).await.unwrap();
    rebuild_rollback(&store).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn snapshot_rebuild_postgres() {
    let Some((_schema, url)) = crate::sqlx_repo::postgres_test_schema::postgres_test_schema(
        "DISTRIBUTED_REBUILD_TEST_POSTGRES_URL",
        "Postgres source snapshot test",
        "snapshot_rebuild",
    )
    .await
    else {
        return;
    };
    let store = crate::PostgresRepository::connect_and_migrate(&url)
        .await
        .unwrap();
    let mut registry = crate::table::TableSchemaRegistry::new();
    registry
        .register_schema(SnapshotRow::schema().clone())
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    rebuild_matrix(&store).await;
    sqlx::query("ALTER TABLE source_snapshot_rows ADD CONSTRAINT rebuild_test_reject CHECK (title <> 'reject me')")
        .execute(store.pool()).await.unwrap();
    rebuild_rollback(&store).await;
}

/// Rebuild `records` rows from their complete history on a counted pool and
/// pin the statements of the inventory read and of the apply.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn rebuild_statements<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ProjectionProtocolStore,
    records: usize,
    inventory_bound: usize,
    apply_bound: usize,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    use crate::sqlx_repo::statement_count_tests::{assert_at_most, statements};
    let projector = rebuild_projector();
    let history = (0..records)
        .map(|index| event(&format!("counted-{index}"), 1, "title", false))
        .collect::<Vec<_>>();
    let (rebuild, inventory) = statements(pool, projector.begin_snapshot_rebuild(store)).await;
    assert_at_most(
        &format!("rebuild inventory before {records} records"),
        &inventory,
        inventory_bound,
    );
    let plan = rebuild.unwrap().from_complete_history(&history).unwrap();
    let (applied, apply) = statements(pool, plan.apply(store)).await;
    assert_eq!(applied.unwrap(), records);
    assert_at_most(
        &format!("rebuild of {records} records"),
        &apply,
        apply_bound,
    );
}

#[cfg(any(feature = "sqlite", feature = "postgres"))]
async fn register_rebuild_topology(store: &impl ProjectionProtocolStore) {
    let projector = rebuild_projector();
    let (_, binding) = projector.modeled[0].raw().unwrap();
    let physical = binding.physical_topology().unwrap();
    let compiled = CompiledProjectionTopology::from_modeled_binding(
        ProjectorTopologyId::new(physical.version(), physical.name(), physical.digest()).unwrap(),
        binding
            .outputs()
            .iter()
            .map(|o| (o.model(), o.storage(), o.schema())),
    )
    .unwrap();
    store
        .register_projection_models(compiled.topology(), compiled.ownership())
        .await
        .unwrap();
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite_rebuild_statements_are_pinned() {
    use crate::sqlx_repo::statement_count_tests::{counted_sqlite_pool, COUNTING};
    let counting = COUNTING.lock().await;
    let pool = counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    let mut registry = crate::table::TableSchemaRegistry::new();
    registry
        .register_schema(SnapshotRow::schema().clone())
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    register_rebuild_topology(&store).await;
    // Inventory: partition lock upsert, generation check and one read of
    // every record; the store's first also reads the registered topology and
    // inserts the first generation.
    // Apply: the inventory again, partition ownership, one read of the
    // records, then per record its row version and row upsert, one change
    // insert, one record upsert and the partition head update. The first
    // apply adds the first generation, the registered model and its
    // ownership. The change feed entry comes last. Only the two statements
    // per record grow.
    rebuild_statements(&pool, &store, 1, 5, 14).await;
    rebuild_statements(&pool, &store, 10, 3, 29).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn postgres_rebuild_statements_are_pinned() {
    use crate::sqlx_repo::statement_count_tests::{counted_postgres_pool, COUNTING};
    let counting = COUNTING.lock().await;
    // Its own schema of the shared protocol database: a rebuild inventories
    // the whole topology, and this history is the same on every run.
    let Some((_schema, pool)) = counted_postgres_pool(
        &counting,
        "DISTRIBUTED_TEST_POSTGRES_URL",
        "rebuild_statements",
    )
    .await
    else {
        return;
    };
    let store = crate::PostgresRepository::new(pool.clone());
    let mut registry = crate::table::TableSchemaRegistry::new();
    registry
        .register_schema(SnapshotRow::schema().clone())
        .unwrap();
    store
        .bootstrap_table_schema_for_dev(&registry)
        .await
        .unwrap();
    register_rebuild_topology(&store).await;
    // As SQLite's first run; a database that already holds the partition runs
    // one and two fewer.
    rebuild_statements(&pool, &store, 10, 5, 32).await;
}
