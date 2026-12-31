//! The corpus held against `distributed::graphql::live_list`, for what each
//! database returned. A change is what a commit publishes, so the rules do not
//! learn what a row was before it unless the list holds the row.
//!
//! Run with `--nocapture` to see how many cases of each kind they decide.

use std::collections::BTreeMap;

use distributed::graphql::live_list::LiveList;
use distributed::graphql::{CmpOp, FilterExpr, LitValue, Operand, Truth};
use distributed::read_model::{RelationalReadModel, RowChange};
use distributed::table::{ColumnType, RowKey, RowValue, TableSqlDialect};
use serde_json::Value as Json;

use super::super::claim_literal;
use super::{Change, ListCase, ListCorpus, ListRow, Lists, Query, CORPUS_PATH, SCHEMA};

/// The filter the compiler makes of a client `where`.
fn client_filter(filter: &Json) -> FilterExpr {
    let list = |value: &Json| {
        let items = value.as_array().expect("a list").iter();
        items.map(client_filter).collect()
    };
    let entries = filter.as_object().expect("a filter").iter();
    let all = entries.flat_map(|(name, value)| match name.as_str() {
        "_and" => list(value),
        "_or" => vec![FilterExpr::Or(list(value))],
        "_not" => vec![FilterExpr::Not(Box::new(client_filter(value)))],
        column => {
            let operators = value.as_object().expect("comparisons").iter();
            // A null operand asks for nothing.
            let given = operators.filter(|(_, operand)| !operand.is_null());
            given
                .map(|(operator, operand)| comparison(column, operator, operand))
                .collect()
        }
    });
    FilterExpr::And(all.collect())
}

fn comparison(column: &str, operator: &str, operand: &Json) -> FilterExpr {
    let schema = SCHEMA.columns.iter();
    let column_type = schema
        .filter(|known| known.column_name == column)
        .map(|known| &known.column_type)
        .next()
        .expect("a column");
    let literal = |value: &Json| {
        Operand::Lit(match column_type {
            ColumnType::Integer => LitValue::I64(value.as_i64().expect("an integer")),
            ColumnType::Float => LitValue::F64(value.as_f64().expect("a float")),
            ColumnType::Boolean => LitValue::Bool(value.as_bool().expect("a boolean")),
            _ => LitValue::String(value.as_str().expect("text").into()),
        })
    };
    let column = column.to_string();
    let op = match operator {
        "_in" | "_nin" => {
            return FilterExpr::In {
                column,
                values: operand
                    .as_array()
                    .expect("a list")
                    .iter()
                    .map(literal)
                    .collect(),
                negated: operator == "_nin",
            }
        }
        "_is_null" => {
            return FilterExpr::IsNull {
                column,
                is_null: operand == &Json::Bool(true),
            }
        }
        "_eq" => CmpOp::Eq,
        "_neq" => CmpOp::Neq,
        "_gt" => CmpOp::Gt,
        "_gte" => CmpOp::Gte,
        "_lt" => CmpOp::Lt,
        "_lte" => CmpOp::Lte,
        "_icontains" => CmpOp::Ilike,
        other => unreachable!("no operator {other}"),
    };
    FilterExpr::Cmp {
        column,
        op,
        rhs: literal(operand),
    }
}

/// What the rules make of a case.
enum Answer {
    List(Vec<String>),
    /// The list but for its last row, which the database has if there is one.
    AllButLast(Vec<String>),
    Ask,
}

impl ListCorpus {
    fn answer(&self, case: &ListCase, before: &[String], dialect: TableSqlDialect) -> Answer {
        let Query {
            where_,
            row_policy,
            order_by,
            limit,
            offset,
        } = &case.query;
        let order_by: Vec<_> = order_by
            .as_array()
            .expect("orderBy array")
            .iter()
            .flat_map(|entry| entry.as_object().expect("an entry"))
            .map(|(column, direction)| (column.as_str(), direction.as_str().expect("a direction")))
            .collect();
        let limit = limit.unwrap_or_else(|| {
            let limit = self.pagination["default_limit"].as_u64();
            limit.expect("a page size") as usize
        });
        let filter = FilterExpr::And(
            row_policy
                .iter()
                .cloned()
                .chain(where_.as_ref().map(client_filter))
                .collect(),
        );
        let offset = offset.unwrap_or(0);
        let list = LiveList::new(&SCHEMA, dialect, &filter, &order_by, limit, offset)
            .expect("every column of the corpus has an order");

        let record = |id: &str| self.records.iter().find(|row| row.id == id);
        let held: Vec<_> = before
            .iter()
            .map(|id| {
                let row = record(id).expect("a listed row").to_row().expect("a row");
                list.place(|column| row.get(column)).expect("a place")
            })
            .collect();
        let after = match &case.change {
            Change::Insert(row) => Some(row.clone()),
            Change::Update(columns) => {
                let mut row = serde_json::to_value(record(case.change.id())).expect("a row");
                let fields = row.as_object_mut().expect("an updated row");
                fields.extend(columns.clone());
                Some(serde_json::from_value::<ListRow>(row).expect("an updated row"))
            }
            Change::Delete(_) => None,
        };
        let id = case.change.id().to_string();
        let change = RowChange {
            key: RowKey::new([("id", RowValue::String(id.clone()))]),
            row: after.map(|row| row.to_row().expect("a row")),
        };
        let meets = change.row.as_ref().map_or(Some(false), |row| {
            let claims = |claim: &_, column_type: &_| {
                let claim: &distributed::graphql::ClaimRef = claim;
                claim_literal(&self.claims, &claim.header, column_type)
            };
            filter.met_by(&SCHEMA, row, &claims, &|_| Truth::Unknown)
        });

        let Some(edit) = list.change(&held, &change, meets) else {
            return Answer::Ask;
        };
        let mut ids = before.to_vec();
        if let Some(from) = edit.from {
            assert_eq!(ids.remove(from), id);
        }
        if edit.next.is_some() {
            return Answer::AllButLast(ids);
        }
        if let Some((to, _)) = edit.to {
            ids.insert(to, id);
        }
        ids.truncate(limit);
        Answer::List(ids)
    }
}

#[test]
fn the_rules_give_what_sql_gave_or_ask() {
    let text = std::fs::read_to_string(CORPUS_PATH).expect("read the list corpus");
    let corpus: ListCorpus = serde_json::from_str(&text).expect("parse the list corpus");
    // Of a kind: the lists given, given but for the last row, and asked for
    // where SQL shows that the list decides, and that it does not.
    let mut counts = BTreeMap::<String, [[usize; 3]; 2]>::new();
    for case in &corpus.cases {
        let postgres = case.postgres.as_ref().unwrap_or(&case.lists);
        for (backend, dialect, lists) in [
            ("SQLite", TableSqlDialect::Sqlite, &case.lists),
            ("Postgres", TableSqlDialect::Postgres, postgres),
        ] {
            let name = &case.name;
            let Lists { before, after, ask } = lists;
            let answer = match corpus.answer(case, before, dialect) {
                Answer::List(ids) => {
                    assert!(
                        ask.is_none(),
                        "{name}, {backend}: only SQL knows, not {ids:?}"
                    );
                    assert_eq!(&ids, after, "{name}, {backend}");
                    0
                }
                Answer::AllButLast(ids) => {
                    let last = after.strip_prefix(ids.as_slice());
                    let last = last.unwrap_or_else(|| panic!("{name}, {backend}: {ids:?}"));
                    assert!(last.len() <= 1, "{name}, {backend}: {last:?} are missing");
                    1
                }
                Answer::Ask => 2,
            };
            let change = match case.change {
                Change::Insert(_) => "insert",
                Change::Update(_) => "update",
                Change::Delete(_) => "delete",
            };
            let (page, _) = name.split_once(':').expect("a page and a kind");
            for kind in [
                format!("{backend}: {change}"),
                format!("{backend}: {change}, {page}"),
            ] {
                counts.entry(kind).or_default()[usize::from(ask.is_some())][answer] += 1;
            }
        }
    }
    println!(
        "{:<44} list, but one row, ask | unknown: but one row, ask",
        ""
    );
    for (kind, [known, unknown]) in &counts {
        println!("{kind:<44} {known:>3?} | {:>3?}", &unknown[1..]);
    }
    for backend in ["SQLite", "Postgres"] {
        // Rules that always ask would pass every case above.
        for (change, least) in [("insert", 39), ("update", 99), ("delete", 40)] {
            let [[given, ..], _] = counts[&format!("{backend}: {change}")];
            assert!(given >= least, "{backend}: only {given} {change}s decided");
        }
    }
}
