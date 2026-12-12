//! Todo bounded-context module: command mounts + eventual projection.

use distributed::microsvc::{AggregateDependencies, Routes, ServiceStores};
use distributed::projection::LocalProjectionMounts;
use e2e_projections::TODOS;
use todo_domain::Todo;

/// Mount todo commands and the todo projection.
pub fn routes<St: ServiceStores>(
    stores: &St,
    projections: &LocalProjectionMounts,
) -> Routes<AggregateDependencies<St, Todo>> {
    Routes::for_aggregate(stores)
        .mount(todo_domain::commands::create())
        .mount(todo_domain::commands::rename())
        .mount(todo_domain::commands::complete())
        .mount(todo_domain::commands::reopen())
        .mount(todo_domain::commands::archive())
        .mount(todo_domain::commands::force_archive())
        .mount(todo_domain::commands::purge())
        .consume_projection(projections.projector(TODOS))
}

#[cfg(test)]
mod tests {
    use distributed::bus::{Bus, InMemoryBus, RunOptions};
    use distributed::microsvc::{SqlStores, SqliteStores};
    use distributed::outbox::OutboxMessage;
    use distributed::read_model::ReadModelWorkspaceExt;
    use distributed::table::{RowKey, RowValue};
    use e2e_readmodels::Todos;
    use todo_domain::Todo;

    use crate::modules::compose::build_service;

    /// A bus that does not keep one todo's events in order (celld Queue
    /// retries, a Redis Streams replica) hands the projector `completed`
    /// before `created`. Each event carries the whole row, so the newest one
    /// stands and the older one, arriving late, changes nothing.
    #[tokio::test]
    async fn a_todo_event_arriving_after_a_newer_one_leaves_the_newer_row() {
        let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
        stores
            .bootstrap_read_models(e2e_readmodels::read_models().catalog())
            .await
            .unwrap();
        let bus = InMemoryBus::new();
        let service = || build_service(&stores).with_bus(bus.clone());

        let mut todo = Todo::default();
        todo.entity.set_causation_id("command-1");
        todo.create("todo-1", "alice", "Read").unwrap();
        todo.complete("alice").unwrap();
        let messages = todo
            .entity
            .pending_domain_events()
            .iter()
            .map(|occurrence| {
                OutboxMessage::from_domain_event_occurrence(occurrence)
                    .unwrap()
                    .into()
            })
            .collect::<Vec<distributed::bus::Message>>();
        assert_eq!(messages.len(), 2);

        let row = || async {
            stores
                .read_models
                .workspace()
                .load::<Todos>(RowKey::new([(
                    "todo_id",
                    RowValue::String("todo-1".into()),
                )]))
                .one()
                .await
                .unwrap()
                .map(|row| row.data.status)
        };
        for message in messages.into_iter().rev() {
            bus.publish_message(message).await.unwrap();
            service().run(RunOptions::until_idle()).await.unwrap();
            assert_eq!(row().await.as_deref(), Some("completed"));
        }
    }
}
