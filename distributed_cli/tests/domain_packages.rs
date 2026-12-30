//! Black-box tests of domain package commands.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/domain-packages")
        .join(name)
}

fn sample_inbox() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/domain-inbox")
}

fn inspect(root: &Path, host: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_distributed"))
        .args(["package", "inspect"])
        .arg(root)
        .current_dir(host)
        .env("PATH", host.join("empty-path"))
        .output()
        .unwrap()
}

#[test]
fn sample_inbox_inspects() {
    let tmp = tempfile::tempdir().unwrap();
    let out = inspect(&sample_inbox(), tmp.path());
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["name"], "inbox");
    assert_eq!(data["client"]["name"], "@distributed/inbox");
    assert_eq!(data["commands"]["MarkRead"], "inbox.mark_read");
}

#[test]
fn rust_only_and_paired() {
    let tmp = tempfile::tempdir().unwrap();
    for (layout, name, version) in [
        ("discovery", "distributed_domain_discovery", "1.0.0"),
        ("notifications", "studio_inbox", "1.2.0"),
    ] {
        let out = inspect(&fixture(layout), tmp.path());
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(data["rust"]["name"], name);
        assert_eq!(data["version"], version);
        if layout == "notifications" {
            assert_eq!(data["client"]["name"], "@studio/inbox");
            assert_eq!(
                data["operations"]["MyNotifications"],
                "graphql/MyNotifications.graphql"
            );
        } else {
            assert!(data.get("client").is_none());
        }
    }
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn invalid_manifest_preserves_host() {
    let host = tempfile::tempdir().unwrap();
    let domain = tempfile::tempdir().unwrap();
    fs::write(host.path().join("Cargo.toml"), "untouched").unwrap();
    let root = domain.path();
    fs::create_dir(root.join("rust")).unwrap();
    fs::write(
        root.join("rust/Cargo.toml"),
        "[package]\nname='crate_name'\nversion='1.0.0'",
    )
    .unwrap();
    fs::write(root.join("view.graphql"), "query WrongName { list }").unwrap();
    for path in ["view.graphql", "../secret.graphql", "/unexpected.graphql"] {
        fs::write(
            root.join("distributed.toml"),
            format!(
                "schema_version=1\nname='mail'\n[rust]\npath='rust'\n[operations]\nInbox='{path}'"
            ),
        )
        .unwrap();
        let output = inspect(root, host.path());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success()
                && error.contains("mail")
                && error.contains("operations.Inbox")
                && error.contains(path),
            "{error}"
        );
    }
    assert_eq!(
        fs::read_to_string(host.path().join("Cargo.toml")).unwrap(),
        "untouched"
    );
    assert_eq!(fs::read_dir(host.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn symlinked_ancestors_are_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    fs::copy(
        fixture("discovery/distributed.toml"),
        tmp.path().join("distributed.toml"),
    )
    .unwrap();
    std::os::unix::fs::symlink(fixture("discovery/rust"), tmp.path().join("rust")).unwrap();
    let output = inspect(tmp.path(), tmp.path());
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("symlink"));
}

fn add(host: &Path, flags: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_distributed"))
        .arg("add")
        .arg(fixture("notifications"))
        .args(flags)
        .current_dir(host)
        .env("PATH", host.join("empty-path"))
        .output()
        .unwrap()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn preview_repeat_and_conflict() {
    let tmp = tempfile::tempdir().unwrap();
    let host = tmp.path();
    let cargo = host.join("Cargo.toml");
    let npm = host.join("package.json");
    let initial = "# keep this comment\n[package]\nname='host'\nversion='0.0.1'\n";
    fs::write(&cargo, initial).unwrap();
    fs::write(&npm, r#"{  "name" : "my-app"  }"#).unwrap();
    let preview = ok(add(host, &["--views", "--dry-run"]));
    let digest = preview.split_whitespace().nth(1).unwrap();
    assert_eq!(fs::read_to_string(&cargo).unwrap(), initial);
    assert_eq!(fs::read_dir(host).unwrap().count(), 2);
    fs::write(&cargo, format!("{initial}# user edit\n")).unwrap();
    let changed = fs::read(&cargo).unwrap();
    assert!(!add(host, &["--views", "--apply", "--expect", digest])
        .status
        .success());
    assert_eq!(fs::read(&cargo).unwrap(), changed);
    fs::write(&npm, r#"{"dependencies":{"@studio/inbox":"2"}}"#).unwrap();
    let before = fs::read(&npm).unwrap();
    assert!(!add(host, &["--views", "--apply"]).status.success());
    assert_eq!(fs::read(&cargo).unwrap(), changed);
    assert_eq!(fs::read(&npm).unwrap(), before);
    fs::write(&npm, r#"{  "name" : "my-app"  }"#).unwrap();
    let actual = ok(add(host, &["--views", "--apply"]));
    assert!(actual.contains("studio_inbox"));
    let after = [fs::read(&cargo).unwrap(), fs::read(&npm).unwrap()];
    assert!(after[0].starts_with(&changed));
    assert!(fs::read_to_string(&npm)
        .unwrap()
        .starts_with(r#"{  "name" : "my-app""#));
    assert!(ok(add(host, &["--views", "--apply"])).contains("No changes"));
    assert_eq!(after, [fs::read(&cargo).unwrap(), fs::read(&npm).unwrap()]);
}

#[test]
fn inspect_host_before_and_after_add() {
    let tmp = tempfile::tempdir().unwrap();
    let host = tmp.path();
    fs::write(host.join("package.json"), "{}").unwrap();
    for f in [
        "Cargo.lock",
        "package-lock.json",
        "routes",
        "auth",
        "migrations",
        "workers",
    ] {
        fs::write(host.join(f), "untouched").unwrap();
    }
    let flags = ["--client-only", "--views", "--apply"];
    ok(add(host, &flags));
    assert_eq!(fs::read_dir(host).unwrap().count(), 7);
    for entry in fs::read_dir(host).unwrap() {
        let path = entry.unwrap().path();
        if !path.ends_with("package.json") {
            assert_eq!(fs::read_to_string(path).unwrap(), "untouched");
        }
    }
    let args = ["--client-only", "--operation", "MyNotifications", "--apply"];
    let client = host.join("distributed.clients.json");
    let initial = r#"{"schema_version":1,"clients":[{"module":"$distributed","surface":"host","output":"generated","documents":["Home.graphql"]}]}"#;
    fs::write(&client, initial).unwrap();
    fs::write(host.join("Home.graphql"), "query MyNotifications { home }").unwrap();
    let out = add(host, &args);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already owned"));
    assert_eq!(fs::read_to_string(&client).unwrap(), initial);
    assert!(!add(
        host,
        &["--client-only", "--views", "--ui", "../away", "--apply"]
    )
    .status
    .success());
}

#[test]
fn require_explicit_command_binding() {
    let source = fixture("notifications");
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for file in ["Cargo.toml", "backend/Cargo.toml", "web/package.json"] {
        fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        fs::copy(source.join(file), root.join(file)).unwrap();
    }
    fs::write(root.join("Read.graphql"), "mutation Read { markRead }").unwrap();
    let manifest = root.join("distributed.toml");
    let base = fs::read_to_string(source.join("distributed.toml")).unwrap();
    let (header, _) = base.split_once("[operations]").unwrap();
    let query = format!("{header}[operations]\nRead = 'Read.graphql'\n");
    fs::write(&manifest, &query).unwrap();
    let err = inspect(root, root);
    assert!(!err.status.success());
    assert!(String::from_utf8_lossy(&err.stderr).contains("commands binding"));
    fs::write(
        &manifest,
        format!("{query}[commands]\nRead = 'inbox.markRead'\n"),
    )
    .unwrap();
    let domain: serde_json::Value = serde_json::from_str(&ok(inspect(root, root))).unwrap();
    assert_eq!(domain["commands"]["Read"], "inbox.markRead");
}

fn package(action: &str, root: &Path, options: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_distributed"))
        .args(["package", action])
        .arg(root)
        .args(options)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap()
}

#[test]
fn repeat_pack_and_tamper() {
    let temp = tempfile::tempdir().unwrap();
    let project = fixture("discovery");
    let out = temp.path().join("first");
    let again = temp.path().join("second");
    let pack = |dir: &Path| ok(package("pack", &project, &["--out", dir.to_str().unwrap()]));
    pack(&out);
    pack(&again);
    let bytes = fs::read(out.join("inventory.json")).unwrap();
    assert_eq!(fs::read(again.join("inventory.json")).unwrap(), bytes);
    let data: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(data["members"].as_array().unwrap().len(), 1);
    let artifact = out.join(data["members"][0]["filename"].as_str().unwrap());
    use sha2::{Digest, Sha256};
    let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
    let verify = || package("verify", &out, &["--expect", &digest]);
    ok(verify());
    fs::write(out.join(".env"), "forbidden").unwrap();
    assert!(!verify().status.success());
    fs::remove_file(out.join(".env")).unwrap();
    fs::write(&artifact, "modified").unwrap();
    assert!(!verify().status.success());
    assert!(
        !package("pack", &project, &["--out", out.to_str().unwrap()])
            .status
            .success()
    );
    assert_eq!(fs::read_to_string(&artifact).unwrap(), "modified");
    fs::remove_file(artifact).unwrap();
    assert!(!verify().status.success());
}

#[test]
fn pack_reference_and_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("domain");
    fs::create_dir_all(source.join("rust/src")).unwrap();
    for file in ["distributed.toml", "rust/Cargo.toml", "rust/src/lib.rs"] {
        fs::copy(fixture("discovery").join(file), source.join(file)).unwrap();
    }
    let out = tmp.path().join("out");
    let attempt = || package("pack", &source, &["--out", out.to_str().unwrap()]);
    fs::write(source.join(".env"), "must stay private").unwrap();
    assert!(!attempt().status.success());
    assert!(!out.exists());
    fs::remove_file(source.join(".env")).unwrap();
    fs::write(source.join("query.graphql"), "query Missing { missing }").unwrap();
    let file = source.join("distributed.toml");
    let manifest = fs::read_to_string(&file).unwrap();
    fs::write(
        &file,
        format!("{manifest}\n[operations]\nMissing='query.graphql'\n"),
    )
    .unwrap();
    let result = attempt();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("reference"));
    assert!(!out.exists());
    assert!(!source.join("rust/Cargo.lock").exists());
}

#[path = "support/client.rs"]
mod client;

const PACKAGED: &str = "node_modules/@studio/inbox/dist/graphql/Inbox.graphql";
const INBOX: &str = "query Messages @load { todos { id title } }";

fn client_host() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    client::write_document(
        root,
        "client-manifest.json",
        &client::sealed_manifest(client::ROLE_MANIFEST),
    );
    client::write_document(
        root,
        "node_modules/@studio/inbox/package.json",
        r#"{"name":"@studio/inbox","version":"1.2.0","exports":{"./graphql/*.graphql":"./dist/graphql/*.graphql"}}"#,
    );
    client::write_document(root, PACKAGED, INBOX);
    temp
}

#[test]
fn host_package_selections() {
    let temp = client_host();
    let host = temp.path();
    ok(client::generate(host, PACKAGED, &[]));
    let before = client::snapshot_tree(host);
    ok(client::generate(host, PACKAGED, &["--check"]));
    assert_eq!(before, client::snapshot_tree(host));
    let islands: serde_json::Value =
        serde_json::from_slice(&before["generated/islands.json"]).unwrap();
    assert_eq!(islands["islands"][0]["source"]["path"], PACKAGED);
    assert_eq!(islands["islands"][0]["operation"], "Messages");
    assert!(before.contains_key("generated/operations/messages.ts"));
    assert!(before.contains_key("generated/sveltekit.ts"));
}

#[test]
fn reject_invalid_domain_operation() {
    let temp = client_host();
    let host = temp.path();
    ok(client::generate(host, PACKAGED, &[]));
    let before = client::snapshot_tree(&host.join("generated"));
    let extra = "src/duplicate.graphql";
    client::write_document(host, extra, INBOX);
    for (body, args, reason) in [
        (
            "query Messages { todos { private_field } } # SECRET_CLAIM",
            vec![],
            "private_field",
        ),
        ("mutation Messages { change }", vec![], "exact command"),
        (INBOX, vec!["--documents", extra], "duplicate"),
    ] {
        client::write_document(host, PACKAGED, body);
        let output = client::generate(host, PACKAGED, &args);
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success());
        for context in ["host user", "@studio/inbox", "Messages", reason] {
            assert!(error.contains(context), "{error}");
        }
        assert!(!error.contains("SECRET_CLAIM"));
        assert_eq!(before, client::snapshot_tree(&host.join("generated")));
    }
    client::write_document(
        host,
        "node_modules/@studio/inbox/package.json",
        r#"{"name":"@studio/inbox","version":"1.2.0","exports":{"./graphql/*.graphql":"./dist/graphql/*.graphql","./graphql/Inbox.graphql":null}}"#,
    );
    let output = client::generate(host, PACKAGED, &["--check"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not a public GraphQL export"));
    assert_eq!(before, client::snapshot_tree(&host.join("generated")));
}

#[test]
fn package_files_require_explicit_selection() {
    let temp = client_host();
    let host = temp.path();
    let output = client::generate(
        host,
        "node_modules/@studio/inbox/dist/graphql/*.graphql",
        &[],
    );
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("explicitly"));
    #[cfg(unix)]
    {
        let path = host.join(PACKAGED);
        client::write_document(host, "src/other.graphql", INBOX);
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(host.join("src/other.graphql"), path).unwrap();
        let output = client::generate(host, PACKAGED, &[]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("symlink"));
    }
    assert!(!host.join("generated").exists());
}

#[test]
fn root_globs_and_installed_package_documents_check_the_operation_name() {
    for path in ["Home.graphql", PACKAGED] {
        let tmp = client_host();
        let root = tmp.path();
        client::write_document(root, "package.json", r#"{"name":"host"}"#);
        let doc = if path == PACKAGED {
            path
        } else {
            "Home*.graphql"
        };
        let inventory = format!(
            r#"{{"schema_version":1,"clients":[{{"module":"$distributed","surface":"host","output":"generated","documents":["{doc}"]}}]}}"#
        );
        client::write_document(root, "distributed.clients.json", &inventory);
        let args = [
            "--client-only",
            "--operation",
            "MyNotifications",
            "--dry-run",
        ];
        client::write_document(root, path, "query Home { home }");
        ok(add(root, &args));
        client::write_document(root, path, "query MyNotifications { home }");
        let result = add(root, &args);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("already owned"));
    }
}

#[test]
fn command_only_package_builds_checks_and_verifies_in_tree() {
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let write = |path, data: &str| client::write_document(root, path, data);
    write(
        "distributed.toml",
        r#"schema_version = 1
name = "ping"
[rust]
path = "rust"
[client]
path = "web"
exports = ["./graphql/*.graphql"]
[reference]
example = "surface"
surface = "ping"
role = "user"
[operations]
Client_pingTodos = "graphql/Client_pingTodos.graphql"
[commands]
Client_pingTodos = "todo.ping"
"#,
    );
    write("rust/Cargo.toml", "[package]\nname='ping'\nversion='1.0.0'\nedition='2021'\n[workspace]\n[features]\ngraphql=[]");
    write("rust/src/lib.rs", "");
    write(
        "web/package.json",
        r#"{
        "name":"@studio/ping", "version":"1.0.0", "files":["dist"],
        "exports":{"./graphql/*.graphql":"./dist/graphql/*.graphql"},
        "scripts":{"build":"node build.mjs"}
    }"#,
    );
    write(
        "web/build.mjs",
        r#"import { cpSync } from 'node:fs';
        cpSync('../graphql', 'dist/graphql', {recursive: true});"#,
    );
    write(
        "rust/examples/surface.rs",
        r#"fn main() { print!("{}", include_str!("surface.json")); }"#,
    );
    let mutation =
        "mutation Client_pingTodos($commandId: ID!) { pingTodos(commandId: $commandId) { ok } }";
    write("graphql/Client_pingTodos.graphql", mutation);
    let mut manifest: serde_json::Value = serde_json::from_str(client::ROLE_MANIFEST).unwrap();
    manifest["surface"] = json!({"kind":"application","name":"ping","eligible_roles":["user"],"schema_roles":["user"]});
    let status = "query Distributed_CommandStatus($commandId: ID!) { commandStatus(commandId: $commandId) { state } }";
    manifest["capabilities"]["causal_receipts"] = json!(true);
    manifest["protocol_operations"]["command_status"] = json!({
        "name":"Distributed_CommandStatus", "operation":status,
        "operation_hash":format!("sha256:{:x}", Sha256::digest(status))
    });
    manifest["commands"] = json!([{
        "version":1, "name":"todo.ping", "mutation_field":"pingTodos", "grants":["user"],
        "input":{"kind":"none"},
        "output":{"kind":"object","definition":{"name":"PingTodosPayload","fields":[
            {"name":"ok","type_name":"Boolean","nullable":false,"list":false,"item_nullable":false,"codec":"boolean"}]}},
        "operation":mutation, "operation_hash":format!("sha256:{:x}",Sha256::digest(mutation)),
        "extensions":{"version":2,"consistency":{"version":1,"kind":"succeeded"}}
    }]);
    write(
        "rust/examples/surface.json",
        &client::sealed_manifest(&manifest.to_string()),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        write("rust/check.sh", "#!/bin/sh\nexit 0\n");
        fs::set_permissions(
            root.join("rust/check.sh"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        write(
            "rust/build.rs",
            r#"fn main() { assert!(std::process::Command::new("./check.sh").status().unwrap().success()); }"#,
        );
    }
    let build = root.join("compiled");
    ok(package("build", root, &["--out", build.to_str().unwrap()]));
    assert!(fs::read_to_string(build.join("reference/commands.ts"))
        .unwrap()
        .contains("todo.ping"));
    fs::remove_dir_all(build).unwrap();
    ok(package("check", root, &[]));
    let release = root.join("release");
    ok(package("pack", root, &["--out", release.to_str().unwrap()]));
    let inventory = fs::read(release.join("inventory.json")).unwrap();
    let digest = format!("sha256:{:x}", Sha256::digest(inventory));
    ok(package("verify", &release, &["--expect", &digest]));

    // Exercise the documented directory dependency from a separate host.
    let host_dir = tempfile::tempdir().unwrap();
    let host = host_dir.path();
    client::write_document(host, "package.json", r#"{"name":"host","private":true}"#);
    client::write_document(host, "Home.graphql", "query Home { todos { id } }");
    client::write_document(
        host,
        "distributed.clients.json",
        r#"{"schema_version":1,"clients":[{"module":"$distributed","surface":"host","output":"generated","documents":["Home.graphql"]}]}"#,
    );
    let run = |dir: &Path, args: &[&str]| {
        ok(Command::new("npm")
            .current_dir(dir)
            .args(["--offline", "--ignore-scripts", "--no-audit", "--no-fund"])
            .args(args)
            .output()
            .unwrap())
    };
    run(&root.join("web"), &["run", "build"]);
    let plan = ok(Command::new(env!("CARGO_BIN_EXE_distributed"))
        .current_dir(host)
        .arg("add")
        .arg(root)
        .args([
            "--client-only",
            "--operation",
            "Client_pingTodos",
            "--apply",
        ])
        .output()
        .unwrap());
    assert!(plan.contains("npm install --install-links"));
    run(host, &["install", "--install-links"]);
    manifest["surface"] = json!({"kind":"role","name":"user"});
    client::write_document(
        host,
        "client-manifest.json",
        &client::sealed_manifest(&manifest.to_string()),
    );
    let inventory: serde_json::Value =
        serde_json::from_slice(&fs::read(host.join("distributed.clients.json")).unwrap()).unwrap();
    let selected = inventory["clients"][0]["documents"][1].as_str().unwrap();
    ok(client::generate(host, selected, &[]));
    assert!(fs::read_to_string(host.join("generated/commands.ts"))
        .unwrap()
        .contains("todo.ping"));
}

#[test]
fn native_diagnostics_require_explicit_opt_in() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for file in ["distributed.toml", "rust/Cargo.toml"] {
        client::write_document(
            root,
            file,
            &fs::read_to_string(fixture("discovery").join(file)).unwrap(),
        );
    }
    client::write_document(
        root,
        "rust/src/lib.rs",
        r#"compile_error!("private build detail");"#,
    );
    for args in [vec![], vec!["--verbose"]] {
        let result = package("build", root, &args);
        assert!(!result.status.success());
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(error.contains("Rust member"), "{error}");
        assert_eq!(error.contains("private build detail"), !args.is_empty());
    }
}
