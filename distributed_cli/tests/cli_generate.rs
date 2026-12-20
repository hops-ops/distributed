//! Integration tests for `distributed generate` / `distributed g`: dry-run,
//! deterministic paths, overwrite safety, and compiling the generated crate.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn shared_target_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("distributed-generate-shared-target");
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn project_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "distributed-generate-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn distributed_generate(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_distributed"))
        .arg("generate")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("distributed generate should run")
}

fn generate_ok(cwd: &Path, args: &[&str]) -> String {
    let output = distributed_generate(cwd, args);
    assert!(
        output.status.success(),
        "distributed generate {args:?} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn dry_run_prints_paths_and_writes_nothing() {
    let dir = project_dir("generate-dry-run");
    let stdout = generate_ok(&dir, &["aggregate", "Order", "--dry-run"]);
    assert!(stdout.contains("dry-run:"), "{stdout}");
    assert!(stdout.contains("src/models/order.rs"), "{stdout}");
    assert!(stdout.contains("#[sourced("), "{stdout}");
    assert!(!dir.join("src/models/order.rs").exists());

    let alias = Command::new(env!("CARGO_BIN_EXE_distributed"))
        .args(["g", "saga", "Transfer", "--dry-run"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(alias.status.success());
    let stdout = String::from_utf8_lossy(&alias.stdout);
    assert!(stdout.contains("src/sagas/transfer.rs"), "{stdout}");
    assert!(!dir.join("src").exists());
}

#[test]
fn generate_writes_deterministic_paths_and_refuses_overwrite() {
    let dir = project_dir("generate-write");
    generate_ok(&dir, &["aggregate", "Order"]);
    generate_ok(&dir, &["saga", "Transfer"]);
    generate_ok(&dir, &["projection", "Order"]);
    generate_ok(&dir, &["route", "Order"]);

    assert!(dir.join("src/models/order.rs").is_file());
    assert!(dir.join("src/sagas/transfer.rs").is_file());
    assert!(dir.join("src/read_models/order.rs").is_file());
    assert!(dir.join("src/routes/order.rs").is_file());

    let again = distributed_generate(&dir, &["aggregate", "Order"]);
    assert!(again.status.success(), "identical rewrite is a no-op");
    assert!(String::from_utf8_lossy(&again.stdout).contains("unchanged"));

    fs::write(dir.join("src/models/order.rs"), "// local edit\n").unwrap();
    let refused = distributed_generate(&dir, &["aggregate", "Order"]);
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("--force"), "{stderr}");
    assert_eq!(
        fs::read_to_string(dir.join("src/models/order.rs")).unwrap(),
        "// local edit\n"
    );

    generate_ok(&dir, &["aggregate", "Order", "--force"]);
    let restored = fs::read_to_string(dir.join("src/models/order.rs")).unwrap();
    assert!(restored.contains("#[sourced("));
}

#[test]
fn invalid_name_fails_without_writing() {
    let dir = project_dir("generate-bad-name");
    let output = distributed_generate(&dir, &["aggregate", "../x"]);
    assert!(!output.status.success());
    assert!(!dir.join("src").exists());
}

#[test]
fn generated_modules_compile_and_their_unit_tests_pass() {
    let dir = project_dir("generate-compile");
    generate_ok(&dir, &["aggregate", "Order"]);
    generate_ok(&dir, &["saga", "Transfer"]);
    generate_ok(&dir, &["projection", "Order"]);
    generate_ok(&dir, &["route", "Order"]);

    let distributed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .join("Cargo.toml");
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "generated-scaffold"
version = "0.1.0"
edition = "2021"

[dependencies]
distributed = {{ path = "{}", features = ["graphql", "sqlite"] }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
tokio = {{ version = "1", features = ["macros", "rt-multi-thread"] }}

[workspace]
"#,
            distributed
                .parent()
                .unwrap()
                .display()
                .to_string()
                .replace('\\', "/")
        ),
    )
    .unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        r#"
pub mod models {
    pub mod order;
}
pub mod sagas {
    pub mod transfer;
}
pub mod read_models {
    pub mod order;
}
pub mod routes {
    pub mod order;
}

#[cfg(test)]
mod snapshot_order {
    use distributed::bus::{Bus, InMemoryBus, Message, RunOptions};
    use distributed::microsvc::{Service, SqlStores, SqliteStores};
    use distributed::outbox::OutboxMessage;
    use distributed::read_model::ReadModelWorkspaceExt;
    use distributed::table::{RowKey, RowValue};

    use crate::models::order::Order;
    use crate::read_models::order::Orders;
    use crate::routes::order::{projections, routes};

    #[tokio::test]
    async fn an_older_event_arriving_after_a_newer_one_leaves_the_newer_row() {
        let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
        stores
            .bootstrap_read_models(
                &distributed::table::ReadModelCatalog::new("orders").read_model::<Orders>(),
            )
            .await
            .unwrap();
        let bus = InMemoryBus::new();
        let mounts = projections();

        let mut order = Order::default();
        order.entity.set_causation_id("command-1");
        order.create("alice", "order-1", "Hello").unwrap();
        order.rename("Hello again").unwrap();
        let messages = order
            .entity
            .pending_domain_events()
            .iter()
            .map(|occurrence| {
                OutboxMessage::from_domain_event_occurrence(occurrence)
                    .unwrap()
                    .into()
            })
            .collect::<Vec<Message>>();
        assert_eq!(messages.len(), 2);

        for message in messages.into_iter().rev() {
            bus.publish_message(message).await.unwrap();
            Service::new()
                .named("order")
                .routes(routes(&stores, &mounts))
                .with_bus(bus.clone())
                .run(RunOptions::until_idle())
                .await
                .unwrap();
            let title = stores
                .read_models
                .workspace()
                .load::<Orders>(RowKey::new([(
                    "order_id",
                    RowValue::String("order-1".into()),
                )]))
                .one()
                .await
                .unwrap()
                .map(|row| row.data.title);
            assert_eq!(title.as_deref(), Some("Hello again"));
        }
    }
}
"#,
    )
    .unwrap();

    let output = Command::new("cargo")
        .args(["test", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", shared_target_dir())
        .output()
        .expect("cargo test generated crate");
    assert!(
        output.status.success(),
        "generated crate failed to compile/test:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn generated_owner_modules_compile_despite_owner_id_field() {
    let dir = project_dir("generate-compile-owner");
    generate_ok(&dir, &["aggregate", "Owner"]);
    generate_ok(&dir, &["projection", "Owner"]);
    generate_ok(&dir, &["route", "Owner"]);

    let aggregate = fs::read_to_string(dir.join("src/models/owner.rs")).unwrap();
    assert!(aggregate.contains("pub owner_key: String"));
    assert!(aggregate.contains("pub owner_id: String"));

    let distributed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .display()
        .to_string()
        .replace('\\', "/");
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "generated-owner-scaffold"
version = "0.1.0"
edition = "2021"

[dependencies]
distributed = {{ path = "{distributed}", features = ["graphql", "sqlite"] }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
tokio = {{ version = "1", features = ["macros", "rt-multi-thread"] }}

[workspace]
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        r#"
pub mod models {
    pub mod owner;
}
pub mod read_models {
    pub mod owner;
}
pub mod routes {
    pub mod owner;
}
"#,
    )
    .unwrap();

    let output = Command::new("cargo")
        .args(["test", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", shared_target_dir())
        .output()
        .expect("cargo test generated Owner crate");
    assert!(
        output.status.success(),
        "generated Owner crate failed to compile/test:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn generated_collision_prone_names_compile() {
    let dir = project_dir("generate-compile-collisions");
    for name in ["Entity", "Create", "Status", "Category"] {
        generate_ok(&dir, &["aggregate", name]);
        generate_ok(&dir, &["projection", name]);
        generate_ok(&dir, &["route", name]);
    }
    generate_ok(&dir, &["saga", "Saga"]);

    let entity = fs::read_to_string(dir.join("src/read_models/entity.rs")).unwrap();
    assert!(entity.contains("pub struct Entities"));
    assert!(entity.contains("upsert_entities"));
    let status = fs::read_to_string(dir.join("src/read_models/status.rs")).unwrap();
    assert!(status.contains("pub struct Statuses"));
    let create = fs::read_to_string(dir.join("src/routes/create.rs")).unwrap();
    assert!(create.contains("CreateMount"));

    let distributed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .display()
        .to_string()
        .replace('\\', "/");
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "generated-collision-scaffold"
version = "0.1.0"
edition = "2021"

[dependencies]
distributed = {{ path = "{distributed}", features = ["graphql", "sqlite"] }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"

[workspace]
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        r#"
pub mod models {
    pub mod category;
    pub mod create;
    pub mod entity;
    pub mod status;
}
pub mod sagas {
    pub mod saga;
}
pub mod read_models {
    pub mod category;
    pub mod create;
    pub mod entity;
    pub mod status;
}
pub mod routes {
    pub mod category;
    pub mod create;
    pub mod entity;
    pub mod status;
}
"#,
    )
    .unwrap();

    let output = Command::new("cargo")
        .args(["test", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", shared_target_dir())
        .output()
        .expect("cargo test generated collision crate");
    assert!(
        output.status.success(),
        "generated collision crate failed to compile/test:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn framework_root() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .display()
        .to_string()
        .replace('\\', "/")
}

fn scaffold_order_feature(dir: &Path) {
    generate_ok(dir, &["aggregate", "Order"]);
    generate_ok(dir, &["projection", "Order"]);
    generate_ok(dir, &["route", "Order"]);
}

fn assert_regeneration_keeps_hand_edit(dir: &Path) {
    let path = dir.join("src/models/order.rs");
    fs::write(&path, "// local edit\n").unwrap();
    let refused = distributed_generate(dir, &["aggregate", "Order"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--force"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "// local edit\n");
    generate_ok(dir, &["aggregate", "Order", "--force"]);
}

fn write_consumer_crate(dir: &Path, workspace_manifest: bool) {
    let distributed = framework_root();
    let workspace = if workspace_manifest {
        ""
    } else {
        "\n[workspace]\n"
    };
    fs::write(
        dir.join("Cargo.toml"),
        format!(
            r#"[package]
name = "generated-consumer"
version = "0.1.0"
edition = "2021"

[dependencies]
distributed = {{ path = "{distributed}", features = ["graphql", "sqlite"] }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
tokio = {{ version = "1", features = ["macros", "rt-multi-thread", "time"] }}
axum = "0.8"
reqwest = {{ version = "0.12", default-features = false, features = ["json"] }}
{workspace}"#
        ),
    )
    .unwrap();
    fs::write(
        dir.join("src/lib.rs"),
        r#"
pub mod models {
    pub mod order;
}
pub mod read_models {
    pub mod order;
}
pub mod routes {
    pub mod order;
}

#[cfg(test)]
mod consumer {
    use std::sync::Arc;
    use std::time::Duration;

    use distributed::microsvc::{{
        spawn_service_consumer_loop, Service, SqlStores, SqliteStores,
    }};
    use distributed::read_model::ReadModelWorkspaceExt;
    use distributed::table::{ReadModelCatalog, RowKey, RowValue};
    use serde_json::json;

    use crate::read_models::order::Orders;
    use crate::routes::order::{projections, routes};

    fn service(stores: &SqliteStores) -> Service {
        let mounts = projections();
        Service::new()
            .named("order")
            .routes(routes(stores, &mounts))
            .with_http_command_routes()
            .with_bus(stores.bus("order"))
    }

    #[tokio::test]
    async fn authenticated_create_projects_the_order_row() {
        let stores = SqliteStores::connect("sqlite::memory:").await.unwrap();
        stores
            .bootstrap_read_models(&ReadModelCatalog::new("orders").read_model::<Orders>())
            .await
            .unwrap();

        let consumer_stores = stores.clone();
        spawn_service_consumer_loop(move || service(&consumer_stores));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let router = distributed::microsvc::router(Arc::new(service(&stores)));
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = reqwest::Client::new();
        let denied = client
            .post(format!("{base}/order.create"))
            .json(&json!({
                "commandId": "0190a000-0000-7000-8000-000000000001",
                "input": { "order_id": "order-1", "title": "Hello" }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 401);

        let created = client
            .post(format!("{base}/order.create"))
            .header("x-user-id", "alice")
            .header("x-roles", "user")
            .json(&json!({
                "commandId": "0190a000-0000-7000-8000-000000000002",
                "input": { "order_id": "order-1", "title": "Hello" }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(created.status(), 200, "{}", created.text().await.unwrap());

        let mut title = None;
        for _ in 0..50 {
            title = stores
                .read_models
                .workspace()
                .load::<Orders>(RowKey::new([(
                    "order_id",
                    RowValue::String("order-1".into()),
                )]))
                .one()
                .await
                .unwrap()
                .map(|row| row.data.title);
            if title.as_deref() == Some("Hello") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(title.as_deref(), Some("Hello"));
    }
}
"#,
    )
    .unwrap();
}

fn cargo_test_manifest(manifest: &Path) {
    let output = Command::new("cargo")
        .args(["test", "--manifest-path"])
        .arg(manifest)
        .env("CARGO_TARGET_DIR", shared_target_dir())
        .output()
        .expect("cargo test consumer fixture");
    assert!(
        output.status.success(),
        "consumer fixture failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn scaffolded_feature_serves_an_authenticated_command_in_a_standalone_app() {
    let dir = project_dir("generate-consumer-standalone");
    scaffold_order_feature(&dir);
    assert_regeneration_keeps_hand_edit(&dir);
    write_consumer_crate(&dir, false);
    cargo_test_manifest(&dir.join("Cargo.toml"));
}

#[test]
fn scaffolded_feature_serves_an_authenticated_command_in_a_workspace_member() {
    let root = project_dir("generate-consumer-workspace");
    let member = root.join("orders");
    fs::create_dir_all(&member).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"orders\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    scaffold_order_feature(&member);
    assert_regeneration_keeps_hand_edit(&member);
    write_consumer_crate(&member, true);
    cargo_test_manifest(&member.join("Cargo.toml"));
}

fn orders_manifest() -> String {
    let json = r#"{
      "manifest_version": 2,
      "protocol_version": 1,
      "service_id": "orders",
      "surface": { "kind": "role", "name": "user" },
      "execution": {
        "max_depth": 8,
        "max_fields": 500,
        "max_rows": 200000,
        "max_bool_width": 256,
        "max_in_list": 1000
      },
      "capabilities": {
        "live_queries": true,
        "record_revisions": false,
        "tombstones": false,
        "causal_receipts": false,
        "live_resume": false,
        "query_fallback": "revalidate",
        "cache_scope": true,
        "confirmed_persistence": false
      },
      "scalar_codecs": [
        { "scalar": "BigInt", "codec": "json_number_precision_limited" },
        { "scalar": "Boolean", "codec": "boolean" },
        { "scalar": "Bytea", "codec": "base64" },
        { "scalar": "Float", "codec": "float64" },
        { "scalar": "ID", "codec": "string" },
        { "scalar": "Int", "codec": "int32" },
        { "scalar": "JSON", "codec": "json" },
        { "scalar": "String", "codec": "string" },
        { "scalar": "Timestamptz", "codec": "string_unvalidated_timestamp" }
      ],
      "models": [{
        "id": "Orders",
        "typename": "Orders",
        "source_table": "orders",
        "dependencies": ["orders"],
        "normalization": {
          "kind": "normalized",
          "fields": [{ "name": "order_id", "codec": "string" }],
          "encoding": "canonical_json_tuple_v1"
        },
        "fields": [
          { "name": "order_id", "scalar": "String", "codec": "string", "nullable": false },
          { "name": "owner_id", "scalar": "String", "codec": "string", "nullable": false },
          { "name": "title", "scalar": "String", "codec": "string", "nullable": false }
        ],
        "relationships": [],
        "filter_input": {
          "type_name": "orders_bool_exp",
          "fields": [
            { "name": "order_id", "operators": ["_eq"] },
            { "name": "owner_id", "operators": ["_eq"] },
            { "name": "title", "operators": ["_eq"] }
          ],
          "relationships": []
        },
        "row_policy": { "kind": "unrestricted" },
        "record_revisions": false,
        "tombstones": false
      }],
      "roots": [{
        "id": "query:orders",
        "operation": "query",
        "name": "orders",
        "kind": "list",
        "model": "Orders",
        "arguments": [
          { "name": "where", "kind": "filter", "type_name": "orders_bool_exp", "nullable": true, "list": false },
          { "name": "order_by", "kind": "order", "type_name": "orders_order_by", "nullable": true, "list": true },
          { "name": "limit", "kind": "limit", "type_name": "Int", "nullable": true, "list": false, "codec": "int32" },
          { "name": "offset", "kind": "offset", "type_name": "Int", "nullable": true, "list": false, "codec": "int32" }
        ],
        "filter": {
          "fields": [
            { "name": "order_id", "operators": ["_eq"] },
            { "name": "owner_id", "operators": ["_eq"] },
            { "name": "title", "operators": ["_eq"] }
          ],
          "relationships": [],
          "row_policy": { "kind": "unrestricted" }
        },
        "order": {
          "fields": ["order_id", "owner_id", "title"],
          "values": ["asc", "asc_nulls_first", "asc_nulls_last", "desc", "desc_nulls_first", "desc_nulls_last"]
        },
        "pagination": { "kind": "offset", "default_limit": 100, "max_limit": 1000, "coverage": "window" },
        "aggregate": null,
        "dependencies": ["orders"],
        "live": true
      }],
      "commands": [],
      "protocol_operations": { "version": 1, "command_status": null },
      "projectors": [],
      "projection_programs": [],
      "projection_bindings": []
    }"#;
    let mut value: serde_json::Value = serde_json::from_str(json).unwrap();
    let mut subscription = value["roots"][0].clone();
    subscription["id"] = "subscription:orders".into();
    subscription["operation"] = "subscription".into();
    value["roots"].as_array_mut().unwrap().push(subscription);
    value["protocol_fingerprint"] = distributed::graphql::client_protocol_fingerprint()
        .unwrap()
        .into();
    value["schema_fingerprint"] = "".into();
    let manifest: distributed::graphql::DistributedClientManifest =
        serde_json::from_value(value.clone()).unwrap();
    value["schema_fingerprint"] = manifest.computed_schema_fingerprint().unwrap().into();
    serde_json::to_string_pretty(&value).unwrap()
}

#[test]
fn component_pilot_writes_local_bindings_and_validates_the_selected_surface() {
    let dir = project_dir("generate-component");
    fs::write(dir.join("client-manifest.json"), orders_manifest()).unwrap();

    let dry = distributed_generate(
        &dir,
        &[
            "component",
            "Order",
            "--manifest",
            "client-manifest.json",
            "--role",
            "user",
            "--dry-run",
        ],
    );
    assert!(
        dry.status.success(),
        "{}",
        String::from_utf8_lossy(&dry.stderr)
    );
    assert!(!dir.join("src/lib/orders/Orders.query.graphql").exists());

    generate_ok(
        &dir,
        &[
            "component",
            "Order",
            "--manifest",
            "client-manifest.json",
            "--role",
            "user",
        ],
    );
    let query = fs::read_to_string(dir.join("src/lib/orders/Orders.query.graphql")).unwrap();
    assert!(query.contains("query Orders($ownerId: String!) @load @live"));
    let bindings =
        fs::read_to_string(dir.join("src/lib/orders/Orders.query.graphql.bindings.js")).unwrap();
    assert!(bindings.contains("./distributed-sveltekit.js"));
    assert!(bindings.contains("sessionClaim('user', 'id')"));
    let mutation =
        fs::read_to_string(dir.join("src/lib/orders/OrdersCreate.mutation.graphql")).unwrap();
    assert!(mutation.contains("mutation OrdersCreate"));
    let island = fs::read_to_string(dir.join("src/lib/orders/Orders.island.json")).unwrap();
    assert!(island.contains("\"live\": true"));
    let view = fs::read_to_string(dir.join("src/lib/orders/Orders.svelte")).unwrap();
    assert!(view.contains("from '$distributed'"));
    assert!(view.contains("commands.order.create"));
    assert!(view.contains("operation.artifact === Orders.artifact"));
    assert!(view.contains(".boundary(selection).use("));
    assert!(view.contains("session: page.data.session"));
    assert!(!view.contains("Orders.use()"));
    let clients = fs::read_to_string(dir.join("distributed.clients.json")).unwrap();
    assert!(clients.contains("src/lib/orders/*.query.graphql"));

    let wrong_role = distributed_generate(
        &dir,
        &[
            "component",
            "Order",
            "--manifest",
            "client-manifest.json",
            "--role",
            "admin",
        ],
    );
    assert!(!wrong_role.status.success());
    assert!(String::from_utf8_lossy(&wrong_role.stderr).contains("surface_mismatch"));
}
