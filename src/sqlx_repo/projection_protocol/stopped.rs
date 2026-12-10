//! Every stopped projection in a database, whichever service owns it: the
//! operator's view, read without building the service.

use super::*;
use crate::microsvc::{ProjectionRepairHandle, StoppedProjection};

impl<DB> SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    for<'c> &'c Pool<DB>: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    /// Every projection partition a durable failure has stopped in this
    /// database, of any service, in failure-ID order: the projector's name,
    /// the failure code and the repair handle, as
    /// [`Service::stopped_projections`](crate::microsvc::Service::stopped_projections)
    /// reports a service's own. Repairing still takes the service that owns
    /// the projector ([`Service::repair_projection`](crate::microsvc::Service::repair_projection)).
    pub async fn stopped_projections(
        &self,
    ) -> Result<Vec<StoppedProjection>, ProjectionProtocolError> {
        let rows = QueryBuilder::<DB>::new(
            "SELECT partition.topology_bytes, partition.stopped_failure_id, failure.failure_code \
             FROM projection_partitions partition \
             LEFT JOIN projection_failures failure \
             ON failure.failure_id = partition.stopped_failure_id \
             WHERE partition.stopped_failure_id IS NOT NULL \
             ORDER BY partition.stopped_failure_id",
        )
        .build()
        .fetch_all(self.pool())
        .await
        .map_err(|error| protocol_storage_error::<DB>("list stopped projections", error))?;
        rows.iter()
            .map(|row| {
                let decode =
                    |error| protocol_storage_error::<DB>("decode stopped projection", error);
                let topology: Vec<u8> = row.try_get("topology_bytes").map_err(decode)?;
                let failure_id: String = row.try_get("stopped_failure_id").map_err(decode)?;
                let failure: Option<String> = row.try_get("failure_code").map_err(decode)?;
                let failure = failure.ok_or_else(|| {
                    ProjectionProtocolError::StorageCorruption(
                        "a stopped partition names a failure that is not stored".into(),
                    )
                })?;
                Ok(StoppedProjection {
                    projection: ProjectorTopologyId::from_canonical_bytes(&topology)?
                        .name()
                        .to_owned(),
                    failure,
                    repair: ProjectionRepairHandle::for_stored_failure(failure_id).ok_or_else(
                        || {
                            ProjectionProtocolError::StorageCorruption(
                                "a stopped partition's failure ID is not one the framework mints"
                                    .into(),
                            )
                        },
                    )?,
                })
            })
            .collect()
    }
}
