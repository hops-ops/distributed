//! What a seed means: a table, lists of it and commits to it.
//!
//! Each type has a few common values, so that rows tie, filters match and
//! updates change nothing, and after them the ones that databases, JSON and
//! Rust may each treat in their own way.

use distributed::graphql::{claim, col, CmpOp, FilterExpr, LitValue, Operand};
use distributed::microsvc::USER_ID_KEY;
use distributed::table::{
    ColumnType, DeleteTableRowMutation, ExpectedVersion, PatchMode, PatchTableRowMutation,
    PrimaryKey, RowKey, RowPatch, RowValue, RowValues, RowWriteMode, TableColumn, TableKind,
    TableMutation, TableRowMutation, TableSchema,
};
use serde_json::json;

use super::{Rng, TABLE};

/// Rows a table can hold.
const ROWS: usize = 12;
/// How many of a type's values are the common ones.
const COMMON: usize = 4;

pub const COLUMNS: [(&str, ColumnType); 8] = [
    ("name", ColumnType::Text),
    ("count", ColumnType::Integer),
    ("size", ColumnType::UnsignedInteger),
    ("score", ColumnType::Float),
    ("flag", ColumnType::Boolean),
    ("seen_at", ColumnType::Timestamp),
    ("blob", ColumnType::Bytes),
    ("doc", ColumnType::Json),
];

pub const DIRECTIONS: [&str; 6] = [
    "asc",
    "desc",
    "asc_nulls_first",
    "asc_nulls_last",
    "desc_nulls_first",
    "desc_nulls_last",
];

/// A list: the rows that meet its role's policy, in an order, or a page.
#[derive(Clone, Debug)]
pub struct Shape {
    pub policy: FilterExpr,
    pub order_by: Vec<(String, &'static str)>,
    pub limit: Option<usize>,
    pub offset: usize,
}

pub fn values(column_type: &ColumnType) -> Vec<RowValue> {
    let texts = |texts: &[&str]| -> Vec<RowValue> {
        let texts = texts.iter().map(|text| RowValue::String(text.to_string()));
        texts.collect()
    };
    match column_type {
        // Case, accents composed and not, a trailing space, digits, and a
        // character that UTF-16 puts before `\u{ffff}` and UTF-8 behind it.
        ColumnType::Text => texts(&[
            "a",
            "b",
            "A",
            "ab",
            "",
            "B",
            "Z",
            "a ",
            "10",
            "9",
            "\u{e9}",
            "e\u{301}",
            "\u{df}",
            "ss",
            "\u{ffff}",
            "\u{1f600}",
            "a\u{1}",
            "a%_",
            "null",
        ]),
        // The last three are one number to an f64.
        ColumnType::Integer => [0, 1, 2, -1, 10, 9, i64::MIN, i64::MAX, i64::MAX - 1]
            .into_iter()
            .chain([9_007_199_254_740_992, 9_007_199_254_740_993])
            .map(RowValue::I64)
            .collect(),
        ColumnType::UnsignedInteger => [0, 1, 2, 3, 10, i64::MAX as u64, i64::MAX as u64 - 1]
            .map(RowValue::U64)
            .into(),
        ColumnType::Float => [0.0, 1.0, 0.5, -1.5, -0.0, 0.3, 0.1 + 0.2, 1e300, 5e-324]
            .into_iter()
            .chain([9_007_199_254_740_992.0, f64::NAN])
            .map(RowValue::F64)
            .collect(),
        ColumnType::Boolean => [true, false].map(RowValue::Bool).into(),
        ColumnType::Timestamp => texts(&[
            "2026-01-01T00:00:00Z",
            "2026-01-02T00:00:00Z",
            "2026-01-01T12:30:45.5Z",
            "2025-12-31T23:59:59.999999Z",
            // The first, twice more.
            "2026-01-01T02:00:00+02:00",
            "2026-01-01T00:00:00.000Z",
            // Text puts it behind the first, and time before.
            "2026-01-01T01:00:00+05:30",
            "2026-01-01T00:00:00.000001Z",
            "2026-01-01T00:00:00+00:00",
            "2024-02-29T23:59:59-12:00",
            "0001-01-01T00:00:00Z",
            "9999-12-31T23:59:59Z",
        ]),
        ColumnType::Bytes => [&b"a"[..], b"b", b"ab", b"", b"\0", b"\0\0", b"\xff", b"A"]
            .map(|bytes| RowValue::Bytes(bytes.into()))
            .into(),
        ColumnType::Json => [
            json!(1),
            json!("1"),
            json!({ "a": 1 }),
            json!([1, 2]),
            json!(null),
            json!({ "b": null, "a": 1.0 }),
            json!(10),
            json!(true),
        ]
        .map(RowValue::Json)
        .into(),
        ColumnType::Unsupported(name) => panic!("no values of {name}"),
    }
}

fn value(rng: &mut Rng, column: &TableColumn) -> RowValue {
    if column.nullable && rng.chance(20) {
        return RowValue::Null;
    }
    let mut values = values(&column.column_type);
    if rng.chance(65) {
        values.truncate(COMMON);
    }
    values.swap_remove(rng.below(values.len()))
}

/// The table with a key of these types, named `key0` and so on. A mutation
/// holds its schema for `'static`, so each seed leaks its one.
pub fn table(key: &[ColumnType], columns: Vec<TableColumn>) -> &'static TableSchema {
    let key = key.iter().enumerate().map(|(n, column_type)| {
        let name = format!("key{n}");
        TableColumn {
            primary_key: true,
            ..TableColumn::new(&name, &name, column_type.clone())
        }
    });
    let key: Vec<TableColumn> = key.collect();
    Box::leak(Box::new(TableSchema {
        model_name: "Listed".into(),
        table_name: TABLE.into(),
        primary_key: PrimaryKey::new(key.iter().map(|column| &column.column_name)),
        columns: [key, columns].concat(),
        version_column: Some("_sourced_version".into()),
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    }))
}

pub fn schema(rng: &mut Rng) -> &'static TableSchema {
    let key: &[ColumnType] = rng.pick(&[
        &[ColumnType::Text][..],
        &[ColumnType::Text],
        &[ColumnType::Integer],
        &[ColumnType::Text, ColumnType::Integer],
        &[ColumnType::Boolean, ColumnType::UnsignedInteger],
    ]);
    let columns = COLUMNS.map(|(name, column_type)| TableColumn {
        // SQLite stores NaN as NULL, and refuses it where no NULL may be; the
        // engine refuses to show the JSON `null` there.
        nullable: matches!(column_type, ColumnType::Float | ColumnType::Json) || rng.chance(70),
        ..TableColumn::new(name, name, column_type)
    });
    table(key, columns.into())
}

pub fn shape(rng: &mut Rng, schema: &TableSchema) -> Shape {
    let mut columns: Vec<_> = schema.columns.iter().collect();
    // Every list by a JSON column asks about every change.
    if rng.chance(90) {
        columns.retain(|column| column.column_type != ColumnType::Json);
    }
    let order_by = (0..*rng.pick(&[0, 1, 1, 1, 2, 2])).map(|_| {
        let column = columns.remove(rng.below(columns.len()));
        (column.column_name.clone(), *rng.pick(&DIRECTIONS))
    });
    let order_by = order_by.collect();
    let paged = rng.chance(75);
    Shape {
        policy: match rng.chance(30) {
            true => FilterExpr::And(Vec::new()),
            false => policy(rng, schema, 2),
        },
        order_by,
        limit: paged.then(|| *rng.pick(&[1, 2, 2, 3, 3, 4, 5, 0])),
        offset: match rng.chance(30) {
            true => 1 + rng.below(3),
            false => 0,
        },
    }
}

/// A row policy at most `depth` combinations deep.
fn policy(rng: &mut Rng, schema: &TableSchema, depth: usize) -> FilterExpr {
    if depth > 0 && rng.chance(40) {
        let left = policy(rng, schema, depth - 1);
        return match rng.below(3) {
            0 => left.and(policy(rng, schema, depth - 1)),
            1 => left.or(policy(rng, schema, depth - 1)),
            _ => left.not(),
        };
    }
    let column = rng.pick(&schema.columns);
    let name = column.column_name.clone();
    // No literal of a policy is NaN.
    let literal = |rng: &mut Rng| loop {
        break match value(rng, column) {
            RowValue::Null => continue,
            RowValue::F64(number) if number.is_nan() => continue,
            RowValue::Bool(value) => LitValue::Bool(value),
            RowValue::I64(value) => LitValue::I64(value),
            RowValue::U64(value) => LitValue::I64(value as i64),
            RowValue::F64(value) => LitValue::F64(value),
            RowValue::String(value) => LitValue::String(value),
            RowValue::Bytes(_) | RowValue::Json(_) => unreachable!("only `is_null` reads these"),
        };
    };
    let is_null = |rng: &mut Rng| col(&name).is_null(rng.chance(50));
    match (&column.column_type, rng.below(12)) {
        // SQLite has no JSON operators.
        (ColumnType::Bytes | ColumnType::Json, _) | (_, 0) => is_null(rng),
        (ColumnType::Text, 1 | 2) => col(&name).eq(claim(USER_ID_KEY)),
        (ColumnType::Text, 3) => FilterExpr::Cmp {
            op: *rng.pick(&[CmpOp::Like, CmpOp::Ilike]),
            rhs: Operand::Lit(LitValue::String("a%".into())),
            column: name,
        },
        (_, 1..=4) => FilterExpr::In {
            values: (0..rng.below(4))
                .map(|_| Operand::Lit(literal(rng)))
                .collect(),
            negated: rng.chance(50),
            column: name,
        },
        _ => FilterExpr::Cmp {
            op: *rng.pick(&[
                CmpOp::Eq,
                CmpOp::Neq,
                CmpOp::Gt,
                CmpOp::Gte,
                CmpOp::Lt,
                CmpOp::Lte,
            ]),
            rhs: Operand::Lit(literal(rng)),
            column: name,
        },
    }
}

/// The table's first rows, or a change of one row or of several, and what to
/// call it. `keys` are the rows there are.
pub fn commit(
    rng: &mut Rng,
    schema: &'static TableSchema,
    keys: &mut Vec<RowKey>,
    first: bool,
) -> (&'static str, Vec<TableMutation>) {
    let rows = match first {
        true => ROWS / 2,
        false => *rng.pick(&[1, 1, 1, 1, 1, 1, 2, 3]),
    };
    let (key_columns, columns) = schema.columns.split_at(schema.primary_key.columns.len());
    let mut kind = "several";
    let mut mutations: Vec<TableMutation> = Vec::new();
    let mut written: Vec<RowKey> = Vec::new();
    while mutations.len() < rows {
        let known = (!keys.is_empty()).then(|| rng.below(keys.len()));
        let new = first || keys.len() < 3 || (keys.len() < ROWS && rng.chance(35));
        let key = match known {
            Some(known) if !new => keys[known].clone(),
            _ => RowKey::new(key_columns.iter().map(|column| {
                let values = values(&column.column_type);
                (&column.column_name, rng.pick(&values).clone())
            })),
        };
        if written.contains(&key) || (new && keys.contains(&key)) {
            continue;
        }
        written.push(key.clone());
        let set = |rng: &mut Rng, columns: &[TableColumn]| {
            let columns = columns.iter();
            let values = columns.map(|column| (column.column_name.clone(), value(rng, column)));
            values.collect::<Vec<_>>()
        };
        let what = match rng.below(10) {
            _ if new => "insert",
            0..=2 => "delete",
            _ => "update",
        };
        mutations.push(match what {
            "delete" => {
                keys.retain(|known| *known != key);
                TableMutation::DeleteRow(DeleteTableRowMutation {
                    schema,
                    key,
                    expected_version: ExpectedVersion::Any,
                })
            }
            // The columns that a patch leaves out come back from the database.
            "update" if rng.chance(70) => {
                let at = rng.below(columns.len());
                let count = 1 + rng.below(2);
                let columns = &columns[at..columns.len().min(at + count)];
                let patch = set(rng, columns).into_iter();
                TableMutation::PatchRow(PatchTableRowMutation {
                    schema,
                    key,
                    patch: patch.fold(RowPatch::new(), |patch, (name, value)| {
                        patch.set(name, value)
                    }),
                    expected_version: ExpectedVersion::Any,
                    mode: PatchMode::UpdateExisting,
                })
            }
            _ => {
                if new {
                    keys.push(key.clone());
                }
                let mut values = RowValues::new();
                for (name, value) in key.iter() {
                    values.insert(name, value.clone());
                }
                for (name, value) in set(rng, columns) {
                    values.insert(name, value);
                }
                TableMutation::UpsertRow(TableRowMutation {
                    schema,
                    key,
                    values,
                    expected_version: ExpectedVersion::Any,
                    mode: RowWriteMode::Upsert,
                })
            }
        });
        if rows == 1 {
            kind = what;
        }
    }
    (kind, mutations)
}
