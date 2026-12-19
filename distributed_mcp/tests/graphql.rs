#![cfg(feature = "graphql")]

use std::sync::Arc;

use distributed::graphql::{
    claim, col, read, AuthorizedReadModel, GraphqlEngine, ModelPermissions,
};
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::read_model::ReadModel;
use distributed::table::ReadModelCatalog;
use distributed::SqliteRepository;
use distributed_mcp::{FrameworkPrincipal, McpServer, QueryTool, StaticAuthenticator};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(primary_key = ["todo_id"])]
struct Todos {
    #[readmodel(id)]
    todo_id: String,
    owner_id: String,
    title: String,
}

impl AuthorizedReadModel for Todos {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant(
            "user",
            read()
                .all_columns()
                .rows(col("owner_id").eq(claim("x-user-id"))),
        )
    }
}

fn alice_session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "alice");
    session.set(ROLE_KEY, "user");
    session.set("x-org-id", "org-1");
    session
}

#[tokio::test]
async fn mcp_graphql_query_matches_engine_row_filter() {
    let repository = SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    let catalog = ReadModelCatalog::new("todos").read_model::<Todos>();
    repository
        .bootstrap_table_schema_for_dev(&catalog.table_registry().unwrap())
        .await
        .unwrap();
    sqlx::query("INSERT INTO todos (todo_id, owner_id, title) VALUES ('t1', 'alice', 'mine'), ('t2', 'bob', 'theirs')")
        .execute(repository.pool())
        .await
        .unwrap();

    let engine = Arc::new(
        GraphqlEngine::builder(&repository)
            .identity(distributed::graphql::IdentityConfig::dev_headers())
            .roles(&["user"])
            .model::<Todos>(Todos::permissions())
            .build()
            .unwrap(),
    );
    let query = "{ todos { todo_id owner_id title } }";
    let graphql = engine
        .execute(&alice_session(), async_graphql::Request::new(query))
        .await;
    assert!(graphql.errors.is_empty(), "{:?}", graphql.errors);
    let graphql_data = serde_json::to_value(&graphql.data).unwrap();

    let principal = FrameworkPrincipal::new(
        alice_session(),
        distributed::command_dispatch::VerifiedPrincipal::internal("alice").unwrap(),
        ["todos:read"],
    )
    .unwrap();
    let server = McpServer::builder("todos")
        .authenticator(StaticAuthenticator::new(principal.clone()))
        .query(
            QueryTool::new("list_todos", distributed_mcp::graphql_query(engine, query))
                .require(["user"]),
        )
        .build()
        .unwrap();
    let response = server
        .handle_message(
            std::sync::Arc::new(principal.clone()),
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": { "name": "list_todos", "arguments": {} }
            }),
        )
        .await
        .unwrap();
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    let mcp_data: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(mcp_data, graphql_data);
    let rows = mcp_data["todos"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["todo_id"], "t1");
}
