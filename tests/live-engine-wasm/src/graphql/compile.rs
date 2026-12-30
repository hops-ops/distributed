//! What `live_engine.rs` takes from `src/graphql/compile`, copied: that module
//! also imports `async_graphql` and the request session.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::mem::discriminant;

use serde_json::Value as JsonValue;

use crate::table::ColumnType;

#[derive(Clone, Debug, PartialEq)]
pub enum BindValue {
    Null,
    Bool(bool),
    I64(i64),
    F64(f64),
    Text(String),
}

impl Eq for BindValue {}

impl Hash for BindValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        discriminant(self).hash(state);
        match self {
            Self::Null => {}
            Self::Bool(value) => value.hash(state),
            Self::I64(value) => value.hash(state),
            Self::F64(value) => value.to_bits().hash(state),
            Self::Text(value) => value.hash(state),
        }
    }
}

pub(crate) fn parse_claim(raw: &str, column_type: &ColumnType) -> Result<BindValue, String> {
    let parsed = match column_type {
        ColumnType::Integer | ColumnType::UnsignedInteger => raw.parse().ok().map(BindValue::I64),
        ColumnType::Float => raw.parse().ok().map(BindValue::F64),
        ColumnType::Boolean => match raw {
            "true" | "TRUE" | "1" => Some(BindValue::Bool(true)),
            "false" | "FALSE" | "0" => Some(BindValue::Bool(false)),
            _ => None,
        },
        ColumnType::Json => None,
        _ => Some(BindValue::Text(raw.to_string())),
    };
    parsed.ok_or_else(|| String::from("the claim does not parse"))
}

pub(crate) struct QueryRecordEvidence {
    pub(crate) key_columns: BTreeMap<String, JsonValue>,
}

pub(crate) struct ExtractedQueryEvidence {
    pub(crate) records: Vec<QueryRecordEvidence>,
    pub(crate) complete: bool,
}
