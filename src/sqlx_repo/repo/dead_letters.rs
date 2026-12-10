//! [`DeadLetterStore`] over the `dead_letters` table, beside the outbox.

use super::*;
use crate::dead_letters::{
    DeadLetter, DeadLetterRecord, DeadLetterStatus, DeadLetterStore, RedriveOutcome, RedriveRequest,
};
use crate::repository::sql::dead_letters as sql;

impl<DB> DeadLetterStore for SqlxOutboxStore<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Vec<u8>: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'q> &'q [u8]: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    fn record_dead_letter<'a>(
        &'a self,
        id: &'a str,
        dead: &'a DeadLetter,
    ) -> impl Future<Output = Result<bool, RepositoryError>> + Send + 'a {
        async move {
            let mut connection = self.acquire().await?;
            sql::record(
                &mut ConnectionExecutor::<DB>(&mut connection),
                id,
                dead,
                crate::time::now(),
            )
            .await
        }
    }

    fn dead_letters(
        &self,
        status: Option<DeadLetterStatus>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<DeadLetterRecord>, RepositoryError>> + Send + '_ {
        async move {
            let mut connection = self.acquire().await?;
            sql::list(
                &mut ConnectionExecutor::<DB>(&mut connection),
                status,
                limit,
            )
            .await
        }
    }

    fn dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<Option<DeadLetterRecord>, RepositoryError>> + Send + 'a {
        async move {
            let mut connection = self.acquire().await?;
            sql::get(&mut ConnectionExecutor::<DB>(&mut connection), id).await
        }
    }

    fn request_redrive<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<RedriveRequest, RepositoryError>> + Send + 'a {
        async move {
            let mut connection = self.acquire().await?;
            sql::request_redrive(
                &mut ConnectionExecutor::<DB>(&mut connection),
                id,
                crate::time::now(),
            )
            .await
        }
    }

    fn prune_dead_letters(
        &self,
        settled_before: std::time::SystemTime,
    ) -> impl Future<Output = Result<u64, RepositoryError>> + Send + '_ {
        async move {
            let mut connection = self.acquire().await?;
            sql::prune(
                &mut ConnectionExecutor::<DB>(&mut connection),
                settled_before,
            )
            .await
        }
    }

    fn claim_redrive<'a>(
        &'a self,
        consumer: &'a str,
        worker: &'a str,
        lease: std::time::Duration,
    ) -> impl Future<Output = Result<Option<DeadLetterRecord>, RepositoryError>> + Send + 'a {
        async move {
            let mut connection = self.acquire().await?;
            sql::claim(
                &mut ConnectionExecutor::<DB>(&mut connection),
                consumer,
                worker,
                lease,
                crate::time::now(),
            )
            .await
        }
    }

    fn settle_redrive<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a RedriveOutcome,
    ) -> impl Future<Output = Result<bool, RepositoryError>> + Send + 'a {
        async move {
            let mut connection = self.acquire().await?;
            sql::settle(
                &mut ConnectionExecutor::<DB>(&mut connection),
                id,
                worker,
                outcome,
                crate::time::now(),
            )
            .await
        }
    }

    fn discard_dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move {
            let mut connection = self.acquire().await?;
            sql::discard(
                &mut ConnectionExecutor::<DB>(&mut connection),
                id,
                crate::time::now(),
            )
            .await
        }
    }
}

impl<DB: SqlxRepoBackend> SqlxOutboxStore<DB> {
    async fn acquire(&self) -> Result<sqlx::pool::PoolConnection<DB>, RepositoryError> {
        self.pool.acquire().await.map_err(|error| {
            repository_storage_error::<DB>("acquire dead letter connection", error)
        })
    }
}
