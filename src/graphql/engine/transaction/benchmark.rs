//! Opt-in release benchmark. Keep the compile-only cut and precompiled SQL
//! reference here so neither needs a public, reusable authorization token.
use super::*;
use crate::graphql::execute::GraphqlBackend;
use crate::graphql::{claim, col};
use crate::table::{ColumnType, PrimaryKey, TableColumn};
use sqlx::{Executor, PgPool, Postgres};
use std::time::Instant;
use tokio::sync::Barrier;

const QUERY: &str = "{ projects(limit: 10) { id } }";

async fn compile(engine: &GraphqlEngine, session: &Session) -> Arc<SqlPlan> {
    let (mode, job) = TransactionRead::channel();
    let Prepared {
        schema, request, ..
    } = engine.prepare(session, Request::new(QUERY), mode).unwrap();
    tokio::select! {
        response = schema.execute(request) => panic!("no SQL plan: {response:?}"),
        job = job => job.unwrap().0,
    }
}

fn engine(pool: PgPool) -> GraphqlEngine {
    let schema = TableSchema {
        model_name: "Project".into(),
        table_name: "projects".into(),
        columns: vec![
            TableColumn {
                primary_key: true,
                ..TableColumn::new("id", "id", ColumnType::Text)
            },
            TableColumn::new("owner", "owner", ColumnType::Text),
        ],
        primary_key: PrimaryKey::new(["id"]),
        version_column: None,
        indexes: vec![],
        relationships: vec![],
        kind: TableKind::ReadModel,
    };
    let mut builder = GraphqlEngine::from_schema_catalog(
        &ReadModelCatalog::new("benchmark").table_schema(schema),
        pool,
    )
    .unwrap()
    .identity(IdentityConfig::dev_headers());
    builder
        .permissions
        .entry("reader".into())
        .or_default()
        .insert(
            "Project".into(),
            read()
                .columns(["id"])
                .rows(col("owner").eq(claim(USER_ID_KEY))),
        );
    builder.build().unwrap()
}

#[derive(Debug, Clone, Copy)]
enum Path {
    Compile,
    Sql,
    Borrowed,
    Managed,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "release benchmark, requires DATABASE_URL"]
async fn transaction_latency() {
    let url = std::env::var("DATABASE_URL").unwrap();
    let mut user = Session::new();
    user.set(ROLE_KEY, "reader");
    user.set(USER_ID_KEY, "alice");
    for workers in [1, 8] {
        let options = sqlx::postgres::PgPoolOptions::new()
            .max_connections(workers)
            .min_connections(workers)
            .after_connect(|conn, _| {
                Box::pin(async move {
                    conn.execute("CREATE TEMP TABLE projects (id TEXT PRIMARY KEY, owner TEXT)")
                        .await?;
                    conn.execute(
                        "INSERT INTO projects SELECT i::text, 'alice' FROM generate_series(1,100) i"
                    ).await?;
                    Ok(())
                })
            });
        let pool = common::postgres::connect(options, url.parse().unwrap())
            .await
            .unwrap();
        let engine = Arc::new(engine(pool.clone()));
        let plan = compile(&engine, &user).await;
        for path in [Path::Compile, Path::Sql, Path::Borrowed, Path::Managed] {
            let ready = Arc::new(Barrier::new(workers as usize));
            let mut tasks = tokio::task::JoinSet::new();
            for _ in 0..workers {
                let (engine, plan, pool, user) =
                    (engine.clone(), plan.clone(), pool.clone(), user.clone());
                let ready = ready.clone();
                tasks.spawn(async move {
                    let mut tx = match path {
                        Path::Borrowed | Path::Sql => Some(pool.begin().await.unwrap()),
                        _ => None,
                    };
                    let mut samples = Vec::with_capacity(500);
                    let mut first = Instant::now();
                    for iteration in 0..520 {
                        if iteration == 20 {
                            ready.wait().await;
                            first = Instant::now();
                        }
                        let start = Instant::now();
                        match path {
                            Path::Compile => {
                                std::hint::black_box(compile(&engine, &user).await);
                            }
                            Path::Sql => {
                                // Exact same statement and binds, through SQLx, including JSON decode.
                                let json = Postgres::fetch(tx.as_mut().unwrap(), &[&plan], true)
                                    .await
                                    .unwrap();
                                assert_eq!(json[0].as_array().unwrap().len(), 10);
                            }
                            Path::Borrowed | Path::Managed => {
                                let request = Request::new(QUERY);
                                let response = match &mut tx {
                                    Some(tx) => {
                                        engine.execute_in_transaction(&user, request, tx).await
                                    }
                                    None => engine.execute(&user, request).await,
                                };
                                assert!(response.is_ok(), "{:?}", response.errors);
                            }
                        }
                        if iteration >= 20 {
                            samples.push(start.elapsed());
                        }
                    }
                    (first, Instant::now(), samples)
                });
            }
            let (mut start, mut end, mut samples) = tasks.join_next().await.unwrap().unwrap();
            while let Some(result) = tasks.join_next().await {
                let (first, finished, times) = result.unwrap();
                start = start.min(first);
                end = end.max(finished);
                samples.extend(times);
            }
            samples.sort_unstable();
            let us = |p: usize| samples[samples.len() * p / 100].as_micros();
            println!(
                "{path:?} workers={workers} pool={} p50/p95/p99={}/{}/{} us throughput={:.0}/s",
                pool.size(),
                us(50),
                us(95),
                us(99),
                samples.len() as f64 / (end - start).as_secs_f64()
            );
        }
        pool.close().await;
    }
}
