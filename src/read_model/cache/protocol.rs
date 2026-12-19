//! Forward [`ProjectionProtocolStore`] through [`CachedReadModelStore`] and
//! invalidate after a successful modeled or causal projection commit.

#![expect(
    clippy::manual_async_fn,
    reason = "async trait impls return impl Future + Send to preserve public Send bounds"
)]

use std::collections::HashSet;
use std::future::Future;

use super::CachedReadModelStore;
use crate::projection::rebuild::{RebuildContext, SnapshotProjectionRebuildPlan};
use crate::projection_protocol::{
    PartitionId, ProjectionCausationEvidenceBatch, ProjectionCausationEvidenceRequest,
    ProjectionCommitBatch, ProjectionCommitOutcome, ProjectionCommitResult,
    ProjectionExecutionSnapshotBatch, ProjectionExecutionSnapshotBatchRequest, ProjectionFailure,
    ProjectionFailureBatch, ProjectionFailureLocation, ProjectionInputDisposition,
    ProjectionModelOwnership, ProjectionPartitionRuntimeState, ProjectionProtocolError,
    ProjectionProtocolStore, ProjectionQuerySnapshot, ProjectionQuerySnapshotRequest,
    ProjectionRecordMetadata, ProjectorTopologyId, StoppedProjectionFailure,
    TrustedProjectionInput,
};

#[expect(
    private_bounds,
    reason = "ProjectionProtocolStore is crate-private; invalidation after commit is an internal helper"
)]
impl<S> CachedReadModelStore<S>
where
    S: ProjectionProtocolStore,
{
    fn invalidate_applied_tables(&self, tables: HashSet<String>) {
        self.cache.invalidate_tables(tables);
    }
}

fn mutation_tables(batch: &ProjectionCommitBatch) -> HashSet<String> {
    batch
        .mutations
        .iter()
        .map(|mutation| mutation.mutation.table_name().to_string())
        .collect()
}

fn rebuild_tables(plan: &SnapshotProjectionRebuildPlan) -> HashSet<String> {
    plan.context
        .compiled
        .ownership()
        .iter()
        .map(|ownership| ownership.table.clone())
        .collect()
}

impl<S> ProjectionProtocolStore for CachedReadModelStore<S>
where
    S: ProjectionProtocolStore,
{
    fn projection_rebuild_records<'a>(
        &'a self,
        context: &'a RebuildContext,
    ) -> impl Future<Output = Result<Vec<ProjectionRecordMetadata>, ProjectionProtocolError>> + Send + 'a
    {
        self.inner.projection_rebuild_records(context)
    }

    fn commit_projection_rebuild(
        &self,
        plan: SnapshotProjectionRebuildPlan,
    ) -> impl Future<Output = Result<usize, ProjectionProtocolError>> + Send + '_ {
        async move {
            let tables = rebuild_tables(&plan);
            let written = self.inner.commit_projection_rebuild(plan).await?;
            self.invalidate_applied_tables(tables);
            Ok(written)
        }
    }

    fn register_projection_models<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        ownership: &'a [ProjectionModelOwnership],
    ) -> impl Future<Output = Result<(), ProjectionProtocolError>> + Send + 'a {
        self.inner.register_projection_models(topology, ownership)
    }

    fn commit_projection(
        &self,
        batch: ProjectionCommitBatch,
    ) -> impl Future<Output = Result<ProjectionCommitResult, ProjectionProtocolError>> + Send + '_
    {
        async move {
            let tables = mutation_tables(&batch);
            let result = self.inner.commit_projection(batch).await?;
            if result.outcome == ProjectionCommitOutcome::Applied {
                self.invalidate_applied_tables(tables);
            }
            Ok(result)
        }
    }

    fn record_projection_failure(
        &self,
        batch: ProjectionFailureBatch,
    ) -> impl Future<Output = Result<ProjectionFailure, ProjectionProtocolError>> + Send + '_ {
        self.inner.record_projection_failure(batch)
    }

    fn projection_input_disposition<'a>(
        &'a self,
        input: &'a TrustedProjectionInput,
    ) -> impl Future<Output = Result<ProjectionInputDisposition, ProjectionProtocolError>> + Send + 'a
    {
        self.inner.projection_input_disposition(input)
    }

    fn projection_query_snapshot<'a>(
        &'a self,
        request: &'a ProjectionQuerySnapshotRequest,
    ) -> impl Future<Output = Result<ProjectionQuerySnapshot, ProjectionProtocolError>> + Send + 'a
    {
        self.inner.projection_query_snapshot(request)
    }

    fn projection_execution_snapshot_batch<'a>(
        &'a self,
        request: &'a ProjectionExecutionSnapshotBatchRequest,
    ) -> impl Future<Output = Result<ProjectionExecutionSnapshotBatch, ProjectionProtocolError>>
           + Send
           + 'a {
        self.inner.projection_execution_snapshot_batch(request)
    }

    fn projection_causation_evidence<'a>(
        &'a self,
        request: &'a ProjectionCausationEvidenceRequest,
    ) -> impl Future<Output = Result<ProjectionCausationEvidenceBatch, ProjectionProtocolError>>
           + Send
           + 'a {
        self.inner.projection_causation_evidence(request)
    }

    fn projection_partition_runtime_state<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
    ) -> impl Future<Output = Result<Option<ProjectionPartitionRuntimeState>, ProjectionProtocolError>>
           + Send
           + 'a {
        self.inner
            .projection_partition_runtime_state(topology, partition)
    }

    fn repair_projection<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        failure_id: &'a str,
    ) -> impl Future<
        Output = Result<crate::projection_protocol::ProjectionGeneration, ProjectionProtocolError>,
    > + Send
           + 'a {
        self.inner
            .repair_projection(topology, partition, failure_id)
    }

    fn discard_projection_input<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<ProjectionFailure, ProjectionProtocolError>> + Send + 'a {
        self.inner
            .discard_projection_input(topology, partition, failure_id)
    }

    fn projection_failure<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
        partition: &'a PartitionId,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<Option<ProjectionFailure>, ProjectionProtocolError>> + Send + 'a
    {
        self.inner
            .projection_failure(topology, partition, failure_id)
    }

    fn projection_failure_location<'a>(
        &'a self,
        failure_id: &'a str,
    ) -> impl Future<Output = Result<Option<ProjectionFailureLocation>, ProjectionProtocolError>>
           + Send
           + 'a {
        self.inner.projection_failure_location(failure_id)
    }

    fn stopped_projection_failures<'a>(
        &'a self,
        topology: &'a ProjectorTopologyId,
    ) -> impl Future<Output = Result<Vec<StoppedProjectionFailure>, ProjectionProtocolError>> + Send + 'a
    {
        self.inner.stopped_projection_failures(topology)
    }
}
