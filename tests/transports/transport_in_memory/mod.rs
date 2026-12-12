//! The bus contract over `InMemoryBus`, with no external service.

use common::transport::bus::{BusCapabilities, BusHarness, KindCapabilities};
use distributed::bus::InMemoryBus;

/// One queue for commands and one log for events, both in publish order. A
/// nacked command goes back to the head of the queue; the queue keeps every
/// send, the log stores a stable id once. A redelivery is not delayed.
pub(crate) const IN_MEMORY: BusCapabilities = BusCapabilities {
    commands: KindCapabilities {
        dedupes_ids: false,
        honours_backoff: false,
        replicas_work_side_by_side: true,
        ..KindCapabilities::LOG
    },
    events: KindCapabilities {
        honours_backoff: false,
        ..KindCapabilities::LOG
    },
    rebalance_may_redeliver: false,
    orders_a_group_across_replicas: true,
    added_metadata: &[],
};

/// Every bus is a clone of one in-memory bus.
struct InMemory(InMemoryBus);

impl BusHarness for InMemory {
    type Bus = InMemoryBus;

    const CAPABILITIES: BusCapabilities = IN_MEMORY;

    async fn start() -> Option<Self> {
        Some(Self(InMemoryBus::new()))
    }

    async fn bus(&self) -> InMemoryBus {
        self.0.clone()
    }
}

common::bus_conformance_tests!(InMemory);
#[cfg(all(feature = "sqlite", feature = "graphql"))]
common::projector_conformance_tests!(InMemory);

/// Only a stream-ordered projector's consumer is ordered: a snapshot
/// projector takes any order, so its consumer is unordered and its replicas
/// share the work on every bus.
#[cfg(all(feature = "sqlite", feature = "graphql"))]
#[tokio::test]
async fn only_a_stream_ordered_projector_consumes_in_order() {
    use common::transport::projector::{Sheet, SNAPSHOTS, TITLES};
    use distributed::bus::MessageRouter as _;
    use distributed::microsvc::{Routes, Service, SqlStores as _, SqliteStores};
    use distributed::projection::LocalProjectionMounts;
    use std::sync::Arc;

    let stores = SqliteStores::connect("sqlite::memory:")
        .await
        .expect("sqlite stores");
    let mounts = LocalProjectionMounts::builder("ordered-consumers", "domain-events")
        .eventual(SNAPSHOTS)
        .eventual(TITLES)
        .build()
        .expect("projection catalog");
    let service = Arc::new(
        Service::new()
            .named("ordered-consumers")
            .routes(
                Routes::for_aggregate::<Sheet, _>(&stores)
                    .consume_projection(mounts.projector(SNAPSHOTS)),
            )
            .routes(
                Routes::for_aggregate::<Sheet, _>(&stores)
                    .consume_projection(mounts.projector(TITLES)),
            ),
    );
    let ordered: Vec<(String, bool)> = service
        .projector_consumers()
        .iter()
        .map(|consumer| (consumer.projection().to_owned(), consumer.ordered()))
        .collect();
    assert_eq!(
        ordered,
        vec![
            ("conformance_sheet_snapshots".to_owned(), false),
            ("conformance_sheet_titles".to_owned(), true),
        ]
    );
}
