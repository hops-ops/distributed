//! Read-model change notification seam (always compiled).
//!
//! The emitting side lives in `sqlx_repo` (broadcast + Postgres NOTIFY) and must
//! not depend on the `graphql` feature. Subscriptions consume
//! [`ReadModelChange`] via `SqlxRepository::read_model_changes()` or
//! `GraphqlEngineBuilder::change_stream`.

use std::collections::{BTreeMap, BTreeSet};

use crate::table::{RowKey, RowValues};

/// What a successful read-model commit changed.
///
/// An empty change means "anything may have changed": the signal a lagging
/// receiver stands in for the changes it missed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadModelChange {
    /// Every table the commit wrote.
    pub tables: BTreeSet<String>,
    /// The rows written, by table: all of them, for each table present. A
    /// table named only in `tables` may have changed anywhere (the change
    /// came from another process, or from a rebuild).
    pub rows: BTreeMap<String, Vec<RowChange>>,
}

/// One row a commit wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct RowChange {
    pub key: RowKey,
    /// The row's columns after the commit, or `None` when the row is gone. A
    /// column that is left out has a value the writer does not know.
    pub row: Option<RowValues>,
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
}
