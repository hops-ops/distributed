//! What a caller of `LiveList` could do wrong: each a sequence of correct
//! answers whose sum would be a list that SQL does not give. The rules refuse
//! it, but for one (commits out of order) that they cannot see. Every change
//! here is one a commit publishes, and `next` is answered by the table.

use std::collections::BTreeMap;

use async_graphql::Request;
use common::graphql::{session, Db};
use common::{on_each_dialect, with_repository};
use distributed::graphql::live_list::LiveList;
use distributed::graphql::{
    claim, col, read, rel, FilterExpr, GraphqlEngine, IdentityConfig, Truth,
};
use distributed::read_model::RowChange;
use distributed::table::{
    ColumnType, ExpectedVersion, PrimaryKey, ReadModelCatalog, RelationshipDef, RelationshipKind,
    RowKey, RowValue, RowValues, RowWriteMode, TableColumn, TableKind, TableMutation,
    TableRowMutation, TableSchema, TableSqlDialect, TableWritePlan,
};
use distributed::ReadModelWritePlanStore;

use super::super::generate::{self, Shape, COLUMNS};
use super::super::{apply, follow, Listed, Table, TABLE};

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

/// Row `id` is written with `n`, or gone.
fn change(id: &str, n: Option<i64>) -> RowChange {
    RowChange {
        key: RowKey::new([("id", RowValue::String(id.into()))]),
        row: n.map(|n| row(id, n)),
    }
}

impl Page {
    fn of(items: &Items, offset: usize) -> Self {
        let list = LiveList::new(
            &schema(),
            TableSqlDialect::Sqlite,
            &FilterExpr::And(Vec::new()),
            &[("n", "asc")],
            LIMIT,
            offset,
        )
        .expect("a list");
        let rows = sorted(items).skip(offset).take(LIMIT);
        let places = rows.map(|row| list.place(|column| row.get(column)).expect("a place"));
        Self {
            held: places.collect(),
            list,
        }
    }

    /// Apply the edit of a change; the cursor it asks for, if any.
    fn change(&mut self, id: &str, n: Option<i64>) -> Option<FilterExpr> {
        let edit = self
            .list
            .change(&self.held, &change(id, n), Some(n.is_some()))
            .expect("the rules know");
        let next = edit.next.clone();
        apply(edit, &mut self.held, LIMIT);
        next
    }

    /// Whether the rules know what the answer to `next` makes of the page.
    fn answer(&mut self, items: &Items, next: &FilterExpr) -> bool {
        let found = sorted(items).find(|row| {
            next.met_by(&schema(), row, &|_, _| None, &|_| Truth::Unknown) == Some(true)
        });
        let edit = self.list.answer(&self.held, found.as_ref());
        let known = edit.is_some();
        if let Some(edit) = edit {
            apply(edit, &mut self.held, LIMIT);
        }
        known
    }
}

/// The rows of the table in the order of the list.
fn sorted(items: &Items) -> impl Iterator<Item = RowValues> {
    let mut rows: Vec<_> = items.iter().map(|(id, n)| (*n, *id)).collect();
    rows.sort_unstable();
    rows.into_iter().map(|(n, id)| row(id, n))
}

/// A page that waits for its last row would look like a list that has no more
/// rows, and `e` come in where SQL has `d`.
#[test]
fn a_change_while_the_next_row_is_awaited() {
    let mut items = Items::from([("a", 1), ("b", 2), ("c", 3), ("d", 4)]);
    let mut page = Page::of(&items, 0);
    items.remove("b");
    let next = page.change("b", None).expect("a page one short");
    // Before the database answers, a row is written behind `d`.
    items.insert("e", 5);
    let early = change("e", Some(5));
    assert_eq!(page.list.change(&page.held, &early, Some(true)), None);
    // The change waits for the answer.
    assert!(page.answer(&items, &next));
    assert_eq!(page.change("e", Some(5)), None);
    assert_eq!(page.held, Page::of(&items, 0).held);
    // Nor does a page that awaits nothing take an answer.
    assert!(!page.answer(&items, &next));
}

/// The row that the database returns may be on the page already, at its place
/// before a change that has yet to be applied.
#[test]
fn the_next_row_may_be_held_already() {
    let mut items = Items::from([("a", 1), ("b", 2), ("c", 3), ("d", 10)]);
    let mut page = Page::of(&items, 0);
    // Two commits; the first is applied when both are in the database.
    items.remove("a");
    items.insert("b", 9);
    let next = page.change("a", None).expect("a page one short");
    // It finds `b`. A page of `b` and `c` alone would then have taken `b` to
    // its end, and `d` would be missing.
    assert!(!page.answer(&items, &next));
}

/// The row that the database returns may have stood in front of an offset page
/// until a change that has yet to be applied. The page would list it, and
/// nobody see that the rows in front are one less.
#[test]
fn the_next_row_may_have_stood_in_front() {
    let items = Items::from([("a", 1), ("b", 2), ("c", 3), ("d", 4)]);
    let page = Page::of(&items, 1);
    let gone = change("b", None);
    assert_eq!(page.list.change(&page.held, &gone, Some(false)), None);
}

/// Two commits of one row, published the wrong way round. `RowChange` has no
/// version, so neither the rules nor their caller can tell: the caller has to
/// know that they come in order.
#[test]
fn two_changes_of_a_row_out_of_order() {
    let mut items = Items::from([("a", 10), ("b", 20), ("c", 30)]);
    let mut page = Page::of(&items, 0);
    items.insert("a", 25);
    items.insert("a", 5);
    for n in [5, 25] {
        assert_eq!(page.change("a", Some(n)), None);
    }
    assert_ne!(page.held, Page::of(&items, 0).held);
    items.insert("a", 25);
    assert_eq!(page.held, Page::of(&items, 0).held, "the older row");
}

/// A row that did not change need not meet the filter still when that looks at
/// another table: here the commit writes no row of the list. So there are no
/// rules for such a list.
#[tokio::test]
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
        .permission::<Listed>("reader", read().all_columns().rows(policy.clone()))
        .build()
        .expect("an engine");
    let ask = async || {
        let request = Request::new(format!("{{ {TABLE} {{ key0 }} }}"));
        let response = engine.execute(&session("reader", "a"), request).await;
        assert!(response.errors.is_empty(), "{response:?}");
        let data = response.data.into_json().expect("JSON");
        data[TABLE].as_array().expect("a list").len()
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
        // Nobody follows a database in memory: what comes is the commit.
        changes.recv().await.expect("published").rows
    };
    write(groups, [("id", "g"), ("state", "open")]).await;
    write(listed, [("key0", "a"), ("group_id", "g")]).await;
    assert_eq!(ask().await, 1);
    let changed = write(groups, [("id", "g"), ("state", "closed")]).await;
    assert!(!changed.contains_key(TABLE), "{changed:?}");
    assert_eq!(ask().await, 0);

    for filter in [
        policy.clone(),
        policy.clone().not(),
        policy.or(col("key0").eq("a")),
    ] {
        let list = LiveList::new(listed, TableSqlDialect::Sqlite, &filter, &[], 100, 0);
        assert!(list.is_none(), "{filter:?}");
    }
}

/// Nor need it when Postgres reads the filter's time off its clock. SQLite
/// compares the text.
#[test]
fn a_time_that_moves_changes_the_list() {
    let schema = generate::table(
        &[ColumnType::Text],
        vec![TableColumn::new(
            "seen_at",
            "seen_at",
            ColumnType::Timestamp,
        )],
    );
    let fixed = "2026-01-01T00:00:00Z";
    let any = |times: &[&str]| col("seen_at").is_in(times.iter().copied());
    for (filter, on_postgres) in [
        (col("seen_at").lt(fixed), true),
        (any(&[fixed]), true),
        (col("seen_at").is_null(false), true),
        (col("key0").lt("now"), true),
        (col("seen_at").lt("now"), false),
        (any(&[fixed, "today"]).not(), false),
        // It may be `now`.
        (col("seen_at").lt(claim("x-since")), false),
    ] {
        for (dialect, known) in [
            (TableSqlDialect::Sqlite, true),
            (TableSqlDialect::Postgres, on_postgres),
        ] {
            let list = LiveList::new(schema, dialect, &filter, &[], 100, 0);
            assert_eq!(list.is_some(), known, "{dialect:?}: {filter:?}");
        }
    }
}

/// A trigger that discards the write publishes a row of which nothing is known,
/// not even that it exists.
pub async fn a_row_of_which_nothing_is_known(db: Db) {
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
    let refuse = format!("CREATE TRIGGER refuse BEFORE INSERT ON {TABLE}");
    if db.is_postgres() {
        db.execute(
            "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql \
             AS 'BEGIN RETURN NULL; END'",
        )
        .await;
        db.execute(format!("{refuse} FOR EACH ROW EXECUTE FUNCTION refuse()"))
            .await;
    } else {
        db.execute(format!("{refuse} BEGIN SELECT RAISE(IGNORE); END"))
            .await;
    }
    let write = super::filters::upsert(schema, "a", RowValues::new());
    let changes = table.commit(vec![write]).await;
    assert_eq!(changes[0].row, Some(RowValues::new()));
    let lists = table.lists();
    assert_eq!(table.places(&lists).await, [Some(Vec::new())]);
    let after = follow(&table, 0, lists[0].as_ref(), Some(Vec::new()), &changes).await;
    assert_eq!(after, (2, None), "a list of a row that is not there");
}

on_each_dialect! { ;
    a_row_of_which_nothing_is_known,
}

/// A table whose text columns do not compare by their bytes: only the
/// generated DDL pins that, no statement does. Documented as unsupported
/// (`docs/guides/graphql.md`), and nothing refuses such a table; the list of
/// the rules is then not SQL's.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn text_in_another_collation() {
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
    db.execute("ALTER TABLE listed ALTER COLUMN name TYPE text COLLATE \"en-x-icu\"")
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
    assert_ne!(kept, table.places(&lists).await[0]);
}
