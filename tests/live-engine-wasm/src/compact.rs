//! Arguments in a small binary form: a tag, then a length or eight bytes.
//! No serde_json parser, no derives. `encode` in `loader.mjs` writes it.

use serde_json::{Map, Number, Value};

use crate::change::ReadModelChange;
use crate::graphql::filter::{ClaimRef, CmpOp, FilterExpr, LitValue, Operand};
use crate::table::TableSchema;
use crate::{wire, Plan, Row};

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn len(&mut self) -> Option<usize> {
        let bytes = self.take(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes) as usize)
    }

    fn text(&mut self) -> Option<String> {
        let len = self.len()?;
        std::str::from_utf8(self.take(len)?).ok().map(String::from)
    }

    fn value(&mut self) -> Option<Value> {
        Some(match self.take(1)?[0] {
            0 => Value::Null,
            1 => Value::Bool(false),
            2 => Value::Bool(true),
            3 => i64::from_le_bytes(self.take(8)?.try_into().ok()?).into(),
            4 => {
                let float = f64::from_le_bytes(self.take(8)?.try_into().ok()?);
                Value::Number(Number::from_f64(float)?)
            }
            5 => Value::String(self.text()?),
            6 => (0..self.len()?)
                .map(|_| self.value())
                .collect::<Option<Vec<_>>>()?
                .into(),
            7 => {
                let mut fields = Map::new();
                for _ in 0..self.len()? {
                    fields.insert(self.text()?, self.value()?);
                }
                fields.into()
            }
            _ => return None,
        })
    }
}

fn value(input: &[u8]) -> Option<Value> {
    Reader(input).value()
}

fn object(input: &[u8]) -> Option<Row> {
    match value(input)? {
        Value::Object(row) => Some(row),
        _ => None,
    }
}

/// A policy as the client manifest spells it: `{ "kind", "value" }`.
fn policy(mut expression: Value) -> Option<FilterExpr> {
    let mut value = expression.get_mut("value")?.take();
    let column = |value: &Value| Some(value.get("column")?.as_str()?.to_string());
    let all = |value: Value| match value {
        Value::Array(items) => items.into_iter().map(policy).collect(),
        _ => None,
    };
    Some(match expression.get("kind")?.as_str()? {
        "and" => FilterExpr::And(all(value)?),
        "or" => FilterExpr::Or(all(value)?),
        "not" => FilterExpr::Not(Box::new(policy(value)?)),
        "cmp" => FilterExpr::Cmp {
            column: column(&value)?,
            op: match value.get("op")?.as_str()? {
                "eq" => CmpOp::Eq,
                "neq" => CmpOp::Neq,
                "gt" => CmpOp::Gt,
                "gte" => CmpOp::Gte,
                "lt" => CmpOp::Lt,
                "lte" => CmpOp::Lte,
                "like" => CmpOp::Like,
                "ilike" => CmpOp::Ilike,
                "contains" => CmpOp::Contains,
                "contained_in" => CmpOp::ContainedIn,
                "has_key" => CmpOp::HasKey,
                _ => return None,
            },
            rhs: operand(value.get_mut("rhs")?.take())?,
        },
        "in" => FilterExpr::In {
            column: column(&value)?,
            values: match value.get_mut("values")?.take() {
                Value::Array(values) => values.into_iter().map(operand).collect::<Option<_>>()?,
                _ => return None,
            },
            negated: value.get("negated")?.as_bool()?,
        },
        "is_null" => FilterExpr::IsNull {
            column: column(&value)?,
            is_null: value.get("is_null")?.as_bool()?,
        },
        "rel" => FilterExpr::Rel {
            field: value.get("field")?.as_str()?.to_string(),
            predicate: Box::new(policy(value.get_mut("predicate")?.take())?),
        },
        _ => return None,
    })
}

fn operand(mut operand: Value) -> Option<Operand> {
    let mut value = operand.get_mut("value")?.take();
    if operand.get("kind")?.as_str()? == "claim" {
        let header = value.get("header")?.as_str()?.to_string();
        return Some(Operand::Claim(ClaimRef { header }));
    }
    let literal = value.get_mut("value").map_or(Value::Null, Value::take);
    Some(Operand::Lit(match value.get("kind")?.as_str()? {
        "string" => LitValue::String(literal.as_str()?.to_string()),
        "i64" => LitValue::I64(literal.as_i64()?),
        "f64" => LitValue::F64(literal.as_f64()?),
        "bool" => LitValue::Bool(literal.as_bool()?),
        "json" => LitValue::Json(literal),
        "null" => LitValue::Null,
        _ => return None,
    }))
}

pub(crate) fn plan(input: &[u8]) -> Option<Plan> {
    wire::plan(value(input)?, policy)
}

pub(crate) fn row(input: &[u8]) -> Option<Row> {
    object(input)
}

#[cfg(feature = "lists")]
pub(crate) fn rows(input: &[u8]) -> Option<Vec<Row>> {
    let Value::Array(rows) = value(input)? else {
        return None;
    };
    let row = |row| match row {
        Value::Object(row) => Some(row),
        _ => None,
    };
    rows.into_iter().map(row).collect()
}

#[cfg(feature = "routing")]
pub(crate) fn keys(input: &[u8]) -> Option<crate::graphql::compile::ExtractedQueryEvidence> {
    wire::keys(value(input)?)
}

pub(crate) fn change(schema: &TableSchema, input: &[u8]) -> Option<ReadModelChange> {
    wire::change(schema, value(input)?)
}
