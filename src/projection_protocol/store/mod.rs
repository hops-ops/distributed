//! Sealed projection commit vocabulary shared by repository adapters.
//!
//! Application projectors never construct these batches directly. A
//! framework-owned workspace validates scopes and stages row mutations, then
//! hands one closed batch to a repository. This keeps row data, dedupe,
//! revisions, observations, checkpoints, and change publication inside one
//! adapter transaction.

use std::fmt;
use std::future::Future;
use std::num::NonZeroU64;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    PartitionId, ProjectionChangeCursor, ProjectionCommitOutcome, ProjectionEpoch,
    ProjectionProtocolValidationError, ProjectionRecordScope, ProjectionScopeCodec,
    ProjectorTopologyId, RecordRevision, StreamPosition, StreamVersion,
    MAX_PROJECTION_PARTITION_BYTES, MAX_PROJECTION_POSITION, MAX_PROJECTION_RECORD_KEY_BYTES,
};
use crate::projection::ProjectionProgramId;
use crate::repository::RepositoryError;
use crate::table::{
    RowKey, RowValues, TableMutation, TableSchema, TableStoreError, TableWritePlan,
};

mod backend_helpers;
mod commit;
mod decisions;
mod error;
mod helpers;
mod identity;
mod kind_codec;
mod ownership;
mod query;
mod replay;
mod r#trait;

#[cfg(test)]
pub(crate) mod scenario_tests;
#[cfg(test)]
mod tests;

use helpers::{bounded_name, bounded_opaque, digest_hex, validate_scope};
use identity::{
    FAILURE_FINGERPRINT_DOMAIN, MAX_CAUSATION_ID_BYTES, MAX_FAILURE_CODE_BYTES,
    MAX_FAILURE_DETAIL_BYTES, MAX_FAILURE_ID_BYTES, MAX_MESSAGE_ID_BYTES,
};

pub(crate) use backend_helpers::{
    change_kind_for_mutation, checked_next, failure_matches_batch, table_model_name,
};
pub(crate) use commit::{
    ProjectionCommitBatch, ProjectionFailureBatch, SameTransactionProjectionBatch,
};
// The change read's production caller exists only with `graphql`; the
// conformance suite reads changes through it on every backend.
pub(crate) use decisions::{
    advanced_head, classify_input, commit_step, corrupt_storage, discarded_input,
    ensure_active_input, next_record, out_of_order, plan_discard, plan_repair,
    program_id_for_model, resolve_observation, sort_causation_evidence, validate_physical_row,
    DiscardPlan, StoredReceipt, OUT_OF_ORDER_INPUT,
};
#[cfg_attr(not(feature = "graphql"), allow(unused_imports))]
pub(crate) use decisions::{change_page, change_read_window};
pub use error::ProjectionProtocolError;
pub(super) use helpers::domain_separated_digest;
pub(crate) use identity::{
    InputOrder, ProjectionInputDisposition, ProjectionModelOwnership, ProjectionObservationRequest,
    ProjectionObservationTarget, ProjectionRecordExpectation, ProjectionRecordMutation,
    RecordTransition, TrustedProjectionInput, MAX_PROJECTION_EVIDENCE_BATCH_ITEMS,
    MAX_PROJECTION_QUERY_BATCH_ROWS,
};
pub use identity::{
    ProjectionChangeRetention, ProjectionGeneration, ProjectionInputFingerprint,
    ProjectionObservationKind, DEFAULT_MAX_RETAINED_PROJECTION_CHANGES,
};
pub(crate) use ownership::validate_ownership_batch;
pub use query::*;
pub use r#trait::ProjectionChangeRead;
#[cfg(test)]
pub(crate) use r#trait::ProjectionProtocolInspect;
pub(crate) use r#trait::ProjectionProtocolStore;
pub(crate) use replay::SameTransactionProjectionEvidence;

/// Every table the projection store writes that a query's causal evidence
/// (snapshot, records, observations, receipts, stream heads, failures) can
/// read. A cache that stores a response with its evidence must invalidate on
/// writes to all of them, including no-op commits.
/// `proof_tables_cover_every_projection_table` keeps this list in step with
/// the migrations.
pub const PROOF_TABLES: &[&str] = &[
    "projection_partitions",
    "projection_generations",
    "projection_stream_heads",
    "projection_input_receipts",
    "projection_table_ownership_fences",
    "projection_causal_tables",
    "projection_registered_models",
    "projection_model_ownership",
    "projection_records",
    "projection_observations",
    "projection_failures",
    "projection_changes",
];

#[cfg(test)]
mod proof_table_tests {
    use super::PROOF_TABLES;
    use std::collections::BTreeSet;

    /// The `projection_*` tables the migrations of `dialect` leave, applied
    /// in version order: created, dropped and renamed.
    fn created_projection_tables(dialect: &str) -> BTreeSet<String> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("migrations")
            .join(dialect);
        let mut paths = std::fs::read_dir(&dir)
            .expect("migrations directory")
            .map(|entry| entry.expect("migration").path())
            .collect::<Vec<_>>();
        paths.sort();
        let name_after = |sql: &str, keyword: &str| -> String {
            sql[keyword.len()..]
                .trim_start()
                .trim_start_matches("IF NOT EXISTS")
                .trim_start_matches("IF EXISTS")
                .trim_start()
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        let mut tables = BTreeSet::new();
        for path in paths {
            // Comments may hold `;`, so drop them before splitting.
            let sql = std::fs::read_to_string(path)
                .expect("migration")
                .lines()
                .filter(|line| !line.trim_start().starts_with("--"))
                .collect::<Vec<_>>()
                .join("\n");
            for statement in sql.split(';') {
                let statement = statement.trim();
                if statement.starts_with("CREATE TABLE") {
                    tables.insert(name_after(statement, "CREATE TABLE"));
                } else if statement.starts_with("DROP TABLE") {
                    tables.remove(&name_after(statement, "DROP TABLE"));
                } else if let Some(rename) = statement
                    .strip_prefix("ALTER TABLE")
                    .filter(|rest| rest.contains(" RENAME TO "))
                {
                    let (from, to) = rename.split_once(" RENAME TO ").expect("checked above");
                    tables.remove(from.trim());
                    tables.insert(to.trim().to_owned());
                }
            }
        }
        tables.retain(|table| table.starts_with("projection_"));
        tables
    }

    #[test]
    fn proof_tables_cover_every_projection_table() {
        let listed: BTreeSet<String> = PROOF_TABLES
            .iter()
            .map(|table| (*table).to_owned())
            .collect();
        assert_eq!(listed.len(), PROOF_TABLES.len());
        for dialect in ["postgres", "sqlite"] {
            assert_eq!(
                created_projection_tables(dialect),
                listed,
                "{dialect}: every projection_* table must be in PROOF_TABLES"
            );
        }
    }
}
