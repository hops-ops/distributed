//! Idempotent search projector over domain-event occurrence ids.

use std::collections::BTreeSet;

use super::index::SearchIndex;
use super::types::SearchDocument;
use crate::error::ToolkitResult;

/// Index mutation derived from a domain event.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexOp {
    Upsert(SearchDocument),
    Delete { index: String, id: String },
}

/// Applies [`IndexOp`]s once per occurrence id.
#[derive(Debug, Clone)]
pub struct SearchProjector<I> {
    index: I,
    seen: BTreeSet<String>,
}

impl<I: SearchIndex> SearchProjector<I> {
    pub fn new(index: I) -> Self {
        Self {
            index,
            seen: BTreeSet::new(),
        }
    }

    pub fn index(&self) -> &I {
        &self.index
    }

    pub fn index_mut(&mut self) -> &mut I {
        &mut self.index
    }

    /// Apply `op` unless `occurrence_id` was already processed.
    ///
    /// Returns `true` when the index changed.
    pub fn apply(&mut self, occurrence_id: &str, op: IndexOp) -> ToolkitResult<bool> {
        if !self.seen.insert(occurrence_id.to_string()) {
            return Ok(false);
        }
        match op {
            IndexOp::Upsert(document) => self.index.upsert(document)?,
            IndexOp::Delete { index, id } => self.index.delete(&index, &id)?,
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{InMemorySearchIndex, SearchQuery};
    use std::collections::BTreeMap;

    #[test]
    fn projector_upserts_once_per_occurrence() {
        let mut projector = SearchProjector::new(InMemorySearchIndex::new());
        let document = SearchDocument {
            index: "todos".into(),
            id: "1".into(),
            text: "Write docs".into(),
            fields: BTreeMap::new(),
        };
        assert!(projector
            .apply("occ-1", IndexOp::Upsert(document.clone()))
            .unwrap());
        assert!(!projector.apply("occ-1", IndexOp::Upsert(document)).unwrap());
        let result = projector
            .index()
            .query(&SearchQuery::new("todos", "docs"))
            .unwrap();
        assert_eq!(result.total, 1);
        assert!(projector
            .apply(
                "occ-2",
                IndexOp::Delete {
                    index: "todos".into(),
                    id: "1".into()
                }
            )
            .unwrap());
        assert_eq!(
            projector
                .index()
                .query(&SearchQuery::new("todos", "docs"))
                .unwrap()
                .total,
            0
        );
    }
}
