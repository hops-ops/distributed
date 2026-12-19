use super::{
    ProjectionChangeKind, ProjectionFailure, ProjectionFailureBatch, ProjectionProtocolError,
    RecordTransition,
};
use crate::projection_protocol::MAX_PROJECTION_POSITION;
use crate::table::TableMutation;

pub(crate) fn checked_next(
    value: u64,
    domain: &'static str,
) -> Result<u64, ProjectionProtocolError> {
    if value >= MAX_PROJECTION_POSITION {
        return Err(ProjectionProtocolError::PositionOverflow { domain });
    }
    Ok(value + 1)
}

pub(crate) fn table_model_name(mutation: &TableMutation) -> &str {
    match mutation {
        TableMutation::UpsertRow(mutation) => &mutation.schema.model_name,
        TableMutation::PatchRow(mutation) => &mutation.schema.model_name,
        TableMutation::DeleteRow(mutation) => &mutation.schema.model_name,
    }
}

pub(crate) fn change_kind_for_mutation(kind: RecordTransition) -> ProjectionChangeKind {
    match kind {
        RecordTransition::Upsert => ProjectionChangeKind::RecordUpsert,
        RecordTransition::Delete => ProjectionChangeKind::RecordDelete,
        RecordTransition::Recreate => ProjectionChangeKind::RecordRecreate,
    }
}

pub(crate) fn failure_matches_batch(
    failure: &ProjectionFailure,
    batch: &ProjectionFailureBatch,
) -> bool {
    failure.failure_id == batch.failure_id
        && failure.topology == batch.input.topology
        && failure.partition == batch.input.partition
        && failure.version == batch.input.version
        && failure.input_fingerprint == batch.input.fingerprint
        && failure.message_id == batch.input.message_id
        && failure.causation_id == batch.input.causation_id
        && failure.generation == batch.input.generation
        && failure.failure_code == batch.failure_code
        && failure.failure_bytes == batch.failure_bytes
        && failure.failure_digest == batch.failure_digest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection_protocol::{
        PartitionId, ProjectionChangeCursor, ProjectionEpoch, ProjectionGeneration,
        ProjectionInputFingerprint, ProjectorTopologyId, TrustedProjectionInput,
    };

    fn topology() -> ProjectorTopologyId {
        ProjectorTopologyId::new(1, "todos", [7; 32]).unwrap()
    }

    fn partition() -> PartitionId {
        PartitionId::new(b"tenant:a".to_vec()).unwrap()
    }

    fn failure_batch() -> ProjectionFailureBatch {
        let input = TrustedProjectionInput::mint(
            topology(),
            partition(),
            None,
            ProjectionInputFingerprint::of_input(b"input-1", "cause-1"),
            "message-1",
            "cause-1",
            ProjectionGeneration::initial(),
        )
        .unwrap();
        ProjectionFailureBatch::new(input, "failure-1", "decode_error", b"bad payload".to_vec())
            .unwrap()
    }

    #[test]
    fn failure_matches_batch_compares_the_whole_input_identity() {
        let batch = failure_batch();
        let mut failure = ProjectionFailure {
            failure_id: batch.failure_id.clone(),
            topology: topology(),
            partition: partition(),
            version: None,
            input_fingerprint: ProjectionInputFingerprint::of_input(b"input-2", "cause-1"),
            message_id: batch.input.message_id.clone(),
            causation_id: batch.input.causation_id.clone(),
            generation: batch.input.generation,
            failure_code: batch.failure_code.clone(),
            failure_bytes: batch.failure_bytes.clone(),
            failure_digest: batch.failure_digest,
            change: ProjectionChangeCursor::new(
                topology(),
                partition(),
                ProjectionEpoch::new("changes-v1").unwrap(),
                1,
            )
            .unwrap(),
            input_message: None,
        };

        assert!(!failure_matches_batch(&failure, &batch));

        failure.input_fingerprint = batch.input.fingerprint;
        assert!(failure_matches_batch(&failure, &batch));
    }
}
