use super::*;
use serde::Serialize;

#[derive(Clone, serde::Serialize, serde::Deserialize, crate::read_model::ReadModel)]
#[readmodel(table = "derived_rows", primary_key = ["bytes"])]
struct DerivedRows {
    bytes: u64,
}
#[allow(non_snake_case)]
fn SaveDerived() -> crate::mutation::Mutation<()> {
    crate::mutation_file!("tests/fixtures/derived_event_save.graphql")
}
use crate::projection::lower::{EventualOnly, ProjectionDescriptor};
crate::projection! {
    const DERIVED_ROWS: ProjectionDescriptor<EventualOnly> = {
        name: "derived-rows", version: 1, model: DerivedRows,
        on { events: [Indexed], mutation: SaveDerived, input: { row: body }, },
    };
}
crate::projection! {
    const SNAPSHOT_ROWS: ProjectionDescriptor<EventualOnly> = {
        name: "derived-snapshot-rows", version: 1, model: DerivedRows,
        source: aggregate_snapshot,
        on { events: [Indexed], mutation: SaveDerived, input: { row: body }, },
    };
}
crate::projection! {
    const EXTERNAL_ROWS: ProjectionDescriptor<EventualOnly> = {
        name: "external-source-rows", version: 1, model: DerivedRows,
        source: external_snapshot,
        on { events: [Indexed], mutation: SaveDerived, input: { row: body }, },
    };
}

fn external(position: u64, bytes: u64) -> DomainEventOccurrence {
    DomainEventOccurrence::capture_external(
        ExternalEventSource {
            producer: "external.ledger".into(),
            stream: "source:account".into(),
            position,
            key: "balance".into(),
            variant: None,
        },
        std::time::UNIX_EPOCH,
        Default::default(),
        &Indexed { bytes },
    )
    .unwrap()
}

fn variant(position: u64, bytes: u64, variant: Option<&str>) -> DomainEventOccurrence {
    let mut source = external(position, bytes).external_source().unwrap().clone();
    source.variant = variant.map(str::to_owned);
    DomainEventOccurrence::capture_external_fact(source, std::time::UNIX_EPOCH, &Indexed { bytes })
        .unwrap()
}

/// A variant names one of several facts at one position: a fact of its own
/// (its own id), in the same stream at the same version.
#[test]
fn a_variant_is_another_fact_at_the_same_stream_version() {
    let plain = variant(7, 10, None);
    let a = variant(7, 10, Some("a"));
    let b = variant(7, 11, Some("b"));
    assert_eq!(
        plain.id(),
        external(7, 10).id(),
        "no variant, the id as before"
    );
    assert_ne!(a.id(), plain.id());
    assert_ne!(a.id(), b.id());
    let version = |occurrence: &DomainEventOccurrence| {
        let version =
            crate::projection_protocol::StreamVersion::from_occurrence(occurrence).unwrap();
        (version.stream_bytes(), version.position())
    };
    assert_eq!(version(&a), version(&b));
    assert_eq!(version(&a), version(&plain));
    let wire = serde_json::to_value(&plain).unwrap();
    assert!(wire["external"].get("variant").is_none());
    assert_eq!(
        DomainEventOccurrence::from_canonical_bytes(&a.canonical_bytes().unwrap()).unwrap(),
        a
    );
    for invalid in ["", "line\nbreak"] {
        let mut source = a.external_source().unwrap().clone();
        source.variant = Some(invalid.into());
        assert!(DomainEventOccurrence::capture_external_fact(
            source,
            std::time::UNIX_EPOCH,
            &Indexed { bytes: 10 }
        )
        .is_err());
    }
}

/// A fact a command relays is the producer's alone: caused by itself, with
/// no metadata of the run, so two relays are the same bytes.
#[test]
fn a_relayed_external_fact_is_caused_by_itself_and_repeats_byte_for_byte() {
    let first = variant(7, 10, None);
    assert_eq!(first.causation_id(), Some(first.id()));
    assert_eq!(first.metadata().len(), 1);
    assert_eq!(
        first.canonical_bytes().unwrap(),
        variant(7, 10, None).canonical_bytes().unwrap()
    );
}

#[test]
fn external_occurrence_has_no_aggregate_and_stable_content_independent_identity() {
    let first = external(7, 10);
    let retry = external(7, 10);
    let conflict = external(7, 11);
    assert_eq!(first, retry);
    assert_eq!(first.id(), conflict.id());
    assert_ne!(
        first.canonical_bytes().unwrap(),
        conflict.canonical_bytes().unwrap()
    );
    assert_ne!(first.id(), external(8, 10).id());
    let wire = serde_json::to_value(&first).unwrap();
    assert!(wire.get("aggregate_type").is_none());
    assert!(wire.get("aggregate_id").is_none());
    assert!(wire.get("aggregate_sequence").is_none());
    assert_eq!(
        DomainEventOccurrence::from_canonical_bytes(&first.canonical_bytes().unwrap()).unwrap(),
        first
    );
    let outbox = crate::outbox::OutboxMessage::from_domain_event_occurrence(&first).unwrap();
    assert_eq!(outbox.domain_event_occurrence().unwrap(), first);
    let derived = first
        .derive("indexer", "summary", &Indexed { bytes: 12 })
        .unwrap();
    assert_eq!(derived.external_source(), first.external_source());
    assert_eq!(
        DomainEventOccurrence::from_canonical_bytes(&derived.canonical_bytes().unwrap()).unwrap(),
        derived
    );
}

#[test]
fn external_source_snapshots_fence_positions_conflicts_and_origin() {
    use crate::projection_protocol::StreamVersion as Version;
    let first = external(7, 10);
    let fence = Version::from_occurrence(&first).unwrap();
    assert!(!Version::from_occurrence(&external(6, 9))
        .unwrap()
        .advances(&fence)
        .unwrap());
    assert!(!Version::from_occurrence(&first)
        .unwrap()
        .advances(&fence)
        .unwrap());
    assert!(Version::from_occurrence(&external(8, 11))
        .unwrap()
        .advances(&fence)
        .unwrap());
    assert!(Version::from_occurrence(&external(7, 11))
        .unwrap()
        .advances(&fence)
        .is_err());
    assert!(Version::from_occurrence(&source())
        .unwrap()
        .advances(&fence)
        .is_err());
    assert!(EXTERNAL_ROWS
        .server_executor()
        .unwrap()
        .plan(&first)
        .is_ok());
    assert!(EXTERNAL_ROWS
        .server_executor()
        .unwrap()
        .plan(&source())
        .is_err());
    assert!(SNAPSHOT_ROWS
        .server_executor()
        .unwrap()
        .plan(&first)
        .is_err());
    assert!(DERIVED_ROWS.server_executor().unwrap().plan(&first).is_ok());
}

#[derive(Serialize)]
struct Indexed {
    bytes: u64,
}
impl DomainEventContract for Indexed {
    const EVENT_NAME: &'static str = "document.indexed";
    const EVENT_VERSION: u64 = 1;
    fn descriptor() -> DomainEventDescriptor {
        <Self as DomainEvent>::DESCRIPTOR.clone()
    }
}
impl DomainEvent for Indexed {
    const DESCRIPTOR: DomainEventDescriptor = DomainEventDescriptor {
        name: std::borrow::Cow::Borrowed("document.indexed"),
        version: 1,
        body: DomainEventBodyDescriptor::distributed_json(
            DomainEventBodyKind::Event,
            "Indexed",
            1,
            "indexed-v1",
            "sha256:1111111111111111111111111111111111111111111111111111111111111111",
        ),
    };
}
fn source() -> DomainEventOccurrence {
    let mut entity = crate::Entity::with_id("document-1");
    entity.set_causation_id("command-1");
    entity.set_correlation_id("request-1");
    entity.digest("document.changed", &()).unwrap();
    entity
        .capture_domain_event("document", &Indexed { bytes: 1 })
        .unwrap();
    entity.pending_domain_events()[0].clone()
}

#[test]
fn derived_retry_round_trip_preserves_source_provenance() {
    let source = source();
    let derived = source
        .derive("indexer", "summary", &Indexed { bytes: 10 })
        .unwrap();
    let repeated = source
        .derive("indexer", "summary", &Indexed { bytes: 10 })
        .unwrap();
    assert_eq!(derived, repeated);
    assert_eq!(
        derived.canonical_bytes().unwrap(),
        repeated.canonical_bytes().unwrap()
    );
    assert_eq!(derived.aggregate_id(), source.aggregate_id());
    assert_eq!(derived.aggregate_sequence(), source.aggregate_sequence());
    assert_eq!(derived.occurred_at_unix_ms(), source.occurred_at_unix_ms());
    assert_eq!(derived.causation_id(), source.causation_id());
    assert_eq!(derived.correlation_id(), source.correlation_id());
    assert_eq!(
        derived.derivation().unwrap().source_occurrence_id,
        source.id()
    );
    assert_eq!(
        DomainEventOccurrence::from_canonical_bytes(&derived.canonical_bytes().unwrap()).unwrap(),
        derived
    );
    assert!(source.derivation().is_none());
    assert_eq!(
        DomainEventOccurrence::from_canonical_bytes(&source.canonical_bytes().unwrap()).unwrap(),
        source
    );
    let nested = derived
        .derive("renderer", "html", &Indexed { bytes: 20 })
        .unwrap();
    assert_eq!(
        nested.derivation().unwrap().source_occurrence_id,
        derived.id()
    );
    assert_eq!(nested.aggregate_id(), source.aggregate_id());
}

#[test]
fn derived_identity_binds_producer_key_body_and_parent() {
    let source = source();
    let first = source
        .derive("indexer", "one", &Indexed { bytes: 10 })
        .unwrap();
    for other in [
        source
            .derive("other", "one", &Indexed { bytes: 10 })
            .unwrap(),
        source
            .derive("indexer", "two", &Indexed { bytes: 10 })
            .unwrap(),
        source
            .derive("indexer", "one", &Indexed { bytes: 11 })
            .unwrap(),
        first
            .derive("indexer", "one", &Indexed { bytes: 10 })
            .unwrap(),
    ] {
        assert_ne!(first.id(), other.id());
    }
}

#[test]
fn derived_keys_and_canonical_tampering_fail_closed() {
    let source = source();
    for key in ["".into(), " ".into(), "a\nb".into(), "x".repeat(1025)] {
        assert!(source
            .derive("indexer", &key, &Indexed { bytes: 1 })
            .is_err());
    }
    assert!(source.derive("", "key", &Indexed { bytes: 1 }).is_err());
    let derived = source
        .derive("indexer", "one", &Indexed { bytes: 10 })
        .unwrap();
    for (pointer, value) in [
        ("/derivation/output_key", serde_json::json!("changed")),
        ("/aggregate_sequence", serde_json::json!(10)),
        ("/occurred_at_unix_ms", serde_json::json!(0)),
        ("/body", serde_json::json!("e30=")),
    ] {
        let mut wire = serde_json::to_value(&derived).unwrap();
        *wire.pointer_mut(pointer).unwrap() = value;
        assert!(
            DomainEventOccurrence::from_canonical_bytes(&canonical_json_bytes(&wire).unwrap())
                .is_err()
        );
    }
}

/// A derived fact orders at its parent's version under its own id, and keeps
/// its parent's origin. A snapshot program declaring that origin takes it as a
/// whole-row snapshot at that version; one declaring the other origin refuses
/// it, as it refuses the parent.
#[test]
fn a_derived_fact_is_a_snapshot_of_its_parents_origin_and_version() {
    use crate::projection_protocol::StreamVersion;
    let source = source();
    let derived = source
        .derive("indexer", "one", &Indexed { bytes: 10 })
        .unwrap();
    let parent = StreamVersion::from_occurrence(&source).unwrap();
    let child = StreamVersion::from_occurrence(&derived).unwrap();
    assert_eq!(child.position(), parent.position());
    assert_eq!(child.stream_bytes(), parent.stream_bytes());
    assert_ne!(child.occurrence_id(), parent.occurrence_id());
    let plan = |program: ProjectionDescriptor<EventualOnly>, event: &DomainEventOccurrence| {
        program.server_executor().unwrap().plan(event)
    };
    assert_eq!(plan(DERIVED_ROWS, &derived).unwrap().records().count(), 1);
    let snapshot = plan(SNAPSHOT_ROWS, &derived).unwrap();
    assert!(snapshot.resolved.source_snapshots());
    assert_eq!(snapshot.records().count(), 1);
    assert!(
        plan(EXTERNAL_ROWS, &derived).is_err(),
        "not an external fact"
    );

    let external_parent = external(7, 10);
    let external_derived = external_parent
        .derive("indexer", "summary", &Indexed { bytes: 12 })
        .unwrap();
    assert_eq!(
        StreamVersion::from_occurrence(&external_derived)
            .unwrap()
            .stream_bytes(),
        StreamVersion::from_occurrence(&external_parent)
            .unwrap()
            .stream_bytes()
    );
    assert!(plan(EXTERNAL_ROWS, &external_derived)
        .unwrap()
        .resolved
        .source_snapshots());
    assert!(
        plan(SNAPSHOT_ROWS, &external_derived).is_err(),
        "not an aggregate's"
    );
}

/// An external fact's outbox row is a row of its entity's stream at its
/// position, the same for every command that relays it, so the outbox claims
/// one entity's facts in position order whatever order they were enqueued in.
#[tokio::test]
async fn the_outbox_claims_an_entitys_external_facts_in_position_order() {
    use crate::outbox::OutboxMessage;
    use crate::outbox_worker::{ClaimOutboxMessages, OutboxStore};
    use crate::{CommitBatch, InMemoryRepository, TransactionalCommit};

    let later = OutboxMessage::from_domain_event_occurrence(&external(8, 1)).unwrap();
    let earlier = OutboxMessage::from_domain_event_occurrence(&external(7, 1)).unwrap();
    assert_eq!(
        (&later.source_aggregate_type, &later.source_aggregate_id),
        (&earlier.source_aggregate_type, &earlier.source_aggregate_id)
    );
    assert_eq!(
        (later.source_sequence, earlier.source_sequence),
        (Some(8), Some(7))
    );
    assert!(OutboxMessage::from_domain_event_occurrence(&external(8, 1))
        .unwrap()
        .is_same_message(&later));

    let repo = InMemoryRepository::new();
    for message in [&later, &earlier] {
        let mut batch = CommitBatch::empty();
        batch.outbox_messages.push(message.clone());
        repo.commit_batch(batch).await.unwrap();
    }
    let store = repo.outbox_store();
    let head = store
        .claim(ClaimOutboxMessages::new(
            "worker",
            1,
            std::time::Duration::from_secs(60),
        ))
        .await
        .unwrap();
    assert_eq!(
        head.iter().map(OutboxMessage::id).collect::<Vec<_>>(),
        [earlier.id()]
    );
    let behind = store
        .claim(ClaimOutboxMessages::new(
            "other",
            1,
            std::time::Duration::from_secs(60),
        ))
        .await
        .unwrap();
    assert!(behind.is_empty(), "a later position waits for the earlier");
}
