//! Explicit, local host edits. Planning uses only source files, never native installers.
use super::manifest::{inside, text, unique_map};
use super::{pack, resolve_domain, Member};
use crate::contracts::{validate_catalog_path, ClientInventory};
use serde::Deserialize;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use toml_edit::{DocumentMut, InlineTable, Item};

#[derive(Debug, clap::Args)]
pub struct AddArgs {
    /// Local directory containing distributed.toml
    path: PathBuf,
    /// Root of the host project
    #[arg(long, default_value = ".")]
    host: PathBuf,
    /// UI directory under the host
    #[arg(long, default_value = ".")]
    ui: String,
    /// Omit the server dependency for an existing backend
    #[arg(long)]
    client_only: bool,
    /// Include the client package's default components
    #[arg(long)]
    views: bool,
    /// Select a named GraphQL document (repeatable)
    #[arg(long)]
    operation: Vec<String>,
    /// Select an existing module in distributed.clients.json
    #[arg(long, default_value = "$distributed")]
    client: String,
    /// Install this verified npm tarball instead of linking the source directory
    #[arg(long)]
    client_archive: Option<PathBuf>,
    /// Preview only (the default)
    #[arg(long, conflicts_with = "apply")]
    dry_run: bool,
    /// Replace the selected host manifests without installing dependencies
    #[arg(long)]
    apply: bool,
    /// Require the digest printed by a previous preview
    #[arg(long, requires = "apply")]
    expect: Option<String>,
}

struct Edit {
    file: PathBuf,
    before: String,
    after: String,
    description: String,
}

pub(super) struct Plan {
    edits: Vec<Edit>,
    pending: Vec<&'static str>,
    archive_digest: Option<String>,
}

impl Plan {
    fn edit(
        &mut self,
        file: PathBuf,
        description: String,
        update: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<(), String> {
        let before = text(&file)?;
        let after = update(&before).map_err(|e| format!("{}: {e}", file.display()))?;
        self.edits.push(Edit {
            file,
            before,
            after,
            description,
        });
        Ok(())
    }

    fn digest(&self) -> String {
        let mut hash = Sha256::new();
        for edit in &self.edits {
            for input in [
                edit.file.as_os_str().as_encoded_bytes(),
                edit.before.as_bytes(),
                edit.after.as_bytes(),
            ] {
                hash.update(Sha256::digest(input));
            }
        }
        if let Some(digest) = &self.archive_digest {
            hash.update(Sha256::digest(digest.as_bytes()));
        }
        format!("{:x}", hash.finalize())
    }

    pub(super) fn preview(&self) -> String {
        let mut lines = vec![format!("Plan {}", self.digest())];
        for edit in &self.edits {
            if edit.before != edit.after {
                lines.push(format!("+ {}  {}", edit.file.display(), edit.description));
            }
        }
        if lines.len() == 1 {
            lines.push("No changes".into());
        }
        lines.push("Host decisions still required".into());
        lines.extend(self.pending.iter().map(|p| format!("  - {p}")));
        lines.join("\n")
    }

    // Stage replacements and recoverable originals on the same filesystem.
    // Lock stable directories, since rename replaces a file's inode. Editors
    // ignoring advisory locks are detected by best-effort content checks.
    pub(super) fn apply(
        &self,
        before_replace: impl Fn(usize) -> Result<(), String>,
    ) -> Result<(), String> {
        let directories: BTreeSet<_> = self
            .edits
            .iter()
            .filter_map(|edit| edit.file.parent())
            .collect();
        let mut locks = Vec::new();
        for dir in directories {
            let lock = lock_directory(dir)
                .map_err(|e| format!("cannot lock {} for distributed add: {e}", dir.display()))?;
            locks.push(lock);
        }
        let mut staged = Vec::new();
        for edit in &self.edits {
            edit.check(&edit.before)?;
            if edit.before != edit.after {
                staged.push((edit, edit.stage(&edit.before)?, edit.stage(&edit.after)?));
            }
        }
        let mut replaced = Vec::new();
        for (i, (edit, original, new)) in staged.into_iter().enumerate() {
            let write = before_replace(i)
                .and_then(|_| {
                    self.edits.iter().try_for_each(|candidate| {
                        let done = replaced
                            .iter()
                            .any(|(e, _): &(&Edit, NamedTempFile)| e.file == candidate.file);
                        candidate.check(if done {
                            &candidate.after
                        } else {
                            &candidate.before
                        })
                    })
                })
                .and_then(|_| replace(new, &edit.file));
            if let Err(mut err) = write {
                for (prior, old) in replaced.into_iter().rev() {
                    if let Err(e) = prior
                        .check(&prior.after)
                        .and_then(|_| replace(old, &prior.file))
                    {
                        err.push_str(&format!(
                            "; could not restore {}: {e}",
                            prior.file.display()
                        ));
                    }
                }
                return Err(err);
            }
            replaced.push((edit, original));
        }
        Ok(())
    }
}

fn lock_directory(dir: &Path) -> std::io::Result<fs::File> {
    #[cfg(unix)]
    let lock = fs::File::open(dir)?;
    // Windows cannot flock a directory. Keep the lock file outside the host
    // and leave it in place so concurrent callers always lock the same file.
    #[cfg(not(unix))]
    let lock = {
        let key = Sha256::digest(dir.as_os_str().as_encoded_bytes());
        fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(std::env::temp_dir().join(format!("distributed-add-{key:x}.lock")))?
    };
    fs2::FileExt::try_lock_exclusive(&lock)?;
    Ok(lock)
}

fn replace(file: NamedTempFile, path: &Path) -> Result<(), String> {
    file.persist(path)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl Edit {
    fn check(&self, expected: &str) -> Result<(), String> {
        if self.file.canonicalize().as_ref().ok() != Some(&self.file)
            || Sha256::digest(text(&self.file)?) != Sha256::digest(expected)
        {
            return Err(format!("concurrent edit to {}", self.file.display()));
        }
        Ok(())
    }

    fn stage(&self, data: &str) -> Result<NamedTempFile, String> {
        let stage = || -> std::io::Result<_> {
            let mut temp = NamedTempFile::new_in(self.file.parent().unwrap())?;
            temp.write_all(data.as_bytes())?;
            temp.as_file()
                .set_permissions(fs::metadata(&self.file)?.permissions())?;
            temp.as_file().sync_all()?;
            Ok(temp)
        };
        stage().map_err(|e| format!("{}: {e}", self.file.display()))
    }
}

fn relative(base: &Path, dest: &Path) -> Result<String, String> {
    for (up, ancestor) in base.ancestors().enumerate() {
        if let Ok(suffix) = dest.strip_prefix(ancestor) {
            let s = suffix
                .to_str()
                .ok_or("native dependency path is not UTF-8")?;
            let path = format!(
                "{}{}",
                "../".repeat(up),
                s.replace(std::path::MAIN_SEPARATOR, "/")
            );
            if path.contains(['\\', '#', '?', '%']) || path.chars().any(char::is_control) {
                return Err("ambiguous native dependency path".into());
            }
            return Ok(path);
        }
    }
    Err("domain and host must share a filesystem root".into())
}

fn cargo_dependency(input: &str, name: &str, path: &str, version: &str) -> Result<String, String> {
    let mut doc = input
        .parse::<DocumentMut>()
        .map_err(|_| "invalid Cargo.toml")?;
    if !doc.contains_key("package") {
        return Err("select a Cargo package, not a virtual workspace".into());
    }
    let exact = format!("={version}");
    let mut dep = InlineTable::new();
    dep.insert("path", path.into());
    dep.insert("version", exact.clone().into());
    let newline = if input.contains("\r\n") { "\r\n" } else { "\n" };
    let Some(item) = doc.get_mut("dependencies") else {
        return Ok(format!(
            "{input}{newline}[dependencies]{newline}{name} = {dep}{newline}"
        ));
    };
    let deps = item
        .as_table_like_mut()
        .ok_or("invalid dependencies table")?;
    for (key, value) in deps.iter() {
        let pkg = value.get("package").and_then(Item::as_str).unwrap_or(key);
        if key == name || pkg.replace('-', "_") == name.replace('-', "_") {
            if key == name
                && pkg == name
                && value.get("path").and_then(Item::as_str) == Some(path)
                && value.get("version").and_then(Item::as_str) == Some(&exact)
            {
                return Ok(input.to_owned());
            }
            return Err(format!("conflicting dependency {name}"));
        }
    }
    deps.insert(name, toml_edit::value(dep));
    let result = doc.to_string();
    Ok(if input.contains("\r\n") {
        result.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        result
    })
}

// RawValue borrows the original JSON. Insert just the selected members without
// reserializing scripts, client programs, whitespace or unrelated numbers.
fn append_json(input: &str, container: &str, additions: &str) -> String {
    let content = container[1..container.len() - 1].trim_end();
    let at = container.as_ptr() as usize - input.as_ptr() as usize + 1 + content.len();
    let sep = if content.is_empty() { "" } else { ", " };
    format!("{}{sep}{additions}{}", &input[..at], &input[at..])
}

fn npm_object(input: &str) -> Result<BTreeMap<String, &RawValue>, String> {
    let mut parser = serde_json::Deserializer::from_str(input);
    let map = unique_map(&mut parser).map_err(|e| format!("invalid package.json: {e}"))?;
    parser.end().map_err(|_| "trailing data in package.json")?;
    Ok(map)
}

fn npm_dependency(input: &str, name: &str, source: &str) -> Result<String, String> {
    let package = npm_object(input)?;
    let mut present = false;
    for key in [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ] {
        if let Some(raw) = package.get(key) {
            let deps = npm_object(raw.get())?;
            if let Some(existing) = deps.get(name) {
                if key != "dependencies"
                    || serde_json::from_str::<String>(existing.get())
                        .ok()
                        .as_deref()
                        != Some(source)
                {
                    return Err(format!("conflicting {key} entry for {name}"));
                }
                present = true;
            }
        }
    }
    if present {
        return Ok(input.to_owned());
    }
    let entry = format!("{}: {}", serde_json::json!(name), serde_json::json!(source));
    Ok(match package.get("dependencies") {
        Some(raw) => append_json(input, raw.get(), &entry),
        None => append_json(
            input,
            input.trim(),
            &format!(r#""dependencies": {{{entry}}}"#),
        ),
    })
}

pub(super) fn exported_document(client: &Member, source: &str) -> Result<String, String> {
    let file = source.rsplit('/').next().unwrap();
    let stem = file
        .strip_suffix(".graphql")
        .ok_or("invalid operation extension")?;
    let key = format!("./graphql/{file}");
    let pattern = "./graphql/*.graphql";
    let export = if client.targets.contains_key(&key) {
        &key
    } else {
        pattern
    };
    let target = client
        .targets
        .get(export)
        .and_then(|v| v.as_str())
        .filter(|_| client.exports.iter().any(|s| s == export))
        .ok_or_else(|| format!("{} does not export {key}", client.name))?;
    let target = target.strip_prefix("./").ok_or("invalid export target")?;
    let path = if export == pattern {
        if target.matches('*').count() != 1 {
            return Err(format!("ambiguous GraphQL target {target}"));
        }
        target.replace('*', stem)
    } else {
        target.to_owned()
    };
    let document = format!("node_modules/{}/{path}", client.name);
    validate_catalog_path(&document, false).map_err(|e| e.to_string())?;
    Ok(document)
}

fn check_host_sources(
    ui: &Path,
    doc: &str,
    selected: &BTreeMap<String, String>,
) -> Result<(), String> {
    let direct = ui.join(doc);
    if direct.is_file() || !doc.contains(['*', '?', '[']) {
        return check_document(ui, doc, selected);
    }

    // ClientInventory has already validated the relative pattern and rejected
    // recursive globs. A fixed-depth route glob can span a directory segment.
    let root = ui.to_str().ok_or("UI path is not UTF-8")?;
    let pattern = format!("{}/{doc}", glob::Pattern::escape(root));
    let paths = glob::glob_with(
        &pattern,
        glob::MatchOptions {
            case_sensitive: true,
            require_literal_separator: true,
            require_literal_leading_dot: true,
        },
    )
    .map_err(|e| format!("{doc}: {e}"))?;
    for (index, path) in paths.enumerate() {
        if index >= crate::contracts::MAX_CATALOG_GLOB_MATCHES {
            return Err(format!("too many matches for {doc}"));
        }
        let path = path.map_err(|e| format!("{doc}: {e}"))?;
        let relative = path
            .strip_prefix(ui)
            .ok()
            .and_then(Path::to_str)
            .ok_or("invalid matched document path")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        check_document(ui, &relative, selected)?;
    }
    Ok(())
}

fn check_document(ui: &Path, doc: &str, selected: &BTreeMap<String, String>) -> Result<(), String> {
    let file = inside(ui, doc)?;
    let parsed = async_graphql_parser::parse_query(text(&file)?)
        .map_err(|_| format!("invalid GraphQL in {doc}"))?;
    for (name, _) in parsed.operations.iter() {
        if let Some(name) = name {
            if selected.contains_key(name.as_str()) {
                return Err(format!("operation {name} already owned by {doc}"));
            }
        }
    }
    Ok(())
}

fn inventory(
    input: &str,
    ui: &Path,
    module: &str,
    selected: &BTreeMap<String, String>,
) -> Result<String, String> {
    let inventory = ClientInventory::from_json_str(input).map_err(|e| e.to_string())?;
    let index = inventory
        .clients
        .iter()
        .position(|c| c.module == module)
        .ok_or_else(|| format!("unknown client {module}"))?;
    let client = &inventory.clients[index];
    let documents: BTreeSet<_> = selected.values().collect();
    if documents.len() != selected.len() {
        return Err("multiple operations resolved to the same document".into());
    }
    // The same export can be selected by several independent programs. Only
    // operations in the selected program can collide with this edit.
    for doc in &client.documents {
        if documents.contains(doc) {
            continue;
        }
        if doc.starts_with("node_modules/") {
            if doc.contains(['*', '?']) {
                return Err(format!("conflicting package document {doc}"));
            }
            if ui.join(doc).is_file() {
                check_document(ui, doc, selected)?;
            } else if selected
                .keys()
                .any(|n| doc.ends_with(&format!("/{n}.graphql")))
            {
                return Err(format!("conflicting package document {doc}"));
            }
        } else {
            check_host_sources(ui, doc, selected)?;
        }
    }
    let extra: Vec<_> = documents
        .into_iter()
        .filter(|d| !client.documents.contains(*d))
        .collect();
    if extra.is_empty() {
        return Ok(input.to_owned());
    }
    #[derive(Deserialize)]
    struct RawInventory<'a> {
        #[serde(borrow)]
        clients: Vec<RawClient<'a>>,
    }
    #[derive(Deserialize)]
    struct RawClient<'a> {
        #[serde(borrow)]
        documents: &'a RawValue,
    }
    let raw: RawInventory = serde_json::from_str(input).map_err(|_| "invalid inventory")?;
    let additions = extra
        .iter()
        .map(|d| serde_json::json!(d).to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let new = append_json(input, raw.clients[index].documents.get(), &additions);
    ClientInventory::from_json_str(&new).map_err(|e| e.to_string())?;
    Ok(new)
}

pub(super) fn plan_edits(args: &AddArgs) -> Result<Plan, String> {
    let root = args.path.canonicalize().map_err(|e| e.to_string())?;
    let host = args.host.canonicalize().map_err(|e| e.to_string())?;
    if host.starts_with(&root) {
        return Err("host cannot be inside the package".into());
    }
    let domain = resolve_domain(&root)?;
    let mut plan = Plan {
        edits: vec![],
        pending: vec![],
        archive_digest: None,
    };
    if !args.client_only {
        let name = &domain.rust.name;
        let path = relative(&host, &root.join(&domain.rust.path))?;
        plan.edit(
            host.join("Cargo.toml"),
            format!("{name} ={} from {path}", domain.version),
            |s| cargo_dependency(s, name, &path, &domain.version),
        )?;
        plan.pending
            .push("Choose typed aggregate, handler and read model mounts and a server role");
    }
    if args.views || !args.operation.is_empty() {
        let ui = if args.ui == "." {
            host.clone()
        } else {
            inside(&host, &args.ui)?
        };
        if ui.starts_with(&root) {
            return Err("UI cannot be inside the package".into());
        }
        let client = domain.client.as_ref().ok_or("domain has no client")?;
        if args.views && !client.exports.iter().any(|e| e == "./components") {
            return Err("missing ./components export".into());
        }
        let source = if let Some(archive) = &args.client_archive {
            let archive = archive.canonicalize().map_err(|e| e.to_string())?;
            if archive.extension().and_then(|ext| ext.to_str()) != Some("tgz") {
                return Err("--client-archive requires an npm .tgz archive".into());
            }
            let verified = pack::check_client_archive(&root, &domain, client, &archive)
                .map_err(|e| format!("{}: {e}", archive.display()))?;
            plan.archive_digest = Some(verified.digest);
            archive
        } else {
            plan.pending.push("Build the client package and run npm install --install-links in the UI before client generation");
            root.join(&client.path)
        };
        let path = format!("file:{}", relative(&ui, &source)?);
        plan.edit(
            ui.join("package.json"),
            format!("{} {path}", client.name),
            |s| npm_dependency(s, &client.name, &path),
        )?;
        if args.views {
            plan.pending
                .push("Select components, island bindings and menu placement");
        }
        let mut selected = BTreeMap::new();
        for op in &args.operation {
            let file = domain
                .operations
                .get(op)
                .ok_or_else(|| format!("unknown operation {op}"))?;
            if selected
                .insert(op.clone(), exported_document(client, file)?)
                .is_some()
            {
                return Err(format!("duplicate operation {op}"));
            }
        }
        if !selected.is_empty() {
            plan.edit(
                ui.join("distributed.clients.json"),
                format!(
                    "{} {}",
                    args.client,
                    selected.values().cloned().collect::<Vec<_>>().join(", ")
                ),
                |s| inventory(s, &ui, &args.client, &selected),
            )?;
            plan.pending
                .push("Bind the authorized client role, session variables, queries and commands");
        }
    } else if args.client_only || args.client_archive.is_some() {
        return Err("--client-only and --client-archive require --operation or --views".into());
    }
    plan.pending
        .push("Review access policy, install native dependencies and update locks explicitly");
    Ok(plan)
}

impl AddArgs {
    pub(crate) fn run(&self) -> Result<(), String> {
        let plan = plan_edits(self)?;
        if self
            .expect
            .as_ref()
            .is_some_and(|expected| *expected != plan.digest())
        {
            return Err("the reviewed plan changed, preview again".into());
        }
        if self.apply {
            plan.apply(|_| Ok(()))?;
        }
        println!("{}", plan.preview());
        Ok(())
    }
}
