//! Integration tests for `distributed generate` / `distributed g`: dry-run,
//! deterministic paths, overwrite safety, and compiling the generated crate.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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
distributed = {{ path = "{}" }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"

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
"#,
    )
    .unwrap();

    let target_dir = dir.join("target");
    let output = Command::new("cargo")
        .args(["test", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", &target_dir)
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
distributed = {{ path = "{distributed}" }}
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

    let target_dir = dir.join("target");
    let output = Command::new("cargo")
        .args(["test", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .expect("cargo test generated Owner crate");
    assert!(
        output.status.success(),
        "generated Owner crate failed to compile/test:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
