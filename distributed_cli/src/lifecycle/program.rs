//! Production UI identity. Inputs are the selected generated contract and the
//! files actually shipped to browsers, independent of source and build paths.

use super::build::{
    program_contract, MAX_HASHED_FILES, MAX_HASHED_FILE_BYTES, MAX_HASHED_TOTAL_BYTES,
    MAX_HASH_DEPTH,
};
use super::{validate_content_identity, LifecycleBuildReport, LifecycleProjectPlan};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const DESCRIPTOR: &str = "distributed-program.json";

pub(crate) enum UiOutput {
    Adapter(PathBuf),
    Static(PathBuf),
}

pub(crate) fn seal_project(
    output: &UiOutput,
    plan: &LifecycleProjectPlan,
    report: Option<&LifecycleBuildReport>,
) -> Result<(), Box<dyn Error>> {
    #[derive(Deserialize)]
    struct Application {
        name: String,
    }

    let (root, identity) = program_contract(plan, report)?;
    let manifest = fs::File::open(root.join(super::project::APPLICATION_OUTPUT))?;
    let application: Application = serde_json::from_reader(io::BufReader::new(manifest))?;
    seal(
        output,
        &application.name,
        identity.trim_start_matches("sha256:"),
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Program<'a> {
    version: u8,
    application: &'a str,
    contract_id: &'a str,
    program_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_id: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Serialize)]
struct Asset {
    path: String,
    sha256: String,
}

pub(crate) fn seal(
    output: &UiOutput,
    application: &str,
    contract_id: &str,
) -> Result<(), Box<dyn Error>> {
    if application.is_empty()
        || application.len() > 128
        || !application
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("invalid program application name".into());
    }
    validate_content_identity(&format!("sha256:{contract_id}"), "contract ID")?;
    let (root, client, server_id) = match output {
        UiOutput::Adapter(build) => {
            let server = files(build, false)?;
            (
                build,
                build.join("client"),
                Some(identity(&server.iter().collect::<Vec<_>>())?),
            )
        }
        UiOutput::Static(dist) => (dist, dist.clone(), None),
    };
    let assets = files(&client, true)?;
    if assets.is_empty() {
        return Err("no public UI assets to seal".into());
    }
    // Compact JSON arrays give Rust and JavaScript the same byte representation.
    let version = 1;
    let program_id = identity(&(
        version,
        application,
        contract_id,
        assets.iter().collect::<Vec<_>>(),
    ))?;
    let program = Program {
        version,
        application,
        contract_id,
        program_id,
        server_id,
        assets: assets
            .into_iter()
            .map(|(path, sha256)| Asset { path, sha256 })
            .collect(),
    };
    let bytes = serde_json::to_vec(&program)?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("UI program descriptor exceeds 4 MiB".into());
    }
    let mut temp = tempfile::NamedTempFile::new_in(root)?;
    temp.write_all(&bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    temp.persist(root.join(DESCRIPTOR))?;
    eprintln!("distributed seal: {} {}", application, program.program_id);
    Ok(())
}

fn identity(value: &impl Serialize) -> Result<String, serde_json::Error> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

fn files(root: &Path, public: bool) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    if !root.symlink_metadata()?.is_dir() {
        return Err(format!("expected a non-symlink UI directory at {}", root.display()).into());
    }
    let mut files = BTreeMap::new();
    let mut pending = vec![(root.to_owned(), String::new())];
    let mut total = 0;
    while let Some((dir, prefix)) = pending.pop() {
        if prefix.matches('/').count() > MAX_HASH_DEPTH {
            return Err("UI build exceeds directory depth limit".into());
        }
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "non-UTF-8 UI path")?;
            let path = format!("{prefix}/{name}");
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                if public || path != "/client" {
                    pending.push((entry.path(), path));
                }
                continue;
            }
            if !metadata.is_file() {
                return Err(format!("UI path {path} must be a regular file").into());
            }
            // HTML is stamped at request time. SvelteKit's polling version
            // defaults to a build timestamp.
            if prefix.is_empty() && name == DESCRIPTOR
                || public && (path == "/_app/version.json" || name.ends_with(".html"))
                || [".map", ".gz", ".br"].iter().any(|ext| name.ends_with(ext))
            {
                continue;
            }
            if public
                && (path.len() > 2048
                    || !path
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"/._~@+-".contains(&b)))
            {
                return Err(format!("unsafe public UI path {path}").into());
            }
            if files.len() >= MAX_HASHED_FILES || metadata.len() > MAX_HASHED_FILE_BYTES {
                return Err(format!("UI build exceeds hashing bounds at {path}").into());
            }
            let mut digest = Sha256::new();
            let mut file = fs::File::open(entry.path())?.take(MAX_HASHED_FILE_BYTES + 1);
            let size = io::copy(&mut file, &mut digest)?;
            total += size;
            if size != metadata.len() || total > MAX_HASHED_TOTAL_BYTES {
                return Err(format!("UI build changed or exceeded size limit at {path}").into());
            }
            if files
                .insert(path, format!("{:x}", digest.finalize()))
                .is_some()
            {
                return Err("duplicate UI path".into());
            }
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn read(root: &Path) -> Value {
        serde_json::from_slice(&fs::read(root.join(DESCRIPTOR)).unwrap()).unwrap()
    }

    #[test]
    fn program_binds_only_public_assets_and_generated_contract() {
        let dir = tempfile::tempdir().unwrap();
        let build = dir.path();
        let client = build.join("client");
        fs::create_dir_all(client.join("assets")).unwrap();
        fs::create_dir(client.join("_app")).unwrap();
        fs::create_dir(build.join("server")).unwrap();
        fs::write(build.join("server/ssr.js"), "ssr").unwrap();
        fs::write(build.join("index.js"), "index").unwrap();
        fs::write(client.join("other.wasm"), "second").unwrap();
        fs::write(client.join("assets/app.js"), "first").unwrap();
        for ignored in [
            "assets/app.js.map",
            "other.wasm.br",
            "other.wasm.gz",
            "index.html",
            "_app/version.json",
        ] {
            fs::write(client.join(ignored), "ignored").unwrap();
        }

        let adapter = UiOutput::Adapter(build.to_owned());
        let contract = "a".repeat(64);
        seal(&adapter, "todo", &contract).unwrap();
        let original = read(build);
        // Independent SHA-256 vectors computed with Node's JSON.stringify.
        assert_eq!(
            original["programId"],
            "a4b892bfe51facbd39f4fc9cda5eb9ebb9fb68387dd65aa8baa91affd7526466"
        );
        assert_eq!(
            original["serverId"],
            "7eaa95c84af2f20c3b3e02b300b914d5651f573b6411a78702d6dc498a80a6ae"
        );
        assert_eq!(original["assets"][0]["path"], "/assets/app.js");
        assert_eq!(original["assets"][1]["path"], "/other.wasm");

        fs::write(build.join("server/ssr.js"), "next").unwrap();
        seal(&adapter, "todo", &contract).unwrap();
        assert_ne!(original["serverId"], read(build)["serverId"]);
        assert_eq!(original["programId"], read(build)["programId"]);

        let dist = UiOutput::Static(client.clone());
        for _ in 0..2 {
            seal(&dist, "todo", &contract).unwrap();
            assert_eq!(original["programId"], read(&client)["programId"]);
            assert!(read(&client).get("serverId").is_none());
        }
        seal(&dist, "todo", &"b".repeat(64)).unwrap();
        assert_ne!(original["programId"], read(&client)["programId"]);
        fs::write(client.join("other.wasm"), "next").unwrap();
        seal(&dist, "todo", &contract).unwrap();
        assert_ne!(original["programId"], read(&client)["programId"]);
    }

    #[test]
    fn invalid_builds_cannot_replace_a_valid_descriptor() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let dist = UiOutput::Static(root.to_owned());
        let contract = "a".repeat(64);
        let run = || seal(&dist, "todo", &contract);
        assert!(run().is_err());
        fs::write(root.join("app.js"), "first").unwrap();
        run().unwrap();
        let original = read(root);
        assert!(seal(&dist, "invalid name", &contract).is_err());
        assert!(seal(&dist, "todo", &"A".repeat(64)).is_err());
        for name in ["#hash.js", "space name", "escape%2Fme"] {
            fs::write(root.join(name), "invalid").unwrap();
            assert!(run().is_err());
            fs::remove_file(root.join(name)).unwrap();
        }
        fs::File::create(root.join("large.js"))
            .unwrap()
            .set_len(MAX_HASHED_FILE_BYTES + 1)
            .unwrap();
        assert!(run().is_err());
        fs::remove_file(root.join("large.js")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root, root.join("link")).unwrap();
            assert!(run().is_err());
        }
        assert_eq!(original, read(root));
    }
}
