use super::*;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::symlink;

const E2E_UI_CLIENTS: &str = include_str!("../../../tests/e2e-ui/ui/distributed.clients.json");

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("distributed_cli has a repository parent")
        .to_path_buf()
}

struct TemporaryDirectory(tempfile::TempDir);

impl TemporaryDirectory {
    fn new() -> Self {
        Self(tempfile::tempdir().expect("temporary directory"))
    }

    fn path(&self) -> &Path {
        self.0.path()
    }
}

#[test]
fn client_inventory_loads_the_e2e_ui_declarations() {
    let inventory = ClientInventory::from_path(
        repository_root().join("tests/e2e-ui/ui/distributed.clients.json"),
    )
    .expect("client inventory");
    assert_eq!(inventory.clients.len(), 3);
    assert!(inventory
        .clients
        .iter()
        .any(|client| client.surface == "e2e-ui-admin"));
}

#[test]
fn client_inventory_rejects_sparse_oversized_files_before_reading() {
    let root = TemporaryDirectory::new();
    let path = root.path().join("distributed.clients.json");
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&path)
        .expect("sparse file");
    file.set_len(1024 * 1024 + 1).expect("sparse file length");
    let error = ClientInventory::from_path(&path)
        .expect_err("sparse oversized inventory must fail before allocation");
    assert_eq!(error.code(), ContractDiagnosticCode::CatalogInputLimit);
}

#[test]
fn client_inventory_rejects_excessive_json_bytes_and_depth() {
    let oversized = format!("{{\"padding\":\"{}\"}}", "x".repeat(1024 * 1024));
    let error = ClientInventory::from_json_str(&oversized)
        .expect_err("oversized JSON must fail before parsing");
    assert_eq!(error.code(), ContractDiagnosticCode::CatalogInputLimit);

    let depth = 25;
    let nested = format!(
        "{{\"padding\":{}null{}}}",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let error = ClientInventory::from_json_str(&nested).expect_err("deeply nested JSON must fail");
    assert_eq!(error.code(), ContractDiagnosticCode::CatalogInputLimit);
}

#[cfg(unix)]
#[test]
fn client_inventory_loader_rejects_symlink_inputs() {
    let root = TemporaryDirectory::new();
    let inventory = root.path().join("distributed.clients.json");
    fs::write(&inventory, E2E_UI_CLIENTS).expect("inventory fixture");
    let link = root.path().join("inventory-link.json");
    symlink(&inventory, &link).expect("inventory symlink fixture");

    let error = ClientInventory::from_path(&link)
        .expect_err("inventory symlink inputs must be rejected before following them");
    assert_eq!(error.code(), ContractDiagnosticCode::CatalogSymlinkEscape);
    assert_eq!(error.message(), "client inventory must not be a symlink");
}

#[test]
fn client_inventory_validate_rejects_direct_secret_mutation() {
    let mut inventory = ClientInventory::from_json_str(E2E_UI_CLIENTS).expect("client inventory");
    inventory.clients[0]
        .documents
        .insert("src/routes/token=secret.graphql".to_string());
    let error = inventory
        .validate()
        .expect_err("validation must cover public mutations");
    assert_eq!(error.code(), ContractDiagnosticCode::EnvironmentValue);

    // The JSON loader refuses credential-like strings before `validate`
    // runs; a value built in code reaches only `validate`.
    for (field, edit) in [
        (
            "module",
            (|client: &mut ClientDeclaration| client.module = "$distributed/token=abc".into())
                as fn(&mut ClientDeclaration),
        ),
        ("manifest entrypoint", |client| {
            client.manifest_entrypoint = Some("bearer abc".into())
        }),
    ] {
        let mut inventory =
            ClientInventory::from_json_str(E2E_UI_CLIENTS).expect("client inventory");
        edit(&mut inventory.clients[0]);
        let error = inventory
            .validate()
            .expect_err("credential-like value must be refused");
        assert_eq!(
            error.code(),
            ContractDiagnosticCode::EnvironmentValue,
            "{field}"
        );
    }
}

#[test]
fn client_inventory_matches_schema_vectors() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/contracts/client-inventory-vectors.json"
    ))
    .expect("client inventory vectors JSON");
    for vector in vectors["vectors"].as_array().expect("vectors") {
        let name = vector["name"].as_str().expect("vector name");
        let expected = vector["valid"].as_bool().expect("vector result");
        let input = serde_json::to_string(&vector["inventory"]).expect("vector inventory JSON");
        assert_eq!(
            ClientInventory::from_json_str(&input).is_ok(),
            expected,
            "client inventory vector `{name}`"
        );
    }
}

/// A valid one-client inventory as JSON, for rows that edit the raw document.
fn inventory_json() -> Value {
    serde_json::json!({
        "schema_version": 1,
        "clients": [{
            "module": "$distributed/client",
            "surface": "e2e-ui",
            "documents": ["src/routes/example/+page.graphql"],
            "output": "src/lib/generated/example",
            "manifest_entrypoint": "crate::surface::client"
        }]
    })
}

type InventoryEdit = fn(&mut Value);

/// Each rule of the client inventory, one row per rule, with its code.
#[test]
fn client_inventory_rejects_each_rule_with_its_code() {
    let rows: [(&str, InventoryEdit, ContractDiagnosticCode); 18] = [
        (
            "unsupported schema version",
            |value| value["schema_version"] = 2.into(),
            ContractDiagnosticCode::CatalogInvalid,
        ),
        (
            "no clients",
            |value| value["clients"] = serde_json::json!([]),
            ContractDiagnosticCode::CatalogInputLimit,
        ),
        (
            "module outside $distributed",
            |value| value["clients"][0]["module"] = "virtual/client".into(),
            ContractDiagnosticCode::CatalogInvalid,
        ),
        (
            "module carrying a credential",
            |value| value["clients"][0]["module"] = "$distributed/token=abc".into(),
            ContractDiagnosticCode::EnvironmentValue,
        ),
        (
            "surface with unsupported characters",
            |value| value["clients"][0]["surface"] = "e2e ui".into(),
            ContractDiagnosticCode::CatalogInvalid,
        ),
        (
            "output with a glob",
            |value| value["clients"][0]["output"] = "src/lib/*".into(),
            ContractDiagnosticCode::CatalogUnboundedGlob,
        ),
        (
            "client without documents",
            |value| value["clients"][0]["documents"] = serde_json::json!([]),
            ContractDiagnosticCode::CatalogInputLimit,
        ),
        (
            "document that is not GraphQL",
            |value| value["clients"][0]["documents"][0] = "src/routes/page.ts".into(),
            ContractDiagnosticCode::CatalogInvalid,
        ),
        (
            "recursive document glob",
            |value| value["clients"][0]["documents"][0] = "src/**/page.graphql".into(),
            ContractDiagnosticCode::CatalogUnboundedGlob,
        ),
        (
            "document glob at the root",
            |value| value["clients"][0]["documents"][0] = "*.graphql".into(),
            ContractDiagnosticCode::CatalogUnboundedGlob,
        ),
        (
            "entrypoint that is not a Rust path",
            |value| value["clients"][0]["manifest_entrypoint"] = "crate::".into(),
            ContractDiagnosticCode::CatalogInvalid,
        ),
        (
            "entrypoint carrying a credential",
            |value| value["clients"][0]["manifest_entrypoint"] = "bearer abc".into(),
            ContractDiagnosticCode::EnvironmentValue,
        ),
        (
            "module declared twice",
            |value| {
                let mut second = value["clients"][0].clone();
                second["surface"] = "other".into();
                second["output"] = "src/lib/generated/other".into();
                value["clients"]
                    .as_array_mut()
                    .expect("clients")
                    .push(second);
            },
            ContractDiagnosticCode::CatalogDuplicateScope,
        ),
        (
            "surface declared twice",
            |value| {
                let mut second = value["clients"][0].clone();
                second["module"] = "$distributed/other".into();
                second["output"] = "src/lib/generated/other".into();
                value["clients"]
                    .as_array_mut()
                    .expect("clients")
                    .push(second);
            },
            ContractDiagnosticCode::CatalogDuplicateScope,
        ),
        (
            "output declared twice",
            |value| {
                let mut second = value["clients"][0].clone();
                second["module"] = "$distributed/other".into();
                second["surface"] = "other".into();
                value["clients"]
                    .as_array_mut()
                    .expect("clients")
                    .push(second);
            },
            ContractDiagnosticCode::CatalogDuplicateOutput,
        ),
        (
            "forbidden metadata field",
            |value| value["clients"][0]["env"] = "production".into(),
            ContractDiagnosticCode::EnvironmentValue,
        ),
        (
            "string longer than the limit",
            |value| value["clients"][0]["surface"] = "s".repeat(4097).into(),
            ContractDiagnosticCode::CatalogInputLimit,
        ),
        (
            "array longer than the limit",
            |value| value["clients"][0]["documents"] = serde_json::json!(vec![0; 8193]),
            ContractDiagnosticCode::CatalogInputLimit,
        ),
    ];
    let valid = serde_json::to_string(&inventory_json()).expect("inventory JSON");
    ClientInventory::from_json_str(&valid).expect("the unmodified inventory is valid");
    for (name, edit, code) in rows {
        let mut value = inventory_json();
        edit(&mut value);
        let input = serde_json::to_string(&value).expect("inventory JSON");
        let error = ClientInventory::from_json_str(&input)
            .err()
            .unwrap_or_else(|| panic!("{name}: inventory was accepted"));
        assert_eq!(error.code(), code, "{name}: {}", error.message());
    }

    let error = ClientInventory::from_json_str("{").expect_err("malformed JSON");
    assert_eq!(error.code(), ContractDiagnosticCode::CatalogInvalid);
}

/// What the file loader refuses before parsing: a missing path, a directory
/// and bytes that are not UTF-8.
#[test]
fn client_inventory_loader_refuses_missing_special_and_non_utf8_files() {
    let root = TemporaryDirectory::new();
    let missing =
        ClientInventory::from_path(root.path().join("absent.json")).expect_err("missing inventory");
    assert_eq!(missing.code(), ContractDiagnosticCode::CatalogPath);

    let directory = ClientInventory::from_path(root.path()).expect_err("directory inventory");
    assert_eq!(directory.code(), ContractDiagnosticCode::CatalogSpecialFile);

    let binary = root.path().join("binary.json");
    fs::write(&binary, [0xff, 0xfe, 0x00]).expect("binary fixture");
    let error = ClientInventory::from_path(&binary).expect_err("non-UTF-8 inventory");
    assert_eq!(error.code(), ContractDiagnosticCode::CatalogInvalid);
}

/// The code strings are a stable vocabulary: tools match on them.
#[test]
fn diagnostic_codes_render_their_stable_strings() {
    use ContractDiagnosticCode::*;
    for (code, text) in [
        (CatalogInvalid, "CTL-CATALOG-INVALID"),
        (CatalogInputLimit, "CTL-CATALOG-LIMIT"),
        (CatalogPath, "CTL-CATALOG-PATH"),
        (CatalogSymlinkEscape, "CTL-CATALOG-SYMLINK"),
        (CatalogSpecialFile, "CTL-CATALOG-FILE"),
        (CatalogDuplicateScope, "CTL-CATALOG-DUPLICATE-SCOPE"),
        (CatalogDuplicateOwner, "CTL-CATALOG-DUPLICATE-OWNER"),
        (CatalogDuplicateOutput, "CTL-CATALOG-DUPLICATE-OUTPUT"),
        (CatalogUnboundedGlob, "CTL-CATALOG-GLOB"),
        (EnvironmentValue, "CTL-ENV-VALUE"),
        (ChainMissingPredecessor, "CTL-CHAIN-MISSING"),
        (ChainKindMismatch, "CTL-CHAIN-KIND"),
        (ChainIdentityMismatch, "CTL-CHAIN-IDENTITY"),
        (ChainCycle, "CTL-CHAIN-CYCLE"),
    ] {
        assert_eq!(code.to_string(), text);
    }
    let error = ClientInventory::from_json_str("{").expect_err("malformed JSON");
    assert!(
        error
            .to_string()
            .starts_with("CTL-CATALOG-INVALID: parse client inventory JSON"),
        "{error}"
    );
}
