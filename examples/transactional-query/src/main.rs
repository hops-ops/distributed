//! Run with DATABASE_URL set and `cargo run -p distributed-transactional-query`.
//! Pass `--manifest` to print just the role's client manifest.
use async_graphql::Request;
use distributed::graphql::{claim, col, read, GraphqlEngine, IdentityConfig, ModelPermissions};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, Executor};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("projects")]
struct Project {
    #[id("project_id")]
    project_id: String,
    owner: String,
    #[readmodel(has_many = "Task", foreign_key = "project_id")]
    tasks: Vec<Task>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("tasks")]
struct Task {
    #[id("task_id")]
    task_id: String,
    project_id: String,
    owner: String,
    title: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy(&std::env::var("DATABASE_URL")?)?;
    let own = || col("owner").eq(claim(USER_ID_KEY));
    let engine = GraphqlEngine::builder(pool.clone())
        // Required transport setting, unused here. Never serve dev headers publicly.
        .identity(IdentityConfig::dev_headers())
        .subscriptions(false)
        .service_id("projects")
        .roles(&["member"])
        .model::<Project>(
            ModelPermissions::new().grant("member", read().columns(["project_id"]).rows(own())),
        )
        .model::<Task>(
            ModelPermissions::new().grant(
                "member",
                read()
                    .columns(["task_id", "project_id", "title"])
                    .rows(own()),
            ),
        )
        .build()?;
    if std::env::args().nth(1).as_deref() == Some("--manifest") {
        println!(
            "{}",
            serde_json::to_string_pretty(&engine.client_manifest_for_role("member")?)?
        );
        return Ok(());
    }

    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
        .await?;
    // Stand in for application migrations and writes. No framework tables.
    tx.execute(
        r#"CREATE TEMP TABLE projects (project_id TEXT COLLATE "C" PRIMARY KEY,
        owner TEXT COLLATE "C" NOT NULL)"#,
    )
    .await?;
    tx.execute(
        r#"CREATE TEMP TABLE tasks (task_id TEXT COLLATE "C" PRIMARY KEY,
        project_id TEXT COLLATE "C" REFERENCES projects, owner TEXT COLLATE "C" NOT NULL,
        title TEXT COLLATE "C" NOT NULL)"#,
    )
    .await?;
    tx.execute("INSERT INTO projects VALUES ('p1','alice')")
        .await?;
    tx.execute("INSERT INTO tasks VALUES ('t1','p1','alice','Draft'), ('t2','p1','bob','Review')")
        .await?;

    // Claims from the application's authenticated principal.
    let mut session = Session::new();
    session.set(ROLE_KEY, "member");
    session.set(USER_ID_KEY, "alice");
    let request = Request::new("{ projects { project_id tasks { title } } }");
    let response = engine
        .execute_in_transaction(&session, request, &mut tx)
        .await;
    tx.rollback().await?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    assert_eq!(
        response
            .into_result()
            .map_err(|_| "query failed")?
            .data
            .into_json()?,
        serde_json::json!({"projects":[{"project_id":"p1","tasks":[{"title":"Draft"}]}]})
    );
    Ok(())
}
