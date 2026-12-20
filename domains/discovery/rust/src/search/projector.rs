//! Version-aware search projector with durable occurrence receipts.

use std::collections::{BTreeMap, BTreeSet};

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use super::index::SearchIndex;
use super::types::SearchDocument;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Index mutation derived from a domain event.
#[derive(Debug, Clone, PartialEq)]
pub enum IndexOp {
    Upsert(SearchDocument),
    Delete {
        index: String,
        id: String,
        version: u64,
    },
}

/// Public search-index receipt state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct SearchIndexReceiptState {
    pub receipt_id: String,
    pub occurrence_id: String,
    pub index: String,
    pub document_id: String,
    pub version: u64,
    pub applied: bool,
}

/// Durable receipt for one search occurrence.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "receipt_id")]
pub struct SearchIndexReceipt {
    #[serde(skip, default)]
    pub entity: Entity,
    pub receipt_id: String,
    pub occurrence_id: String,
    pub index: String,
    pub document_id: String,
    pub version: u64,
    pub applied: bool,
}

impl From<&SearchIndexReceipt> for SearchIndexReceiptState {
    fn from(receipt: &SearchIndexReceipt) -> Self {
        Self {
            receipt_id: receipt.receipt_id.clone(),
            occurrence_id: receipt.occurrence_id.clone(),
            index: receipt.index.clone(),
            document_id: receipt.document_id.clone(),
            version: receipt.version,
            applied: receipt.applied,
        }
    }
}

impl SearchIndexReceipt {
    pub fn is_created(&self) -> bool {
        !self.receipt_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "SearchIndexReceiptEvent",
    aggregate_type = "toolkit.search_index_receipt",
    domain_state = SearchIndexReceiptState,
)]
impl SearchIndexReceipt {
    pub fn mark_applied(
        &mut self,
        occurrence_id: impl Into<String>,
        index: impl Into<String>,
        document_id: impl Into<String>,
        version: u64,
    ) -> ToolkitResult<()> {
        let occurrence_id = require_nonempty(&occurrence_id.into(), "occurrence_id")?;
        if self.is_created() {
            if self.occurrence_id == occurrence_id {
                return Ok(());
            }
            return Err(ToolkitError::rejected("search receipt already exists"));
        }
        let index = require_nonempty(&index.into(), "index")?;
        let document_id = require_nonempty(&document_id.into(), "document_id")?;
        self.record_applied(
            occurrence_id.clone(),
            occurrence_id,
            index,
            document_id,
            version,
        )?;
        Ok(())
    }

    #[event("toolkit.search_index_receipt.applied", version = 1, domain)]
    fn record_applied(
        &mut self,
        receipt_id: String,
        occurrence_id: String,
        index: String,
        document_id: String,
        version: u64,
    ) {
        self.entity.set_id(&receipt_id);
        self.receipt_id = receipt_id;
        self.occurrence_id = occurrence_id;
        self.index = index;
        self.document_id = document_id;
        self.version = version;
        self.applied = true;
    }
}

/// Applies [`IndexOp`]s once per occurrence id after the index write succeeds.
#[derive(Debug, Clone)]
pub struct SearchProjector<I> {
    index: I,
    seen: BTreeSet<String>,
    versions: BTreeMap<(String, String), u64>,
}

impl<I: SearchIndex> SearchProjector<I> {
    pub fn new(index: I) -> Self {
        Self {
            index,
            seen: BTreeSet::new(),
            versions: BTreeMap::new(),
        }
    }

    pub fn restore(index: I, receipts: impl IntoIterator<Item = SearchIndexReceipt>) -> Self {
        let mut projector = Self::new(index);
        for receipt in receipts {
            if receipt.applied {
                projector.seen.insert(receipt.occurrence_id);
                projector
                    .versions
                    .entry((receipt.index, receipt.document_id))
                    .and_modify(|version| *version = (*version).max(receipt.version))
                    .or_insert(receipt.version);
            }
        }
        projector
    }

    pub fn index(&self) -> &I {
        &self.index
    }

    pub fn index_mut(&mut self) -> &mut I {
        &mut self.index
    }

    fn op_target(op: &IndexOp) -> (String, String, u64) {
        match op {
            IndexOp::Upsert(document) => (
                document.index.clone(),
                document.id.clone(),
                document.version,
            ),
            IndexOp::Delete { index, id, version } => (index.clone(), id.clone(), *version),
        }
    }

    /// Apply `op` unless `occurrence_id` was already processed.
    ///
    /// The occurrence is recorded only after the index write succeeds, so a
    /// failed write can be retried. Stale versions are acknowledged without
    /// mutating the index.
    pub fn apply(&mut self, occurrence_id: &str, op: IndexOp) -> ToolkitResult<bool> {
        if self.seen.contains(occurrence_id) {
            return Ok(false);
        }
        let (index, id, version) = Self::op_target(&op);
        let current = self
            .versions
            .get(&(index.clone(), id.clone()))
            .copied()
            .unwrap_or(0);
        if version < current {
            self.seen.insert(occurrence_id.to_string());
            return Ok(false);
        }
        match op {
            IndexOp::Upsert(document) => self.index.upsert(document)?,
            IndexOp::Delete { index, id, version } => self.index.delete_at(&index, &id, version)?,
        }
        self.versions.insert((index, id), version);
        self.seen.insert(occurrence_id.to_string());
        Ok(true)
    }

    /// Apply `op` and mark a durable receipt only after the write succeeds.
    pub fn apply_with_receipt(
        &mut self,
        receipt: &mut SearchIndexReceipt,
        occurrence_id: &str,
        op: IndexOp,
    ) -> ToolkitResult<bool> {
        let (index, id, version) = Self::op_target(&op);
        let changed = self.apply(occurrence_id, op)?;
        receipt.mark_applied(occurrence_id, index, id, version)?;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{InMemorySearchIndex, SearchQuery};
    use std::collections::BTreeMap;

    fn doc(version: u64, text: &str) -> SearchDocument {
        SearchDocument {
            index: "todos".into(),
            id: "1".into(),
            text: text.into(),
            fields: BTreeMap::new(),
            version,
        }
    }

    struct FailingIndex;

    impl SearchIndex for FailingIndex {
        fn upsert(&mut self, _document: SearchDocument) -> ToolkitResult<()> {
            Err(ToolkitError::rejected("index unavailable"))
        }
        fn delete(&mut self, _index: &str, _id: &str) -> ToolkitResult<()> {
            Err(ToolkitError::rejected("index unavailable"))
        }
        fn query(&self, _query: &SearchQuery) -> ToolkitResult<crate::search::SearchResult> {
            Err(ToolkitError::rejected("index unavailable"))
        }
    }

    #[test]
    fn projector_upserts_once_per_occurrence() {
        let mut projector = SearchProjector::new(InMemorySearchIndex::new());
        assert!(projector
            .apply("occ-1", IndexOp::Upsert(doc(1, "Write docs")))
            .unwrap());
        assert!(!projector
            .apply("occ-1", IndexOp::Upsert(doc(1, "Write docs")))
            .unwrap());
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
                    id: "1".into(),
                    version: 2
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

    #[test]
    fn failed_write_can_retry_and_late_upsert_cannot_revive_a_delete() {
        let mut failing = SearchProjector::new(FailingIndex);
        assert!(failing
            .apply("occ-fail", IndexOp::Upsert(doc(1, "Write docs")))
            .is_err());
        assert!(failing
            .apply("occ-fail", IndexOp::Upsert(doc(1, "Write docs")))
            .is_err());

        let mut projector = SearchProjector::new(InMemorySearchIndex::new());
        projector
            .apply("occ-1", IndexOp::Upsert(doc(1, "Write docs")))
            .unwrap();
        projector
            .apply(
                "occ-2",
                IndexOp::Delete {
                    index: "todos".into(),
                    id: "1".into(),
                    version: 2,
                },
            )
            .unwrap();
        assert!(!projector
            .apply("occ-late", IndexOp::Upsert(doc(1, "Write docs")))
            .unwrap());
        assert_eq!(
            projector
                .index()
                .query(&SearchQuery::new("todos", "docs"))
                .unwrap()
                .total,
            0
        );

        let mut receipt = SearchIndexReceipt::default();
        receipt.mark_applied("occ-2", "todos", "1", 2).unwrap();
        let restored = SearchProjector::restore(InMemorySearchIndex::new(), [receipt]);
        assert!(restored.seen.contains("occ-2"));
    }

    #[test]
    fn restore_keeps_the_highest_document_version() {
        let mut newer = SearchIndexReceipt::default();
        newer.mark_applied("occ-3", "todos", "1", 3).unwrap();
        let mut older = SearchIndexReceipt::default();
        older.mark_applied("occ-1", "todos", "1", 1).unwrap();
        let mut projector = SearchProjector::restore(InMemorySearchIndex::new(), [newer, older]);
        projector
            .apply("occ-seed", IndexOp::Upsert(doc(3, "current")))
            .unwrap();
        assert!(!projector
            .apply("occ-2", IndexOp::Upsert(doc(2, "stale")))
            .unwrap());
        let result = projector
            .index()
            .query(&SearchQuery::new("todos", "current"))
            .unwrap();
        assert_eq!(result.total, 1);
        assert_eq!(
            projector
                .index()
                .query(&SearchQuery::new("todos", "stale"))
                .unwrap()
                .total,
            0
        );
    }
}
