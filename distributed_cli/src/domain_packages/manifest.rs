//! Resolve member identities from native manifests without invoking Cargo or Node.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::contracts::read_bounded_file;

#[derive(Debug, Serialize, PartialEq)]
pub struct Domain {
    pub name: String,
    pub version: String,
    pub rust: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<Reference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<Member>,
    pub operations: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub commands: BTreeMap<String, String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Member {
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exports: Vec<String>,
    #[serde(skip)]
    pub(super) targets: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema_version: u32,
    name: String,
    rust: Rust,
    reference: Option<Reference>,
    client: Option<Client>,
    #[serde(default)]
    operations: BTreeMap<String, String>,
    #[serde(default)]
    commands: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub example: String,
    pub surface: String,
    pub role: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rust {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Client {
    path: String,
    exports: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Npm {
    pub(super) name: String,
    pub(super) version: String,
    #[serde(deserialize_with = "unique_map")]
    pub(super) exports: BTreeMap<String, Value>,
}

pub(super) fn unique_map<'de, D, T>(de: D) -> Result<BTreeMap<String, T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    use serde::de::{Error, MapAccess, Visitor};
    use std::marker::PhantomData;
    struct Unique<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with unique keys")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut items = BTreeMap::new();
            while let Some((key, target)) = map.next_entry::<String, T>()? {
                if items.insert(key.clone(), target).is_some() {
                    return Err(A::Error::custom(format!("duplicate key {key}")));
                }
            }
            Ok(items)
        }
    }
    de.deserialize_map(Unique(PhantomData))
}

pub(super) fn text(path: &Path) -> Result<String, String> {
    let bytes = read_bounded_file(path, 1024 * 1024, "domain input")
        .map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|_| format!("{}: expected UTF-8", path.display()))
}

// Check every existing ancestor, even for exports whose dist/ files do not exist yet.
pub(super) fn inside(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if relative.contains(['\\', ':']) || relative.chars().any(char::is_control) {
        return Err(format!("invalid path {relative:?}"));
    }
    let mut path = root.to_owned();
    for part in relative.split('/') {
        if matches!(part, "" | "." | "..") {
            return Err(format!(
                "expected a relative path inside the package: {relative:?}"
            ));
        }
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_symlink() => return Err(format!("symlink at {}", path.display())),
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(format!("{}: {e}", path.display()))
            }
            _ => {}
        }
    }
    Ok(path)
}

fn valid_name(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn cargo_identity(root: &Path, dir: &Path) -> Result<(String, String), String> {
    // Cargo metadata can look above a checkout or resolve dependencies. Only read
    // the package and the nearest workspace declaration within this domain.
    let mut package_name = None;
    for parent in dir.ancestors().take_while(|p| p.starts_with(root)) {
        let file = parent.join("Cargo.toml");
        if parent != dir && !file.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let input = text(&file)?;
        let cargo: toml::Table = toml::from_str(&input)
            .map_err(|e: toml::de::Error| format!("{}: {}", file.display(), e.message()))?;
        if parent == dir {
            let pkg = cargo.get("package").ok_or("missing [package]")?;
            let name = pkg
                .get("name")
                .and_then(|n| n.as_str())
                .filter(|n| valid_name(n))
                .ok_or("invalid package.name")?;
            if pkg.get("workspace").is_some() {
                return Err("package.workspace redirects are not supported".into());
            }
            let version = pkg.get("version").ok_or("missing package.version")?;
            if let Some(v) = version.as_str() {
                return Ok((name.to_owned(), v.to_owned()));
            }
            if version.get("workspace").and_then(|v| v.as_bool()) != Some(true) {
                return Err("invalid package.version".into());
            }
            package_name = Some(name.to_owned());
        }
        if let Some(ws) = cargo.get("workspace") {
            let v = ws
                .get("package")
                .and_then(|p| p.get("version"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    format!("missing workspace.package.version in {}", file.display())
                })?;
            return Ok((package_name.ok_or("missing package.name")?, v.to_owned()));
        }
    }
    Err("package.version inherits from outside the domain".into())
}

fn check_target(root: &Path, value: &Value) -> Result<(), String> {
    match value {
        Value::String(s) => {
            let path = s.strip_prefix("./").ok_or("export must start with ./")?;
            inside(root, path)?;
            Ok(())
        }
        Value::Object(obj) if !obj.is_empty() => {
            obj.values().try_for_each(|v| check_target(root, v))
        }
        Value::Array(array) if !array.is_empty() => {
            array.iter().try_for_each(|v| check_target(root, v))
        }
        _ => Err("empty or invalid npm export target".into()),
    }
}

fn client_member(root: &Path, client: Client, version: &str) -> Result<Member, String> {
    let dir = inside(root, &client.path)?;
    let pkg: Npm = serde_json::from_str(&text(&dir.join("package.json"))?)
        .map_err(|e| format!("invalid client manifest (name, version or client.exports): {e}"))?;
    let name = pkg.name.strip_prefix('@').unwrap_or(&pkg.name);
    if name.matches('/').count() != usize::from(pkg.name.starts_with('@'))
        || !name.split('/').all(|s| {
            !s.starts_with('.')
                && !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
        })
    {
        return Err("invalid client.name".into());
    }
    if pkg.version != version {
        return Err(format!(
            "client.version {} disagrees with rust version {version}",
            pkg.version
        ));
    }
    let mut unique = BTreeSet::new();
    for key in &client.exports {
        if !unique.insert(key) {
            return Err(format!("client.exports: duplicate {key}"));
        }
        let value = pkg
            .exports
            .get(key)
            .ok_or_else(|| format!("client.exports: unknown {key}"))?;
        if key != "." {
            inside(
                &dir,
                key.strip_prefix("./")
                    .ok_or("invalid client.exports path")?,
            )?;
        }
        check_target(&dir, value).map_err(|e| format!("client.exports[{key}]: {e}"))?;
    }
    Ok(Member {
        name: pkg.name,
        path: client.path,
        exports: client.exports,
        targets: pkg.exports,
    })
}

impl Manifest {
    fn resolve(self, root: &Path) -> Result<Domain, String> {
        if self.schema_version != 1 {
            return Err("unsupported schema_version".into());
        }
        if !valid_name(&self.name) {
            return Err("invalid domain name".into());
        }
        let rust_dir = inside(root, &self.rust.path).map_err(|e| format!("rust.path: {e}"))?;
        let (name, version) = cargo_identity(root, &rust_dir)
            .map_err(|e| format!("{}: {e}", rust_dir.join("Cargo.toml").display()))?;
        semver::Version::parse(&version)
            .map_err(|e| format!("rust package.version in {}: {e}", rust_dir.display()))?;
        let client = self
            .client
            .map(|c| {
                let path = c.path.clone();
                client_member(root, c, &version)
                    .map_err(|e| format!("client {path}/package.json: {e}"))
            })
            .transpose()?;
        if let Some(reference) = &self.reference {
            if ![&reference.example, &reference.surface, &reference.role]
                .iter()
                .all(|s| valid_name(s))
            {
                return Err("invalid reference.example, surface or role".into());
            }
        }
        let mut bindings = BTreeSet::new();
        for (op, command) in &self.commands {
            if !self.operations.contains_key(op)
                || !command.split('.').all(valid_name)
                || !bindings.insert(command)
            {
                return Err(format!(
                    "commands.{op}: expected a unique command binding for a declared mutation"
                ));
            }
        }
        let mut files = BTreeSet::new();
        for (operation, path) in &self.operations {
            let field = format!("operations.{operation} ({path})");
            if !path.ends_with(".graphql") || !files.insert(path) {
                return Err(format!("{field}: expected a unique .graphql path"));
            }
            let source = inside(root, path)
                .and_then(|p| text(&p))
                .map_err(|e| format!("{field}: {e}"))?;
            let doc =
                async_graphql_parser::parse_query(&source).map_err(|e| format!("{field}: {e}"))?;
            let mut ops = doc.operations.iter();
            let (name, definition) = ops
                .next()
                .ok_or_else(|| format!("{field}: missing operation"))?;
            let declared = name.map(|n| n.as_str());
            use async_graphql_parser::types::OperationType;
            match (definition.node.ty, self.commands.contains_key(operation)) {
                (OperationType::Query, false) | (OperationType::Mutation, true) => {}
                _ => {
                    return Err(format!(
                        "{field}: expected a query or a mutation with a commands binding"
                    ))
                }
            }
            if declared != Some(operation.as_str()) || ops.next().is_some() {
                return Err(format!(
                    "{field}: expected exactly one matching named operation"
                ));
            }
        }
        Ok(Domain {
            name: self.name,
            version,
            rust: Member {
                name,
                path: self.rust.path,
                exports: vec![],
                targets: BTreeMap::new(),
            },
            client,
            operations: self.operations,
            reference: self.reference,
            commands: self.commands,
        })
    }
}

/// Inspect a domain without executing its build or reading host configuration.
pub fn resolve_domain(root: &Path) -> Result<Domain, String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let file = root.join("distributed.toml");
    let input = text(&file)?;
    let manifest: Manifest = toml::from_str(&input)
        .map_err(|e: toml::de::Error| format!("{}: {}", file.display(), e.message()))?;
    let name = manifest.name.clone();
    manifest
        .resolve(&root)
        .map_err(|e| format!("{name} ({}): {e}", file.display()))
}
