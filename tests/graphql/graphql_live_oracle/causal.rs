//! The causal commit path: the same rows, written by a projector.
//!
//! A table a projector owns refuses a plain write plan, and its commits also
//! record revisions, which reach clients in each frame's envelope.

use std::sync::{Arc, LazyLock, Mutex};

use common::graphql::Db;
use common::with_repository;
use distributed::bus::{Bus, InMemoryBus, Message, RunOptions};
use distributed::domain_event::{DomainEvent, DomainEventOccurrence, ExternalEventSource};
use distributed::graphql::SurfaceProjector;
use distributed::microsvc::{CausalProjectorContext, HandlerError, Routes, Service};
use distributed::outbox::OutboxMessage;
use distributed::read_model::{RelationalReadModel, RelationalReadModelIncludes};
use distributed::table::{RowKey, RowValue, RowValues, TableSchema, TableStoreError};
use serde::{Deserialize, Serialize};

use super::generate::{self, Rng};
use super::SERVICE;

/// A projector names its models by type, so the seeds that use one share this
/// schema: three tables, the last joining the first two.
pub static SCHEMAS: LazyLock<Vec<&'static TableSchema>> = LazyLock::new(|| {
    (0..)
        .map(|seed| generate::schemas(&mut Rng::new(seed)))
        .find(|schemas| schemas.len() == 3 && schemas[0].relationships.len() == 3)
        .expect("a seed with a join table")
});

/// The model type of table `t{N}`. `GraphqlEngineBuilder::permission` reads
/// only its model name, which is the same whatever columns a seed generates.
#[derive(Clone, Debug)]
pub struct Row<const N: usize>(RowValues);

impl<const N: usize> RelationalReadModel for Row<N> {
    fn schema() -> &'static TableSchema {
        SCHEMAS[N]
    }

    fn primary_key(&self) -> Result<RowKey, TableStoreError> {
        Ok(key(self.0.get("id").expect("a row has an id")))
    }

    fn to_row(&self) -> Result<RowValues, TableStoreError> {
        Ok(self.0.clone())
    }

    fn from_row(row: RowValues) -> Result<Self, TableStoreError> {
        Ok(Self(row))
    }
}

impl<const N: usize> RelationalReadModelIncludes for Row<N> {
    fn hydrate_include(&mut self, _: &str, _: Vec<RowValues>) -> Result<(), TableStoreError> {
        unreachable!("no include is loaded")
    }

    fn include_rows(&self, _: &str) -> Result<Vec<RowValues>, TableStoreError> {
        unreachable!("no include is loaded")
    }

    fn include_target_schema(_: &str) -> Result<&'static TableSchema, TableStoreError> {
        unreachable!("no include is loaded")
    }
}

fn key(id: &RowValue) -> RowKey {
    RowKey::new([("id", id.clone())])
}

/// One row at a commit; `row` is `None` where it does not exist.
pub struct Change {
    pub table: usize,
    pub id: RowValue,
    pub row: Option<RowValues>,
}

/// The fact each commit answers. The rows travel beside it, in `pending`.
#[derive(Clone, Debug, Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "live_oracle.rows_changed", version = 1)]
struct RowsChanged {}

pub fn declaration() -> SurfaceProjector {
    SurfaceProjector::new("project_rows")
        .facts(["live_oracle.rows_changed"])
        .models(["T0", "T1", "T2"])
}

#[derive(Default)]
pub struct Projector {
    bus: InMemoryBus,
    position: u64,
}

impl Projector {
    /// Commit `changes` in one projector transaction.
    pub async fn commit(&mut self, db: &Db, changes: Vec<Change>) {
        let pending = Arc::new(Mutex::new(changes));
        let changes = Arc::clone(&pending);
        let handle = move |context: CausalProjectorContext, _: RowsChanged| {
            let changes: Vec<Change> = std::mem::take(&mut *changes.lock().unwrap());
            async move {
                for change in changes {
                    match change.table {
                        0 => project::<0>(&context, change).await?,
                        1 => project::<1>(&context, change).await?,
                        _ => project::<2>(&context, change).await?,
                    }
                }
                Ok::<(), HandlerError>(())
            }
        };
        let service = Service::new().named(SERVICE);
        let service = with_repository!(db, repository => service.routes(
            Routes::new()
                .with_read_model_store(repository.clone())
                .causal_projector::<RowsChanged>(declaration())
                .model::<Row<0>>()
                .model::<Row<1>>()
                .model::<Row<2>>()
                .handle(handle),
        ));
        let fact = self.next_fact();
        self.bus
            .publish_message(fact)
            .await
            .expect("the fact is published");
        service
            .with_bus(self.bus.clone())
            .run(RunOptions::until_idle())
            .await
            .expect("the fact is projected");
        assert!(
            pending.lock().unwrap().is_empty(),
            "the projector did not run"
        );
    }

    fn next_fact(&mut self) -> Message {
        self.position += 1;
        let source = ExternalEventSource {
            producer: SERVICE.into(),
            stream: "rows".into(),
            position: self.position,
            key: "rows".into(),
            variant: None,
        };
        let cause = distributed::trace_context::CAUSATION_ID.to_string();
        let metadata = [(cause, format!("commit-{}", self.position))].into();
        let at = std::time::UNIX_EPOCH;
        let fact = DomainEventOccurrence::capture_external(source, at, metadata, &RowsChanged {})
            .expect("a valid fact");
        OutboxMessage::from_domain_event_occurrence(&fact)
            .expect("a valid message")
            .into()
    }
}

async fn project<const N: usize>(
    context: &CausalProjectorContext,
    change: Change,
) -> Result<(), HandlerError> {
    let key = key(&change.id);
    let Some(row) = change.row.map(Row::<N>) else {
        let row = context.load::<Row<N>>(key.clone()).await?;
        context.delete::<Row<N>>(key, &row.expect("a live row").revision)?;
        return Ok(());
    };
    match context.tombstone_revision::<Row<N>>(key).await? {
        Some(tombstone) => context.recreate(&row, &tombstone)?,
        None => context.project(&row).await?,
    };
    Ok(())
}
