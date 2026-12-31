//! Drive one ordinary resolver with a borrowed transaction. Request data
//! must be 'static, so only the plan and its result cross the resolver boundary.

use std::sync::Mutex;

use async_graphql::{parser::types::OperationType, Value};
use tokio::sync::oneshot;

use super::request::{bad_request, single_root_field, Mode, Prepared};
use super::*;
use crate::graphql::compile::{QueryPlan, SqlPlan};
use crate::graphql::execute::{apply_statement_timeout, fetch_values, ExecuteError};
use crate::graphql::schema::client_error;

/// A transaction borrowed for [`GraphqlEngine::execute_in_transaction`].
/// Pass `&mut tx` directly. The engine cannot take ownership or finish it.
pub enum GraphqlTransaction<'a, 'c> {
    #[cfg(feature = "postgres")]
    Postgres(&'a mut sqlx::Transaction<'c, sqlx::Postgres>),
    #[cfg(feature = "sqlite")]
    Sqlite(&'a mut sqlx::Transaction<'c, sqlx::Sqlite>),
}

#[cfg(feature = "postgres")]
impl<'a, 'c> From<&'a mut sqlx::Transaction<'c, sqlx::Postgres>> for GraphqlTransaction<'a, 'c> {
    fn from(tx: &'a mut sqlx::Transaction<'c, sqlx::Postgres>) -> Self {
        Self::Postgres(tx)
    }
}

#[cfg(feature = "sqlite")]
impl<'a, 'c> From<&'a mut sqlx::Transaction<'c, sqlx::Sqlite>> for GraphqlTransaction<'a, 'c> {
    fn from(tx: &'a mut sqlx::Transaction<'c, sqlx::Sqlite>) -> Self {
        Self::Sqlite(tx)
    }
}

impl GraphqlTransaction<'_, '_> {
    fn dialect(&self) -> SqlDialect {
        match self {
            #[cfg(feature = "postgres")]
            Self::Postgres(_) => SqlDialect::Postgres,
            #[cfg(feature = "sqlite")]
            Self::Sqlite(_) => SqlDialect::Sqlite,
        }
    }

    async fn fetch(self, plan: &SqlPlan) -> Result<Value, ExecuteError> {
        let mut fetched = match self {
            #[cfg(feature = "postgres")]
            Self::Postgres(tx) => fetch_values::<sqlx::Postgres>(tx, &[plan], true).await?,
            #[cfg(feature = "sqlite")]
            Self::Sqlite(tx) => fetch_values::<sqlx::Sqlite>(tx, &[plan], true).await?,
        };
        Ok(fetched.remove(0).0)
    }
}

/// Check the selected schema field, never its alias. External and command
/// status roots have their own resolvers that cannot use this transaction.
#[allow(
    clippy::result_large_err,
    reason = "same refusal as request preparation"
)]
pub(super) fn validate(
    inner: &EngineInner,
    privilege: &str,
    request: &mut Request,
) -> Result<(), Response> {
    if inner.protocol.is_some() {
        return Err(bad_request(
            "transactional reads require an engine without causal protocol evidence",
        ));
    }
    for (key, value) in request.extensions.iter() {
        if key != "distributed"
            || !matches!(value, Value::Object(fields) if fields.len() == 1 && fields.contains_key("client"))
        {
            return Err(bad_request(
                "transactional reads support only the distributed.client extension",
            ));
        }
    }
    let Some((OperationType::Query, name)) = single_root_field(request) else {
        return Err(bad_request("transactional reads require one query root"));
    };
    if !inner
        .role_surfaces
        .get(privilege)
        .is_some_and(|surface| surface.query_fields.iter().any(|field| field.name == name))
    {
        return Err(bad_request(
            "transactional reads require a granted relational root",
        ));
    }
    Ok(())
}

type Reply = oneshot::Sender<Result<Value, ExecuteError>>;
type Job = (Arc<SqlPlan>, Reply);

/// A single use prevents accidental fallback to the pool or a second
/// statement at a different READ COMMITTED snapshot.
pub(crate) struct TransactionRead(Mutex<Option<oneshot::Sender<Job>>>);

impl TransactionRead {
    fn channel() -> (Mode, oneshot::Receiver<Job>) {
        let (sender, job) = oneshot::channel();
        (Mode::Transaction(Self(Mutex::new(Some(sender)))), job)
    }

    pub(crate) async fn execute(&self, plan: QueryPlan) -> Result<Value, async_graphql::Error> {
        let QueryPlan::Sql(plan) = plan else {
            return Err(client_error(
                "BAD_REQUEST",
                "transactional reads require SQL",
            ));
        };
        let failed = || client_error("INTERNAL", "transactional read unavailable");
        let sender = self
            .0
            .lock()
            .map_err(|_| failed())?
            .take()
            .ok_or_else(failed)?;
        let (reply, result) = oneshot::channel();
        sender.send((plan, reply)).map_err(|_| failed())?;
        result
            .await
            .map_err(|_| failed())?
            .map_err(|error| error.client_error())
    }
}

impl GraphqlEngine {
    /// Run one relational query root in a caller-owned SQLx transaction.
    ///
    /// Supply a trusted session and a transaction on the appropriate database
    /// and schema for this engine. Only the dialect is checked. The engine
    /// never acquires a connection, changes settings or starts or ends a
    /// transaction. PostgreSQL READ COMMITTED uses the statement snapshot,
    /// including commits before the statement starts. Stronger isolation can
    /// retain an earlier snapshot. SQLite uses the transaction's own snapshot.
    ///
    /// As with [`Self::execute`], inspect `Response::errors` before committing.
    /// Protocol-enabled engines, live, delivery and non-SQL reads are refused.
    /// The engine timeout bounds waiting for SQL, without setting a server
    /// timeout. Dropping the future or timing out need not stop database work.
    /// A PostgreSQL error can abort the transaction. The caller owns recovery,
    /// including rollback after cancellation.
    pub async fn execute_in_transaction<'a, 'c: 'a>(
        &self,
        session: &Session,
        request: Request,
        tx: impl Into<GraphqlTransaction<'a, 'c>>,
    ) -> Response {
        let tx = tx.into();
        if tx.dialect() != self.inner.dialect {
            return bad_request("transaction and GraphQL engine SQL dialects differ");
        }
        let (mode, job) = TransactionRead::channel();
        let Prepared {
            schema,
            request,
            after,
        } = match self.prepare(session, request, mode) {
            Ok(prepared) => prepared,
            Err(response) => return response,
        };
        let start = std::time::Instant::now();
        let response = schema.execute(request);
        tokio::pin!(response);
        // Validation errors and skipped roots finish without sending a plan.
        // Both futures stay in this task and are dropped together on cancellation.
        let response = tokio::select! {
            response = &mut response => response,
            Ok((plan, reply)) = job => {
                let result = apply_statement_timeout(self.inner.statement_timeout, tx.fetch(&plan)).await;
                let _ = reply.send(result);
                response.await
            }
        };
        after.finish_once(response, start)
    }
}

#[cfg(all(test, feature = "postgres"))]
mod benchmark;
