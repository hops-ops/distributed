//! Native archives and a deterministic, content-addressed inventory.
use super::add::exported_document;
use super::build::{sensitive, Native, Result};
use super::manifest::{inside, text};
use super::{Domain, Member};
use crate::contracts::read_bounded_file;
use crate::lifecycle::digest_bytes;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Component, Path};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Archive {
    pub(super) filename: String,
    pub(super) digest: String,
    files: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct Inventory<'a> {
    schema_version: u8,
    domain: &'a Domain,
    source_revision: &'a str,
    requirements: &'a BTreeMap<String, String>,
    members: Vec<Archive>,
}

pub(super) fn archive(file: &Path, prefix: &str) -> Result<Archive> {
    let raw = read_bounded_file(file, 64 * 1024 * 1024, "domain archive")?;
    let mut files = BTreeMap::new();
    let mut tar = tar::Archive::new(GzDecoder::new(raw.as_slice()).take(128 * 1024 * 1024));
    let mut size = 0_u64;
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.strip_prefix(prefix)?.to_owned();
        let key = path.to_str().ok_or("non-UTF8 archive entry")?.to_owned();
        if key.is_empty()
            || key.contains(['\\', ':'])
            || key.chars().any(char::is_control)
            || !entry.header().entry_type().is_file()
            || !path
                .components()
                .all(|c| matches!(c,Component::Normal(part) if !sensitive(&part.to_string_lossy())))
            || key.split('/').any(|s| matches!(s, "" | "." | ".."))
        {
            return Err(format!("unexpected archive entry {key:?}").into());
        }
        if prefix == "package"
            && !key.starts_with("dist/")
            && !matches!(key.as_str(), "package.json" | "README.md" | "LICENSE")
        {
            return Err(format!("unexpected npm input {key}").into());
        }
        size = size.saturating_add(entry.size());
        if size > 64 * 1024 * 1024 || files.len() >= 8192 {
            return Err("archive expands beyond verification limit".into());
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        if files.insert(key.clone(), digest_bytes(&buf)).is_some() {
            return Err(format!("duplicate archive entry {key}").into());
        }
    }
    if files.is_empty() {
        return Err("empty package archive".into());
    }
    let filename = file
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid archive name")?
        .into();
    Ok(Archive {
        filename,
        digest: digest_bytes(&raw),
        files,
    })
}

fn verify_exports(target: &Value, files: &BTreeMap<String, String>) -> Result<()> {
    match target {
        Value::String(path) => {
            let key = path.strip_prefix("./").ok_or("non-relative export")?;
            if !key.contains('*') && !files.contains_key(key) {
                return Err(format!("missing npm export {key}").into());
            }
        }
        Value::Object(obj) => {
            for target in obj.values() {
                verify_exports(target, files)?;
            }
        }
        Value::Array(list) => {
            for target in list {
                verify_exports(target, files)?;
            }
        }
        _ => return Err("invalid npm export".into()),
    }
    Ok(())
}

fn pack_client(
    native: Native,
    root: &Path,
    dest: &Path,
    domain: &Domain,
    client: &Member,
) -> Result<Archive> {
    let js = root.join(&client.path);
    let file = format!(
        "{}-{}.tgz",
        client.name.trim_start_matches('@').replace('/', "-"),
        domain.version
    );
    native.capture(
        &js,
        "npm",
        &[
            "pack",
            "--offline",
            "--ignore-scripts",
            "--pack-destination",
            dest.to_str().ok_or("invalid output directory")?,
        ],
        "client pack",
    )?;
    check_client_archive(root, domain, client, &dest.join(file))
}

pub(super) fn check_client_archive(
    root: &Path,
    domain: &Domain,
    client: &Member,
    file: &Path,
) -> Result<Archive> {
    let artifact = archive(file, "package")?;
    let manifest = inside(root, &format!("{}/package.json", client.path))?;
    let expected_manifest = digest_bytes(text(&manifest)?.as_bytes());
    if artifact.files.get("package.json") != Some(&expected_manifest) {
        return Err("npm archive manifest differs from the package source".into());
    }
    for key in &client.exports {
        verify_exports(&client.targets[key], &artifact.files)?;
    }
    let mut expected = BTreeMap::new();
    for path in domain.operations.values() {
        let target = exported_document(client, path)?;
        let relative = target
            .strip_prefix(&format!("node_modules/{}/", client.name))
            .ok_or("invalid document target")?;
        if expected
            .insert(
                relative.to_owned(),
                digest_bytes(text(&inside(root, path)?)?.as_bytes()),
            )
            .is_some()
        {
            return Err(format!("duplicate operation target {relative}").into());
        }
    }
    let actual: BTreeMap<_, _> = artifact
        .files
        .iter()
        .filter(|(name, _)| name.ends_with(".graphql") || name.ends_with(".gql"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if actual != expected {
        return Err("npm GraphQL files differ from the declared source set".into());
    }
    Ok(artifact)
}

pub(super) fn pack_domain(
    native: Native,
    root: &Path,
    dest: &Path,
    domain: &Domain,
    revision: &str,
    requirements: &BTreeMap<String, String>,
) -> Result<()> {
    let rust = root.join(&domain.rust.path);
    let target = root.join("target/archive");
    native.capture(
        &rust,
        "cargo",
        &[
            "package",
            "--offline",
            "--locked",
            "--no-verify",
            "--target-dir",
            target.to_str().ok_or("invalid Cargo target")?,
        ],
        "crate pack",
    )?;
    let prefix = format!("{}-{}", domain.rust.name, domain.version);
    let filename = format!("{prefix}.crate");
    let file = dest.join(&filename);
    fs::copy(target.join("package").join(&filename), &file)?;
    let artifact = archive(&file, &prefix)?;
    if !artifact.files.contains_key("Cargo.toml") {
        return Err("missing packaged Cargo.toml".into());
    }
    let mut members = vec![artifact];
    if let Some(client) = &domain.client {
        members.push(pack_client(native, root, dest, domain, client)?);
    } else if !domain.operations.is_empty() {
        return Err("declared operations require a client package for native distribution".into());
    }
    let inventory = Inventory {
        schema_version: 1,
        domain,
        source_revision: revision,
        requirements,
        members,
    };
    let bytes = serde_json::to_vec_pretty(&inventory)?;
    fs::write(dest.join("inventory.json"), &bytes)?;
    verify(dest, &digest_bytes(&bytes))
}

pub(super) fn check_member_digest(root: &Path, member: &Archive) -> Result<()> {
    let file = inside(root, &member.filename)?;
    let data = read_bounded_file(&file, 64 * 1024 * 1024, "release member")?;
    if digest_bytes(&data) != member.digest {
        return Err(format!("digest mismatch for {}", member.filename).into());
    }
    Ok(())
}

pub(super) fn verify(root: &Path, expected: &str) -> Result<()> {
    let data = text(&root.join("inventory.json"))?;
    if digest_bytes(data.as_bytes()) != expected {
        return Err("inventory digest mismatch".into());
    }
    let inventory: Value = serde_json::from_str(&data)?;
    if inventory["schema_version"] != 1 {
        return Err("unknown release schema".into());
    }
    let members: Vec<Archive> = serde_json::from_value(inventory["members"].clone())?;
    let mut names = BTreeSet::from(["inventory.json".to_owned()]);
    if members.is_empty() || members.len() > 2 {
        return Err("invalid release membership".into());
    }
    for member in &members {
        if !names.insert(member.filename.clone()) {
            return Err("duplicate release member".into());
        }
        check_member_digest(root, member)?;
    }
    for entry in fs::read_dir(root)? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|_| "non-UTF8 release file")?;
        if !names.contains(&name) {
            return Err(format!("unexpected release file {name}").into());
        }
    }
    println!("Verified inventory {expected}");
    Ok(())
}
