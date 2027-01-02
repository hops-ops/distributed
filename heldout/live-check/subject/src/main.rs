//! One process of an application on the Distributed framework, made from a
//! generated description. It uses the framework's public API only, as an
//! application would:
//!
//! - `subject origin <app.json> <database> <address> [versions]` serves GraphQL;
//! - `subject writer <app.json> <database>` only commits, as a second process
//!   of the same application;
//! - `subject gateway <app.json> <origin url> <address> [snapshots]` is a native
//!   gateway in front, which may keep the answers to queries;
//! - `subject sdl <app.json> <database>` prints each role's schema.
//!
//! The first two take commits from stdin, a JSON line each, and answer on
//! stdout. A line that starts with `$` is SQL for the database, and `?` asks for
//! the statements that this process had it execute since it was last asked (see
//! [`statements`]). Every process ends with its stdin, so none outlives the
//! checker.

mod gateway;
mod models;
mod projector;
mod statements;

use distributed::bus::InMemoryBus;
use distributed::graphql::delivery::GatewayVersionStore;
use distributed::graphql::{GraphqlEngine, GraphqlPool, IdentityConfig, OidcConfig};
use distributed::microsvc::{router, PostgresStores, Service, SqlStores, SqliteStores};
use distributed::ReadModelWritePlanStore;
use spec::{App, Commit, Reply};
use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

#[tokio::main]
async fn main() -> Result<(), Failure> {
    statements::listen();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["gateway", app, origin, address, ref rest @ ..] => {
            let app: App = serde_json::from_slice(&std::fs::read(app)?)?;
            gateway::serve(&app, origin, address, rest.contains(&"snapshots")).await
        }
        [role @ ("origin" | "writer" | "sdl"), app, database, ref rest @ ..] => {
            let app: App = serde_json::from_slice(&std::fs::read(app)?)?;
            models::declare(&app);
            if database.starts_with("postgres") {
                run(PostgresStores::connect(database).await?, &app, role, rest).await
            } else {
                run(SqliteStores::connect(database).await?, &app, role, rest).await
            }
        }
        _ => Err("usage: subject origin|writer|gateway|sdl ...".into()),
    }
}

async fn run<St: SqlStores>(
    stores: St,
    app: &App,
    role: &str,
    rest: &[&str],
) -> Result<(), Failure> {
    let catalog = models::catalog(app);
    if role == "writer" {
        // The origin made the tables; this process only learns of them.
        reply(&Reply::Ready(String::new()));
        return commits(&stores, app).await;
    }
    stores.bootstrap_read_models(&catalog).await?;
    let changes = stores.read_model_changes();
    let pool = stores.graphql_pool();
    let versions = if rest.contains(&"versions") {
        let tables = app.tables.iter().map(|table| table.name.clone());
        Some(GatewayVersionStore::install(pool.pool(), &app.name, tables).await?)
    } else {
        None
    };
    let roles: Vec<&str> = app.roles.iter().map(String::as_str).collect();
    let mut engine = GraphqlEngine::builder(pool)
        .service_id(&app.name)
        .roles(&roles)
        .identity(IdentityConfig::oidc_bearer(oidc(app)))
        .change_stream(changes);
    if let Some(key) = app.protocol_key {
        engine = engine.protocol_token_key(key);
    }
    // A database that is starved by what else its host does needs longer.
    if let Ok(seconds) = std::env::var("STATEMENT_TIMEOUT_S") {
        engine = engine.statement_timeout(Duration::from_secs(seconds.parse()?));
    }
    if let Some(versions) = versions {
        engine = engine.gateway_versions(versions);
    }
    if app.projected {
        engine = engine.client_projectors([projector::declaration(app)]);
    }
    let engine = models::expose(engine, app).build()?;
    if role == "sdl" {
        for role in roles {
            println!(
                "# {role}\n{}",
                engine.sdl_for_role(role).unwrap_or_default()
            );
        }
        return Ok(());
    }
    let service = Service::new().named(&app.name).with_graphql(engine);
    let listener = tokio::net::TcpListener::bind(rest[0]).await?;
    reply(&Reply::Ready(format!("http://{}", listener.local_addr()?)));
    tokio::select! {
        served = axum::serve(listener, router(Arc::new(service))) => Ok(served?),
        ended = commits(&stores, app) => ended,
    }
}

/// Who may sign in, and as what.
pub fn oidc(app: &App) -> OidcConfig {
    let roles: Vec<&str> = app.roles.iter().map(String::as_str).collect();
    OidcConfig::new(&app.issuer, &app.audience)
        .with_static_jwks(&app.jwks)
        .require_auth(true)
        .engine_roles(&roles)
}

/// Write each commit that stdin names.
async fn commits<St: SqlStores>(stores: &St, app: &App) -> Result<(), Failure> {
    let bus = InMemoryBus::new();
    let mut lines = BufReader::with_capacity(1 << 20, tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        if line == "?" {
            reply(&Reply::Ready(serde_json::to_string(&statements::take())?));
            continue;
        }
        if let Some(sql) = line.strip_prefix('$') {
            let done = match stores.graphql_pool().pool() {
                GraphqlPool::Sqlite(pool) => execute(pool, sql).await,
                GraphqlPool::Postgres(pool) => execute(pool, sql).await,
            };
            reply(&match done {
                Ok(()) => Reply::Committed,
                Err(error) => Reply::Refused(error.to_string()),
            });
            continue;
        }
        let commit: Commit = serde_json::from_str(&line)?;
        let committed = if app.projected {
            projector::commit(stores, app, &bus, &commit).await
        } else {
            let plan = models::plan(&commit);
            let committed = stores.read_models().commit_write_plan(plan).await;
            committed.map_err(Failure::from)
        };
        reply(&match committed {
            Ok(()) => Reply::Committed,
            Err(error) => Reply::Refused(error.to_string()),
        });
    }
    Ok(())
}

async fn execute<DB: sqlx::Database>(pool: &sqlx::Pool<DB>, sql: &str) -> Result<(), sqlx::Error>
where
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(pool)
        .await?;
    Ok(())
}

pub fn reply(reply: &Reply) {
    let mut out = std::io::stdout().lock();
    let line = serde_json::to_string(reply).expect("a reply is JSON");
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}
