use distributed::read_model::ReadModelWritePlanBuilder;
use distributed::read_model::{ReadModel, ReadModelWorkspaceExt, RelationalReadModel, Versioned};
use distributed::table::{RowKey, RowValue, TableSchemaRegistry};
use distributed::{ReadModelWritePlanStore, RelationalReadModelQueryStore};
use serde::{Deserialize, Serialize};

use super::scenario::unique_id;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("conformance_seat_views")]
struct SeatView {
    #[id]
    id: String,
    status: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "conformance_ticket_views", primary_key = ["number"])]
struct TicketView {
    number: u64,
    seats: u32,
    price: f64,
}

/// The tables the conformance scenarios write, which SQL backends bootstrap
/// in `open`; the in-memory repository needs no schema.
pub fn conformance_table_registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    registry
        .register::<SeatView>()
        .expect("SeatView schema should register");
    registry
        .register::<TicketView>()
        .expect("TicketView schema should register");
    registry
        .register::<super::storage::CounterView>()
        .expect("CounterView schema should register");
    registry
}

fn seat_view_key(id: &str) -> RowKey {
    RowKey::new([("id", RowValue::String(id.into()))])
}

async fn load_seat_view<R>(repo: &R, id: &str) -> Option<Versioned<SeatView>>
where
    R: RelationalReadModelQueryStore + Send + Sync,
{
    let request = ReadModelWritePlanBuilder::new()
        .load::<SeatView>(seat_view_key(id))
        .expect("load request should build");
    let graph = repo
        .load_graph(request)
        .await
        .expect("read model should load");
    graph.root.map(|root| Versioned {
        data: SeatView::from_row(root.data).expect("row should hydrate"),
        version: root.version,
    })
}

pub async fn standalone_relational_write_plan_persists_row<R>(repo: R)
where
    R: ReadModelWritePlanStore + RelationalReadModelQueryStore + Send + Sync,
{
    let view = SeatView {
        id: unique_id("read-model-view"),
        status: "available".into(),
    };
    let mut read_models = ReadModelWritePlanBuilder::new();
    read_models
        .upsert(&view)
        .expect("row mutation should serialize");

    read_models
        .commit(&repo)
        .await
        .expect("read model write plan should commit");

    let loaded = load_seat_view(&repo, &view.id)
        .await
        .expect("read model row should exist");
    assert_eq!(loaded.version, 1);
    assert_eq!(loaded.data, view);
}

/// A stored row and the model it came from hold the same values, unsigned ones
/// too: a key finds the row however it is spelled, and an unchanged model has
/// nothing to write.
pub async fn an_unsigned_row_loads_and_syncs<R>(repo: R)
where
    R: ReadModelWritePlanStore + RelationalReadModelQueryStore + Send + Sync,
{
    let mut ticket = TicketView {
        number: 7,
        seats: 2,
        price: 3.0,
    };
    let mut read_models = ReadModelWritePlanBuilder::new();
    read_models.upsert(&ticket).unwrap();
    read_models.commit(&repo).await.unwrap();

    for (number, version) in [(RowValue::I64(7), 1), (RowValue::U64(7), 2)] {
        let mut workspace = repo.workspace();
        let loaded = workspace
            .load::<TicketView>(RowKey::new([("number", number)]))
            .one()
            .await
            .unwrap()
            .expect("the ticket is stored");
        assert_eq!((&loaded.data, loaded.version), (&ticket, version));

        workspace.sync(loaded.data).unwrap();
        assert!(workspace.is_empty(), "an unchanged ticket has no write");

        ticket.price += 0.5;
        workspace.sync(ticket.clone()).unwrap();
        workspace.commit().await.unwrap();
    }
}
