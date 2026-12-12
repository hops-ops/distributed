use std::error::Error as _;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::bus::{Bus, FailurePolicy, InMemoryBus, RunOptions};
use crate::bus::{Message, MessageKind};
use crate::graphql::SurfaceProjector;
use crate::microsvc::{CausalProjectorContext, HandlerError, ProjectionRepairHandle, Routes};
use crate::projection_protocol::{
    CompiledProjectionTopology, ProjectionProtocolStore, ProjectionQuerySnapshotRequest,
};
#[cfg(feature = "graphql")]
use crate::projection_protocol::{ProjectionScopeCodec, ProjectorTopologyId};
use crate::read_model::RelationalReadModel;
use crate::table::{RowKey, RowValue};
use crate::InMemoryRepository;

use crate::microsvc::Service;

const FACT_NAME: &str = "task15.todo_changed";

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, crate::domain_event::DomainState)]
#[domain_state(version = 1)]
struct TodoChanged {
    id: String,
    title: String,
}

#[derive(
    Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, crate::read_model::ReadModel,
)]
#[readmodel(table = "task15_primary_views", primary_key = ["id"])]
struct PrimaryView {
    id: String,
    title: String,
}

#[derive(
    Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, crate::read_model::ReadModel,
)]
#[readmodel(table = "task15_secondary_views", primary_key = ["id"])]
struct SecondaryView {
    id: String,
    title: String,
}

#[derive(
    Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, crate::read_model::ReadModel,
)]
#[readmodel(table = "task15_malformed_views", primary_key = ["id"])]
struct MalformedView {
    id: String,
}

#[cfg(feature = "graphql")]
fn generated_modeled_projector_program(
) -> Result<crate::projection::ProjectionProgram, crate::projection::ProjectionProgramError> {
    modeled_projector_program("title")
}

/// The projector's program, with the row's title taken from the event's
/// `title_from` field.
#[cfg(feature = "graphql")]
fn modeled_projector_program(
    title_from: &'static str,
) -> Result<crate::projection::ProjectionProgram, crate::projection::ProjectionProgramError> {
    use crate::mutation::{
        body_field_binding, compile_projection, MutationColumn, MutationOperation, MutationProgram,
        ProjectionHandler,
    };
    use crate::projection::MutationKind;
    use crate::projection::{
        ProjectionEventSelector, ProjectionPartition, ProjectionTarget, ProjectionValueType,
    };

    let column = |name: &str| MutationColumn::try_new(name, ProjectionValueType::String, [name]);
    let mutation = MutationProgram::try_new(
        "task11_multi_mutation",
        1,
        vec![
            MutationOperation::try_new(
                "upsert-primary",
                MutationKind::Upsert,
                ProjectionTarget::try_new("PrimaryView", "task15_primary_views")?,
                vec![column("id")?],
                vec![column("id")?, column("title")?],
            )?,
            MutationOperation::try_new(
                "upsert-secondary",
                MutationKind::Upsert,
                ProjectionTarget::try_new("SecondaryView", "task15_secondary_views")?,
                vec![column("id")?],
                vec![column("id")?, column("title")?],
            )?,
        ],
    )?;
    let selector = ProjectionEventSelector::try_from_descriptor(
        &crate::domain_event::DomainEventDescriptor::state::<TodoChanged>("task15.todo_changed", 1),
    )?;
    compile_projection(
        "task11-generated-multi-table",
        1,
        ProjectionPartition::Unit,
        [ProjectionHandler::try_new(
            "changed",
            selector,
            vec![
                body_field_binding(["id"], ["id"], ProjectionValueType::String)?,
                body_field_binding(["title"], [title_from], ProjectionValueType::String)?,
            ],
            mutation,
        )?],
    )
}

#[cfg(feature = "graphql")]
fn generated_modeled_projector_lower(
    plan: &crate::projection::ResolvedProjectionPlan,
) -> Result<
    crate::projection::lower::LoweredProjectionPlan,
    crate::projection::lower::ProjectionLoweringError,
> {
    use crate::projection::lower::{finish_lowering, lower_model_mutation};
    let mut records = Vec::new();
    for mutation in plan.mutations() {
        match mutation.target().model() {
            "PrimaryView" => records.push(lower_model_mutation::<PrimaryView>(mutation)?),
            "SecondaryView" => records.push(lower_model_mutation::<SecondaryView>(mutation)?),
            other => {
                return Err(crate::projection::lower::ProjectionLoweringError::Table(
                    crate::table::TableStoreError::Metadata(format!("unknown model `{other}`")),
                ));
            }
        }
    }
    finish_lowering(plan, records)
}

#[cfg(feature = "graphql")]
fn generated_modeled_projector_inventory() -> Result<
    crate::projection::lower::ProjectionOutputInventory,
    crate::projection::lower::ProjectionLoweringError,
> {
    use crate::projection::lower::{ProjectionOutputInventory, ProjectionOutputModel};
    Ok(ProjectionOutputInventory::new(
        vec![
            ProjectionOutputModel::of::<PrimaryView>()?,
            ProjectionOutputModel::of::<SecondaryView>()?,
        ],
        Vec::new(),
    ))
}

#[cfg(feature = "graphql")]
const GENERATED_MODELED_PROJECTOR: crate::projection::lower::ProjectionDescriptor<
    crate::projection::lower::EventualOnly,
> = crate::projection::lower::ProjectionDescriptor::new(
    "task11-generated-multi-table",
    1,
    || {
        static PROGRAM: crate::projection::lower::ProjectionProgramCell =
            crate::projection::lower::ProjectionProgramCell::new();
        PROGRAM.get_or_build(generated_modeled_projector_program)
    },
    generated_modeled_projector_lower,
    generated_modeled_projector_inventory,
);

/// The same projection after a release changed its program: the title is
/// now the event's id.
#[cfg(feature = "graphql")]
const CHANGED_MODELED_PROJECTOR: crate::projection::lower::ProjectionDescriptor<
    crate::projection::lower::EventualOnly,
> = crate::projection::lower::ProjectionDescriptor::new(
    "task11-generated-multi-table",
    1,
    || {
        static PROGRAM: crate::projection::lower::ProjectionProgramCell =
            crate::projection::lower::ProjectionProgramCell::new();
        PROGRAM.get_or_build(|| modeled_projector_program("id"))
    },
    generated_modeled_projector_lower,
    generated_modeled_projector_inventory,
);

fn primary_projector() -> SurfaceProjector {
    SurfaceProjector::new("task15_a_primary")
        .facts([FACT_NAME])
        .models(["PrimaryView"])
}

fn secondary_projector() -> SurfaceProjector {
    SurfaceProjector::new("task15_b_secondary")
        .facts([FACT_NAME])
        .models(["SecondaryView"])
}

/// The delivery of one `TodoChanged` occurrence of aggregate `todo/{id}`, as
/// the outbox publishes it.
fn fact_message(id: &str, title: &str) -> Message {
    versioned_fact_message(id, title, 1)
}

fn versioned_fact_message(id: &str, title: &str, event_version: u64) -> Message {
    occurrence_message(
        FACT_NAME,
        event_version,
        id,
        &TodoChanged {
            id: id.into(),
            title: title.into(),
        },
    )
}

/// The delivery of one occurrence named `name` with `body`, as the outbox
/// publishes it: the message id is the occurrence id and the causation is
/// the occurrence's.
fn occurrence_message(
    name: &str,
    event_version: u64,
    id: &str,
    body: &impl serde::Serialize,
) -> Message {
    let mut occurrence = crate::domain_event::DomainEventOccurrence::capture(
        crate::domain_event::DomainEventDescriptor::state::<TodoChanged>(
            name.to_owned(),
            event_version,
        ),
        crate::domain_event::DomainEventEnvelope {
            aggregate_type: "todo".into(),
            aggregate_id: id.into(),
            aggregate_sequence: 1,
            publication_ordinal: 0,
            occurred_at: std::time::UNIX_EPOCH + std::time::Duration::from_secs(1),
            metadata: std::collections::BTreeMap::new(),
        },
        body,
    )
    .unwrap();
    occurrence.overwrite_causation_id(&format!("command-{id}"));
    crate::outbox::OutboxMessage::from_domain_event_occurrence(&occurrence)
        .unwrap()
        .into()
}

fn row_key(id: &str) -> RowKey {
    RowKey::new([("id", RowValue::String(id.to_string()))])
}

#[cfg(feature = "graphql")]
fn generated_modeled_projector(
    route: crate::projection::placement::ProjectionExecutorRoute,
) -> (SurfaceProjector, ProjectorTopologyId) {
    modeled_projector(GENERATED_MODELED_PROJECTOR, route)
}

#[cfg(feature = "graphql")]
fn modeled_projector(
    descriptor: crate::projection::lower::ProjectionDescriptor<
        crate::projection::lower::EventualOnly,
    >,
    route: crate::projection::placement::ProjectionExecutorRoute,
) -> (SurfaceProjector, ProjectorTopologyId) {
    use crate::graphql::SurfaceModeledProjection;
    use crate::projection::catalog::{ProjectionBindingActivation, ProjectionCatalog};
    use crate::projection::placement::{
        ProjectionBinding, ProjectionBindingState, ProjectionOutput, ProjectionOwner,
        ProjectionPhysicalTopology, ProjectionSourceBinding, PROJECTION_PARTITION_CODEC_VERSION,
    };

    let topology = ProjectorTopologyId::new(1, "task11-generated-runtime", [0x6b; 32]).unwrap();
    let binding = ProjectionBinding::materialize_eventual(
        descriptor.eventual(),
        ProjectionSourceBinding::try_new("task11-domain", "ordered-domain-events", 1).unwrap(),
        ProjectionOwner::try_new("task11-generated-owner").unwrap(),
        "distributed-projection-partition",
        PROJECTION_PARTITION_CODEC_VERSION,
        vec![
            ProjectionOutput::try_new(
                "PrimaryView",
                "task15_primary_views",
                PrimaryView::schema().clone(),
            )
            .unwrap(),
            ProjectionOutput::try_new(
                "SecondaryView",
                "task15_secondary_views",
                SecondaryView::schema().clone(),
            )
            .unwrap(),
        ],
        Vec::new(),
        Some(ProjectionPhysicalTopology::from_protocol(&topology)),
    )
    .unwrap();
    let catalog = ProjectionCatalog::try_new(vec![binding.clone()]).unwrap();
    let active = catalog
        .activate(vec![ProjectionBindingActivation::new(
            binding.id(),
            binding.program_id(),
            ProjectionBindingState::Active,
            Some(route),
        )])
        .unwrap();
    let modeled =
        SurfaceModeledProjection::try_from_descriptor(descriptor, &catalog, &active, binding.id())
            .unwrap();
    (
        SurfaceProjector::new("task11-generated-runtime").modeled(modeled),
        topology,
    )
}

#[cfg(feature = "graphql")]
#[test]
#[should_panic(expected = "mount it with `Routes::modeled_projector(...).handle(...)`")]
fn legacy_route_builder_rejects_unit_partition_modeled_projection() {
    let (projector, _) = generated_modeled_projector(
        crate::projection::placement::ProjectionExecutorRoute::local("task11-service").unwrap(),
    );

    let _ = Routes::new()
        .with_read_model_store(InMemoryRepository::new())
        .causal_projector::<TodoChanged>(projector)
        .model::<PrimaryView>()
        .handle(|_context: CausalProjectorContext, _fact: TodoChanged| async move { Ok(()) });
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn explicit_modeled_projector_handler_applies_the_compiled_projection() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let invoked = Arc::new(AtomicBool::new(false));
    let handler_invoked = Arc::clone(&invoked);
    let (projector, topology) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-explicit").unwrap());
    let routes = Routes::new()
        .with_read_model_store(repository.clone())
        .modeled_projector(projector)
        .handle(move |context, projection| {
            let invoked = Arc::clone(&handler_invoked);
            async move {
                invoked.store(true, Ordering::Release);
                projection
                    .apply(GENERATED_MODELED_PROJECTOR, &context)
                    .await
            }
        });
    let service = Service::new()
        .named("task11-explicit")
        .routes(routes)
        .with_bus(bus.clone());
    bus.publish_message(versioned_fact_message(
        "todo-explicit",
        "visible handler",
        1,
    ))
    .await
    .unwrap();

    service.run(RunOptions::until_idle()).await.unwrap();

    assert!(invoked.load(Ordering::Acquire));
    let snapshot = repository
        .projection_query_snapshot(&modeled_snapshot_request(
            &topology,
            "PrimaryView",
            PrimaryView::schema(),
            "todo-explicit",
        ))
        .await
        .unwrap();
    assert_eq!(
        snapshot
            .row
            .as_ref()
            .and_then(|row| row.get_serde::<String>("title").ok())
            .as_deref(),
        Some("visible handler")
    );
}

#[cfg(feature = "graphql")]
fn modeled_snapshot_request(
    topology: &ProjectorTopologyId,
    model: &str,
    schema: &'static crate::table::TableSchema,
    id: &str,
) -> ProjectionQuerySnapshotRequest {
    let codec = ProjectionScopeCodec::with_models(
        topology.clone(),
        [
            ("PrimaryView", PrimaryView::schema()),
            ("SecondaryView", SecondaryView::schema()),
        ],
    )
    .unwrap();
    ProjectionQuerySnapshotRequest::new(
        &codec,
        None,
        model,
        RowKey::new([("id", RowValue::String(id.into()))]),
    )
    .unwrap_or_else(|error| {
        panic!(
            "modeled snapshot request for {} / {} failed: {error}",
            schema.model_name, model
        )
    })
}

#[cfg(feature = "graphql")]
#[test]
fn generated_catalog_mount_is_fluent_and_remote_routes_do_not_subscribe() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let repository = InMemoryRepository::new();
    let (local, _) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-service").unwrap());
    let local_routes = Routes::new()
        .with_read_model_store(repository.clone())
        .consume_projection(local);
    assert_eq!(
        Service::new()
            .routes(local_routes)
            .subscription_plan()
            .events,
        vec![FACT_NAME]
    );

    let (remote, _) =
        generated_modeled_projector(ProjectionExecutorRoute::remote("task11-remote").unwrap());
    let remote_routes = Routes::new()
        .with_read_model_store(repository)
        .consume_projection(remote);
    assert!(Service::new()
        .routes(remote_routes)
        .subscription_plan()
        .events
        .is_empty());
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn the_same_catalog_program_executes_in_a_separate_projector_service() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let (application_route, _) =
        generated_modeled_projector(ProjectionExecutorRoute::remote("task11-remote").unwrap());
    let application = Service::new().routes(
        Routes::new()
            .with_read_model_store(repository.clone())
            .consume_projection(application_route),
    );
    assert!(
        application.subscription_plan().events.is_empty(),
        "the application records the remote binding without consuming its event"
    );

    let (projector_route, topology) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-remote").unwrap());
    let projector_service = Service::new()
        .named("task11-remote")
        .routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .consume_projection(projector_route),
        )
        .with_bus(bus.clone());
    assert_eq!(
        projector_service.subscription_plan().events,
        vec![FACT_NAME]
    );

    bus.publish_message(versioned_fact_message("todo-remote", "remote catalog", 1))
        .await
        .unwrap();
    projector_service
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    for (model, schema) in [
        ("PrimaryView", PrimaryView::schema()),
        ("SecondaryView", SecondaryView::schema()),
    ] {
        let snapshot = repository
            .projection_query_snapshot(&modeled_snapshot_request(
                &topology,
                model,
                schema,
                "todo-remote",
            ))
            .await
            .unwrap();
        assert_eq!(
            snapshot
                .row
                .as_ref()
                .and_then(|row| row.get_serde::<String>("title").ok())
                .as_deref(),
            Some("remote catalog")
        );
        assert_eq!(
            snapshot
                .record
                .as_ref()
                .map(|record| record.revision.revision()),
            Some(1)
        );
        // The commit's last change is at or after the record's own.
        let record_change = snapshot.record.as_ref().unwrap().change.position();
        assert!(snapshot.change_head.unwrap().position() >= record_change);
    }
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn generated_local_mount_rejects_missing_or_mismatched_service_identity_before_bootstrap() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let (unnamed, _) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-service").unwrap());
    let unnamed = Service::new().routes(
        Routes::new()
            .with_read_model_store(InMemoryRepository::new())
            .consume_projection(unnamed),
    );
    assert!(matches!(
        unnamed.bootstrap_projectors().await,
        Err(HandlerError::Projection(
            crate::projection_protocol::ProjectionProtocolError::InvalidBatch(_)
        ))
    ));

    let (mismatched, _) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-service").unwrap());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Service::new()
            .routes(
                Routes::new()
                    .with_read_model_store(InMemoryRepository::new())
                    .consume_projection(mismatched),
            )
            .named("different-service")
    }));
    assert!(result.is_err());
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn generated_mount_applies_both_modeled_rows_through_one_causal_commit() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let (projector, topology) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-service").unwrap());
    let service = Service::new()
        .named("task11-service")
        .routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .consume_projection(projector),
        )
        .with_bus(bus.clone());
    bus.publish_message(versioned_fact_message("todo-modeled", "catalog runtime", 1))
        .await
        .unwrap();

    service.run(RunOptions::until_idle()).await.unwrap();
    let primary = repository
        .projection_query_snapshot(&modeled_snapshot_request(
            &topology,
            "PrimaryView",
            PrimaryView::schema(),
            "todo-modeled",
        ))
        .await
        .unwrap();
    let secondary = repository
        .projection_query_snapshot(&modeled_snapshot_request(
            &topology,
            "SecondaryView",
            SecondaryView::schema(),
            "todo-modeled",
        ))
        .await
        .unwrap();
    for snapshot in [primary, secondary] {
        assert_eq!(
            snapshot
                .row
                .as_ref()
                .and_then(|row| row.get_serde::<String>("title").ok())
                .as_deref(),
            Some("catalog runtime")
        );
        assert_eq!(
            snapshot
                .record
                .as_ref()
                .map(|record| record.revision.revision()),
            Some(1)
        );
        // The commit's last change is at or after the record's own.
        let record_change = snapshot.record.as_ref().unwrap().change.position();
        assert!(snapshot.change_head.unwrap().position() >= record_change);
    }
}

/// The stored change epoch of the modeled projector's one partition, read
/// from the head of its change log.
#[cfg(feature = "graphql")]
async fn stored_change_epoch(
    repository: &InMemoryRepository,
    topology: &ProjectorTopologyId,
) -> crate::projection_protocol::ProjectionEpoch {
    use crate::projection_protocol::{ProjectionChangeRead, ProjectionProtocolInspect};

    let partition = ProjectionScopeCodec::new(topology.clone())
        .encode_partition(None)
        .unwrap();
    match repository
        .projection_changes(topology, &partition, None, 100)
        .await
        .unwrap()
    {
        ProjectionChangeRead::Changes {
            head: Some(head), ..
        } => head.epoch().clone(),
        other => panic!("the partition has a readable change log: {other:?}"),
    }
}

#[cfg(feature = "graphql")]
async fn modeled_title(
    repository: &InMemoryRepository,
    topology: &ProjectorTopologyId,
    id: &str,
) -> Option<String> {
    repository
        .projection_query_snapshot(&modeled_snapshot_request(
            topology,
            "PrimaryView",
            PrimaryView::schema(),
            id,
        ))
        .await
        .unwrap()
        .row
        .and_then(|row| row.get_serde::<String>("title").ok())
}

/// A store an earlier release wrote: its partition was created with the
/// epoch the application declared then. The service starts on it and
/// delivers into the same change log, with nothing reset or refused.
#[cfg(feature = "graphql")]
#[tokio::test]
async fn a_partition_created_with_a_declared_epoch_keeps_it_when_the_service_starts() {
    use crate::projection::placement::ProjectionExecutorRoute;
    use crate::projection_protocol::ProjectionEpoch;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let (projector, topology) = modeled_projector(
        GENERATED_MODELED_PROJECTOR,
        ProjectionExecutorRoute::local("task11-service").unwrap(),
    );
    let declared = ProjectionEpoch::new("todos-v1").unwrap();
    repository.insert_projection_partition(
        &topology,
        &ProjectionScopeCodec::new(topology.clone())
            .encode_partition(None)
            .unwrap(),
        &declared,
    );
    let service = Service::new()
        .named("task11-service")
        .routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .consume_projection(projector),
        )
        .with_bus(bus.clone());
    bus.publish_message(versioned_fact_message("todo-kept", "delivered", 1))
        .await
        .unwrap();

    service.run(RunOptions::until_idle()).await.unwrap();

    assert_eq!(
        modeled_title(&repository, &topology, "todo-kept")
            .await
            .as_deref(),
        Some("delivered")
    );
    assert_eq!(stored_change_epoch(&repository, &topology).await, declared);
}

/// During a rollout two nodes of one service run different programs of the
/// same projection. Both write the one partition: each event is projected by
/// the program of the node that received it, into one change log.
#[cfg(feature = "graphql")]
#[tokio::test]
async fn nodes_on_different_projection_programs_write_the_same_partition() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let node = |descriptor| {
        let (projector, topology) = modeled_projector(
            descriptor,
            ProjectionExecutorRoute::local("task11-service").unwrap(),
        );
        let service = Service::new()
            .named("task11-service")
            .routes(
                Routes::new()
                    .with_read_model_store(repository.clone())
                    .consume_projection(projector),
            )
            .with_bus(bus.clone());
        (service, topology)
    };
    let (previous, topology) = node(GENERATED_MODELED_PROJECTOR);
    let (next, next_topology) = node(CHANGED_MODELED_PROJECTOR);
    assert_eq!(topology, next_topology);
    assert_ne!(
        GENERATED_MODELED_PROJECTOR.program_id().unwrap(),
        CHANGED_MODELED_PROJECTOR.program_id().unwrap()
    );

    bus.publish_message(versioned_fact_message("todo-1", "first", 1))
        .await
        .unwrap();
    previous.run(RunOptions::until_idle()).await.unwrap();
    let epoch = stored_change_epoch(&repository, &topology).await;

    bus.publish_message(versioned_fact_message("todo-2", "second", 1))
        .await
        .unwrap();
    next.run(RunOptions::until_idle()).await.unwrap();
    bus.publish_message(versioned_fact_message("todo-3", "third", 1))
        .await
        .unwrap();
    let (previous, _) = node(GENERATED_MODELED_PROJECTOR);
    previous.run(RunOptions::until_idle()).await.unwrap();

    let title = |id| modeled_title(&repository, &topology, id);
    assert_eq!(title("todo-1").await.as_deref(), Some("first"));
    assert_eq!(title("todo-2").await.as_deref(), Some("todo-2"));
    assert_eq!(title("todo-3").await.as_deref(), Some("third"));
    assert_eq!(stored_change_epoch(&repository, &topology).await, epoch);
}

#[cfg(feature = "graphql")]
#[tokio::test]
/// A fact a name-based transport fans to this projector, of a version its
/// selector does not take, is not its input: nothing is written and nothing
/// fails.
async fn same_name_different_version_is_not_this_projectors_input() {
    use crate::projection::placement::ProjectionExecutorRoute;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let (projector, topology) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-service").unwrap());
    let service = Service::new()
        .named("task11-service")
        .routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .consume_projection(projector),
        )
        .with_bus(bus.clone());
    bus.publish_message(versioned_fact_message("todo-v2", "not selected", 2))
        .await
        .unwrap();

    service.run(RunOptions::until_idle()).await.unwrap();
    let snapshot = repository
        .projection_query_snapshot(&modeled_snapshot_request(
            &topology,
            "PrimaryView",
            PrimaryView::schema(),
            "todo-v2",
        ))
        .await
        .unwrap();
    assert!(snapshot.row.is_none());
    assert_eq!(
        snapshot.change_head, None,
        "a skipped selector writes nothing"
    );
}

#[tokio::test]
async fn public_builder_fans_one_fact_out_and_replays_partial_success_exactly() {
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let fail_secondary_once = Arc::new(AtomicBool::new(true));

    let primary = primary_projector();
    let secondary = secondary_projector();
    let primary_calls = Arc::clone(&calls);
    let secondary_calls = Arc::clone(&calls);
    let secondary_failure = Arc::clone(&fail_secondary_once);
    let routes = Routes::new()
        .with_read_model_store(repository.clone())
        .causal_projector::<TodoChanged>(primary.clone())
        .model::<PrimaryView>()
        .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
            let calls = Arc::clone(&primary_calls);
            async move {
                {
                    let mut calls = calls.lock().unwrap();
                    if calls.contains(&"primary") {
                        return Err(HandlerError::Rejected(
                            "an applied projector must not be reinvoked on sibling retry".into(),
                        ));
                    }
                    calls.push("primary");
                }
                context
                    .project(&PrimaryView {
                        id: fact.id,
                        title: fact.title,
                    })
                    .await?;
                Ok(())
            }
        })
        .causal_projector::<TodoChanged>(secondary)
        .model::<SecondaryView>()
        .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
            let calls = Arc::clone(&secondary_calls);
            let fail = Arc::clone(&secondary_failure);
            async move {
                calls.lock().unwrap().push("secondary");
                if fail.swap(false, Ordering::SeqCst) {
                    return Err(HandlerError::Other(
                        "injected transient projector failure".into(),
                    ));
                }
                context
                    .project(&SecondaryView {
                        id: fact.id,
                        title: fact.title,
                    })
                    .await?;
                Ok(())
            }
        });
    let service = Service::new().routes(routes).with_bus(bus.clone());
    bus.publish_message(fact_message("todo-1", "causal cache"))
        .await
        .unwrap();

    service.run(RunOptions::until_idle()).await.unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        vec!["primary", "secondary", "secondary"],
        "an applied sibling is skipped while only the failed projector retries"
    );

    let compiled = CompiledProjectionTopology::compile(
        &primary.name,
        &primary.facts,
        &primary.models,
        &primary.partition,
        [PrimaryView::schema()],
    )
    .unwrap();
    let codec = compiled.codec();
    let snapshot = repository
        .projection_query_snapshot(
            &ProjectionQuerySnapshotRequest::new(&codec, None, "PrimaryView", row_key("todo-1"))
                .unwrap(),
        )
        .await
        .unwrap();
    let row = snapshot.row.expect("projected physical row");
    assert_eq!(row.get_serde::<String>("title").unwrap(), "causal cache");
    let record = snapshot.record.expect("projection record revision");
    assert_eq!(record.revision.incarnation(), 1);
    assert_eq!(record.revision.revision(), 1);
    assert!(snapshot.change_head.unwrap().position() >= record.change.position());
}

#[tokio::test]
async fn service_fans_same_fact_out_across_projector_only_route_bundles() {
    static INFERRED_PRIMARY_CALLS: AtomicUsize = AtomicUsize::new(0);

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let secondary_calls = Arc::new(AtomicUsize::new(0));
    INFERRED_PRIMARY_CALLS.store(0, Ordering::SeqCst);

    let primary_routes = Routes::new()
        .with_read_model_store(repository.clone())
        .causal_projector::<TodoChanged>(primary_projector())
        .model::<PrimaryView>()
        .handle(|context, fact: TodoChanged| async move {
            INFERRED_PRIMARY_CALLS.fetch_add(1, Ordering::SeqCst);
            context
                .project(&PrimaryView {
                    id: fact.id,
                    title: fact.title,
                })
                .await?;
            Ok(())
        });
    let secondary_seen = Arc::clone(&secondary_calls);
    let secondary_routes = Routes::new()
        .with_read_model_store(repository)
        .causal_projector::<TodoChanged>(secondary_projector())
        .model::<SecondaryView>()
        .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
            let seen = Arc::clone(&secondary_seen);
            async move {
                seen.fetch_add(1, Ordering::SeqCst);
                context
                    .project(&SecondaryView {
                        id: fact.id,
                        title: fact.title,
                    })
                    .await?;
                Ok(())
            }
        });
    let service = Service::new()
        .routes(primary_routes)
        .routes(secondary_routes)
        .with_bus(bus.clone());
    assert_eq!(
        service.subscription_plan().events,
        vec![FACT_NAME.to_string()]
    );
    bus.publish_message(fact_message("todo-2", "cross bundle"))
        .await
        .unwrap();
    service.run(RunOptions::until_idle()).await.unwrap();

    assert_eq!(INFERRED_PRIMARY_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(secondary_calls.load(Ordering::SeqCst), 1);
}

/// What the primary projector of [`two_projector_service`] does with an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Primary {
    Projects,
    /// Refuses every input, the way a release with a deterministic
    /// projection bug does.
    Rejects,
    /// Fails every input with a retryable error, the way a projection whose
    /// dependency never comes back does.
    FailsRetryably,
    /// Fails the first delivery of input `b` with a retryable error and
    /// projects everything else, the way a dependency that blips does.
    BlipsOnB,
    /// Never returns from the first delivery of input `b` and projects
    /// everything else, the way a process that dies or stalls holding it
    /// does: the delivery is neither acknowledged nor handed back.
    ParksOnB,
}

/// Where [`two_projector_service`] registers its routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    /// The default delivery lane.
    Routes,
    /// A named delivery lane, next to an event handler of the same fact in
    /// another lane, so the service's own consumer has two lanes.
    Lanes,
}

/// Two projectors of one fact in a named service.
fn two_projector_service(
    repository: &InMemoryRepository,
    primary: Primary,
    applied: &Arc<Mutex<Vec<(&'static str, String)>>>,
    placement: Placement,
) -> Service {
    let primary_applied = Arc::clone(applied);
    let secondary_applied = Arc::clone(applied);
    let projectors = Routes::new()
        .with_read_model_store(repository.clone())
        .causal_projector::<TodoChanged>(primary_projector())
        .model::<PrimaryView>()
        .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
            let applied = Arc::clone(&primary_applied);
            async move {
                applied.lock().unwrap().push(("primary", fact.id.clone()));
                match primary {
                    Primary::Projects => {}
                    Primary::Rejects => {
                        return Err(HandlerError::rejected("the primary view cannot hold this"))
                    }
                    Primary::FailsRetryably => {
                        return Err(HandlerError::Other("the primary store is down".into()))
                    }
                    Primary::BlipsOnB => {
                        let deliveries_of_b = applied
                            .lock()
                            .unwrap()
                            .iter()
                            .filter(|seen| **seen == ("primary", "b".to_string()))
                            .count();
                        if fact.id == "b" && deliveries_of_b == 1 {
                            return Err(HandlerError::Other("the primary store blipped".into()));
                        }
                    }
                    Primary::ParksOnB => {
                        let deliveries_of_b = applied
                            .lock()
                            .unwrap()
                            .iter()
                            .filter(|seen| **seen == ("primary", "b".to_string()))
                            .count();
                        if fact.id == "b" && deliveries_of_b == 1 {
                            std::future::pending::<()>().await;
                        }
                    }
                }
                let id = fact.id.clone();
                context
                    .project(&PrimaryView {
                        id: fact.id,
                        title: fact.title,
                    })
                    .await?;
                applied.lock().unwrap().push(("primary projected", id));
                Ok(())
            }
        })
        .causal_projector::<TodoChanged>(secondary_projector())
        .model::<SecondaryView>()
        .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
            let applied = Arc::clone(&secondary_applied);
            async move {
                applied.lock().unwrap().push(("secondary", fact.id.clone()));
                context
                    .project(&SecondaryView {
                        id: fact.id,
                        title: fact.title,
                    })
                    .await?;
                Ok(())
            }
        });
    let service = Service::new().named("task15-isolation");
    match placement {
        Placement::Routes => service.routes(projectors),
        Placement::Lanes => service.lane("projections", projectors).lane(
            "effects",
            Routes::new().with_dependencies(()).event(FACT_NAME).handle(
                |_ctx: &crate::microsvc::Context<()>| async { Ok(serde_json::Value::Null) },
            ),
        ),
    }
}

/// A delivery its transport could not decode is never passed by a
/// projector: the projector cannot tell which input it skips, so its
/// consumer retains the delivery and stops. Only a delivery whose name is
/// known and is not one of the projector's events goes the ordinary way.
#[test]
fn a_projector_never_passes_a_delivery_it_cannot_decode() {
    use crate::bus::{MessageRouter as _, TransportError};

    let repository = InMemoryRepository::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let service = Arc::new(two_projector_service(
        &repository,
        Primary::Projects,
        &applied,
        Placement::Routes,
    ));
    let error = || TransportError::permanent("envelope header is not UTF-8");
    for consumer in service.projector_consumers() {
        for name in [FACT_NAME, ""] {
            let undecodable = Message::new(name, MessageKind::Event, Vec::new());
            let halted = consumer.undecodable(&undecodable, error());
            assert!(halted.should_retain_and_stop(), "{name:?}: {halted}");
            assert!(
                halted.to_string().contains(consumer.projection()),
                "{halted}"
            );
        }
        let other = Message::new("task15.unrelated", MessageKind::Event, Vec::new());
        let passed = consumer.undecodable(&other, error());
        assert!(!passed.should_retain_and_stop(), "{passed}");
    }
}

/// The 2026-11-25 halt: a rollout leaves one projection unable to accept its
/// inputs. That projector must stop alone with a recorded failure, and resume
/// from its failed input once the release is corrected and the failure
/// repaired.
#[tokio::test]
async fn a_projector_that_rejects_its_input_stops_alone_and_resumes_after_repair() {
    failing_projector_stops_alone_and_resumes_after_repair(
        InMemoryBus::new(),
        Primary::Rejects,
        Placement::Routes,
    )
    .await;
}

/// A retryable failure that exhausts its attempts is given up on the same
/// way: recorded as the projector's terminal failure, never dead-lettered
/// and passed, so no later input reaches the projector before the repair.
#[tokio::test]
async fn a_projector_that_exhausts_its_retries_stops_alone_and_resumes_after_repair() {
    failing_projector_stops_alone_and_resumes_after_repair(
        InMemoryBus::new(),
        Primary::FailsRetryably,
        Placement::Routes,
    )
    .await;
}

/// A projector registered in a named delivery lane is still a consumer of
/// its own with one lane, so it never runs on the laned runner: it gives up
/// on its input the same way, recorded and stopped, never dead-lettered.
#[tokio::test]
async fn a_projector_in_a_delivery_lane_exhausts_its_retries_the_same_way() {
    failing_projector_stops_alone_and_resumes_after_repair(
        InMemoryBus::new(),
        Primary::FailsRetryably,
        Placement::Lanes,
    )
    .await;
}

/// The same on a durable bus whose group is set explicitly, as an
/// application does: the projectors still consume as separate groups.
#[cfg(feature = "sqlite")]
#[tokio::test]
async fn a_rejecting_projector_stops_alone_on_a_sql_bus_with_an_explicit_group() {
    projector_stops_alone_on_a_sql_bus(Primary::Rejects).await;
}

/// On the SQL log, which counts a delivery's attempts itself, a retryable
/// failure that exhausts them stops the projector on its input: the input is
/// never dead-lettered and the offset never moves past it.
#[cfg(feature = "sqlite")]
#[tokio::test]
async fn a_projector_exhausting_its_retries_on_a_sql_bus_stops_on_its_input() {
    projector_stops_alone_on_a_sql_bus(Primary::FailsRetryably).await;
}

/// On Redis Streams: a retained input is the group's oldest pending entry,
/// so after the repair it is delivered again before the inputs behind it,
/// which the repaired partition would refuse.
#[cfg(feature = "redis-streams")]
#[tokio::test]
async fn a_projector_on_redis_resumes_from_its_failed_input_after_repair() {
    let Some(url) = crate::test_env::require_service("REDIS_URL", "projector repair on Redis")
    else {
        return;
    };
    for failing in [Primary::Rejects, Primary::FailsRetryably] {
        let bus = crate::bus::RedisStreamBus::connect(&url)
            .unwrap()
            .namespace(format!(
                "projector-repair-{}",
                uuid::Uuid::now_v7().simple()
            ))
            // A retained input is handed back with no delay; the lease only
            // bounds how long a dead consumer holds one.
            .with_lease(std::time::Duration::from_secs(1));
        failing_projector_stops_alone_and_resumes_after_repair(bus, failing, Placement::Routes)
            .await;
    }
}

/// On RabbitMQ: a retained input is requeued in its place, so after the
/// repair it is delivered again before the inputs behind it.
#[cfg(feature = "rabbitmq")]
#[tokio::test]
async fn a_projector_on_rabbitmq_resumes_from_its_failed_input_after_repair() {
    let Some(url) = crate::test_env::require_service("AMQP_URL", "projector repair on RabbitMQ")
    else {
        return;
    };
    for failing in [Primary::Rejects, Primary::FailsRetryably] {
        let bus = crate::bus::RabbitBus::connect(&url)
            .namespace(format!(
                "projector-repair-{}",
                uuid::Uuid::now_v7().simple()
            ))
            .await
            .unwrap();
        failing_projector_stops_alone_and_resumes_after_repair(bus, failing, Placement::Routes)
            .await;
    }
}

/// On NATS JetStream, which counts deliveries on the broker.
#[cfg(feature = "nats")]
#[tokio::test]
async fn a_projector_on_nats_stops_on_its_input_whether_it_rejects_or_exhausts_its_retries() {
    let Some(url) = crate::test_env::require_service(
        "DISTRIBUTED_ARCHIVE_TEST_NATS_URL",
        "projector isolation on NATS",
    ) else {
        return;
    };
    for failing in [Primary::Rejects, Primary::FailsRetryably] {
        let namespace = format!("projector-isolation-{}", uuid::Uuid::now_v7().simple());
        let bus = crate::bus::NatsBus::connect(&url)
            .namespace(&namespace)
            .await
            .unwrap();
        bus.ensure_stream().await.unwrap();
        failing_projector_stops_alone_and_resumes_after_repair(bus, failing, Placement::Routes)
            .await;
    }
}

#[cfg(feature = "sqlite")]
async fn projector_stops_alone_on_a_sql_bus(failing: Primary) {
    use sqlx::Row as _;

    let directory =
        std::env::temp_dir().join(format!("projector-isolation-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir(&directory).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(directory.clone());
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(directory.join("bus.sqlite"))
                .create_if_missing(true),
        )
        .await
        .unwrap();
    let bus = crate::bus::SqliteBus::new(pool.clone()).group("isolation");
    bus.ensure_tables().await.unwrap();

    failing_projector_stops_alone_and_resumes_after_repair(bus, failing, Placement::Routes).await;

    let mut consumers: Vec<String> = sqlx::query("SELECT consumer FROM bus_offset")
        .fetch_all(&pool)
        .await
        .unwrap()
        .iter()
        .map(|row| row.get("consumer"))
        .collect();
    consumers.sort();
    assert_eq!(
        consumers,
        ["isolation-task15_a_primary", "isolation-task15_b_secondary"],
        "one cursor per projector; the service has no event handler of its own"
    );
}

/// Deliveries a retryable failure gets before it is given up on.
const PROJECTOR_ATTEMPTS: u32 = 3;

/// A projector's input that fails once and is retried is projected when
/// the retry succeeds, even though a later input of the same partition was
/// projected while it waited for its backoff (a bus whose retry does not
/// keep the message's place). The retried input must not be taken for one
/// already covered and passed.
async fn a_retried_input_is_projected_after_a_later_one<B>(bus: B)
where
    B: Bus + crate::bus::BusConsumer + Clone + 'static,
{
    let repository = InMemoryRepository::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let service =
        || two_projector_service(&repository, Primary::BlipsOnB, &applied, Placement::Routes);
    for id in ["a", "b", "c"] {
        bus.publish_message(fact_message(id, "title"))
            .await
            .unwrap();
    }
    let projected = |applied: &Arc<Mutex<Vec<(&'static str, String)>>>| -> Vec<String> {
        applied
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| *name == "primary projected")
            .map(|(_, id)| id.clone())
            .collect()
    };
    let shutdown = crate::bus::Shutdown::new();
    let done = {
        let (applied, shutdown) = (Arc::clone(&applied), shutdown.clone());
        async move {
            while projected(&applied).len() < 3 {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            shutdown.trigger();
        }
    };
    // The backoff leaves time for the next input to be delivered while the
    // failed one waits, on a bus that does that.
    let backoff = std::time::Duration::from_millis(300);
    let run = service().with_bus(bus.clone()).run(
        RunOptions::until_shutdown(shutdown.clone())
            .with_backoff(crate::bus::RetryBackoff::new(backoff, backoff)),
    );
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        let (result, ()) = tokio::join!(run, done);
        result
    })
    .await;
    let mut projected = projected(&applied);
    let calls = applied.lock().unwrap().clone();
    outcome
        .unwrap_or_else(|_| panic!("every input is projected; calls: {calls:?}"))
        .unwrap();
    projected.sort();
    assert_eq!(projected, ["a", "b", "c"], "calls: {calls:?}");
}

#[tokio::test]
async fn a_retried_input_is_projected_after_a_later_one_in_memory() {
    a_retried_input_is_projected_after_a_later_one(InMemoryBus::new()).await;
}

#[cfg(feature = "nats")]
#[tokio::test]
async fn a_retried_input_is_projected_after_a_later_one_on_nats() {
    let Some(url) = crate::test_env::require_service(
        "DISTRIBUTED_ARCHIVE_TEST_NATS_URL",
        "projector retry ordering on NATS",
    ) else {
        return;
    };
    let namespace = format!("projector-retry-{}", uuid::Uuid::now_v7().simple());
    let bus = crate::bus::NatsBus::connect(&url)
        .namespace(&namespace)
        .await
        .unwrap();
    bus.ensure_stream().await.unwrap();
    a_retried_input_is_projected_after_a_later_one(bus).await;
}

async fn failing_projector_stops_alone_and_resumes_after_repair<B>(
    bus: B,
    failing: Primary,
    placement: Placement,
) where
    B: Bus + crate::bus::BusConsumer + Clone + 'static,
{
    let repository = InMemoryRepository::new();
    let two_projector_service =
        |repository: &InMemoryRepository,
         primary: Primary,
         applied: &Arc<Mutex<Vec<(&'static str, String)>>>| {
            two_projector_service(repository, primary, applied, placement)
        };
    {
        use crate::bus::MessageRouter as _;
        let service = Arc::new(two_projector_service(
            &repository,
            failing,
            &Arc::new(Mutex::new(Vec::new())),
        ));
        let lanes = match placement {
            Placement::Routes => 1,
            Placement::Lanes => 3,
        };
        assert_eq!(service.delivery_lanes(), lanes);
        for consumer in service.projector_consumers() {
            assert_eq!(consumer.delivery_lanes(), 1, "{}", consumer.projection());
        }
    }
    let applied = Arc::new(Mutex::new(Vec::new()));
    let take = |applied: &Arc<Mutex<Vec<(&'static str, String)>>>| {
        std::mem::take(&mut *applied.lock().unwrap())
    };
    let ids = |projector: &str, applied: &[(&'static str, String)]| -> Vec<String> {
        applied
            .iter()
            .filter(|(name, _)| *name == projector)
            .map(|(_, id)| id.clone())
            .collect()
    };

    let options = || RunOptions::until_idle().with_max_attempts(PROJECTOR_ATTEMPTS);
    // Each projector's group exists before anything is published (RabbitMQ
    // drops an event no queue is bound for).
    two_projector_service(&repository, Primary::Projects, &applied)
        .with_bus(bus.clone())
        .run(options())
        .await
        .unwrap();
    bus.publish_message(fact_message("a", "before the rollout"))
        .await
        .unwrap();
    two_projector_service(&repository, Primary::Projects, &applied)
        .with_bus(bus.clone())
        .run(options())
        .await
        .unwrap();
    let before = take(&applied);
    assert_eq!(ids("primary", &before), ["a"]);
    assert_eq!(ids("secondary", &before), ["a"]);

    // The rollout: the primary projector now rejects its inputs.
    for id in ["b", "c"] {
        bus.publish_message(fact_message(id, "after the rollout"))
            .await
            .unwrap();
    }
    let stopped = two_projector_service(&repository, failing, &applied)
        .with_bus(bus.clone())
        .run(options())
        .await
        .expect_err("the failing projector reports its terminal stop");
    assert!(stopped.is_permanent() && stopped.should_retain_and_stop());
    let handle = repair_handle(&stopped);
    assert!(
        matches!(
            stopped
                .source()
                .and_then(|source| source.downcast_ref::<HandlerError>()),
            Some(HandlerError::ProjectionTerminalRecorded { projection, .. })
                if projection == "task15_a_primary"
        ),
        "the failure is recorded and names its projection: {stopped}"
    );
    assert!(
        stopped.to_string().contains("task15_a_primary"),
        "{stopped}"
    );
    let during = take(&applied);
    assert_eq!(
        ids("secondary", &during),
        ["b", "c"],
        "the other projector keeps delivering, in order"
    );
    let attempts = match failing {
        Primary::FailsRetryably => PROJECTOR_ATTEMPTS as usize,
        _ => 1,
    };
    assert_eq!(
        ids("primary", &during),
        vec!["b".to_string(); attempts],
        "no later input passes the failed one"
    );

    // A restart changes nothing: the stop is durable and still local.
    bus.publish_message(fact_message("d", "while stopped"))
        .await
        .unwrap();
    let still_stopped = two_projector_service(&repository, failing, &applied)
        .with_bus(bus.clone())
        .run(options())
        .await
        .expect_err("the stop survives a restart");
    assert_eq!(repair_handle(&still_stopped), handle);
    // A host learns of the stop from the store, without the run's error.
    let stopped_service = two_projector_service(&repository, failing, &applied);
    assert_eq!(
        stopped_service.stopped_projections().await.unwrap(),
        [crate::microsvc::StoppedProjection {
            projection: "task15_a_primary".into(),
            failure: "handler_error".into(),
            repair: handle.clone(),
        }]
    );
    let while_stopped = take(&applied);
    assert_eq!(ids("secondary", &while_stopped), ["d"]);
    assert!(ids("primary", &while_stopped).is_empty());

    // The release is corrected and the operator repairs the failure.
    let repaired = two_projector_service(&repository, Primary::Projects, &applied);
    assert_eq!(repaired.repair_projection(&handle).await.unwrap().get(), 2);
    assert!(repaired.stopped_projections().await.unwrap().is_empty());
    repaired.with_bus(bus.clone()).run(options()).await.unwrap();
    let after = take(&applied);
    assert_eq!(
        ids("primary", &after),
        ["b", "c", "d"],
        "the repaired projector resumes from its failed input"
    );
    assert!(ids("secondary", &after).is_empty());
}

/// A long-running service does not return when a projector stops. A host
/// still learns which projector stopped, and gets its repair handle, from
/// the store, while the other projector keeps running.
#[tokio::test]
async fn a_long_running_host_can_ask_which_projectors_are_stopped() {
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let secondary = |applied: &Arc<Mutex<Vec<(&'static str, String)>>>| -> Vec<String> {
        applied
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| *name == "secondary")
            .map(|(_, id)| id.clone())
            .collect()
    };

    bus.publish_message(fact_message("a", "before the rollout"))
        .await
        .unwrap();
    two_projector_service(&repository, Primary::Projects, &applied, Placement::Routes)
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .unwrap();

    let shutdown = crate::bus::Shutdown::new();
    let running = tokio::spawn(
        two_projector_service(&repository, Primary::Rejects, &applied, Placement::Routes)
            .with_bus(bus.clone())
            .run(RunOptions::until_shutdown(shutdown.clone())),
    );
    // The host's own service over the same stores, as its API process has.
    let host = two_projector_service(&repository, Primary::Rejects, &applied, Placement::Routes);
    assert!(host.stopped_projections().await.unwrap().is_empty());

    bus.publish_message(fact_message("b", "after the rollout"))
        .await
        .unwrap();
    let stopped = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let stopped = host.stopped_projections().await.unwrap();
            if !stopped.is_empty() {
                break stopped;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the stop is visible while the service runs");
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].projection, "task15_a_primary");
    assert!(!running.is_finished(), "the service keeps running");

    bus.publish_message(fact_message("c", "while stopped"))
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while secondary(&applied) != ["a", "b", "c"] {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the other projector keeps delivering");

    shutdown.trigger();
    let error = running
        .await
        .unwrap()
        .expect_err("the run reports the stop when it ends");
    assert_eq!(repair_handle(&error), stopped[0].repair);
}

/// `GET /health` of `service`, which answers `200` whatever it reports.
#[cfg(feature = "http")]
async fn health(service: Service) -> serde_json::Value {
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    let response = crate::microsvc::router(Arc::new(service))
        .oneshot(
            axum::http::Request::get("/health")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        axum::http::StatusCode::OK,
        "a stopped projection fails no probe"
    );
    let body = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

/// `/health` names a stopped projection, with its failure code and repair
/// handle but not its error text, and says `degraded` until it is repaired.
#[cfg(feature = "http")]
#[tokio::test]
async fn health_reports_a_stopped_projection_until_it_is_repaired() {
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let service =
        |primary| two_projector_service(&repository, primary, &applied, Placement::Routes);

    bus.publish_message(fact_message("a", "before the rollout"))
        .await
        .unwrap();
    service(Primary::Projects)
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    let healthy = health(service(Primary::Projects)).await;
    assert_eq!(healthy["ok"], true);
    assert_eq!(healthy["status"], "ok");
    assert_eq!(healthy["stoppedProjections"], serde_json::json!([]));
    assert!(healthy["commands"].is_array());

    bus.publish_message(fact_message("b", "after the rollout"))
        .await
        .unwrap();
    let stopped = service(Primary::Rejects)
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .expect_err("the primary projector stops");
    let handle = repair_handle(&stopped);
    let degraded = health(service(Primary::Rejects)).await;
    assert_eq!(degraded["ok"], true);
    assert_eq!(degraded["status"], "degraded");
    assert_eq!(
        degraded["stoppedProjections"],
        serde_json::json!([{
            "projection": "task15_a_primary",
            "failure": "handler_error",
            "repair": handle.to_string(),
        }])
    );
    // The store records the error's text (`handle_projector_error`); the
    // body must not repeat it.
    assert!(HandlerError::rejected("the primary view cannot hold this")
        .to_string()
        .contains("cannot hold this"));
    assert!(
        !degraded.to_string().contains("cannot hold this"),
        "the recorded error text stays in the store: {degraded}"
    );

    let repaired = service(Primary::Projects);
    repaired.repair_projection(&handle).await.unwrap();
    let after = health(repaired).await;
    assert_eq!(after["status"], "ok");
    assert_eq!(after["stoppedProjections"], serde_json::json!([]));
}

/// An event handler that retries until a projector has projected the same
/// event. The in-memory bus hands a failed delivery straight back, so the
/// handler's consumer must still let the projector's consumer run.
#[tokio::test]
async fn a_retrying_handler_does_not_starve_the_projector_it_waits_for() {
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let projected = Arc::new(AtomicBool::new(false));
    let retries = Arc::new(AtomicUsize::new(0));
    let (mark_projected, wait_for_projection, count_retries) = (
        Arc::clone(&projected),
        Arc::clone(&projected),
        Arc::clone(&retries),
    );
    let service = Service::new()
        .named("task15-starvation")
        .routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .causal_projector::<TodoChanged>(primary_projector())
                .model::<PrimaryView>()
                .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
                    let projected = Arc::clone(&mark_projected);
                    async move {
                        context
                            .project(&PrimaryView {
                                id: fact.id,
                                title: fact.title,
                            })
                            .await?;
                        projected.store(true, Ordering::SeqCst);
                        Ok(())
                    }
                }),
        )
        .routes(Routes::new().with_dependencies(()).event(FACT_NAME).handle(
            move |_: &crate::microsvc::Context<()>| {
                let projected = Arc::clone(&wait_for_projection);
                let retries = Arc::clone(&count_retries);
                async move {
                    if projected.load(Ordering::SeqCst) {
                        return Ok(serde_json::json!({}));
                    }
                    retries.fetch_add(1, Ordering::SeqCst);
                    Err(HandlerError::Other("the row is not projected yet".into()))
                }
            },
        ))
        .with_bus(bus.clone());

    bus.publish_message(fact_message("a", "awaited"))
        .await
        .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        service.run(RunOptions::until_idle()),
    )
    .await
    .expect("the retrying handler let the projector run")
    .unwrap();

    assert!(projected.load(Ordering::SeqCst));
    assert!(
        retries.load(Ordering::SeqCst) > 0,
        "the handler ran before the projection and retried"
    );
}

/// A handler publishes the fact a projector consumes, after that projector's
/// consumer has already found nothing to do. One drain still projects it.
#[tokio::test]
async fn one_drain_projects_what_a_handler_published_during_it() {
    const TRIGGER: &str = "task15.trigger";
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let projected = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&projected);
    let publisher = bus.clone();
    let service = Service::new()
        .named("task15-drain")
        .routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .causal_projector::<TodoChanged>(primary_projector())
                .model::<PrimaryView>()
                .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
                    let record = Arc::clone(&record);
                    async move {
                        context
                            .project(&PrimaryView {
                                id: fact.id.clone(),
                                title: fact.title,
                            })
                            .await?;
                        record.lock().unwrap().push(fact.id);
                        Ok(())
                    }
                }),
        )
        .routes(Routes::new().with_dependencies(()).event(TRIGGER).handle(
            move |_: &crate::microsvc::Context<()>| {
                let publisher = publisher.clone();
                async move {
                    // Long enough for the projector's consumer to go idle.
                    for _ in 0..8 {
                        tokio::task::yield_now().await;
                    }
                    publisher
                        .publish_message(fact_message("late", "published by a handler"))
                        .await
                        .map_err(|error| HandlerError::Other(Box::new(error)))?;
                    Ok(serde_json::json!({}))
                }
            },
        ))
        .with_bus(bus.clone());

    bus.publish_message(Message::new(TRIGGER, MessageKind::Event, b"{}".to_vec()).with_id("t-1"))
        .await
        .unwrap();
    service.run(RunOptions::until_idle()).await.unwrap();

    assert_eq!(*projected.lock().unwrap(), ["late"]);
}

fn malformed_service(repository: InMemoryRepository, invoked: Arc<AtomicUsize>) -> Service {
    let projector = SurfaceProjector::new("task15_malformed")
        .facts(["task15.malformed"])
        .models(["MalformedView"])
        .partition_by(["tenant"]);
    Service::new().routes(
        Routes::new()
            .with_read_model_store(repository)
            .causal_projector::<TodoChanged>(projector)
            .model::<MalformedView>()
            .handle(
                move |_context: CausalProjectorContext, _fact: TodoChanged| {
                    let invoked = Arc::clone(&invoked);
                    async move {
                        invoked.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    }
                },
            ),
    )
}

fn repair_handle(error: &crate::bus::TransportError) -> ProjectionRepairHandle {
    error
        .source()
        .and_then(|source| source.downcast_ref::<HandlerError>())
        .and_then(HandlerError::projection_repair_handle)
        .cloned()
        .expect("terminal transport error carries an operator repair handle")
}

#[tokio::test]
async fn malformed_ingress_emits_safe_handle_and_repair_restart_stays_terminal() {
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let invoked = Arc::new(AtomicUsize::new(0));
    let malformed = Message::new(
        "task15.malformed",
        MessageKind::Event,
        b"{tenant-secret".to_vec(),
    )
    .with_id("malformed-1")
    .with_metadata(crate::trace_context::CAUSATION_ID, "command-malformed");
    bus.publish_message(malformed).await.unwrap();

    let first = malformed_service(repository.clone(), Arc::clone(&invoked))
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .expect_err("malformed ingress must retain its exact position and stop");
    let first_handle = repair_handle(&first);
    let token = first_handle.to_string();
    assert!(!token.contains("tenant-secret"));
    assert_eq!(
        token.parse::<ProjectionRepairHandle>().unwrap(),
        first_handle
    );
    assert_eq!(
        serde_json::from_str::<ProjectionRepairHandle>(
            &serde_json::to_string(&first_handle).unwrap()
        )
        .unwrap(),
        first_handle
    );

    let repaired = malformed_service(repository, Arc::clone(&invoked));
    assert_eq!(
        repaired
            .repair_projection(&first_handle)
            .await
            .unwrap()
            .get(),
        2
    );
    let second = repaired
        .with_bus(bus)
        .run(RunOptions::until_idle())
        .await
        .expect_err("unchanged malformed bytes must stop the repaired generation again");
    let second_handle = repair_handle(&second);
    assert_ne!(second_handle, first_handle);
    assert_eq!(invoked.load(Ordering::SeqCst), 0);
}

#[test]
fn repair_handle_parser_rejects_noncanonical_or_non_hash_tokens() {
    for token in [
        "",
        "distributed-repair-v2:abcd",
        "distributed-repair-v1:abcd",
        "distributed-repair-v1:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        assert!(token.parse::<ProjectionRepairHandle>().is_err(), "{token}");
    }
}

#[tokio::test]
async fn unrecorded_permanent_projector_failure_retains_and_stops_under_drop_policies() {
    let unqualified = || {
        let message = Message::new(
            FACT_NAME,
            MessageKind::Event,
            br#"{"id":"secret-tenant","title":"must not cross"}"#.to_vec(),
        );
        [
            // No stable message ID.
            message.clone(),
            // A message ID but no causation ID.
            message.with_id("fact-without-causation"),
        ]
    };
    for (policy, message) in [FailurePolicy::DeadLetter, FailurePolicy::LogAndAck]
        .into_iter()
        .flat_map(|policy| unqualified().map(|message| (policy, message)))
    {
        let repository = InMemoryRepository::new();
        let bus = InMemoryBus::new();
        let invoked = Arc::new(AtomicUsize::new(0));
        let handler_invoked = Arc::clone(&invoked);
        let service = Service::new()
            .routes(
                Routes::new()
                    .with_read_model_store(repository)
                    .causal_projector::<TodoChanged>(primary_projector())
                    .model::<PrimaryView>()
                    .handle(move |_context, _fact| {
                        let invoked = Arc::clone(&handler_invoked);
                        async move {
                            invoked.fetch_add(1, Ordering::SeqCst);
                            Ok(())
                        }
                    }),
            )
            .with_bus(bus.clone());
        bus.publish_message(message).await.unwrap();

        let error = service
            .run(RunOptions::until_idle().with_failure_policy(policy))
            .await
            .expect_err("unrecorded permanent projector failure must stop the runner");
        assert!(error.is_permanent());
        assert!(error.should_retain_and_stop());
        let halted = error
            .source()
            .and_then(|source| source.downcast_ref::<HandlerError>());
        assert!(
            matches!(halted, Some(HandlerError::ProjectionDeliveryHalted { .. })),
            "projector-only dispatch must erase the unrecorded internal failure"
        );
        assert!(
            matches!(
                halted
                    .and_then(|halted| halted.source())
                    .and_then(|source| source.downcast_ref::<HandlerError>()),
                Some(HandlerError::UnqualifiedProjectionDelivery(_))
            ),
            "operator diagnostics retain the original failure only as an error source"
        );
        assert!(!error.to_string().contains("secret-tenant"));
        assert_eq!(invoked.load(Ordering::SeqCst), 0);
    }
}

/// An occurrence the closure projector cannot use is a deterministic
/// failure: it is recorded at its exact position and stops the projector
/// before its handler runs, without echoing the payload.
#[tokio::test]
async fn an_unreadable_input_stops_its_projector_with_a_recorded_failure_before_the_handler() {
    let cases = [
        (
            "a body that is not the projector's input type",
            false,
            occurrence_message(
                FACT_NAME,
                1,
                "todo-1",
                &serde_json::json!({ "id": 7, "title": "secret-tenant" }),
            ),
        ),
        (
            "a body without its partition key",
            true,
            fact_message("todo-1", "secret-tenant"),
        ),
    ];
    for (name, partition_by_tenant, message) in cases {
        let invoked = Arc::new(AtomicUsize::new(0));
        let projector = if partition_by_tenant {
            primary_projector().partition_by(["tenant"])
        } else {
            primary_projector()
        };
        let stopped = run_closure_projector(projector, message, &invoked)
            .await
            .expect_err(name);
        assert_recorded_without_payload(name, &stopped);
        assert_eq!(invoked.load(Ordering::SeqCst), 0, "{name}");
    }
}

/// A closure projector service over `projector` with one `PrimaryView`
/// model, run until idle after `message` is published, counting handler
/// invocations.
async fn run_closure_projector(
    projector: SurfaceProjector,
    message: Message,
    invoked: &Arc<AtomicUsize>,
) -> Result<(), crate::bus::TransportError> {
    let invoked = Arc::clone(invoked);
    let bus = InMemoryBus::new();
    bus.publish_message(message).await.unwrap();
    Service::new()
        .routes(
            Routes::new()
                .with_read_model_store(InMemoryRepository::new())
                .causal_projector::<TodoChanged>(projector)
                .model::<PrimaryView>()
                .handle(move |_context, _fact| {
                    let invoked = Arc::clone(&invoked);
                    async move {
                        invoked.fetch_add(1, Ordering::SeqCst);
                        Ok(())
                    }
                }),
        )
        .with_bus(bus)
        .run(RunOptions::until_idle())
        .await
}

/// `stopped` is a recorded, repairable projector failure whose text does not
/// carry the input's payload (`secret-tenant`).
fn assert_recorded_without_payload(case: &str, stopped: &crate::bus::TransportError) {
    assert!(
        stopped.is_permanent() && stopped.should_retain_and_stop(),
        "{case}: {stopped}"
    );
    assert!(
        matches!(
            stopped
                .source()
                .and_then(|source| source.downcast_ref::<HandlerError>()),
            Some(HandlerError::ProjectionTerminalRecorded { .. })
        ),
        "{case}: {stopped}"
    );
    let _ = repair_handle(stopped);
    assert!(!stopped.to_string().contains("secret-tenant"), "{case}");
}

/// `halted` stopped the consumer with nothing recorded: the delivery could
/// not be identified well enough to record a failure against it.
fn assert_halted_unrecorded(case: &str, halted: &crate::bus::TransportError) {
    assert!(halted.should_retain_and_stop(), "{case}: {halted}");
    let halted = halted
        .source()
        .and_then(|source| source.downcast_ref::<HandlerError>());
    assert!(
        matches!(
            halted
                .and_then(|halted| halted.source())
                .and_then(|source| source.downcast_ref::<HandlerError>()),
            Some(HandlerError::UnqualifiedProjectionDelivery(_))
        ),
        "{case}: {halted:?}"
    );
}

/// Deliveries that carry no canonical occurrence agreeing with their
/// envelope. Every projector input is one, so each of these is a recorded
/// ingress failure for a modeled and a closure projector alike.
fn untrusted_occurrences() -> Vec<(&'static str, Message)> {
    let renamed = occurrence_message(
        "task15.other_event",
        1,
        "todo-1",
        &TodoChanged {
            id: "todo-1".into(),
            title: "secret-tenant".into(),
        },
    );
    // The occurrence id covers the event name, so this one keeps its own id
    // and only the transport name differs.
    let mut wrong_name = renamed;
    wrong_name.name = FACT_NAME.into();
    let mut unrelated_payload = fact_message("todo-1", "secret-tenant");
    unrelated_payload.payload = br#"{"id":"todo-1","title":"secret-tenant"}"#.to_vec();
    let mut undecodable = fact_message("todo-1", "secret-tenant");
    undecodable.payload = b"{secret-tenant".to_vec();
    vec![
        ("bytes that are not JSON", undecodable),
        ("JSON that is not a domain occurrence", unrelated_payload),
        (
            "an occurrence whose id is not the message id",
            fact_message("todo-1", "secret-tenant").with_id("another-message"),
        ),
        (
            "an occurrence whose event name is not the message name",
            wrong_name,
        ),
        (
            "an occurrence whose causation is not the message's",
            without_causation(fact_message("todo-1", "secret-tenant"))
                .with_metadata(crate::trace_context::CAUSATION_ID, "command-other"),
        ),
    ]
}

/// Deliveries without the message id or causation id a failure record
/// needs: every projector halts its consumer instead of acknowledging them.
fn unidentified_deliveries() -> Vec<(&'static str, Message)> {
    let message = fact_message("todo-1", "unidentified");
    let mut without_id = message.clone();
    without_id.id = None;
    vec![
        ("no message ID", without_id),
        ("no causation ID", without_causation(message)),
    ]
}

/// Each untrusted delivery is refused for its own reason, not an earlier one.
#[test]
fn an_untrusted_occurrence_is_refused_for_its_own_reason() {
    let expected = [
        "domain occurrence could not be decoded",
        "domain occurrence could not be decoded",
        "its id is not the message id",
        "its event name is not the message name",
        "its causation id is not the message's",
    ];
    let cases = untrusted_occurrences();
    assert_eq!(cases.len(), expected.len());
    for ((name, message), expected) in cases.into_iter().zip(expected) {
        let refused = super::input::occurrence_of(
            &message,
            message.id().unwrap(),
            message.causation_id().unwrap(),
        )
        .expect_err(name);
        assert!(
            matches!(&refused, HandlerError::DecodeFailed(reason) if reason.contains(expected)),
            "{name}: {refused}"
        );
    }
    let trusted = fact_message("todo-1", "trusted");
    let occurrence = super::input::occurrence_of(
        &trusted,
        trusted.id().unwrap(),
        trusted.causation_id().unwrap(),
    )
    .unwrap();
    assert_eq!(Some(occurrence.id()), trusted.id());
}

#[tokio::test]
async fn a_closure_projector_records_an_event_whose_occurrence_it_cannot_trust() {
    for (name, message) in untrusted_occurrences() {
        let invoked = Arc::new(AtomicUsize::new(0));
        let stopped = run_closure_projector(primary_projector(), message, &invoked)
            .await
            .expect_err(name);
        assert_recorded_without_payload(name, &stopped);
        assert_eq!(invoked.load(Ordering::SeqCst), 0, "{name}");
    }
}

#[tokio::test]
async fn a_closure_projector_halts_on_a_delivery_it_cannot_identify() {
    for (name, message) in unidentified_deliveries() {
        let invoked = Arc::new(AtomicUsize::new(0));
        let halted = run_closure_projector(primary_projector(), message, &invoked)
            .await
            .expect_err(name);
        assert_halted_unrecorded(name, &halted);
        assert_eq!(invoked.load(Ordering::SeqCst), 0, "{name}");
    }
}

fn without_causation(mut message: Message) -> Message {
    message
        .metadata
        .retain(|(key, _)| key != crate::trace_context::CAUSATION_ID);
    message
}

/// A modeled projector service named `task11-explicit` whose handler applies
/// its projection only when `applies`, counting its invocations.
#[cfg(feature = "graphql")]
fn explicit_modeled_service(
    repository: &InMemoryRepository,
    applies: bool,
    invoked: &Arc<AtomicUsize>,
) -> (Service, ProjectorTopologyId) {
    use crate::projection::placement::ProjectionExecutorRoute;

    let invoked = Arc::clone(invoked);
    let (projector, topology) =
        generated_modeled_projector(ProjectionExecutorRoute::local("task11-explicit").unwrap());
    let routes = Routes::new()
        .with_read_model_store(repository.clone())
        .modeled_projector(projector)
        .handle(move |context, projection| {
            let invoked = Arc::clone(&invoked);
            async move {
                invoked.fetch_add(1, Ordering::SeqCst);
                if applies {
                    projection
                        .apply(GENERATED_MODELED_PROJECTOR, &context)
                        .await
                } else {
                    Ok(())
                }
            }
        });
    (
        Service::new().named("task11-explicit").routes(routes),
        topology,
    )
}

/// A modeled handler must apply the projection it is handed. One that
/// returns without doing so is a deterministic bug: the projector stops with
/// a recorded failure, and resumes from that input once a corrected release
/// repairs it.
#[cfg(feature = "graphql")]
#[tokio::test]
async fn a_modeled_handler_that_skips_its_projection_stops_and_resumes_after_repair() {
    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let invoked = Arc::new(AtomicUsize::new(0));
    bus.publish_message(versioned_fact_message(
        "todo-skipped",
        "applied after repair",
        1,
    ))
    .await
    .unwrap();

    let (broken, topology) = explicit_modeled_service(&repository, false, &invoked);
    let stopped = broken
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .expect_err("a handler that skips its projection stops the projector");
    assert!(stopped.is_permanent() && stopped.should_retain_and_stop());
    assert!(matches!(
        stopped
            .source()
            .and_then(|source| source.downcast_ref::<HandlerError>()),
        Some(HandlerError::ProjectionTerminalRecorded { .. })
    ));
    let handle = repair_handle(&stopped);
    let request = modeled_snapshot_request(
        &topology,
        "PrimaryView",
        PrimaryView::schema(),
        "todo-skipped",
    );
    assert!(repository
        .projection_query_snapshot(&request)
        .await
        .unwrap()
        .row
        .is_none());

    let (fixed, _) = explicit_modeled_service(&repository, true, &invoked);
    assert_eq!(fixed.repair_projection(&handle).await.unwrap().get(), 2);
    fixed
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    assert_eq!(invoked.load(Ordering::SeqCst), 2, "once broken, once fixed");
    assert_eq!(
        repository
            .projection_query_snapshot(&request)
            .await
            .unwrap()
            .row
            .as_ref()
            .and_then(|row| row.get_serde::<String>("title").ok())
            .as_deref(),
        Some("applied after repair")
    );
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn a_modeled_projector_records_an_event_whose_occurrence_it_cannot_trust() {
    for (name, message) in untrusted_occurrences() {
        let invoked = Arc::new(AtomicUsize::new(0));
        let bus = InMemoryBus::new();
        bus.publish_message(message).await.unwrap();
        let (service, _) = explicit_modeled_service(&InMemoryRepository::new(), true, &invoked);
        let stopped = service
            .with_bus(bus)
            .run(RunOptions::until_idle())
            .await
            .expect_err(name);
        assert_recorded_without_payload(name, &stopped);
        assert_eq!(invoked.load(Ordering::SeqCst), 0, "{name}");
    }
}

#[cfg(feature = "graphql")]
#[tokio::test]
async fn a_modeled_projector_halts_on_a_delivery_it_cannot_identify() {
    for (name, message) in unidentified_deliveries() {
        let invoked = Arc::new(AtomicUsize::new(0));
        let bus = InMemoryBus::new();
        bus.publish_message(message).await.unwrap();
        let (service, _) = explicit_modeled_service(&InMemoryRepository::new(), true, &invoked);
        let halted = service
            .with_bus(bus)
            .run(RunOptions::until_idle())
            .await
            .expect_err(name);
        assert_halted_unrecorded(name, &halted);
        assert_eq!(invoked.load(Ordering::SeqCst), 0, "{name}");
    }
}

// --- a later projector input never passes an earlier one on NATS ----------

#[cfg(feature = "nats")]
type Calls = Arc<Mutex<Vec<(&'static str, String)>>>;

#[cfg(feature = "nats")]
fn primary_projected(applied: &Calls) -> Vec<String> {
    applied
        .lock()
        .unwrap()
        .iter()
        .filter(|(name, _)| *name == "primary projected")
        .map(|(_, id)| id.clone())
        .collect()
}

#[cfg(feature = "nats")]
async fn wait_for(applied: &Calls, seen: impl Fn(&[(&'static str, String)]) -> bool) {
    while !seen(&applied.lock().unwrap()) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// A fresh NATS bus with `a`, `b`, `c` published, or `None` without NATS.
#[cfg(feature = "nats")]
async fn nats_with_three_inputs(what: &str) -> Option<crate::bus::NatsBus> {
    let url = crate::test_env::require_service("DISTRIBUTED_ARCHIVE_TEST_NATS_URL", what)?;
    let namespace = format!("projector-order-{}", uuid::Uuid::now_v7().simple());
    let bus = crate::bus::NatsBus::connect(&url)
        .namespace(&namespace)
        .await
        .unwrap();
    bus.ensure_stream().await.unwrap();
    for id in ["a", "b", "c"] {
        bus.publish_message(fact_message(id, "title"))
            .await
            .unwrap();
    }
    Some(bus)
}

/// Run `replicas` until every input is projected, then assert they were
/// projected in order. A held input is redelivered only after the broker's
/// ack wait (30 s by default), hence the generous limit.
#[cfg(feature = "nats")]
async fn assert_projected_in_order<F>(applied: &Calls, replicas: F)
where
    F: std::future::Future,
{
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(90), async {
        tokio::select! {
            _ = replicas => panic!("a replica stopped"),
            () = wait_for(applied, |calls| {
                calls.iter().filter(|(name, _)| *name == "primary projected").count() >= 3
            }) => {}
        }
    })
    .await;
    let calls = applied.lock().unwrap().clone();
    assert!(
        outcome.is_ok(),
        "every input is projected; calls: {calls:?}"
    );
    assert_eq!(
        primary_projected(applied),
        ["a", "b", "c"],
        "calls: {calls:?}"
    );
}

/// The process consuming for a projector dies while it holds `b`, which it
/// never acknowledged or handed back. The next process must not project `c`
/// first: `b` would then be older than what the partition holds and be
/// skipped as already covered.
#[cfg(feature = "nats")]
#[tokio::test]
async fn a_projector_input_held_by_a_dead_process_is_not_passed_on_nats() {
    let Some(bus) = nats_with_three_inputs("projector order after a crash").await else {
        return;
    };
    let repository = InMemoryRepository::new();
    let applied: Calls = Arc::new(Mutex::new(Vec::new()));
    let service = || {
        two_projector_service(&repository, Primary::ParksOnB, &applied, Placement::Routes)
            .with_bus(bus.clone())
    };
    let dies = service().run(RunOptions::until_shutdown(crate::bus::Shutdown::new()));
    tokio::select! {
        _ = dies => panic!("the first process stopped"),
        () = wait_for(&applied, |calls| calls.contains(&("primary", "b".to_string()))) => {}
    }
    // The first process is gone: its run was dropped while it held `b`.
    let restarted = service().run(RunOptions::until_shutdown(crate::bus::Shutdown::new()));
    assert_projected_in_order(&applied, restarted).await;
}

/// Two replicas of one service consume each projector in one group. While
/// one holds `b`, the other must not project `c`.
#[cfg(feature = "nats")]
#[tokio::test]
async fn a_projector_replica_does_not_pass_an_input_another_holds_on_nats() {
    let Some(bus) = nats_with_three_inputs("projector order across replicas").await else {
        return;
    };
    let repository = InMemoryRepository::new();
    let applied: Calls = Arc::new(Mutex::new(Vec::new()));
    let service = || {
        two_projector_service(&repository, Primary::ParksOnB, &applied, Placement::Routes)
            .with_bus(bus.clone())
    };
    let run = || service().run(RunOptions::until_shutdown(crate::bus::Shutdown::new()));
    let replicas = async {
        let (first, second) = tokio::join!(run(), run());
        (first, second)
    };
    assert_projected_in_order(&applied, replicas).await;
}

/// A process shut down while it holds `b` for a retry hands `b` back; the
/// next process projects `b` before `c`.
#[cfg(feature = "nats")]
#[tokio::test]
async fn a_projector_input_held_at_shutdown_is_projected_first_on_restart_on_nats() {
    let Some(bus) = nats_with_three_inputs("projector order after a shutdown").await else {
        return;
    };
    let repository = InMemoryRepository::new();
    let applied: Calls = Arc::new(Mutex::new(Vec::new()));
    let service = || {
        two_projector_service(&repository, Primary::BlipsOnB, &applied, Placement::Routes)
            .with_bus(bus.clone())
    };
    let shutdown = crate::bus::Shutdown::new();
    // A long backoff, so the shutdown comes while `b` is held.
    let backoff = std::time::Duration::from_secs(60);
    let first = service().run(
        RunOptions::until_shutdown(shutdown.clone())
            .with_backoff(crate::bus::RetryBackoff::new(backoff, backoff)),
    );
    let stop = async {
        wait_for(&applied, |calls| {
            calls.contains(&("primary", "b".to_string()))
        })
        .await;
        shutdown.trigger();
    };
    let (outcome, ()) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(first, stop)
    })
    .await
    .expect("the shutdown ends the run while it holds `b`");
    outcome.unwrap();
    assert_eq!(primary_projected(&applied), ["a"]);

    let restarted = service().run(RunOptions::until_shutdown(crate::bus::Shutdown::new()));
    assert_projected_in_order(&applied, restarted).await;
}

/// The delivery of the `sequence`th `TodoChanged` occurrence of aggregate
/// `todo/{id}`.
fn sequenced_fact_message(id: &str, sequence: u64, title: &str) -> Message {
    let mut occurrence = crate::domain_event::DomainEventOccurrence::capture(
        crate::domain_event::DomainEventDescriptor::state::<TodoChanged>(FACT_NAME.to_owned(), 1),
        crate::domain_event::DomainEventEnvelope {
            aggregate_type: "todo".into(),
            aggregate_id: id.into(),
            aggregate_sequence: sequence,
            publication_ordinal: 0,
            occurred_at: std::time::UNIX_EPOCH + std::time::Duration::from_secs(sequence),
            metadata: std::collections::BTreeMap::new(),
        },
        &TodoChanged {
            id: id.into(),
            title: title.into(),
        },
    )
    .unwrap();
    occurrence.overwrite_causation_id(&format!("command-{id}-{sequence}"));
    crate::outbox::OutboxMessage::from_domain_event_occurrence(&occurrence)
        .unwrap()
        .into()
}

/// A service whose one stream-ordered projector records every title it
/// applies, with its dead letters in `repository`.
fn discarding_service(
    repository: &InMemoryRepository,
    applied: &Arc<Mutex<Vec<String>>>,
) -> Service {
    use crate::microsvc::HasOutboxStore as _;
    discarding_service_with(repository, applied, repository.outbox_store())
}

/// [`discarding_service`] with its dead letters in `dead_letters`.
fn discarding_service_with(
    repository: &InMemoryRepository,
    applied: &Arc<Mutex<Vec<String>>>,
    dead_letters: impl crate::dead_letters::DeadLetterStore + 'static,
) -> Service {
    let applied = Arc::clone(applied);
    Service::new().named("discards").routes(
        Routes::new()
            .with_dead_letter_store(dead_letters)
            .with_read_model_store(repository.clone())
            .causal_projector::<TodoChanged>(primary_projector())
            .model::<PrimaryView>()
            .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
                let applied = Arc::clone(&applied);
                async move {
                    applied.lock().unwrap().push(fact.title.clone());
                    context
                        .project(&PrimaryView {
                            id: fact.id,
                            title: fact.title,
                        })
                        .await?;
                    Ok(())
                }
            }),
    )
}

/// An input a stream-ordered projector receives after a newer one of its
/// stream stops it with `out_of_order_input`, which no repair can apply.
/// The operator discards it: it is recorded as a discarded dead letter of
/// the projector's consumer, naming both versions, and the partition
/// resumes. Its redelivery is a duplicate, and later inputs apply.
#[tokio::test]
async fn a_discarded_out_of_order_input_is_dead_lettered_and_the_projector_resumes() {
    use crate::dead_letters::{DeadLetterStatus, DeadLetterStore as _};
    use crate::microsvc::HasOutboxStore as _;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let late = sequenced_fact_message("a", 1, "first");
    bus.publish_message(sequenced_fact_message("a", 2, "second"))
        .await
        .unwrap();
    bus.publish_message(late.clone()).await.unwrap();
    let options = || RunOptions::until_idle().with_max_attempts(PROJECTOR_ATTEMPTS);

    let stopped = discarding_service(&repository, &applied)
        .with_bus(bus.clone())
        .run(options())
        .await
        .expect_err("the late input stops its stream-ordered projector");
    let handle = repair_handle(&stopped);
    let service = discarding_service(&repository, &applied);
    assert_eq!(
        service.stopped_projections().await.unwrap(),
        [crate::microsvc::StoppedProjection {
            projection: "task15_a_primary".into(),
            failure: "out_of_order_input".into(),
            repair: handle.clone(),
        }]
    );
    let refused = service.repair_projection(&handle).await.unwrap_err();
    assert!(
        refused.to_string().contains("discard the input"),
        "{refused}"
    );

    let id = service.discard_projection_input(&handle).await.unwrap();
    assert!(service.stopped_projections().await.unwrap().is_empty());
    let record = repository
        .outbox_store()
        .dead_letter(&id)
        .await
        .unwrap()
        .expect("the discarded input is a dead letter");
    assert_eq!(record.status, DeadLetterStatus::Discarded);
    assert_eq!(record.dead_letter.message, late);
    assert_eq!(record.dead_letter.consumer, "discards-task15_a_primary");
    assert_eq!(
        record.dead_letter.subscriber.as_deref(),
        Some("task15_a_primary")
    );
    assert_eq!(
        record.dead_letter.reason,
        format!(
            "discarded by an operator: projection `task15_a_primary` stopped on it with \
             out_of_order_input: projection input aggregate todo/a at 1.0 (occurrence `{}`) is \
             older than its stream's head 2.0; this projector needs its inputs in stream order",
            late.id().unwrap()
        )
    );
    // Discarding again finds it done.
    assert_eq!(service.discard_projection_input(&handle).await.unwrap(), id);

    // The retained late input is redelivered: a duplicate now.
    service.with_bus(bus.clone()).run(options()).await.unwrap();
    bus.publish_message(late).await.unwrap();
    bus.publish_message(sequenced_fact_message("a", 3, "third"))
        .await
        .unwrap();
    discarding_service(&repository, &applied)
        .with_bus(bus)
        .run(options())
        .await
        .unwrap();
    assert_eq!(*applied.lock().unwrap(), ["second", "third"]);
}

/// A delivery whose occurrence can never be read stops its projector in the
/// ingress partition. Discarding it settles every redelivery of it.
#[tokio::test]
async fn a_discarded_unreadable_delivery_settles_its_redeliveries() {
    use crate::dead_letters::{DeadLetterStatus, DeadLetterStore as _};
    use crate::microsvc::HasOutboxStore as _;

    let repository = InMemoryRepository::new();
    let bus = InMemoryBus::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let unreadable = Message::new(
        FACT_NAME,
        MessageKind::Event,
        b"{not an occurrence".to_vec(),
    )
    .with_id("unreadable-1")
    .with_metadata(crate::trace_context::CAUSATION_ID, "command-unreadable");
    bus.publish_message(unreadable.clone()).await.unwrap();
    let stopped = discarding_service(&repository, &applied)
        .with_bus(bus.clone())
        .run(RunOptions::until_idle())
        .await
        .expect_err("an unreadable delivery stops the projector");
    let service = discarding_service(&repository, &applied);
    let id = service
        .discard_projection_input(&repair_handle(&stopped))
        .await
        .unwrap();
    let record = repository
        .outbox_store()
        .dead_letter(&id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.status, DeadLetterStatus::Discarded);
    assert_eq!(record.dead_letter.message, unreadable);

    bus.publish_message(unreadable).await.unwrap();
    bus.publish_message(sequenced_fact_message("a", 1, "first"))
        .await
        .unwrap();
    service
        .with_bus(bus)
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    assert_eq!(*applied.lock().unwrap(), ["first"]);
}

/// A dead-letter store whose first `discard_dead_letter` fails, as if the
/// process died after the projection store's discard committed.
struct DiscardFailsOnce {
    inner: crate::InMemoryOutboxStore,
    failed: std::sync::atomic::AtomicBool,
}

impl crate::dead_letters::DeadLetterStore for DiscardFailsOnce {
    fn record_dead_letter<'a>(
        &'a self,
        id: &'a str,
        dead: &'a crate::dead_letters::DeadLetter,
    ) -> impl std::future::Future<Output = Result<bool, crate::RepositoryError>> + Send + 'a {
        self.inner.record_dead_letter(id, dead)
    }

    fn dead_letters(
        &self,
        status: Option<crate::dead_letters::DeadLetterStatus>,
        limit: usize,
    ) -> impl std::future::Future<
        Output = Result<Vec<crate::dead_letters::DeadLetterRecord>, crate::RepositoryError>,
    > + Send
           + '_ {
        self.inner.dead_letters(status, limit)
    }

    fn dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl std::future::Future<
        Output = Result<Option<crate::dead_letters::DeadLetterRecord>, crate::RepositoryError>,
    > + Send
           + 'a {
        self.inner.dead_letter(id)
    }

    fn request_redrive<'a>(
        &'a self,
        id: &'a str,
    ) -> impl std::future::Future<
        Output = Result<crate::dead_letters::RedriveRequest, crate::RepositoryError>,
    > + Send
           + 'a {
        self.inner.request_redrive(id)
    }

    fn discard_dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl std::future::Future<Output = Result<(), crate::RepositoryError>> + Send + 'a {
        async move {
            if !self.failed.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Err(crate::RepositoryError::Storage {
                    operation: "the process died here".into(),
                    retryable: true,
                    source: None,
                });
            }
            self.inner.discard_dead_letter(id).await
        }
    }

    fn prune_dead_letters(
        &self,
        settled_before: std::time::SystemTime,
    ) -> impl std::future::Future<Output = Result<u64, crate::RepositoryError>> + Send + '_ {
        self.inner.prune_dead_letters(settled_before)
    }

    fn claim_redrive<'a>(
        &'a self,
        consumer: &'a str,
        worker: &'a str,
        lease: std::time::Duration,
    ) -> impl std::future::Future<
        Output = Result<Option<crate::dead_letters::DeadLetterRecord>, crate::RepositoryError>,
    > + Send
           + 'a {
        self.inner.claim_redrive(consumer, worker, lease)
    }

    fn settle_redrive<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a crate::dead_letters::RedriveOutcome,
    ) -> impl std::future::Future<Output = Result<bool, crate::RepositoryError>> + Send + 'a {
        self.inner.settle_redrive(id, worker, outcome)
    }
}

/// The handle of the `out_of_order_input` failure a late input stops the
/// discarding service on.
async fn stop_on_a_late_input(
    repository: &InMemoryRepository,
    applied: &Arc<Mutex<Vec<String>>>,
) -> ProjectionRepairHandle {
    let bus = InMemoryBus::new();
    bus.publish_message(sequenced_fact_message("a", 2, "second"))
        .await
        .unwrap();
    bus.publish_message(sequenced_fact_message("a", 1, "first"))
        .await
        .unwrap();
    let stopped = discarding_service(repository, applied)
        .with_bus(bus)
        .run(RunOptions::until_idle().with_max_attempts(PROJECTOR_ATTEMPTS))
        .await
        .expect_err("the late input stops its stream-ordered projector");
    repair_handle(&stopped)
}

/// A discard that stopped after the store resumed the partition, before its
/// dead letter was marked discarded, is finished by running it again.
#[tokio::test]
async fn running_a_discard_again_finishes_one_that_stopped_before_its_last_step() {
    use crate::dead_letters::{DeadLetterStatus, DeadLetterStore as _};
    use crate::microsvc::HasOutboxStore as _;

    let repository = InMemoryRepository::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let handle = stop_on_a_late_input(&repository, &applied).await;
    let service = discarding_service_with(
        &repository,
        &applied,
        DiscardFailsOnce {
            inner: repository.outbox_store(),
            failed: std::sync::atomic::AtomicBool::new(false),
        },
    );

    let died = service.discard_projection_input(&handle).await.unwrap_err();
    assert!(died.to_string().contains("the process died here"), "{died}");
    assert!(service.stopped_projections().await.unwrap().is_empty());
    let id = format!("projection-discard:{}", handle.failure_id());
    let dead = repository
        .outbox_store()
        .dead_letter(&id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dead.status, DeadLetterStatus::Dead);

    assert_eq!(service.discard_projection_input(&handle).await.unwrap(), id);
    let discarded = repository
        .outbox_store()
        .dead_letter(&id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(discarded.status, DeadLetterStatus::Discarded);
}

/// A discard of a failure that no longer stops its partition (it was
/// repaired) is refused before anything is recorded.
#[tokio::test]
async fn a_discard_of_a_repaired_failure_records_nothing() {
    use crate::dead_letters::DeadLetterStore as _;
    use crate::microsvc::HasOutboxStore as _;
    use crate::projection_protocol::ProjectionProtocolStore as _;

    let repository = InMemoryRepository::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let bus = InMemoryBus::new();
    let rejected = fact_message("a", "rejected");
    bus.publish_message(rejected.clone()).await.unwrap();
    // A stream-ordered projector that rejects its first input: a repairable
    // failure.
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let service = || {
        let fail = Arc::clone(&fail);
        let applied = Arc::clone(&applied);
        Service::new().named("discards").routes(
            Routes::new()
                .with_dead_letter_store(repository.outbox_store())
                .with_read_model_store(repository.clone())
                .causal_projector::<TodoChanged>(primary_projector())
                .model::<PrimaryView>()
                .handle(move |context: CausalProjectorContext, fact: TodoChanged| {
                    let fail = Arc::clone(&fail);
                    let applied = Arc::clone(&applied);
                    async move {
                        if fail.load(std::sync::atomic::Ordering::SeqCst) {
                            return Err(HandlerError::Rejected("rejected".into()));
                        }
                        applied.lock().unwrap().push(fact.title.clone());
                        context
                            .project(&PrimaryView {
                                id: fact.id,
                                title: fact.title,
                            })
                            .await?;
                        Ok(())
                    }
                }),
        )
    };
    let stopped = service()
        .with_bus(bus.clone())
        .run(RunOptions::until_idle().with_max_attempts(PROJECTOR_ATTEMPTS))
        .await
        .expect_err("the rejected input stops the projector");
    let handle = repair_handle(&stopped);
    service().repair_projection(&handle).await.unwrap();
    fail.store(false, std::sync::atomic::Ordering::SeqCst);
    service()
        .with_bus(bus)
        .run(RunOptions::until_idle())
        .await
        .unwrap();
    assert_eq!(*applied.lock().unwrap(), ["rejected"]);

    let refused = service()
        .discard_projection_input(&handle)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("not stopped"), "{refused}");
    let id = format!("projection-discard:{}", handle.failure_id());
    assert!(repository
        .outbox_store()
        .dead_letter(&id)
        .await
        .unwrap()
        .is_none());
    assert!(repository
        .projection_failure_location(handle.failure_id())
        .await
        .unwrap()
        .is_some());
}

/// A delivery that classified its input late just before an operator
/// discarded that input finds the failure it records already taken and the
/// input's receipt stored: it settles the input as a duplicate, and the
/// resumed partition goes on.
#[tokio::test]
async fn a_late_input_discarded_while_its_delivery_runs_settles_as_a_duplicate() {
    let repository = InMemoryRepository::new();
    let applied = Arc::new(Mutex::new(Vec::new()));
    let handle = stop_on_a_late_input(&repository, &applied).await;
    use crate::projection_protocol::ProjectionProtocolStore as _;

    let service = discarding_service(&repository, &applied);
    let late = sequenced_fact_message("a", 1, "first");
    // The input as the delivery's preflight minted it, before the stop.
    let location = repository
        .projection_failure_location(handle.failure_id())
        .await
        .unwrap()
        .unwrap();
    let failure = repository
        .projection_failure(&location.topology, &location.partition, handle.failure_id())
        .await
        .unwrap()
        .unwrap();
    let input = crate::projection_protocol::discarded_input(&failure).unwrap();
    service.discard_projection_input(&handle).await.unwrap();

    // The delivery now records the failure it classified before the discard.
    super::errors::record_terminal_protocol_failure(
        &repository,
        &late,
        input,
        crate::projection_protocol::OUT_OF_ORDER_INPUT,
        crate::projection_protocol::ProjectionProtocolError::InvalidBatch("late".into()),
        true,
    )
    .await
    .expect("the discarded input is settled");
    assert!(service.stopped_projections().await.unwrap().is_empty());
}
