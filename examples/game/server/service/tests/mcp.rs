//! Narrow MCP read on the Mob Pit service: the catalog exposes the caller's
//! XP rank and keeps administrative operations unavailable.

use std::sync::Arc;

use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::SqliteRepository;
use distributed_leaderboard::{
    Board, InMemoryLeaderboard, LeaderboardStore, ScorePolicy, ScoreSubmission,
};
use distributed_mcp::{FrameworkPrincipal, McpServer};
use mobpit_service::{build_engine, mcp, read_model_catalog, BearerIdentity};
use serde_json::{json, Value};

fn session(user: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, user);
    session.set(ROLE_KEY, "user");
    session
}

fn principal(user: &str) -> Arc<FrameworkPrincipal> {
    Arc::new(
        FrameworkPrincipal::new(
            session(user),
            distributed::command_dispatch::VerifiedPrincipal::test_oidc(
                "https://mobpit.test",
                user,
                &["mobpit"],
            ),
            std::iter::empty::<String>(),
        )
        .expect("principal"),
    )
}

async fn rpc(server: &McpServer, user: &str, body: Value) -> Value {
    server
        .handle_message(principal(user), body)
        .await
        .expect("response")
}

#[tokio::test]
async fn mobpit_mcp_opts_in_my_rank_and_hides_admin_operations() {
    let repo = SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .expect("repo");
    repo.bootstrap_table_schema_for_dev(&read_model_catalog().table_registry().unwrap())
        .await
        .expect("schema");
    let boards = Arc::new(InMemoryLeaderboard::new());
    let board = Board::high_first(mobpit_crawler::XP_BOARD).expect("board");
    boards
        .submit(
            &board,
            &ScoreSubmission::new("alice", 12.0, ScorePolicy::Replace),
        )
        .await
        .expect("alice score");
    boards
        .submit(
            &board,
            &ScoreSubmission::new("bob", 4.0, ScorePolicy::Replace),
        )
        .await
        .expect("bob score");

    let engine = Arc::new(
        build_engine(
            &repo,
            boards,
            &BearerIdentity {
                issuer: "https://mobpit.test".into(),
                audience: "mobpit".into(),
                jwks: None,
            },
            [7; 32],
        )
        .expect("engine"),
    );
    let server = mcp::build_mcp_server(engine, &["http://localhost:5173".into()]).expect("mcp");

    let listed = rpc(
        &server,
        "alice",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
    )
    .await;
    let names = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert_eq!(names, vec![mcp::MY_XP_RANK_TOOL.to_string()]);

    let alice = rpc(
        &server,
        "alice",
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": { "name": mcp::MY_XP_RANK_TOOL, "arguments": {} }
        }),
    )
    .await;
    assert_eq!(alice["result"]["isError"], false, "{alice}");
    assert_eq!(
        alice["result"]["structuredContent"]["xpMyRank"]["member"],
        "alice"
    );

    let bob = rpc(
        &server,
        "bob",
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": mcp::MY_XP_RANK_TOOL, "arguments": {} }
        }),
    )
    .await;
    assert_eq!(
        bob["result"]["structuredContent"]["xpMyRank"]["member"],
        "bob"
    );

    let admin = rpc(
        &server,
        "alice",
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "mobpit_rollout", "arguments": {} }
        }),
    )
    .await;
    assert_eq!(admin["error"]["code"], -32004, "{admin}");
}
