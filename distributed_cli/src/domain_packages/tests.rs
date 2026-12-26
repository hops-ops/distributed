use super::resolve_domain;
use std::{fs, path::Path};

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/domain-packages"
);

#[test]
fn resolve_members() {
    let single = resolve_domain(&Path::new(FIXTURES).join("discovery")).unwrap();
    assert_eq!(single.rust.name, "distributed_domain_discovery");
    assert!(single.client.is_none());
    let paired = resolve_domain(&Path::new(FIXTURES).join("notifications")).unwrap();
    assert_eq!(paired.version, "1.2.0");
    assert_eq!(paired.rust.name, "studio_inbox");
    assert_eq!(paired.client.unwrap().name, "@studio/inbox");
    assert_eq!(paired.operations.len(), 2);
}

#[test]
fn reject_version_and_export_drift() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let manifest = r#"schema_version = 1
name = "alerts"
[rust]
path = "api"
[client]
path = "web"
exports = ["."]
"#;
    fs::create_dir(root.join("api")).unwrap();
    fs::create_dir(root.join("web")).unwrap();
    fs::write(
        root.join("api/Cargo.toml"),
        "[package]\nname='alerts'\nversion='1.0.0'",
    )
    .unwrap();
    let package = r#"{"name":"alerts","version":"1.0.0","exports":{".":"./dist/index.js"}}"#;
    for (metadata, npm, reason) in [
        (
            manifest.to_owned(),
            package.replace(r#""./dist/index.js""#, r#""./one.js",".":"./two.js""#),
            "duplicate key",
        ),
        (
            manifest.to_owned(),
            package.replace("1.0.0", "2.0.0"),
            "client.version",
        ),
        (
            manifest.replace("[\".\"]", "[\".\",\".\"]"),
            package.to_owned(),
            "duplicate",
        ),
        (
            manifest.replace("[\".\"]", "[\"./absent\"]"),
            package.to_owned(),
            "unknown",
        ),
        (
            manifest.replace("\"api\"", "\"../api\""),
            package.to_owned(),
            "rust.path",
        ),
        (
            manifest.replace("\"web\"", "\"/web\""),
            package.to_owned(),
            "client",
        ),
        (
            manifest.to_owned(),
            package.replace("./dist", "./../dist"),
            "client.exports",
        ),
        (
            manifest.replace("schema_version = 1", "schema_version = 9"),
            package.to_owned(),
            "schema_version",
        ),
    ] {
        fs::write(root.join("distributed.toml"), metadata).unwrap();
        fs::write(root.join("web/package.json"), npm).unwrap();
        let err = resolve_domain(root).unwrap_err();
        assert!(
            err.contains("alerts") && err.contains("distributed.toml") && err.contains(reason),
            "{err}"
        );
    }
}

#[test]
fn workspace_version_stays_inside_the_domain() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("domain");
    fs::create_dir_all(root.join("rust")).unwrap();
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[workspace.package]\nversion='9.0.0'",
    )
    .unwrap();
    fs::write(
        root.join("distributed.toml"),
        "schema_version=1\nname='app'\n[rust]\npath='rust'",
    )
    .unwrap();
    fs::write(
        root.join("rust/Cargo.toml"),
        "[package]\nname='data'\nversion.workspace=true",
    )
    .unwrap();
    assert!(resolve_domain(&root).unwrap_err().contains("outside"));
}

fn host_plan(root: &Path) -> super::add::Plan {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        command: crate::DistributedCommands,
    }
    let args = Cli::parse_from([
        "distributed",
        "add",
        Path::new(FIXTURES).join("notifications").to_str().unwrap(),
        "--host",
        root.to_str().unwrap(),
        "--views",
        "--operation",
        "MyNotifications",
    ]);
    let crate::DistributedCommands::Add(add) = args.command else {
        unreachable!()
    };
    super::add::plan_edits(&add).unwrap()
}

fn make_host() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (file, data) in [
        ("Cargo.toml", "[package]\nname='host'\nversion='0.0.1'\n"),
        ("package.json", r#"{"name":"host","scripts":{}}"#),
        (
            "distributed.clients.json",
            r#"{"schema_version":1,"clients":[{"module":"$distributed","surface":"host","output":"generated","documents":["Home.graphql"]}]}"#,
        ),
        ("Home.graphql", "query Home { home }"),
    ] {
        fs::write(dir.path().join(file), data).unwrap();
    }
    dir
}

#[test]
fn selection_edits() {
    let tmp = make_host();
    let plan = host_plan(tmp.path());
    let preview = plan.preview();
    assert_eq!(preview.lines().filter(|l| l.starts_with('+')).count(), 3);
    assert!(
        preview.contains("studio_inbox")
            && preview.contains("@studio/inbox/dist/graphql/MyNotifications.graphql")
    );
    assert!(!preview.contains("MyNotificationPreferences"));
    plan.apply(|_| Ok(())).unwrap();
    assert!(host_plan(tmp.path()).preview().contains("No changes"));
}

#[test]
fn no_implicit_mounts() {
    let tmp = make_host();
    let plan = host_plan(tmp.path());
    for required in [
        "mounts",
        "role",
        "session variables",
        "commands",
        "menu placement",
    ] {
        assert!(plan.preview().contains(required));
    }
    plan.apply(|_| Ok(())).unwrap();
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 4);
    let inventory =
        crate::contracts::ClientInventory::from_path(tmp.path().join("distributed.clients.json"))
            .unwrap();
    assert_eq!(inventory.clients.len(), 1);
    assert!(inventory.clients[0].manifest_entrypoint.is_none());
}

#[test]
fn rollback_preserves_concurrent_edits() {
    for concurrent in [false, true] {
        let tmp = make_host();
        let root = tmp.path();
        let snapshot = |name: &str| fs::read(root.join(name)).unwrap();
        let files = ["Cargo.toml", "package.json", "distributed.clients.json"];
        let mut expected = files.map(snapshot);
        let plan = host_plan(root);
        let failure = plan
            .apply(|i| {
                if i == 1 {
                    if !concurrent {
                        return Err("injected second write failure".into());
                    }
                    fs::write(root.join("package.json"), "concurrent edit").unwrap();
                }
                Ok(())
            })
            .unwrap_err();
        assert!(failure.contains(if concurrent {
            "concurrent edit"
        } else {
            "injected"
        }));
        if concurrent {
            expected[1] = b"concurrent edit".to_vec();
        }
        assert_eq!(files.map(snapshot), expected);
        assert_eq!(fs::read_dir(root).unwrap().count(), 4);
    }
}

fn sample_archive(dir: &Path, name: &str, source: &[u8]) -> std::path::PathBuf {
    use flate2::write::GzEncoder;
    let file = dir.join("sample.tgz");
    let mut tar = tar::Builder::new(GzEncoder::new(
        fs::File::create(&file).unwrap(),
        flate2::Compression::default(),
    ));
    let mut header = tar::Header::new_gnu();
    header.set_size(source.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    tar.append_data(&mut header, name, source).unwrap();
    tar.into_inner().unwrap().finish().unwrap();
    file
}

#[test]
fn release_inventory_members() {
    let tmp = tempfile::tempdir().unwrap();
    for name in [
        "other/dist/raw.js",
        "package/.npmrc",
        "package/dist/.env",
        "package/dist/reference/index.js",
        "package/private.key",
    ] {
        let file = sample_archive(tmp.path(), name, b"unused");
        assert!(super::pack::archive(&file, "package").is_err(), "{name}");
    }
    let file = sample_archive(tmp.path(), "package/dist/index.js", b"export {};");
    let member = super::pack::archive(&file, "package").unwrap();
    let json = serde_json::to_value(&member).unwrap();
    assert_eq!(
        json["files"]["dist/index.js"],
        crate::lifecycle::digest_bytes(b"export {};")
    );
}

#[test]
fn check_member_digest() {
    let tmp = tempfile::tempdir().unwrap();
    let file = sample_archive(tmp.path(), "package/dist/index.js", b"export {};");
    let member = super::pack::archive(&file, "package").unwrap();
    super::pack::check_member_digest(tmp.path(), &member).unwrap();
    fs::write(&file, "different").unwrap();
    assert!(super::pack::check_member_digest(tmp.path(), &member).is_err());
    fs::remove_file(file).unwrap();
    assert!(super::pack::check_member_digest(tmp.path(), &member).is_err());
}

#[test]
fn domain_diagnostic_context() {
    use super::host::{diagnostic_context, package_root};
    let doc = crate::ClientDocument::new("Inbox.graphql", "query Messages { inbox } # SECRET");
    let context = diagnostic_context("member", "@studio/inbox", &doc).unwrap();
    assert_eq!(
        context,
        "host member, package @studio/inbox, operation Messages"
    );
    let bad = crate::ClientDocument::new("Inbox.graphql", "invalid SECRET");
    let error = diagnostic_context("staff", "inbox", &bad).unwrap_err();
    assert_eq!(
        error,
        "host staff, package inbox: invalid GraphQL in Inbox.graphql"
    );
    for (path, expected) in [
        (
            "node_modules/@studio/inbox/dist/graphql/List.graphql",
            Some("node_modules/@studio/inbox"),
        ),
        (
            "node_modules/inbox/dist/graphql/List.graphql",
            Some("node_modules/inbox"),
        ),
        ("src/node_modules/file.graphql", None),
        ("node_modules/@studio/file.graphql", None),
    ] {
        assert_eq!(package_root(path), expected);
    }
}

#[test]
fn apply_excludes_other_writers_through_rollback() {
    let host = make_host();
    let first = host_plan(host.path());
    let other = host_plan(host.path());
    first
        .apply(|_| {
            assert!(other.apply(|_| Ok(())).unwrap_err().contains("cannot lock"));
            Err("abort".into())
        })
        .unwrap_err();
    other.apply(|_| Ok(())).unwrap();
    assert!(other.preview().contains("npm install --install-links"));
}

#[test]
fn exact_export_overrides_are_checked_even_when_only_the_wildcard_is_selected() {
    let mut domain = resolve_domain(&Path::new(FIXTURES).join("notifications")).unwrap();
    let original = resolve_domain(&Path::new(FIXTURES).join("notifications")).unwrap();
    for target in [
        serde_json::Value::Null,
        serde_json::json!("./dist/private.graphql"),
    ] {
        let client = domain.client.as_mut().unwrap();
        client
            .targets
            .insert("./graphql/MyNotifications.graphql".into(), target);
        assert!(super::add::exported_document(client, "graphql/MyNotifications.graphql").is_err());
        assert_ne!(original, domain);
    }
}
