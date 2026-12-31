use super::*;

impl<DB> ReadModelWritePlanStore for SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    fn commit_write_plan(
        &self,
        mut plan: TableWritePlan,
    ) -> impl Future<Output = Result<(), TableStoreError>> + Send + '_ {
        async move {
            let tables: std::collections::BTreeSet<String> = plan
                .mutations
                .iter()
                .map(|m| m.table_name().to_string())
                .collect();
            plan.conform()?;
            // The ownership fences are read before the rows are written.
            let mut tx = self
                .pool
                .begin_with(DB::BEGIN_READ_THEN_WRITE)
                .await
                .map_err(|err| {
                    crate::sqlx_repo::read_model_storage_error(
                        DB::BACKEND,
                        "begin transaction",
                        err,
                    )
                })?;
            reject_causal_table_writes_in_tx(&mut tx, &tables).await?;
            let rows = apply_read_model_write_plan_in_tx(&mut tx, plan).await?;
            let recorded = Self::record_change(&mut tx, rows.into())
                .await
                .map_err(|err| {
                    crate::sqlx_repo::read_model_storage_error(
                        DB::BACKEND,
                        "record read-model change",
                        err,
                    )
                })?;
            self.commit_and_publish(tx, recorded).await.map_err(|err| {
                crate::sqlx_repo::read_model_storage_error(DB::BACKEND, "commit transaction", err)
            })
        }
    }
}

impl<DB> RelationalReadModelQueryStore for SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c Pool<DB>: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    fn scan_read_model(
        &self,
        request: crate::read_model::ReadModelScanRequest,
    ) -> impl Future<Output = Result<crate::read_model::ReadModelScanPage, TableStoreError>> + Send + '_
    {
        async move {
            request.validate()?;
            {
                let registry = self.read_model_schemas.read().map_err(|_| {
                    TableStoreError::Storage("schema registry lock poisoned".into())
                })?;
                if registry
                    .schema_for_model(&request.schema.model_name)
                    .is_some_and(|s| s != &request.schema)
                {
                    return Err(TableStoreError::Metadata(
                        "scan schema differs from registered model".into(),
                    ));
                }
            }
            crate::sqlx_repo::read_model::scan_read_model(&self.pool, request).await
        }
    }

    fn load_graph(
        &self,
        request: ReadModelLoadRequest,
    ) -> impl Future<Output = Result<ReadModelLoadGraph, TableStoreError>> + Send + '_ {
        async move { load_read_model_graph(&self.pool, &self.read_model_schemas, request).await }
    }
}
