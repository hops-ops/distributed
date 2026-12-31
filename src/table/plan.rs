//! Write plans: the deterministic mutation batches table stores apply.

use super::{TableMutation, TableStoreError};

/// Deterministic unit-of-work output for relational table-store adapters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableWritePlan {
    pub mutations: Vec<TableMutation>,
}

impl TableWritePlan {
    pub fn new(mutations: Vec<TableMutation>) -> Self {
        Self { mutations }
    }

    pub fn is_empty(&self) -> bool {
        self.mutations.is_empty()
    }

    /// Validate every mutation against its schema, and make every value the
    /// variant its column stores.
    pub fn conform(&mut self) -> Result<(), TableStoreError> {
        self.mutations
            .iter_mut()
            .try_for_each(TableMutation::conform)
    }
}
