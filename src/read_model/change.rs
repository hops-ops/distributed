//! Read-model change notification seam (always compiled).
//!
//! The emitting side lives in `sqlx_repo` (the durable feed and this
//! process's part of it) and must not depend on the `graphql` feature.
//! Subscriptions consume [`ReadModelChange`] via
//! `SqlxRepository::read_model_changes()` or
//! `GraphqlEngineBuilder::change_stream`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize, Serializer};

use crate::table::{RowKey, RowValue, RowValues};

/// What a successful read-model commit changed.
///
/// An empty change means "anything may have changed": the signal that stands
/// in for changes a receiver missed. As JSON this is an entry of the feed,
/// where a table may be named by hand: `{"tables":["todos"]}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadModelChange {
    /// Every table the commit wrote.
    pub tables: BTreeSet<String>,
    /// The rows written, by table: all of them, for each table present. A
    /// table named only in `tables` may have changed anywhere (a rebuild
    /// wrote it, or someone who did not say what).
    pub rows: BTreeMap<String, Vec<RowChange>>,
}

/// One row a commit wrote.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RowChange {
    pub key: RowKey,
    /// The row's columns after the commit, or `None` when the row is gone. A
    /// column that is left out has a value the writer does not know, or one
    /// too long for the feed.
    #[serde(serialize_with = "short_values")]
    pub row: Option<RowValues>,
}

/// The longest value, in bytes, that the feed repeats. Row policies compare
/// ids, states and numbers; a document in the row is stored once.
const MAX_FEED_VALUE: usize = 1_024;

fn short_values<S: Serializer>(row: &Option<RowValues>, serializer: S) -> Result<S::Ok, S::Error> {
    let is_short = |value: &RowValue| match value {
        RowValue::String(text) => text.len() <= MAX_FEED_VALUE,
        RowValue::Bytes(bytes) => bytes.len() <= MAX_FEED_VALUE,
        RowValue::Json(json) => json.to_string().len() <= MAX_FEED_VALUE,
        _ => true,
    };
    row.as_ref()
        .map(|row| {
            let values = row.iter().filter(|(_, value)| is_short(value));
            values.collect::<BTreeMap<_, _>>()
        })
        .serialize(serializer)
}

impl ReadModelChange {
    /// A change to `tables` whose rows are not known.
    pub fn new(tables: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            tables: tables.into_iter().map(Into::into).collect(),
            rows: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
    }

    /// Both changes as one.
    pub(crate) fn and(mut self, other: Self) -> Self {
        if self.is_empty() || other.is_empty() {
            return Self::default();
        }
        // The rows of a table are known if each change that names it says
        // which it wrote.
        let unknown = |change: &Self| {
            let tables = change.tables.iter();
            let unknown = tables.filter(|table| !change.rows.contains_key(*table));
            unknown.cloned().collect::<Vec<_>>()
        };
        let unknown = [unknown(&self), unknown(&other)].concat();
        self.tables.extend(other.tables);
        for (table, rows) in other.rows {
            self.rows.entry(table).or_default().extend(rows);
        }
        self.rows.retain(|table, _| !unknown.contains(table));
        self
    }
}

/// The change of a commit that wrote `rows` and nothing else.
impl From<BTreeMap<String, Vec<RowChange>>> for ReadModelChange {
    fn from(rows: BTreeMap<String, Vec<RowChange>>) -> Self {
        Self {
            tables: rows.keys().cloned().collect(),
            rows,
        }
    }
}
