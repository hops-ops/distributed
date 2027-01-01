//! The other way to write read models: each commit is a fact on a bus, and a
//! projector writes its rows. Rows then have revisions, which the answers carry
//! as evidence and by which a difference knows a row that changed.

use crate::models::{self, Slot};
use crate::Failure;
use distributed::bus::{Bus, InMemoryBus, RunOptions};
use distributed::domain_event::{DomainEvent, DomainEventOccurrence, ExternalEventSource};
use distributed::graphql::SurfaceProjector;
use distributed::microsvc::{CausalProjectorContext, HandlerError, Routes, Service, SqlStores};
use distributed::outbox::OutboxMessage;
use distributed::projection_protocol::RecordRevision;
use serde::{Deserialize, Serialize};
use spec::{App, Commit, Row, Write};
use std::time::{SystemTime, UNIX_EPOCH};

const FACT: &str = "check.committed";

#[derive(Serialize, Deserialize, DomainEvent)]
#[domain_event(name = "check.committed", version = 1)]
struct Committed {
    commit: String,
}

/// One projector writes every table, in one partition, so a commit is one
/// transaction as it is without it.
pub fn declaration(app: &App) -> SurfaceProjector {
    SurfaceProjector::new("project_commits")
        .facts([FACT])
        .models(app.tables.iter().map(|table| table.model.clone()))
        .partition_constant(serde_json::Value::Null)
}

/// Publish `commit` and consume it.
pub async fn commit<St: SqlStores>(
    stores: &St,
    app: &App,
    bus: &InMemoryBus,
    commit: &Commit,
) -> Result<(), Failure> {
    // Two processes commit in turn, so their clock orders their facts.
    let position = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros() as u64;
    let source = ExternalEventSource {
        producer: "checker".into(),
        stream: "commits".into(),
        position,
        key: "commit".into(),
        variant: None,
    };
    let fact = Committed {
        commit: serde_json::to_string(commit)?,
    };
    let fact = DomainEventOccurrence::capture_external(
        source,
        SystemTime::now(),
        // A projector takes nothing without a cause.
        [("causation_id".to_owned(), format!("commit-{position}"))].into(),
        &fact,
    )
    .map_err(|error| format!("{error:?}"))?;
    let message =
        OutboxMessage::from_domain_event_occurrence(&fact).map_err(|error| format!("{error:?}"))?;
    bus.publish_message(message.into()).await?;
    let mut projector = Routes::new()
        .with_read_model_store(stores.read_models().clone())
        .causal_projector::<Committed>(declaration(app));
    for table in 0..app.tables.len() {
        projector = models::slot!(table, S => projector.model::<S>());
    }
    let service = Service::new()
        .named(&app.name)
        .routes(projector.handle(project))
        .with_bus(bus.clone());
    Ok(service.run(RunOptions::until_idle()).await?)
}

enum Before {
    Never,
    Deleted(RecordRevision),
    There(RecordRevision),
}

enum After {
    Row(Row),
    Patched(Row),
    Gone,
}

/// A batch names a row once, so the writes of one row become one.
async fn project(context: CausalProjectorContext, fact: Committed) -> Result<(), HandlerError> {
    let commit: Commit = serde_json::from_str(&fact.commit).map_err(refuse)?;
    let mut rows: Vec<(usize, Row, Before, Option<After>)> = Vec::new();
    for write in commit.writes {
        let (table, key) = match &write {
            Write::Put { table, row } | Write::Insert { table, row } => {
                (*table, models::key_of(*table, row))
            }
            Write::Patch { table, key, .. } | Write::Delete { table, key } => (*table, key.clone()),
        };
        let place = match rows.iter().position(|row| row.0 == table && row.1 == key) {
            Some(place) => place,
            None => {
                let before = before(&context, table, &key).await?;
                rows.push((table, key, before, None));
                rows.len() - 1
            }
        };
        let (_, _, before, after) = &mut rows[place];
        let there = match after {
            Some(after) => !matches!(after, After::Gone),
            None => matches!(before, Before::There(_)),
        };
        *after = Some(match (write, after.take()) {
            (Write::Insert { .. }, _) if there => return Err(refuse("the row is there")),
            (Write::Patch { .. }, _) if !there => return Err(refuse("no row to change")),
            (Write::Put { row, .. } | Write::Insert { row, .. }, _) => After::Row(row),
            (Write::Delete { .. }, _) => After::Gone,
            (Write::Patch { set, .. }, Some(After::Row(mut row))) => {
                row.extend(set);
                After::Row(row)
            }
            (Write::Patch { set, .. }, Some(After::Patched(mut earlier))) => {
                earlier.extend(set);
                After::Patched(earlier)
            }
            (Write::Patch { set, .. }, _) => After::Patched(set),
        });
    }
    for (table, key, before, after) in rows {
        let key = models::row_key(&key);
        models::slot!(table, S => match (before, after.expect("written")) {
            (Before::Never, After::Row(row)) => context.create(&S::of(&row)).map(|_| ()),
            (Before::Deleted(at), After::Row(row)) => context.recreate(&S::of(&row), &at).map(|_| ()),
            (Before::There(at), After::Row(row)) => context.save(&S::of(&row), &at).map(|_| ()),
            (Before::There(at), After::Patched(set)) => {
                context.patch::<S>(key, models::row_patch(&set), &at).map(|_| ())
            }
            (Before::There(at), After::Gone) => context.delete::<S>(key, &at).map(|_| ()),
            (_, After::Gone) => Ok(()),
            (_, After::Patched(_)) => unreachable!("no row to change"),
        })?;
    }
    Ok(())
}

async fn before(
    context: &CausalProjectorContext,
    table: usize,
    key: &Row,
) -> Result<Before, HandlerError> {
    let key = models::row_key(key);
    models::slot!(table, S => {
        if let Some(revision) = context.tombstone_revision::<S>(key.clone()).await? {
            return Ok(Before::Deleted(revision));
        }
        Ok(match context.load::<S>(key).await? {
            Some(loaded) => Before::There(loaded.revision),
            None => Before::Never,
        })
    })
}

fn refuse(reason: impl ToString) -> HandlerError {
    HandlerError::Rejected(reason.to_string())
}
