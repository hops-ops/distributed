//! Behavioral suite — GraphQL-only commands + queries, per-user isolation.
//!
//! Set `E2E_BASE_URL` to hit an external process, or leave unset to boot
//! an in-process service (SQLite memory + InMemoryBus + projector loop).

use std::sync::Arc;
use std::time::Duration;

use distributed::bus::{InMemoryBus, RunOptions};
use distributed::microsvc::serve;
use distributed::microsvc::{ServiceStores, SqlStores, SqliteStores};
use distributed::rate_limit::{
    InMemoryRateLimitStore, InMemoryRateLimiter, Quota, RateLimitPolicy, StoreRateLimiter,
};
use distributed::read_model::{CacheConfig, CachedReadModelStore, ReadModelCache};
use distributed::read_model::{ReadModelLoadRequest, RelationalReadModel};
use distributed::table::{RowKey, RowValue};
use distributed::RelationalReadModelQueryStore;
use e2e_readmodels::Todos;
use e2e_service::{
    build_graphql_engine, build_service, distributed_client_surface, read_models,
    spawn_read_model_cache_invalidation, with_cached_read_models, CLIENT_SURFACE,
};
use e2e_suite::{
    assert_http_commands_disabled, cases, graphql, graphql_for_application, graphql_raw,
    mcp_with_bearer, new_command_id, offline_bearer, offline_oidc_identity, todos_archive,
    todos_complete, todos_create, todos_force_archive, todos_purge, todos_rename, todos_reopen,
    wait_ready,
};

async fn ensure_target() -> String {
    if let Ok(url) = std::env::var("E2E_BASE_URL") {
        if !url.is_empty() {
            assert!(
                wait_ready(&url, Duration::from_secs(30)).await,
                "E2E_BASE_URL={url} not ready"
            );
            return url;
        }
    }

    offline_target().await
}

async fn offline_fixture() -> (String, SqliteStores) {
    let app = boot_offline(None).await;
    (app.base, app.raw)
}
struct OfflineApp {
    raw: SqliteStores,
    base: String,
    read_models: distributed::read_model::CachedReadModelStore<distributed::SqliteRepository>,
}

async fn offline_target() -> String {
    boot_offline(None).await.base
}

async fn boot_offline(rate_limit: Option<InMemoryRateLimiter>) -> OfflineApp {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let bind = addr.to_string();
    let base = format!("http://{bind}");

    // Always in-memory SQLite for offline suite (ignore compose DATABASE_URL=postgres).
    let stores = SqliteStores::connect("sqlite::memory:")
        .await
        .expect("stores");
    stores
        .bootstrap_read_models(read_models().catalog())
        .await
        .expect("bootstrap");
    let bus = InMemoryBus::new();
    let hub = e2e_service::broadcast_hub();
    e2e_service::spawn_broadcast_subscriber(bus.clone(), Arc::clone(&hub));

    let change_rx = stores.read_model_changes();
    let graphql_pool = stores.graphql_pool();
    let raw = stores.clone();
    let stores = with_cached_read_models(stores);
    spawn_read_model_cache_invalidation(
        stores.read_models().cache().clone(),
        stores.read_models().inner().read_model_changes(),
    );
    // Offline suite uses a synthetic signed static-JWKS bearer. Durable command
    // tests exercise the same VerifiedPrincipal fence as production.
    let mut service = build_service(&stores).with_bus(bus.clone());
    if let Some(limiter) = rate_limit {
        service = service.with_rate_limit(limiter);
    }
    let gql = build_graphql_engine(
        graphql_pool,
        &service,
        offline_oidc_identity(),
        Some(change_rx),
    )
    .expect("gql");
    let service = Arc::new(service.try_with_graphql(gql).expect("bind gql"));

    // Projector consumer (eventual consistency path — no command-side dual-write).
    let consumer_stores = stores.clone();
    let bus_c = bus.clone();
    tokio::spawn(async move {
        loop {
            let service = build_service(&consumer_stores).with_bus(bus_c.clone());
            if let Err(error) = service.run(RunOptions::until_idle()).await {
                eprintln!("offline projector loop: {error}");
                if let Ok(Some((code, detail))) = sqlx::query_as::<_, (String, Vec<u8>)>(
                    "SELECT failure_code, failure_bytes FROM projection_failures LIMIT 1",
                )
                .fetch_optional(consumer_stores.events.pool())
                .await
                {
                    eprintln!(
                        "offline projector failure {code}: {}",
                        String::from_utf8_lossy(&detail)
                    );
                }
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });

    let svc = Arc::clone(&service);
    let options = e2e_service::HostOptions {
        bind: bind.clone(),
        identity: offline_oidc_identity(),
        public_origin: base.clone(),
        ui_origin: "http://127.0.0.1:9".into(),
        delivery: Default::default(),
    };
    tokio::spawn(async move {
        let _ = e2e_service::serve(svc, &options, hub).await;
    });

    assert!(
        wait_ready(&base, Duration::from_secs(10)).await,
        "in-process todo service not ready at {base}"
    );
    OfflineApp {
        raw,
        base,
        read_models: stores.read_models().clone(),
    }
}

#[tokio::test]
#[ignore = "requires a sealed UI build, its DISTRIBUTED_CLIENT_CONTRACT, the CLI and Chromium"]
async fn production_command() {
    assert!(std::env::var_os("DISTRIBUTED_CLIENT_CONTRACT").is_some());
    let base = offline_target().await;
    let status = tokio::task::spawn_blocking(move || {
        std::process::Command::new("node")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/production-reload.mjs"
            ))
            .env("E2E_API_ORIGIN", base)
            .env("E2E_TEST_BEARER", offline_bearer("alice", "user"))
            .status()
    })
    .await
    .unwrap()
    .expect("start production reload browser test");
    assert!(status.success(), "production reload failed: {status}");
}

async fn poll_todo(base: &str, user: &str, todo_id: &str) -> Option<serde_json::Value> {
    for _ in 0..100 {
        if let Ok(v) = graphql(
            base,
            "{ todos { todo_id owner_id title status } }",
            user,
            "user",
        )
        .await
        {
            if let Some(arr) = v["data"]["todos"].as_array() {
                if let Some(row) = arr.iter().find(|r| r["todo_id"] == todo_id) {
                    return Some(row.clone());
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    None
}

fn id(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let s = SEQ.fetch_add(1, Ordering::Relaxed);
    // The process id keeps concurrent test processes apart: each restarts
    // the sequence, and the clock can repeat between them.
    format!("{prefix}-{n:x}-{:x}-{s:x}", std::process::id())
}

#[tokio::test]
async fn t0_http_command_routes_disabled() {
    let base = ensure_target().await;
    assert_http_commands_disabled(&base)
        .await
        .unwrap_or_else(|e| panic!("{}: {e}", cases::HTTP_OFF));
    eprintln!("{} ok", cases::HTTP_OFF);
}

#[tokio::test]
async fn t1a_application_surface_returns_actual_todo_upsert_and_causal_obligation() {
    let base = ensure_target().await;
    let tid = id("tapp");
    let command_id = new_command_id();
    let mutation = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{
            todo_id: "{tid}", title: "Application projection"
          }}) {{ todo_id owner_id title status }}
        }}"#
    );
    let manifest = distributed_client_surface().manifest().unwrap();
    // e2e-ui eligible roles are admin+user (canonical sorted); schema privilege
    // remains the portable user contract.
    let response = graphql_for_application(
        &base,
        &mutation,
        "alice",
        "user",
        CLIENT_SURFACE.name,
        CLIENT_SURFACE.eligible_roles,
        CLIENT_SURFACE.schema_roles,
        &manifest.schema_fingerprint,
    )
    .await
    .unwrap();
    assert!(response.get("errors").is_none(), "{response}");
    let command = &response["extensions"]["distributed"]["command"];
    assert!(
        matches!(
            command["state"].as_str(),
            Some("succeeded" | "succeeded_pending_projection")
        ),
        "{response}"
    );
    assert_eq!(command["consistency"], "eventual", "{response}");
    assert!(
        command["projection"]["delta"]["operations"]
            .as_array()
            .is_some_and(|operations| operations.iter().any(|operation| {
                operation["mutation"]["op"] == "upsert"
                    && operation["mutation"]["scope"]["model"] == "Todos"
            })),
        "application surface must preserve the actual Todo upsert: {response}"
    );
    assert_eq!(
        command["projection"]["obligations"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "application surface must derive one finite projection obligation: {response}"
    );
    assert_eq!(
        command["expects"].as_array().map(Vec::len),
        Some(1),
        "client confirmation must expose the same finite obligation: {response}"
    );
}

/// GraphQL create input has no owner_id; session principal is always the owner.
#[tokio::test]
async fn t1c_create_owner_from_session_not_input() {
    let base = ensure_target().await;
    let tid = id("towner");
    let command_id = new_command_id();
    // Extra owner_id field must not be accepted as spoof — schema rejects or ignores.
    let spoof = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{ todo_id: "{tid}", title: "owned", owner_id: "evil" }}) {{
            todo_id owner_id
          }}
        }}"#
    );
    let spoof_res = graphql(&base, &spoof, "alice", "user").await;
    match spoof_res {
        Ok(v) => {
            // If engine ignores unknown input fields, owner must still be session.
            if let Some(owner) = v["data"]["todos_create"]["owner_id"].as_str() {
                assert_eq!(
                    owner,
                    "alice",
                    "{}: owner spoofed: {v}",
                    cases::CREATE_OWNER_SESSION
                );
            } else {
                // GraphQL errors (unknown field) also acceptable
                let errs = v.get("errors").and_then(|e| e.as_array());
                assert!(
                    errs.map(|a| !a.is_empty()).unwrap_or(false),
                    "{}: expected errors or alice owner: {v}",
                    cases::CREATE_OWNER_SESSION
                );
            }
        }
        Err(e) => {
            assert!(
                e.to_lowercase().contains("error")
                    || e.contains("400")
                    || e.contains("field")
                    || e.contains("owner"),
                "{}: unexpected: {e}",
                cases::CREATE_OWNER_SESSION
            );
        }
    }

    let tid2 = id("towner2");
    let payload = todos_create(&base, &tid2, "session owner", "alice", "user")
        .await
        .expect(cases::CREATE_OWNER_SESSION);
    assert_eq!(payload["owner_id"], "alice");
    eprintln!("{} ok", cases::CREATE_OWNER_SESSION);
}

#[tokio::test]
async fn t2_owner_isolation_graphql() {
    let base = ensure_target().await;
    let alice_id = id("ta");
    let bob_id = id("tb");

    todos_create(&base, &alice_id, "Alice only", "alice", "user")
        .await
        .expect(cases::OWNER_ISOLATION);
    todos_create(&base, &bob_id, "Bob only", "bob", "user")
        .await
        .expect(cases::OWNER_ISOLATION);

    assert!(poll_todo(&base, "alice", &alice_id).await.is_some());
    assert!(poll_todo(&base, "bob", &bob_id).await.is_some());

    let v = graphql(&base, "{ todos { todo_id owner_id } }", "alice", "user")
        .await
        .expect(cases::OWNER_ISOLATION);
    let arr = v["data"]["todos"].as_array().expect("todos array");
    assert!(
        arr.iter().all(|r| r["owner_id"] == "alice"),
        "{}: alice saw foreign todos: {v}",
        cases::OWNER_ISOLATION
    );
    assert!(
        arr.iter().any(|r| r["todo_id"] == alice_id),
        "{}: missing alice todo",
        cases::OWNER_ISOLATION
    );
    assert!(
        !arr.iter().any(|r| r["todo_id"] == bob_id),
        "{}: alice saw bob's todo",
        cases::OWNER_ISOLATION
    );
    eprintln!("{} ok", cases::OWNER_ISOLATION);
}

/// Admin role: same `todos` query has no owner filter — sees alice + bob rows.
#[tokio::test]
async fn t2b_admin_sees_all_owners() {
    let base = ensure_target().await;
    let alice_id = id("taa");
    let bob_id = id("tbb");

    todos_create(&base, &alice_id, "Alice note", "alice", "user")
        .await
        .expect(cases::ADMIN_SEES_ALL);
    todos_create(&base, &bob_id, "Bob note", "bob", "user")
        .await
        .expect(cases::ADMIN_SEES_ALL);

    assert!(poll_todo(&base, "alice", &alice_id).await.is_some());
    assert!(poll_todo(&base, "bob", &bob_id).await.is_some());

    let v = graphql(
        &base,
        "{ todos { todo_id owner_id title } }",
        "admin-user",
        "admin",
    )
    .await
    .expect(cases::ADMIN_SEES_ALL);
    let arr = v["data"]["todos"].as_array().expect("todos array");
    let owners: Vec<&str> = arr.iter().filter_map(|r| r["owner_id"].as_str()).collect();
    assert!(
        arr.iter().any(|r| r["todo_id"] == alice_id),
        "{}: admin missing alice todo: {v}",
        cases::ADMIN_SEES_ALL
    );
    assert!(
        arr.iter().any(|r| r["todo_id"] == bob_id),
        "{}: admin missing bob todo: {v}",
        cases::ADMIN_SEES_ALL
    );
    assert!(
        owners.contains(&"alice") && owners.contains(&"bob"),
        "{}: admin should see multiple owners, got {owners:?}",
        cases::ADMIN_SEES_ALL
    );
    eprintln!("{} ok alice={alice_id} bob={bob_id}", cases::ADMIN_SEES_ALL);
}

/// Admin-only mutation: force-archive another user's todo; user role cannot call it.
#[tokio::test]
async fn t2c_admin_force_archive() {
    let base = ensure_target().await;
    let tid = id("tfa");

    todos_create(&base, &tid, "Alice will be forced", "alice", "user")
        .await
        .expect(cases::ADMIN_FORCE_ARCHIVE);
    assert!(poll_todo(&base, "alice", &tid).await.is_some());

    // User role must not force-archive (field absent / rejected).
    let user_attempt = todos_force_archive(&base, &tid, "alice", "user").await;
    assert!(
        user_attempt.is_err(),
        "{}: user role must not force-archive (got ok: {user_attempt:?})",
        cases::ADMIN_FORCE_ARCHIVE
    );
    // Denied call must not archive the row.
    let after_deny = poll_todo(&base, "alice", &tid)
        .await
        .expect("todo exists after denied force-archive");
    assert_ne!(
        after_deny["status"],
        "archived",
        "{}: user force-archive must not change status",
        cases::ADMIN_FORCE_ARCHIVE
    );

    let payload = todos_force_archive(&base, &tid, "admin-user", "admin")
        .await
        .unwrap_or_else(|e| panic!("{}: {e}", cases::ADMIN_FORCE_ARCHIVE));
    assert_eq!(payload["todo_id"], tid);
    assert_eq!(payload["owner_id"], "alice");
    assert_eq!(payload["status"], "archived");
    assert_eq!(payload["archived_by"], "admin-user");

    let mut ok = false;
    for _ in 0..100 {
        if let Some(row) = poll_todo(&base, "alice", &tid).await {
            if row["status"] == "archived" {
                ok = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(
        ok,
        "{}: projected status not archived after admin force",
        cases::ADMIN_FORCE_ARCHIVE
    );
    eprintln!("{} ok {tid}", cases::ADMIN_FORCE_ARCHIVE);
}

/// Role SDL: force-archive only on admin schema (engine source of truth).
#[tokio::test]
async fn t2d_sdl_role_split_force_archive() {
    let stores = SqliteStores::connect("sqlite::memory:")
        .await
        .expect("stores");
    stores
        .bootstrap_read_models(read_models().catalog())
        .await
        .expect("bootstrap");
    let service = build_service(&stores);
    let engine = build_graphql_engine(
        stores.graphql_pool(),
        &service,
        offline_oidc_identity(),
        None,
    )
    .expect("gql");
    let user_sdl = engine.sdl_for_role("user").expect("user sdl");
    let admin_sdl = engine.sdl_for_role("admin").expect("admin sdl");
    assert!(
        !user_sdl.contains("todos_force_archive"),
        "{}: user SDL must not expose force-archive",
        cases::SDL_ROLE_SPLIT
    );
    assert!(
        admin_sdl.contains("todos_force_archive"),
        "{}: admin SDL must expose force-archive",
        cases::SDL_ROLE_SPLIT
    );
    assert!(
        admin_sdl.contains("todo.force_archived")
            || admin_sdl.contains("TodoForceArchive")
            || admin_sdl.contains("todos_force_archive"),
        "{}: admin SDL mutation surface incomplete",
        cases::SDL_ROLE_SPLIT
    );
    eprintln!("{} ok", cases::SDL_ROLE_SPLIT);
}

/// Admin todos query supports limit (bounded list).
#[tokio::test]
async fn t2e_admin_todos_respects_limit() {
    let base = ensure_target().await;
    for i in 0..5 {
        let tid = id(&format!("lim{i}"));
        todos_create(&base, &tid, &format!("n{i}"), "alice", "user")
            .await
            .expect(cases::ADMIN_QUERY_LIMIT);
        assert!(poll_todo(&base, "alice", &tid).await.is_some());
    }
    let v = graphql(
        &base,
        "{ todos(limit: 2, order_by: [{ todo_id: asc }]) { todo_id } }",
        "admin-user",
        "admin",
    )
    .await
    .expect(cases::ADMIN_QUERY_LIMIT);
    let arr = v["data"]["todos"].as_array().expect("todos");
    assert!(
        arr.len() <= 2,
        "{}: expected at most 2 rows, got {}: {v}",
        cases::ADMIN_QUERY_LIMIT,
        arr.len()
    );
    eprintln!("{} ok n={}", cases::ADMIN_QUERY_LIMIT, arr.len());
}

#[tokio::test]
async fn t4_not_owner_rejected() {
    let base = ensure_target().await;
    let tid = id("to");
    todos_create(&base, &tid, "Alice task", "alice", "user")
        .await
        .expect(cases::NOT_OWNER);

    let err = todos_complete(&base, &tid, "bob", "user")
        .await
        .expect_err(cases::NOT_OWNER);
    assert!(
        err.to_lowercase().contains("reject")
            || err.to_lowercase().contains("owner")
            || err.to_lowercase().contains("forbidden")
            || err.contains("422")
            || err.contains("UNPROCESSABLE"),
        "{}: unexpected error: {err}",
        cases::NOT_OWNER
    );
    // Rename/archive/reopen IDOR: bob must not succeed (same domain owner gate as complete).
    assert!(
        todos_rename(&base, &tid, "Hijacked", "bob", "user")
            .await
            .is_err(),
        "{}: rename should fail for bob",
        cases::NOT_OWNER_MUTATES
    );
    assert!(
        todos_archive(&base, &tid, "bob", "user").await.is_err(),
        "{}: archive should fail for bob",
        cases::NOT_OWNER_MUTATES
    );
    // GraphQL todos_reopen path — real mutation helper, non-owner rejected.
    assert!(
        todos_reopen(&base, &tid, "bob", "user").await.is_err(),
        "{}: reopen should fail for bob",
        cases::NOT_OWNER_MUTATES
    );
    let row = poll_todo(&base, "alice", &tid).await.expect("row");
    assert_eq!(row["title"], "Alice task");
    assert_eq!(row["status"], "open");
    eprintln!("{} + {} ok", cases::NOT_OWNER, cases::NOT_OWNER_MUTATES);
}

#[tokio::test]
async fn t5_unauthenticated_rejected() {
    let base = ensure_target().await;
    let tid = id("tu");
    let command_id = new_command_id();
    let doc = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{ todo_id: "{tid}", title: "no user" }}) {{
            todo_id
          }}
        }}"#
    );
    // DevHeaders with no identity → command guard rejects.
    let (status, body) = graphql_raw(&base, &doc).await.expect(cases::UNAUTH);
    // GuardRejected is client-facing (often GraphQL errors / 400); Unauthorized
    // remains 401 when identity is checked elsewhere.
    let has_err = body
        .get("errors")
        .and_then(|e| e.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    assert!(
        status == 401 || status == 400 || has_err,
        "{}: expected 401/400 or GraphQL errors, got HTTP {status} {body}",
        cases::UNAUTH
    );
    eprintln!("{} ok", cases::UNAUTH);
}

#[tokio::test]
async fn t7_modeled_no_ops_succeed_without_projection_obligations() {
    let base = ensure_target().await;
    let tid = id("noop");
    todos_create(&base, &tid, "Stable title", "alice", "user")
        .await
        .unwrap();
    assert!(poll_todo(&base, "alice", &tid).await.is_some());

    let rename_id = new_command_id();
    let rename = format!(
        r#"mutation {{
          todos_rename(commandId: "{rename_id}", input: {{
            todo_id: "{tid}", title: "Stable title"
          }}) {{ todo_id title status }}
        }}"#
    );
    let response = graphql(&base, &rename, "alice", "user").await.unwrap();
    assert!(response.get("errors").is_none(), "{response}");
    let receipt = &response["extensions"]["distributed"]["command"];
    assert_eq!(receipt["state"], "succeeded", "{response}");
    assert_eq!(receipt["consistency"], "eventual", "{response}");
    assert_eq!(receipt["expects"], serde_json::json!([]), "{response}");
    let first_payload = response["data"]["todos_rename"].clone();
    let first_receipt = receipt.clone();
    let row_before_retry = poll_todo(&base, "alice", &tid).await.unwrap();

    let retry = graphql(&base, &rename, "alice", "user").await.unwrap();
    assert!(retry.get("errors").is_none(), "{retry}");
    assert_eq!(
        retry["data"]["todos_rename"], first_payload,
        "same commandId must replay the exact zero-occurrence payload"
    );
    assert_eq!(
        retry["extensions"]["distributed"]["command"], first_receipt,
        "same commandId must replay stable zero-obligation receipt bytes"
    );
    let row_after_retry = poll_todo(&base, "alice", &tid).await.unwrap();
    assert_eq!(
        row_after_retry, row_before_retry,
        "zero-occurrence command replay must not change projected status"
    );
    let status = graphql(
        &base,
        &format!(r#"{{ commandStatus(commandId: "{rename_id}") {{ state }} }}"#),
        "alice",
        "user",
    )
    .await
    .unwrap();
    assert!(status.get("errors").is_none(), "{status}");
    assert_eq!(
        status["data"]["commandStatus"]["state"], "succeeded",
        "zero-occurrence replay must remain durably recoverable as succeeded"
    );

    todos_archive(&base, &tid, "alice", "user").await.unwrap();
    let mut archived = None;
    for _ in 0..100 {
        if let Some(row) = poll_todo(&base, "alice", &tid).await {
            if row["status"] == "archived" {
                archived = Some(row);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let archived = archived.expect("first archive must project before testing its no-op replay");

    let archive_id = new_command_id();
    let archive = format!(
        r#"mutation {{
          todos_archive(commandId: "{archive_id}", input: {{ todo_id: "{tid}" }}) {{
            todo_id status
          }}
        }}"#
    );
    let response = graphql(&base, &archive, "alice", "user").await.unwrap();
    assert!(response.get("errors").is_none(), "{response}");
    let receipt = &response["extensions"]["distributed"]["command"];
    assert_eq!(receipt["state"], "succeeded", "{response}");
    assert_eq!(receipt["expects"], serde_json::json!([]), "{response}");
    let replayed = poll_todo(&base, "alice", &tid).await.unwrap();
    assert_eq!(replayed, archived, "no-op replay changed the projected row");
}

#[tokio::test]
async fn t8_explicit_purge_domain_event_deletes_the_todo_row() {
    let base = ensure_target().await;
    let tid = id("purge");
    todos_create(&base, &tid, "Disposable", "alice", "user")
        .await
        .unwrap();
    assert!(poll_todo(&base, "alice", &tid).await.is_some());

    let payload = todos_purge(&base, &tid, "alice", "user").await.unwrap();
    assert_eq!(payload["todo_id"], tid);
    assert_eq!(payload["purged"], true);

    for _ in 0..100 {
        let response = graphql(
            &base,
            "{ todos { todo_id owner_id title status } }",
            "alice",
            "user",
        )
        .await
        .unwrap();
        let present = response["data"]["todos"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["todo_id"] == tid));
        if !present {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("purged todo `{tid}` remained query-visible");
}

#[tokio::test]
async fn t9_chat_room_partition_projects_posted_message() {
    use std::time::{SystemTime, UNIX_EPOCH};

    let base = ensure_target().await;
    let message_id = id("chat");
    let room_id = id("room");
    let now_ms = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis()
    };
    // `created_at` is a `now()` default: whatever the caller sends (here a
    // value from 1970) only previews; the server stamps its own clock.
    let created_at = "1";
    let before = now_ms();
    let command_id = new_command_id();
    let mutation = format!(
        r#"mutation {{
          chat_messages_post(commandId: "{command_id}", input: {{
            message_id: "{message_id}",
            room_id: "{room_id}",
            body: "partitioned hello",
            created_at: "{created_at}"
          }}) {{ message_id room_id author_id body created_at }}
        }}"#
    );
    let response = graphql(&base, &mutation, "alice", "user").await.unwrap();
    assert!(response.get("errors").is_none(), "{response}");
    assert_eq!(response["data"]["chat_messages_post"]["room_id"], room_id);

    let query = format!(
        r#"{{
          chat_messages(where: {{ room_id: {{ _eq: "{room_id}" }} }}) {{
            message_id room_id author_id body created_at
          }}
        }}"#
    );
    let mut projected = None;
    for _ in 0..100 {
        let response = graphql(&base, &query, "alice", "user").await.unwrap();
        assert!(response.get("errors").is_none(), "{response}");
        if let Some(row) = response["data"]["chat_messages"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["message_id"] == message_id))
        {
            projected = Some(row.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let projected = projected.expect("room-partitioned Chat occurrence must project");
    assert_eq!(projected["room_id"], room_id);
    assert_eq!(projected["author_id"], "alice");
    assert_eq!(projected["body"], "partitioned hello");
    let stored: u128 = projected["created_at"]
        .as_str()
        .and_then(|value| value.parse().ok())
        .expect("created_at is canonical unix milliseconds");
    assert!(
        (before.saturating_sub(5_000)..=now_ms() + 5_000).contains(&stored),
        "server must stamp created_at, got {stored}"
    );
    assert_eq!(
        response["data"]["chat_messages_post"]["created_at"], projected["created_at"],
        "the command payload carries the stamped value"
    );
}

#[tokio::test]
async fn t10_blob_direct_projection_is_immediate_and_owner_filtered() {
    let base = ensure_target().await;
    let game_id = id("blob");
    let command_id = new_command_id();
    let mutation = format!(
        r#"mutation {{
          blob_games_start(commandId: "{command_id}", input: {{ game_id: "{game_id}" }}) {{
            game_id owner_id score status
          }}
        }}"#
    );
    let response = graphql(&base, &mutation, "alice", "user").await.unwrap();
    assert!(response.get("errors").is_none(), "{response}");
    assert_eq!(response["data"]["blob_games_start"]["game_id"], game_id);
    assert_eq!(response["data"]["blob_games_start"]["owner_id"], "alice");

    let query = format!(
        r#"{{
          blob_games(where: {{ game_id: {{ _eq: "{game_id}" }} }}) {{
            game_id owner_id score status
          }}
        }}"#
    );
    let alice = graphql(&base, &query, "alice", "user").await.unwrap();
    assert!(alice.get("errors").is_none(), "{alice}");
    assert_eq!(alice["data"]["blob_games"][0]["game_id"], game_id);

    let bob = graphql(&base, &query, "bob", "user").await.unwrap();
    assert!(bob.get("errors").is_none(), "{bob}");
    assert_eq!(bob["data"]["blob_games"], serde_json::json!([]));
}

fn todo_load(todo_id: &str) -> ReadModelLoadRequest {
    ReadModelLoadRequest {
        schema: Todos::schema().clone(),
        key: RowKey::new([("todo_id", RowValue::String(todo_id.into()))]),
        includes: Vec::new(),
    }
}

fn todo_title(graph: &distributed::read_model::ReadModelLoadGraph) -> Option<String> {
    graph
        .root
        .as_ref()
        .and_then(|row| row.data.get_serde::<String>("title").ok())
}

/// The playground's public write surface is GraphQL. Exhausting the
/// per-principal quota must refuse the next mutation over HTTP and must not
/// run the command.
#[tokio::test]
async fn command_rate_limit_refuses_the_next_graphql_mutation() {
    let app = boot_offline(Some(InMemoryRateLimiter::new(
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(60))),
    )))
    .await;
    let first = id("rl-ok");
    let second = id("rl-denied");
    todos_create(&app.base, &first, "Allowed", "alice", "user")
        .await
        .expect("first command is inside the quota");

    let command_id = new_command_id();
    let mutation = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{ todo_id: "{second}", title: "Denied" }}) {{
            todo_id title
          }}
        }}"#
    );
    let refused = graphql(&app.base, &mutation, "alice", "user")
        .await
        .expect("graphql http");
    let error = refused["errors"]
        .as_array()
        .and_then(|errors| errors.first())
        .unwrap_or_else(|| panic!("expected a rate-limit refusal: {refused}"));
    assert_eq!(error["extensions"]["code"], "RATE_LIMITED", "{refused}");
    assert_eq!(error["extensions"]["status"], 429, "{refused}");

    assert!(
        poll_todo(&app.base, "alice", &first).await.is_some(),
        "the admitted command must still project"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    let listed = graphql(&app.base, "{ todos { todo_id } }", "alice", "user")
        .await
        .unwrap();
    let ids: Vec<&str> = listed["data"]["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["todo_id"].as_str())
        .collect();
    assert!(
        !ids.contains(&second.as_str()),
        "a refused command must not create {second}: {listed}"
    );
}

/// A GraphQL write projects, the cached load hits on the second read, and a
/// later write invalidates that entry so the next load sees the new title.
#[tokio::test]
async fn read_model_cache_hits_then_invalidates_after_a_write() {
    let app = boot_offline(None).await;
    let todo_id = id("cache");
    todos_create(&app.base, &todo_id, "Cached", "alice", "user")
        .await
        .expect("create");
    assert!(
        poll_todo(&app.base, "alice", &todo_id).await.is_some(),
        "todo must project before the cache load"
    );

    let request = todo_load(&todo_id);
    let first = app
        .read_models
        .load_graph(request.clone())
        .await
        .expect("first load");
    assert_eq!(todo_title(&first).as_deref(), Some("Cached"));
    let after_miss = app.read_models.stats();
    assert!(after_miss.misses >= 1, "{after_miss:?}");

    let second = app
        .read_models
        .load_graph(request.clone())
        .await
        .expect("second load");
    assert_eq!(todo_title(&second).as_deref(), Some("Cached"));
    let after_hit = app.read_models.stats();
    assert!(
        after_hit.hits > after_miss.hits,
        "second load must hit the cache: before {after_miss:?} after {after_hit:?}"
    );

    todos_rename(&app.base, &todo_id, "Renamed", "alice", "user")
        .await
        .expect("rename");
    let mut renamed = false;
    for _ in 0..100 {
        if let Some(row) = poll_todo(&app.base, "alice", &todo_id).await {
            if row["title"] == "Renamed" {
                renamed = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(renamed, "rename must project before the cache is checked");

    let after_write = app
        .read_models
        .load_graph(request)
        .await
        .expect("load after write");
    assert_eq!(
        todo_title(&after_write).as_deref(),
        Some("Renamed"),
        "cache must not serve the pre-write title"
    );
    let after_invalidate = app.read_models.stats();
    assert!(
        after_invalidate.invalidations > after_hit.invalidations,
        "projection commit must invalidate the cached todo: before {after_hit:?} after {after_invalidate:?}"
    );
}

fn shared_limiter(burst: u32, window: Duration) -> StoreRateLimiter<InMemoryRateLimitStore> {
    StoreRateLimiter::new(
        InMemoryRateLimitStore::new(),
        RateLimitPolicy::per_principal(Quota::per_window(burst, window)),
    )
}

struct PairApp {
    a: String,
    b: String,
    repo: distributed::SqliteRepository,
}

async fn boot_pair(limiter: StoreRateLimiter<InMemoryRateLimitStore>) -> PairApp {
    let path = std::env::temp_dir().join(format!(
        "e2e-ui-pair-{}-{}.db",
        std::process::id(),
        id("db")
    ));
    let url = format!("sqlite://{}?mode=rwc", path.display());
    let stores = SqliteStores::connect(&url).await.expect("stores");
    stores
        .bootstrap_read_models(read_models().catalog())
        .await
        .expect("bootstrap");
    let bus = InMemoryBus::new();
    let repo = stores.read_models.clone();
    let change_rx = stores.read_model_changes();

    let spawn_instance = |stores: SqliteStores, change_rx| {
        let limiter = limiter.clone();
        let bus = bus.clone();
        async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            drop(listener);
            let bind = addr.to_string();
            let graphql_pool = stores.graphql_pool();
            let cached = with_cached_read_models(stores);
            let service = build_service(&cached)
                .with_rate_limit(limiter)
                .with_bus(bus);
            let gql = build_graphql_engine(
                graphql_pool,
                &service,
                offline_oidc_identity(),
                Some(change_rx),
            )
            .expect("gql");
            let service = Arc::new(service.try_with_graphql(gql).expect("bind gql"));
            let svc = Arc::clone(&service);
            let bind_c = bind.clone();
            tokio::spawn(async move {
                let _ = serve(svc, &bind_c).await;
            });
            let base = format!("http://{bind}");
            assert!(wait_ready(&base, Duration::from_secs(10)).await);
            base
        }
    };

    let stores_b = SqliteStores::connect(&url).await.expect("stores b");
    let a = spawn_instance(stores.clone(), change_rx).await;
    let b = spawn_instance(stores_b, stores.read_model_changes()).await;

    let consumer_stores = with_cached_read_models(stores);
    let bus_c = bus.clone();
    tokio::spawn(async move {
        loop {
            let service = build_service(&consumer_stores).with_bus(bus_c.clone());
            if service.run(RunOptions::until_idle()).await.is_err() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    });

    PairApp { a, b, repo }
}

async fn create_on(base: &str, todo_id: &str, title: &str, user: &str) -> serde_json::Value {
    let command_id = new_command_id();
    let mutation = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{ todo_id: "{todo_id}", title: "{title}" }}) {{
            todo_id title
          }}
        }}"#
    );
    graphql(base, &mutation, user, "user")
        .await
        .expect("graphql")
}

/// Two instances share one quota store. Alternating one principal across
/// them exhausts the shared limit; another actor still succeeds.
#[tokio::test]
async fn two_instances_share_one_principal_quota() {
    let pair = boot_pair(shared_limiter(2, Duration::from_secs(60))).await;
    let first = create_on(&pair.a, &id("share-a"), "A", "alice").await;
    assert!(first.get("errors").is_none(), "{first}");
    let second = create_on(&pair.b, &id("share-b"), "B", "alice").await;
    assert!(second.get("errors").is_none(), "{second}");
    let denied = create_on(&pair.a, &id("share-c"), "C", "alice").await;
    let error = denied["errors"]
        .as_array()
        .and_then(|errors| errors.first())
        .unwrap_or_else(|| panic!("shared quota must refuse alice: {denied}"));
    assert_eq!(error["extensions"]["code"], "RATE_LIMITED", "{denied}");
    assert_eq!(error["extensions"]["status"], 429, "{denied}");
    assert_eq!(error["extensions"]["retryable"], true, "{denied}");
    assert!(
        error["extensions"]["retryAfter"].as_u64().unwrap_or(0) >= 1,
        "{denied}"
    );

    let bob = create_on(&pair.b, &id("share-bob"), "Bob", "bob").await;
    assert!(
        bob.get("errors").is_none(),
        "bob keeps his own quota: {bob}"
    );
}

#[derive(Clone)]
struct PausingRepo {
    inner: distributed::SqliteRepository,
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
    pause_once: Arc<std::sync::atomic::AtomicBool>,
}

impl RelationalReadModelQueryStore for PausingRepo {
    fn scan_read_model(
        &self,
        request: distributed::read_model::ReadModelScanRequest,
    ) -> impl std::future::Future<
        Output = Result<
            distributed::read_model::ReadModelScanPage,
            distributed::table::TableStoreError,
        >,
    > + Send
           + '_ {
        self.inner.scan_read_model(request)
    }

    fn load_graph(
        &self,
        request: ReadModelLoadRequest,
    ) -> impl std::future::Future<
        Output = Result<
            distributed::read_model::ReadModelLoadGraph,
            distributed::table::TableStoreError,
        >,
    > + Send
           + '_ {
        let entered = Arc::clone(&self.entered);
        let release = Arc::clone(&self.release);
        let pause_once = Arc::clone(&self.pause_once);
        let inner = self.inner.clone();
        async move {
            let graph = inner.load_graph(request).await?;
            if pause_once.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let released = release.notified();
                entered.notify_one();
                released.await;
            }
            Ok(graph)
        }
    }
}

async fn stale_miss_cannot_repopulate(
    pair: &PairApp,
    todo_id: &str,
    stale_title: &str,
    next_title: &str,
    invalidate: impl FnOnce(&ReadModelCache),
) {
    let entered = Arc::new(tokio::sync::Notify::new());
    let release = Arc::new(tokio::sync::Notify::new());
    let cache_a = CachedReadModelStore::new(
        PausingRepo {
            inner: pair.repo.clone(),
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            pause_once: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        },
        CacheConfig {
            ttl: Duration::from_secs(30),
            capacity: 8,
        },
    );
    let entered_wait = entered.notified();
    let reader = cache_a.clone();
    let request = todo_load(todo_id);
    let read = tokio::spawn({
        let request = request.clone();
        async move { reader.load_graph(request).await.unwrap() }
    });
    entered_wait.await;
    todos_rename(&pair.b, todo_id, next_title, "alice", "user")
        .await
        .expect("instance B commits the projection change");
    let mut projected = false;
    for _ in 0..100 {
        if let Some(row) = poll_todo(&pair.b, "alice", todo_id).await {
            if row["title"] == next_title {
                projected = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(projected, "instance B must project {next_title}");
    invalidate(cache_a.cache());
    release.notify_one();
    let stale = read.await.unwrap();
    assert_eq!(todo_title(&stale).as_deref(), Some(stale_title));

    let fresh = cache_a.load_graph(request).await.unwrap();
    assert_eq!(
        todo_title(&fresh).as_deref(),
        Some(next_title),
        "a miss that overlapped B's commit must not recache the stale graph"
    );
}

/// Instance A starts a cache miss, instance B commits, and the invalidation
/// arrives while A is still reading. The stale graph cannot refill A's cache.
/// The same race is repeated for a rebuild-style full invalidation.
#[tokio::test]
async fn two_instances_fence_a_stale_cache_fill_across_write_and_rebuild() {
    let pair = boot_pair(shared_limiter(60, Duration::from_secs(60))).await;
    let todo_id = id("pair-cache");
    todos_create(&pair.b, &todo_id, "Cached", "alice", "user")
        .await
        .expect("create");
    assert!(poll_todo(&pair.b, "alice", &todo_id).await.is_some());

    stale_miss_cannot_repopulate(&pair, &todo_id, "Cached", "FromB", |cache| {
        cache.invalidate_tables(["todos"]);
    })
    .await;
    stale_miss_cannot_repopulate(&pair, &todo_id, "FromB", "Rebuilt", |cache| {
        cache.invalidate_all();
    })
    .await;

    let alice = graphql(
        &pair.a,
        &format!(r#"{{ todos(where: {{ todo_id: {{ _eq: "{todo_id}" }} }}) {{ todo_id title owner_id }} }}"#),
        "alice",
        "user",
    )
    .await
    .unwrap();
    assert_eq!(alice["data"]["todos"][0]["title"], "Rebuilt", "{alice}");
    assert_eq!(alice["data"]["todos"][0]["owner_id"], "alice", "{alice}");

    let bob = graphql(
        &pair.a,
        &format!(
            r#"{{ todos(where: {{ todo_id: {{ _eq: "{todo_id}" }} }}) {{ todo_id title }} }}"#
        ),
        "bob",
        "user",
    )
    .await
    .unwrap();
    assert_eq!(
        bob["data"]["todos"],
        serde_json::json!([]),
        "a session change must not reveal alice's todo: {bob}"
    );
}

/// A client reads retry metadata from the GraphQL refusal, waits, and
/// retries the same command ID. Exactly one todo is accepted, and only the
/// owner can read it.
#[tokio::test]
async fn client_retries_after_rate_limit_and_sees_one_authorized_todo() {
    let app = boot_offline(Some(InMemoryRateLimiter::new(
        RateLimitPolicy::per_principal(Quota::per_window(1, Duration::from_secs(1))),
    )))
    .await;
    let accepted = id("retry-ok");
    todos_create(&app.base, &accepted, "First", "alice", "user")
        .await
        .expect("first command");

    let todo_id = id("retry-later");
    let command_id = new_command_id();
    let mutation = format!(
        r#"mutation {{
          todos_create(commandId: "{command_id}", input: {{ todo_id: "{todo_id}", title: "Retried" }}) {{
            todo_id title owner_id
          }}
        }}"#
    );
    let refused = graphql(&app.base, &mutation, "alice", "user")
        .await
        .unwrap();
    let error = &refused["errors"][0];
    assert_eq!(error["extensions"]["code"], "RATE_LIMITED", "{refused}");
    assert_eq!(error["extensions"]["retryable"], true, "{refused}");
    let retry_after = error["extensions"]["retryAfter"]
        .as_u64()
        .expect("retryAfter");
    assert!(retry_after >= 1, "{refused}");

    tokio::time::sleep(Duration::from_secs(retry_after + 2)).await;
    let retried = graphql(&app.base, &mutation, "alice", "user")
        .await
        .unwrap();
    assert!(retried.get("errors").is_none(), "{retried}");
    assert_eq!(retried["data"]["todos_create"]["todo_id"], todo_id);

    assert!(poll_todo(&app.base, "alice", &todo_id).await.is_some());
    let alice = graphql(
        &app.base,
        "{ todos { todo_id title owner_id } }",
        "alice",
        "user",
    )
    .await
    .unwrap();
    let matches: Vec<_> = alice["data"]["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["todo_id"] == todo_id)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "retry must accept the command once: {alice}"
    );
    assert_eq!(matches[0]["owner_id"], "alice");
    assert_eq!(matches[0]["title"], "Retried");

    let bob = graphql(&app.base, "{ todos { todo_id } }", "bob", "user")
        .await
        .unwrap();
    let bob_ids: Vec<&str> = bob["data"]["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["todo_id"].as_str())
        .collect();
    assert!(
        !bob_ids.contains(&todo_id.as_str()),
        "bob must not see alice's retried todo: {bob}"
    );
}

#[tokio::test]
async fn t7_mcp_permissions_and_todo_reads() {
    let (base, offline_stores) = if let Ok(url) = std::env::var("E2E_BASE_URL") {
        if url.is_empty() {
            let (base, stores) = offline_fixture().await;
            (base, Some(stores))
        } else {
            assert!(
                wait_ready(&url, Duration::from_secs(30)).await,
                "E2E_BASE_URL={url} not ready"
            );
            (url, None)
        }
    } else {
        let (base, stores) = offline_fixture().await;
        (base, Some(stores))
    };
    let anonymous = e2e_suite::mcp_anonymous(
        &base,
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
    )
    .await
    .unwrap();
    assert_eq!(
        anonymous,
        401,
        "{}: missing bearer must fail closed",
        cases::MCP
    );

    let (_, listed) = e2e_suite::mcp(
        &base,
        "alice",
        "user",
        serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    )
    .await
    .unwrap();
    let names = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(
        names
            .iter()
            .any(|name| name == e2e_service::TODO_CREATE_TOOL),
        "{}: user should see todo_create, got {names:?}",
        cases::MCP
    );
    assert!(
        names
            .iter()
            .any(|name| name == e2e_service::TODOS_LIST_TOOL),
        "{}: user should see todos_list, got {names:?}",
        cases::MCP
    );
    assert!(
        !names
            .iter()
            .any(|name| name == e2e_service::TODO_FORCE_ARCHIVE_TOOL),
        "{}: user must not see admin force-archive, got {names:?}",
        cases::MCP
    );

    let (_, denied) = e2e_suite::mcp(
        &base,
        "alice",
        "user",
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": e2e_service::TODO_FORCE_ARCHIVE_TOOL,
                "arguments": { "todo_id": "missing" }
            }
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        denied["error"]["code"],
        -32003,
        "{}: user force-archive must be forbidden: {denied}",
        cases::MCP
    );

    let tid = id("tmcp");
    let command_id = new_command_id();
    let create = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": e2e_service::TODO_CREATE_TOOL,
            "commandId": command_id,
            "arguments": { "todo_id": tid, "title": "MCP todo" }
        }
    });
    let (_, created) = e2e_suite::mcp(&base, "alice", "user", create.clone())
        .await
        .unwrap();
    assert_eq!(
        created["result"]["isError"],
        false,
        "{}: create failed: {created}",
        cases::MCP
    );
    let mut replay_body = create.clone();
    replay_body["id"] = serde_json::json!(10);
    let (_, replay) = e2e_suite::mcp(&base, "alice", "user", replay_body)
        .await
        .unwrap();
    assert_eq!(
        replay["result"]["structuredContent"],
        created["result"]["structuredContent"],
        "{}: retry with a different JSON-RPC id and the same commandId must replay",
        cases::MCP
    );
    if let Some(stores) = &offline_stores {
        let created_events: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM aggregate_events WHERE aggregate_type = 'todo' AND aggregate_id = ? AND event_name = 'todo.created'",
        )
        .bind(&tid)
        .fetch_one(stores.events.pool())
        .await
        .expect("event stream");
        assert_eq!(
            created_events.0,
            1,
            "{}: retry must leave one todo.created event",
            cases::MCP
        );
    }

    let mut alice_row = None;
    for _ in 0..100 {
        let (_, listed) = e2e_suite::mcp(
            &base,
            "alice",
            "user",
            serde_json::json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": e2e_service::TODOS_LIST_TOOL, "arguments": {} }
            }),
        )
        .await
        .unwrap();
        if let Some(rows) = listed["result"]["structuredContent"]["todos"].as_array() {
            if let Some(row) = rows.iter().find(|row| row["todo_id"] == tid) {
                alice_row = Some(row.clone());
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    let alice_row = alice_row.unwrap_or_else(|| panic!("{}: alice never saw {tid}", cases::MCP));
    assert_eq!(alice_row["owner_id"], "alice");
    let (_, listed_after) = e2e_suite::mcp(
        &base,
        "alice",
        "user",
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": { "name": e2e_service::TODOS_LIST_TOOL, "arguments": {} }
        }),
    )
    .await
    .unwrap();
    let projected = listed_after["result"]["structuredContent"]["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["todo_id"] == tid)
        .count();
    assert_eq!(
        projected,
        1,
        "{}: projection must show one effective create: {listed_after}",
        cases::MCP
    );

    let graphql_alice = graphql(
        &base,
        "{ todos { todo_id owner_id title status } }",
        "alice",
        "user",
    )
    .await
    .unwrap();
    let graphql_ids = graphql_alice["data"]["todos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["todo_id"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(
        graphql_ids.iter().any(|id| id == &tid),
        "{}: GraphQL should show the MCP-created todo",
        cases::MCP
    );

    let (_, bob_list) = e2e_suite::mcp(
        &base,
        "bob",
        "user",
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": { "name": e2e_service::TODOS_LIST_TOOL, "arguments": {} }
        }),
    )
    .await
    .unwrap();
    let bob_sees = bob_list["result"]["structuredContent"]["todos"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|row| row["todo_id"] == tid);
    assert!(
        !bob_sees,
        "{}: bob must not see alice's todo through MCP: {bob_list}",
        cases::MCP
    );

    let (_, alice_read) = e2e_suite::mcp(
        &base,
        "alice",
        "user",
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "resources/read",
            "params": { "uri": format!("distributed://todos/{tid}") }
        }),
    )
    .await
    .unwrap();
    let text = alice_read["result"]["contents"][0]["text"]
        .as_str()
        .unwrap_or("");
    assert!(
        text.contains(&tid),
        "{}: alice should read her todo resource: {alice_read}",
        cases::MCP
    );

    let (_, bob_read) = e2e_suite::mcp(
        &base,
        "bob",
        "user",
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "resources/read",
            "params": { "uri": format!("distributed://todos/{tid}") }
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        bob_read["error"]["code"],
        -32004,
        "{}: bob must not read alice's todo resource: {bob_read}",
        cases::MCP
    );

    let (_, admin_list) = e2e_suite::mcp(
        &base,
        "admin-user",
        "admin",
        serde_json::json!({ "jsonrpc": "2.0", "id": 9, "method": "tools/list", "params": {} }),
    )
    .await
    .unwrap();
    let admin_names = admin_list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect::<Vec<_>>();
    assert!(
        admin_names
            .iter()
            .any(|name| name == e2e_service::TODO_FORCE_ARCHIVE_TOOL),
        "{}: admin should see force-archive, got {admin_names:?}",
        cases::MCP
    );
    // Refresh the admin session after dropping the admin grant. Discovery
    // and a direct call with the previously known tool name both fail closed.
    // This fixture maps an authenticated token with no matching role to
    // `user`, so the revoked grant is `admin`.
    let revoked = offline_bearer("admin-user", "user");
    let (_, revoked_list) = mcp_with_bearer(
        &base,
        &revoked,
        serde_json::json!({ "jsonrpc": "2.0", "id": 12, "method": "tools/list", "params": {} }),
    )
    .await
    .unwrap();
    let revoked_names = revoked_list["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| tool["name"].as_str().unwrap_or("").to_string())
        .collect::<Vec<_>>();
    assert!(
        !revoked_names
            .iter()
            .any(|name| name == e2e_service::TODO_FORCE_ARCHIVE_TOOL),
        "{}: refreshed session must not discover force-archive, got {revoked_names:?}",
        cases::MCP
    );
    let (_, revoked_call) = mcp_with_bearer(
        &base,
        &revoked,
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": e2e_service::TODO_FORCE_ARCHIVE_TOOL,
                "arguments": { "todo_id": tid }
            }
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        revoked_call["error"]["code"],
        -32003,
        "{}: refreshed session must not invoke the known admin tool: {revoked_call}",
        cases::MCP
    );

    eprintln!("{} ok {tid}", cases::MCP);
}

#[tokio::test]
async fn workspace_identity_and_toolkit_commands_project_for_the_playground() {
    let base = ensure_target().await;
    let org_id = id("org");
    let invitation_id = id("inv");
    let contact_id = id("contact");
    let flag_key = id("flag");

    let provision = format!(
        r#"mutation {{
          identity_accounts_provision(commandId: "{}", input: {{
            email: "alice@example.com", display_name: "Alice"
          }}) {{ user_id subject email display_name status }}
        }}"#,
        new_command_id()
    );
    let provisioned = graphql(&base, &provision, "alice", "user").await.unwrap();
    assert!(provisioned.get("errors").is_none(), "{provisioned}");
    assert_eq!(
        provisioned["data"]["identity_accounts_provision"]["subject"],
        "alice"
    );

    let create_org = format!(
        r#"mutation {{
          identity_organizations_create(commandId: "{}", input: {{
            org_id: "{org_id}", name: "Playground"
          }}) {{ org_id name }}
        }}"#,
        new_command_id()
    );
    let org = graphql(&base, &create_org, "alice", "user").await.unwrap();
    assert!(org.get("errors").is_none(), "{org}");

    let invite = format!(
        r#"mutation {{
          identity_invitations_create(commandId: "{}", input: {{
            invitation_id: "{invitation_id}", org_id: "{org_id}",
            email: "bob@example.com", role: "member", token: "invite-token",
            expires_at_ms: 4102444800000
          }}) {{ invitation_id status }}
        }}"#,
        new_command_id()
    );
    let invited = graphql(&base, &invite, "admin", "admin").await.unwrap();
    assert!(invited.get("errors").is_none(), "{invited}");

    let accept = format!(
        r#"mutation {{
          identity_invitations_accept(commandId: "{}", input: {{
            invitation_id: "{invitation_id}", token: "invite-token", now_ms: 1
          }}) {{ invitation_id status accepted_by }}
        }}"#,
        new_command_id()
    );
    let accepted = graphql(&base, &accept, "bob", "user").await.unwrap();
    assert!(accepted.get("errors").is_none(), "{accepted}");
    assert_eq!(
        accepted["data"]["identity_invitations_accept"]["accepted_by"],
        "bob"
    );

    let flag = format!(
        r#"mutation {{
          toolkit_feature_flags_define(commandId: "{}", input: {{
            flag_key: "{flag_key}", enabled: true, rollout_bps: 10000, allow_users: []
          }}) {{ flag_key enabled rollout_bps }}
        }}"#,
        new_command_id()
    );
    let flagged = graphql(&base, &flag, "admin", "admin").await.unwrap();
    assert!(flagged.get("errors").is_none(), "{flagged}");

    let open = format!(
        r#"mutation {{
          toolkit_contacts_open(commandId: "{}", input: {{
            contact_id: "{contact_id}", org_id: "{org_id}", email: "lead@example.com"
          }}) {{ contact_id email email_opt_in }}
        }}"#,
        new_command_id()
    );
    let opened = graphql(&base, &open, "alice", "user").await.unwrap();
    assert!(opened.get("errors").is_none(), "{opened}");

    let consent = format!(
        r#"mutation {{
          toolkit_contacts_consent(commandId: "{}", input: {{
            contact_id: "{contact_id}", email_opt_in: true, sms_opt_in: false
          }}) {{ contact_id email_opt_in }}
        }}"#,
        new_command_id()
    );
    let consented = graphql(&base, &consent, "alice", "user").await.unwrap();
    assert!(consented.get("errors").is_none(), "{consented}");
    assert_eq!(
        consented["data"]["toolkit_contacts_consent"]["email_opt_in"],
        true
    );

    let bob_consent = graphql(&base, &consent, "bob", "user").await.unwrap();
    assert!(
        bob_consent.get("errors").is_some(),
        "bob must not change alice's contact: {bob_consent}"
    );

    let mut seen_flag = false;
    let mut seen_org = false;
    for _ in 0..80 {
        let flags = graphql(
            &base,
            &format!(
                r#"{{ toolkit_feature_flags(where: {{ flag_key: {{ _eq: "{flag_key}" }} }}) {{ flag_key enabled }} }}"#
            ),
            "alice",
            "user",
        )
        .await
        .unwrap();
        if flags["data"]["toolkit_feature_flags"]
            .as_array()
            .is_some_and(|rows| {
                rows.iter()
                    .any(|row| row["enabled"] == true || row["enabled"] == 1)
            })
        {
            seen_flag = true;
        }
        let orgs = graphql(
            &base,
            &format!(
                r#"{{ identity_organizations(where: {{ org_id: {{ _eq: "{org_id}" }} }}) {{ org_id name }} }}"#
            ),
            "admin",
            "admin",
        )
        .await
        .unwrap();
        if orgs["data"]["identity_organizations"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty())
        {
            seen_org = true;
        }
        if seen_flag && seen_org {
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(seen_flag, "feature flag projection");
    assert!(seen_org, "organization projection");
}

#[tokio::test]
async fn todo_create_broadcasts_over_sse_and_websocket() {
    let base = ensure_target().await;
    let tid = id("tbcast");

    let mut sse = reqwest::Client::new()
        .get(format!(
            "{base}/broadcast/sse?channels=public:todos,user:alice"
        ))
        .header("x-user-id", "alice")
        .header(
            "authorization",
            format!("Bearer {}", offline_bearer("alice", "user")),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), 200, "alice may subscribe to her user channel");

    let denied = reqwest::Client::new()
        .get(format!("{base}/broadcast/sse?channel=user:alice"))
        .header("x-user-id", "bob")
        .header(
            "authorization",
            format!("Bearer {}", offline_bearer("bob", "user")),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(
        denied.status(),
        403,
        "bob must not join alice's user channel"
    );

    todos_create(&base, &tid, "Broadcast milk", "alice", "user")
        .await
        .unwrap();

    let mut saw_public = false;
    let mut saw_user = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !(saw_public && saw_user) {
        let event = read_sse_event(&mut sse, deadline).await;
        if event["event"] == "todo.created" && event["payload"]["todo_id"] == tid {
            match event["channel"].as_str() {
                Some("public:todos") => saw_public = true,
                Some("user:alice") => saw_user = true,
                other => panic!("unexpected channel {other:?}: {event}"),
            }
            assert_eq!(event["payload"]["owner_id"], "alice");
            assert_eq!(event["payload"]["title"], "Broadcast milk");
        }
    }

    let ws_url = base.replacen("http://", "ws://", 1);
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("{ws_url}/broadcast/ws"))
        .await
        .expect("websocket");
    use futures_util::SinkExt;
    socket
        .send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"subscribe","channel":"public:todos"}"#.into(),
        ))
        .await
        .unwrap();
    let subscribed = next_ws_json(&mut socket).await;
    assert_eq!(subscribed["type"], "subscribed");

    let tid2 = id("tbcastws");
    todos_create(&base, &tid2, "Broadcast eggs", "alice", "user")
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let frame = tokio::time::timeout_at(deadline, next_ws_json(&mut socket))
            .await
            .expect("websocket event");
        if frame["type"] == "event"
            && frame["event"] == "todo.created"
            && frame["payload"]["todo_id"] == tid2
        {
            assert_eq!(frame["channel"], "public:todos");
            break;
        }
    }

    let last_id = frame_id_from_last_sse(&base, &tid).await;
    let _ = last_id;
}

async fn frame_id_from_last_sse(base: &str, todo_id: &str) -> String {
    let mut sse = reqwest::Client::new()
        .get(format!("{base}/broadcast/sse?channel=user:alice"))
        .header("x-user-id", "alice")
        .header(
            "authorization",
            format!("Bearer {}", offline_bearer("alice", "user")),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(sse.status(), 200);
    let tid = id("tbcastre");
    todos_create(base, &tid, "Reconnect replay", "alice", "user")
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let first = loop {
        let event = read_sse_event(&mut sse, deadline).await;
        if event["payload"]["todo_id"] == tid {
            break event;
        }
    };
    drop(sse);

    todos_create(base, todo_id, "After disconnect", "alice", "user")
        .await
        .ok();
    let follow = id("tbcastfollow");
    todos_create(base, &follow, "Catch up", "alice", "user")
        .await
        .unwrap();

    let mut resumed = reqwest::Client::new()
        .get(format!("{base}/broadcast/sse?channel=user:alice"))
        .header("x-user-id", "alice")
        .header(
            "authorization",
            format!("Bearer {}", offline_bearer("alice", "user")),
        )
        .header("Last-Event-ID", first["id"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let event = read_sse_event(&mut resumed, deadline).await;
        if event["payload"]["todo_id"] == follow {
            break;
        }
    }

    let denied = reqwest::Client::new()
        .get(format!("{base}/broadcast/sse?channel=user:alice"))
        .header("x-user-id", "bob")
        .header(
            "authorization",
            format!("Bearer {}", offline_bearer("bob", "user")),
        )
        .header("Last-Event-ID", first["id"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(
        denied.status(),
        403,
        "reconnect after identity change is denied"
    );
    first["id"].as_str().unwrap().to_string()
}

async fn read_sse_event(
    response: &mut reqwest::Response,
    deadline: tokio::time::Instant,
) -> serde_json::Value {
    let mut buf = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let chunk = tokio::time::timeout(remaining, response.chunk())
            .await
            .expect("sse timed out")
            .expect("sse error")
            .expect("sse closed");
        buf.extend_from_slice(&chunk);
        let text = String::from_utf8_lossy(&buf);
        for block in text.split("\n\n") {
            for line in block.lines() {
                if let Some(data) = line.strip_prefix("data:") {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(data.trim()) {
                        if value.get("payload").is_some() {
                            return value;
                        }
                    }
                }
            }
        }
    }
}

async fn next_ws_json(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> serde_json::Value {
    use futures_util::StreamExt;
    let message = tokio::time::timeout(Duration::from_secs(5), socket.next())
        .await
        .expect("websocket timed out")
        .expect("websocket closed")
        .expect("websocket error");
    serde_json::from_str(&message.into_text().expect("text frame")).unwrap()
}
