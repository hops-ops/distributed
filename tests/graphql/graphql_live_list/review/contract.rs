//! What a caller of `LiveList` has to know and is not told: each a sequence of
//! correct answers whose sum is a list that SQL would not give. Every change
//! here is one a commit publishes, and `next` is answered by the table.

use std::collections::BTreeMap;

use async_graphql::Request;
use common::graphql::{session, Db};
use common::with_repository;
use distributed::graphql::live_list::{Edit, LiveList};
use distributed::graphql::{col, read, rel, FilterExpr, GraphqlEngine, IdentityConfig, Truth};
use distributed::read_model::RowChange;
use distributed::table::{
    ColumnType, ExpectedVersion, PrimaryKey, ReadModelCatalog, RelationshipDef, RelationshipKind,
    RowKey, RowValue, RowValues, RowWriteMode, TableColumn, TableKind, TableMutation,
    TableRowMutation, TableSchema, TableSqlDialect, TableWritePlan,
};
use distributed::ReadModelWritePlanStore;

use super::super::generate::{self, Shape, COLUMNS};
use super::super::{follow, Listed, Table, TABLE};

const LIMIT: usize = 3;

fn schema() -> TableSchema {
    TableSchema {
        model_name: "Item".into(),
        table_name: "items".into(),
        columns: vec![
            TableColumn {
                primary_key: true,
                ..TableColumn::new("id", "id", ColumnType::Text)
            },
            TableColumn::new("n", "n", ColumnType::Integer),
        ],
        primary_key: PrimaryKey::new(["id"]),
        version_column: None,
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }
}

/// `id` to `n`: the table. Every row is on the list, ordered by `n`.
type Items = BTreeMap<&'static str, i64>;

fn row(id: &str, n: i64) -> RowValues {
    let mut row = RowValues::new();
    row.insert("id", RowValue::String(id.into()));
    row.insert("n", RowValue::I64(n));
    row
}

struct Page {
    list: LiveList,
    held: Vec<Vec<RowValue>>,
}

impl Page {
    fn of(items: &Items) -> Self {
        let list = LiveList::new(
            &schema(),
            TableSqlDialect::Sqlite,
            &[("n", "asc")],
            LIMIT,
            0,
        )
        .expect("a list");
        let mut page = Self {
            list,
            held: Vec::new(),
        };
        page.held = page.behind(items, None).into_iter().take(LIMIT).collect();
        page
    }

    /// The rows of the table in order that meet a cursor, as SQL has them.
    fn behind(&self, items: &Items, next: Option<&FilterExpr>) -> Vec<Vec<RowValue>> {
        let mut rows: Vec<_> = items.iter().map(|(id, n)| (*n, *id)).collect();
        rows.sort_unstable();
        let rows = rows.into_iter().map(|(n, id)| row(id, n));
        let met = rows.filter(|row| {
            next.is_none_or(|next| {
                next.met_by(&schema(), row, &|_, _| None, &|_| Truth::Unknown) == Some(true)
            })
        });
        met.map(|row| self.list.place(|column| row.get(column)).expect("a place"))
            .collect()
    }

    /// Apply the edit of a change; the cursor it asks for, if any.
    fn change(&mut self, id: &str, n: Option<i64>) -> Option<FilterExpr> {
        let change = RowChange {
            key: RowKey::new([("id", RowValue::String(id.into()))]),
            row: n.map(|n| row(id, n)),
        };
        let edit = self.list.change(&self.held, &change, Some(n.is_some()));
        let Edit { from, to, next } = edit.expect("the rules know");
        if let Some(from) = from {
            self.held.remove(from);
        }
        if let Some((to, place)) = to {
            self.held.insert(to, place);
        }
        self.held.truncate(LIMIT);
        next
    }

    fn answer(&mut self, items: &Items, next: &FilterExpr) {
        self.held
            .extend(self.behind(items, Some(next)).into_iter().next());
    }
}

/// A page that waits for its last row looks like a list that has no more rows.
#[test]
#[ignore = "review finding 2: LiveList::change does not say that a page with `next` outstanding takes no change"]
fn a_change_while_the_next_row_is_awaited() {
    let mut items = Items::from([("a", 1), ("b", 2), ("c", 3), ("d", 4)]);
    let mut page = Page::of(&items);
    items.remove("b");
    let next = page.change("b", None).expect("a page one short");
    // Before the database answers, a row is written behind `d`.
    items.insert("e", 5);
    assert_eq!(page.change("e", Some(5)), None);
    // The page is full: c, and e where SQL has d.
    assert_eq!(page.held, Page::of(&items).held, "unanswered: {next:?}");
}

/// The row that the database returns may be on the page already, at its place
/// before a change that has yet to be applied.
#[test]
#[ignore = "review finding 2: LiveList does not say that the row `next` finds may be held already"]
fn the_next_row_may_be_held_already() {
    let mut items = Items::from([("a", 1), ("b", 2), ("c", 3)]);
    let mut page = Page::of(&items);
    // Two commits; the first is applied when both are in the database.
    items.remove("a");
    items.insert("b", 9);
    let next = page.change("a", None).expect("a page one short");
    page.answer(&items, &next);
    let next = page.change("b", Some(9));
    if let Some(next) = next {
        page.answer(&items, &next);
    }
    assert_eq!(page.held, Page::of(&items).held);
}

/// Two commits of one row, published the wrong way round. `RowChange` has no
/// version, so neither the rules nor their caller can tell.
#[test]
#[ignore = "review finding 2: LiveList does not say that changes must come in commit order"]
fn two_changes_of_a_row_out_of_order() {
    let mut items = Items::from([("a", 10), ("b", 20), ("c", 30)]);
    let mut page = Page::of(&items);
    items.insert("a", 25);
    items.insert("a", 5);
    for n in [5, 25] {
        assert_eq!(page.change("a", Some(n)), None);
    }
    assert_eq!(page.held, Page::of(&items).held);
}

/// "A row that did not change still meets the filter" is not so when the filter
/// looks at another table: here the commit writes no row of the list.
#[tokio::test]
#[ignore = "review finding 2: LiveList says that an unchanged row still meets the filter, relationships or not"]
async fn a_related_row_changes_the_list() {
    let db = Db::sqlite().await;
    let text = |name: &str| TableColumn::new(name, name, ColumnType::Text);
    let mut listed = generate::table(&[ColumnType::Text], vec![text("group_id")]).clone();
    listed.relationships.push(RelationshipDef {
        references: None,
        field_name: "group".into(),
        kind: RelationshipKind::BelongsTo,
        target_model: "Group".into(),
        foreign_key: Some("group_id".into()),
        through: None,
        target_foreign_key: None,
    });
    let listed: &'static TableSchema = Box::leak(Box::new(listed));
    let groups: &'static TableSchema = Box::leak(Box::new(TableSchema {
        model_name: "Group".into(),
        table_name: "groups".into(),
        columns: vec![
            TableColumn {
                primary_key: true,
                ..text("id")
            },
            text("state"),
        ],
        primary_key: PrimaryKey::new(["id"]),
        relationships: Vec::new(),
        ..listed.clone()
    }));
    db.create_tables([listed, groups]).await;
    let catalog = ReadModelCatalog::new("review")
        .table_schema(listed.clone())
        .table_schema(groups.clone());
    let policy = rel("group", col("state").eq("open"));
    let engine = GraphqlEngine::from_schema_catalog(&catalog, db.pool())
        .expect("a catalog")
        .identity(IdentityConfig::dev_headers())
        .roles(&["reader"])
        .permission::<Listed>("reader", read().all_columns().rows(policy))
        .build()
        .expect("an engine");
    let ask = async || {
        let request = Request::new(format!("{{ {TABLE} {{ key0 }} }}"));
        let response = engine.execute(&session("reader", "a"), request).await;
        assert!(response.errors.is_empty(), "{response:?}");
        let data = response.data.into_json().expect("JSON");
        let rows = data[TABLE].as_array().expect("a list").iter();
        rows.map(|row| vec![RowValue::String(row["key0"].as_str().expect("text").into())])
            .collect::<Vec<_>>()
    };
    let write = async |schema: &'static TableSchema, cells: [(&str, &str); 2]| {
        let mut changes = db.read_model_changes();
        let cells = cells.map(|(name, value)| (name, RowValue::String(value.into())));
        let mut values = RowValues::new();
        for (name, value) in &cells {
            values.insert(*name, value.clone());
        }
        let plan = TableWritePlan::new(vec![TableMutation::UpsertRow(TableRowMutation {
            schema,
            key: RowKey::new([cells[0].clone()]),
            values,
            expected_version: ExpectedVersion::Any,
            mode: RowWriteMode::Upsert,
        })]);
        with_repository!(&db, repository => repository.commit_write_plan(plan).await)
            .expect("a commit");
        changes.recv().await.expect("published").rows
    };
    write(groups, [("id", "g"), ("state", "open")]).await;
    write(listed, [("key0", "a"), ("group_id", "g")]).await;
    let held = ask().await;
    assert_eq!(held.len(), 1);

    let changed = write(groups, [("id", "g"), ("state", "closed")]).await;
    let list = LiveList::new(listed, TableSqlDialect::Sqlite, &[], 100, 0).expect("a list");
    let mut kept = held.clone();
    for change in changed.get(TABLE).into_iter().flatten() {
        let edit = list.change(&kept, change, Some(false)).expect("decided");
        kept.remove(edit.from.expect("held"));
    }
    assert_eq!(kept, ask().await);
}

/// A trigger that discards the write publishes a row of which nothing is known,
/// not even that it exists. `change` then takes its place from the key.
#[tokio::test]
#[ignore = "review finding 3: a row with no known column is placed by its key"]
async fn a_row_of_which_nothing_is_known() {
    let db = Db::sqlite().await;
    let columns = COLUMNS.map(|(name, column_type)| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, column_type)
    });
    let schema = generate::table(&[ColumnType::Text], columns.into());
    let shape = Shape {
        policy: FilterExpr::And(Vec::new()),
        order_by: Vec::new(),
        limit: None,
        offset: 0,
    };
    let table = Table::new(&db, schema, vec![shape]).await;
    db.execute(format!(
        "CREATE TRIGGER refuse BEFORE INSERT ON {TABLE} BEGIN SELECT RAISE(IGNORE); END"
    ))
    .await;
    let write = super::filters::upsert(schema, "a", RowValues::new());
    let changes = table.commit(vec![write]).await;
    assert_eq!(changes[0].row, Some(RowValues::new()));
    let lists = table.lists();
    let (how, kept) = follow(&table, 0, lists[0].as_ref(), Some(Vec::new()), &changes).await;
    let now = table.places(&lists).await.remove(0);
    assert!(how == 2 || kept == now, "{kept:?}, and SQL {now:?}");
}

/// A table whose text columns have the collation of the database: only the
/// generated DDL pins bytes, no statement does. Documented as unsupported
/// (`docs/guides/graphql.md`), and nothing refuses such a table.
#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "review note: a text column without COLLATE \"C\" orders by the database's locale"]
async fn text_in_the_collation_of_the_database() {
    let Some(db) = Db::postgres("a collation").await else {
        return;
    };
    let columns = COLUMNS.map(|(name, column_type)| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, column_type)
    });
    let schema = generate::table(&[ColumnType::Text], columns.into());
    let shape = Shape {
        policy: FilterExpr::And(Vec::new()),
        order_by: vec![("name".into(), "asc")],
        limit: None,
        offset: 0,
    };
    let table = Table::new(&db, schema, vec![shape]).await;
    db.execute("ALTER TABLE listed ALTER COLUMN name TYPE text COLLATE \"default\"")
        .await;
    let mut changes = Vec::new();
    for (key, name) in [("0", "a"), ("1", "B"), ("2", "\u{e9}"), ("3", "Z")] {
        let mut row = RowValues::new();
        row.insert("key0", RowValue::String(key.into()));
        row.insert("name", RowValue::String(name.into()));
        changes.extend(
            table
                .commit(vec![super::filters::upsert(schema, key, row)])
                .await,
        );
    }
    let lists = table.lists();
    let (_, kept) = follow(&table, 0, lists[0].as_ref(), Some(Vec::new()), &changes).await;
    assert_eq!(kept, table.places(&lists).await[0]);
}
