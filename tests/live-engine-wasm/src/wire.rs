//! What JavaScript says, as the engine's types. A plan is spelled with what
//! the client manifest already gives a generated client: fields with their
//! codecs, the row policy, the operation's `where` and `order_by`.

use serde_json::{Map, Value};

use crate::change::{ReadModelChange, RowChange};
use crate::graphql::filter::{CmpOp, FilterExpr, LitValue, Operand};
use crate::table::{
    ColumnType, PrimaryKey, RowKey, RowValue, RowValues, TableColumn, TableKind, TableSchema,
};
use crate::Plan;

fn text(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

fn texts(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(text).collect()
}

/// `{ table, fields: [[name, codec]], key: [name], policy, where, claims,
/// order_by, limit }`.
pub(crate) fn plan(
    mut plan: Value,
    policy: impl FnOnce(Value) -> Option<FilterExpr>,
) -> Option<Plan> {
    let columns = plan.get("fields")?.as_array()?.iter().map(|field| {
        let name = text(field.get(0)?)?;
        let column_type = match field.get(1)?.as_str()? {
            "string" => ColumnType::Text,
            "boolean" => ColumnType::Boolean,
            "int32" | "json_number_precision_limited" => ColumnType::Integer,
            "float64" => ColumnType::Float,
            "json" => ColumnType::Json,
            _ => ColumnType::Timestamp,
        };
        Some(TableColumn::new(name.clone(), name, column_type))
    });
    let table = text(plan.get("table")?)?;
    let schema = TableSchema {
        columns: columns.collect::<Option<_>>()?,
        primary_key: PrimaryKey::new(texts(plan.get("key")?)?),
        model_name: table.clone(),
        table_name: table,
        version_column: None,
        indexes: Vec::new(),
        relationships: Vec::new(),
        kind: TableKind::ReadModel,
    };
    let policy = match plan.get_mut("policy").map(Value::take) {
        None | Some(Value::Null) => FilterExpr::And(Vec::new()),
        Some(expression) => policy(expression)?,
    };
    Some(Plan {
        client: client(&schema, plan.get("where").unwrap_or(&Value::Null))?,
        schema,
        policy,
        claims: match plan.get_mut("claims").map(Value::take) {
            Some(Value::Object(claims)) => claims,
            _ => Map::new(),
        },
        #[cfg(feature = "lists")]
        order: order(plan.get("order_by"))?,
        #[cfg(feature = "lists")]
        limit: plan
            .get("limit")
            .and_then(Value::as_u64)
            .and_then(|limit| usize::try_from(limit).ok()),
    })
}

#[cfg(feature = "lists")]
fn order(entries: Option<&Value>) -> Option<Vec<crate::lists::Key>> {
    let Some(Value::Array(entries)) = entries else {
        return Some(Vec::new());
    };
    let entry = |entry: &Value| {
        let (column, direction) = entry.as_object()?.iter().next()?;
        let direction = direction.as_str()?;
        Some(crate::lists::Key {
            column: column.clone(),
            descending: direction.starts_with("desc"),
            nulls_first: match () {
                () if direction.ends_with("_nulls_first") => Some(true),
                () if direction.ends_with("_nulls_last") => Some(false),
                () => None,
            },
        })
    };
    entries.iter().map(entry).collect()
}

/// A client `where`. A `null` adds no predicate, an empty object admits every
/// row.
fn client(schema: &TableSchema, filter: &Value) -> Option<FilterExpr> {
    let mut all = Vec::new();
    for (name, value) in filter.as_object().into_iter().flatten() {
        let items = || {
            let items = value.as_array().into_iter().flatten();
            items
                .map(|item| client(schema, item))
                .collect::<Option<Vec<_>>>()
        };
        match name.as_str() {
            "_and" => all.push(FilterExpr::And(items()?)),
            "_or" => {
                let any = items()?;
                if !any.is_empty() {
                    all.push(FilterExpr::Or(any));
                }
            }
            "_not" => all.push(FilterExpr::Not(Box::new(client(schema, value)?))),
            name => {
                let column = schema.columns.iter().find(|c| c.column_name == name)?;
                for (op, rhs) in value.as_object().into_iter().flatten() {
                    if !rhs.is_null() {
                        all.push(comparison(column, op, rhs)?);
                    }
                }
            }
        }
    }
    Some(FilterExpr::And(all))
}

fn comparison(column: &TableColumn, op: &str, rhs: &Value) -> Option<FilterExpr> {
    let name = column.column_name.clone();
    let literal = |value: &Value| {
        Some(Operand::Lit(match (&column.column_type, value) {
            (_, Value::Null) => LitValue::Null,
            (ColumnType::Text | ColumnType::Timestamp, Value::String(text)) => {
                LitValue::String(text.clone())
            }
            (ColumnType::Boolean, Value::Bool(value)) => LitValue::Bool(*value),
            (ColumnType::Float, Value::Number(number)) => LitValue::F64(number.as_f64()?),
            (_, Value::Number(number)) => LitValue::I64(number.as_i64()?),
            (_, value) => LitValue::Json(value.clone()),
        }))
    };
    let op = match op {
        "_is_null" => {
            let is_null = rhs.as_bool()?;
            return Some(FilterExpr::IsNull {
                column: name,
                is_null,
            });
        }
        "_in" | "_nin" => {
            return Some(FilterExpr::In {
                column: name,
                values: rhs.as_array()?.iter().map(literal).collect::<Option<_>>()?,
                negated: op == "_nin",
            })
        }
        "_eq" => CmpOp::Eq,
        "_neq" => CmpOp::Neq,
        "_gt" => CmpOp::Gt,
        "_gte" => CmpOp::Gte,
        "_lt" => CmpOp::Lt,
        "_lte" => CmpOp::Lte,
        // Undecided in memory, whatever the pattern.
        "_like" | "_ilike" | "_icontains" => CmpOp::Like,
        "_contains" => CmpOp::Contains,
        "_contained_in" => CmpOp::ContainedIn,
        "_has_key" => CmpOp::HasKey,
        _ => return None,
    };
    Some(FilterExpr::Cmp {
        column: name,
        op,
        rhs: literal(rhs)?,
    })
}

/// The keys of the rows a result holds, as `[{ column: value }]`. The engine
/// reads integer keys as decimal text, as the SQL compiler selects them.
#[cfg(feature = "routing")]
pub(crate) fn keys(keys: Value) -> Option<crate::graphql::compile::ExtractedQueryEvidence> {
    let record = |key: &Value| {
        let columns = key.as_object()?.iter().map(|(column, value)| {
            let value = match value {
                Value::Number(number) => Value::String(number.to_string()),
                value => value.clone(),
            };
            (column.clone(), value)
        });
        Some(crate::graphql::compile::QueryRecordEvidence {
            key_columns: columns.collect(),
        })
    };
    Some(crate::graphql::compile::ExtractedQueryEvidence {
        records: keys.as_array()?.iter().map(record).collect::<Option<_>>()?,
        complete: true,
    })
}

/// `[[key, row or null]]`, each an object of columns.
pub(crate) fn change(schema: &TableSchema, rows: Value) -> Option<ReadModelChange> {
    let cells = |cells: &Value| {
        let cells = cells.as_object()?.iter().map(|(name, value)| {
            let column = schema.columns.iter().find(|c| c.column_name == *name)?;
            Some((name.clone(), cell(&column.column_type, value)?))
        });
        cells.collect::<Option<Vec<_>>>()
    };
    let rows = rows.as_array()?.iter().map(|change| {
        Some(RowChange {
            key: RowKey::new(cells(change.get(0)?)?),
            row: match change.get(1)? {
                Value::Null => None,
                row => {
                    let mut values = RowValues::new();
                    for (column, value) in cells(row)? {
                        values.insert(column, value);
                    }
                    Some(values)
                }
            },
        })
    });
    let rows = rows.collect::<Option<Vec<_>>>()?;
    let mut change = ReadModelChange::new([schema.table_name.as_str()]);
    change.rows.insert(schema.table_name.clone(), rows);
    Some(change)
}

fn cell(column_type: &ColumnType, value: &Value) -> Option<RowValue> {
    Some(match (column_type, value) {
        (ColumnType::Json, value) => RowValue::Json(value.clone()),
        (_, Value::Null) => RowValue::Null,
        (ColumnType::Text | ColumnType::Timestamp, value) => RowValue::String(text(value)?),
        (ColumnType::Boolean, value) => RowValue::Bool(value.as_bool()?),
        (ColumnType::Float, value) => RowValue::F64(value.as_f64()?),
        (_, value) => RowValue::I64(value.as_i64()?),
    })
}
