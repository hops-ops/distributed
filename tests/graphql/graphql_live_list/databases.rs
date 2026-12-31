//! What SQLite and Postgres order in the same way and what not, each shown by
//! the database, and that the rules know.

use async_graphql::Request;
use common::graphql::{session, Db};
use common::on_each_dialect;
use distributed::graphql::{col, FilterExpr};
use distributed::read_model::RowChange;
use distributed::table::{
    ColumnType, ExpectedVersion, RowKey, RowValue, RowValues, RowWriteMode, TableColumn,
    TableMutation, TableRowMutation, TableSchema,
};
use serde_json::json;

use super::generate::{self, Shape, COLUMNS, DIRECTIONS};
use super::{follow, Place, Table, TABLE, USER};

/// More than any type has values: the others are NULL.
const ROWS: usize = 22;

/// A table with a key of `key` and every other column nullable.
fn schema(key: ColumnType) -> &'static TableSchema {
    let columns = COLUMNS.map(|(name, column_type)| TableColumn {
        nullable: true,
        ..TableColumn::new(name, name, column_type)
    });
    generate::table(&[key], columns.into())
}

fn row(
    schema: &'static TableSchema,
    key: RowValue,
    values: Vec<(&str, RowValue)>,
) -> TableMutation {
    let mut row = RowValues::new();
    row.insert("key0", key.clone());
    for (column, value) in values {
        row.insert(column, value);
    }
    TableMutation::UpsertRow(TableRowMutation {
        schema,
        key: RowKey::new([("key0", key)]),
        values: row,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

fn text(text: &str) -> RowValue {
    RowValue::String(text.into())
}

fn list(policy: FilterExpr, order_by: &[(&str, &'static str)]) -> Shape {
    let order_by = order_by
        .iter()
        .map(|(column, way)| (column.to_string(), *way));
    Shape {
        policy,
        order_by: order_by.collect(),
        limit: None,
        offset: 0,
    }
}

fn everything() -> FilterExpr {
    FilterExpr::And(Vec::new())
}

/// Each value of each type, put in its place by the rules and by SQL; and the
/// condition for the row behind each place, which SQL has to answer.
pub async fn every_value_has_its_place(db: Db) {
    let schema = schema(ColumnType::Text);
    let sorted = COLUMNS.iter().filter(|(_, kind)| *kind != ColumnType::Json);
    let shapes = sorted.flat_map(|(column, _)| {
        DIRECTIONS.map(|direction| list(everything(), &[(column, direction)]))
    });
    let table = Table::new(&db, schema, shapes.collect()).await;
    let rows = (0..ROWS).map(|n| {
        let values = COLUMNS.iter().map(|(column, kind)| {
            let value = match generate::values(kind).into_iter().nth(n) {
                // NaN has no place.
                Some(RowValue::F64(number)) if number.is_nan() => None,
                value => value,
            };
            (*column, value.unwrap_or(RowValue::Null))
        });
        row(schema, text(&format!("{n:02}")), values.collect())
    });
    let changes = table.commit(rows.collect()).await;
    let lists = table.lists();
    let answers = table.places(&lists).await;
    for (n, (list, answer)) in lists.iter().zip(answers).enumerate() {
        let shape = &table.shapes[n];
        let answer = answer.unwrap_or_else(|| panic!("{shape:?}: a value without a place"));
        assert_eq!(answer.len(), ROWS, "{shape:?}");
        let ordered = follow(&table, n, list.as_ref(), Some(Vec::new()), &changes).await;
        assert_eq!(ordered, (0, Some(answer.clone())), "{shape:?}");

        // A page of each row alone, and that row gone.
        let list = table.list(n, 1).expect("a list");
        for at in (0..answer.len()).step_by(3) {
            let RowValue::String(key) = &answer[at][1] else {
                panic!("a text key");
            };
            let gone = RowChange {
                key: RowKey::new([("key0", text(key))]),
                row: None,
            };
            let edit = list.change(&answer[at..=at], &gone, Some(false));
            let next = edit.expect("decided").next.expect("a page one short");
            let next: Vec<_> = table.ask(n, Some(&next)).await;
            let next: Option<Vec<Place>> = next.iter().map(|row| table.place(&list, row)).collect();
            let behind = answer.iter().skip(at + 1).take(1).cloned().collect();
            assert_eq!(next, Some(behind), "{shape:?} behind {:?}", answer[at]);
        }
    }
}

/// The keys of the list `n`, as the database has them.
async fn keys(table: &Table<'_>, n: usize) -> Vec<String> {
    let rows = table.ask(n, None).await;
    let keys = rows
        .iter()
        .map(|row| row["key0"].as_str().expect("a text key").into());
    keys.collect()
}

/// Everything the two order or compare apart. What the rules make of each is
/// in the comment; the seeds and the test above hold them to it.
pub async fn where_the_databases_differ(db: Db) {
    let schema = schema(ColumnType::Text);
    let shapes = vec![
        // NULL is the least to one and the greatest to the other: known.
        list(col("name").eq("null"), &[("count", "asc")]),
        list(col("name").eq("null"), &[("count", "desc")]),
        // Text to one and an instant to the other: known for a place. For a
        // filter, only where both agree.
        list(col("name").eq("time"), &[("seen_at", "asc")]),
        list(col("seen_at").eq("2026-01-01T00:00:00Z"), &[]),
        // NULL to one, the greatest number to the other: always asked.
        list(col("name").eq("nan"), &[("score", "desc_nulls_last")]),
        list(col("name").eq("nan").and(col("score").is_null(true)), &[]),
        // Text to one: always asked.
        list(col("name").eq("json"), &[("doc", "asc")]),
    ];
    let table = Table::new(&db, schema, shapes).await;
    let mut rows = Vec::new();
    for (name, column, values) in [
        ("null", "count", vec![RowValue::I64(1), RowValue::Null]),
        (
            "time",
            "seen_at",
            vec![
                text("2026-01-01T00:00:00Z"),
                text("2026-01-01T00:00:00.000Z"),
                text("2026-01-01T01:00:00+05:30"),
            ],
        ),
        (
            "nan",
            "score",
            vec![RowValue::F64(1.0), RowValue::F64(f64::NAN)],
        ),
        (
            "json",
            "doc",
            vec![RowValue::Json(json!(9)), RowValue::Json(json!(10))],
        ),
    ] {
        for (value, key) in values.into_iter().zip(["a", "b", "c"]) {
            let key = text(&format!("{name}-{key}"));
            rows.push(row(
                schema,
                key,
                vec![("name", text(name)), (column, value)],
            ));
        }
    }
    table.commit(rows).await;
    let mut lists = Vec::new();
    for n in 0..table.shapes.len() {
        lists.push(keys(&table, n).await);
    }
    let expected: [&[&str]; 7] = match db.is_postgres() {
        false => [
            &["null-b", "null-a"],
            &["null-a", "null-b"],
            &["time-b", "time-a", "time-c"],
            &["time-a"],
            &["nan-a", "nan-b"],
            &["nan-b"],
            &["json-b", "json-a"],
        ],
        true => [
            &["null-a", "null-b"],
            &["null-b", "null-a"],
            &["time-c", "time-a", "time-b"],
            &["time-a", "time-b"],
            &["nan-b", "nan-a"],
            &[],
            &["json-a", "json-b"],
        ],
    };
    assert_eq!(lists, expected);
}

/// To Postgres two spellings of an instant are one key, to SQLite two.
pub async fn a_key_may_be_spelled_in_two_ways(db: Db) {
    let schema = schema(ColumnType::Timestamp);
    let shapes = vec![
        list(everything(), &[("count", "asc_nulls_first")]),
        list(everything(), &[]),
    ];
    let table = Table::new(&db, schema, shapes).await;
    let lists = table.lists();
    let mut held = vec![Some(Vec::new()); lists.len()];
    for (count, key) in [
        "2026-01-01T00:00:00Z",
        "2026-01-02T00:00:00Z",
        "2026-01-01T02:00:00+02:00",
        "2025-12-31T23:30:00-00:30",
    ]
    .iter()
    .enumerate()
    {
        let count = RowValue::I64(count as i64);
        let changes = table
            .commit(vec![row(schema, text(key), vec![("count", count)])])
            .await;
        for (n, now) in table.places(&lists).await.into_iter().enumerate() {
            let before = held[n].take();
            let after = follow(&table, n, lists[n].as_ref(), before, &changes).await;
            assert_eq!(after, (0, now.clone()), "list {n}, {key}");
            held[n] = now;
        }
    }
    let rows = if db.is_postgres() { 2 } else { 4 };
    assert!(held.iter().flatten().all(|held| held.len() == rows));
}

/// Both sort the infinities at the ends, but the places of a list are read from
/// its answer, and JSON has no such number: SQLite fails the query, Postgres
/// writes text. So a list that gets one asks.
pub async fn an_infinite_float_has_no_place(db: Db) {
    let schema = schema(ColumnType::Text);
    let table = Table::new(&db, schema, vec![list(everything(), &[("score", "asc")])]).await;
    let list = table.list(0, 10).expect("a list");
    for (infinite, written) in [
        (f64::INFINITY, "Infinity"),
        (f64::NEG_INFINITY, "-Infinity"),
    ] {
        let values = vec![("score", RowValue::F64(infinite))];
        let changes = table.commit(vec![row(schema, text("a"), values)]).await;
        assert_eq!(list.change(&[], &changes[0], Some(true)), None);

        let request = Request::new(format!("{{ {TABLE} {{ score }} }}"));
        let answer = table.engine.execute(&session("list0", USER), request).await;
        if db.is_postgres() {
            let rows = answer.data.into_json().expect("JSON");
            assert_eq!(rows, json!({ TABLE: [{ "score": written }] }));
        } else {
            assert!(!answer.errors.is_empty(), "{answer:?}");
        }
    }
}

on_each_dialect! { ;
    an_infinite_float_has_no_place,
    every_value_has_its_place,
    where_the_databases_differ,
    a_key_may_be_spelled_in_two_ways,
}
