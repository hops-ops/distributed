//! Arguments as JSON text, read by serde_json and the policy's own derive.

use serde_json::Value;

use crate::change::ReadModelChange;
use crate::graphql::filter::FilterExpr;
use crate::table::TableSchema;
use crate::{wire, Plan, Row};

fn value(input: &[u8]) -> Option<Value> {
    serde_json::from_slice(input).ok()
}

pub(crate) fn plan(input: &[u8]) -> Option<Plan> {
    wire::plan(value(input)?, |policy| {
        serde_json::from_value::<FilterExpr>(policy).ok()
    })
}

pub(crate) fn row(input: &[u8]) -> Option<Row> {
    serde_json::from_slice(input).ok()
}

#[cfg(feature = "lists")]
pub(crate) fn rows(input: &[u8]) -> Option<Vec<Row>> {
    serde_json::from_slice(input).ok()
}

#[cfg(feature = "routing")]
pub(crate) fn keys(input: &[u8]) -> Option<crate::graphql::compile::ExtractedQueryEvidence> {
    wire::keys(value(input)?)
}

pub(crate) fn change(schema: &TableSchema, input: &[u8]) -> Option<ReadModelChange> {
    wire::change(schema, value(input)?)
}
