//! Offline native builds of explicitly selected, trusted source packages.
use super::manifest::{inside, text};
use super::{pack, resolve_domain, Domain};
use crate::client_compiler::{
    compile_client, write_client_project, ClientCompileInput, ClientDocument, ClientSurfaceIdentity,
};
use crate::contracts::read_bounded_file;
use crate::lifecycle::digest_bytes;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Debug, clap::Args)]
pub struct PackageArgs {
    #[arg(default_value = ".")]
    path: PathBuf,
    /// A new output directory. Defaults to target/domain-<action>
    #[arg(long)]
    out: Option<PathBuf>,
    #[command(flatten)]
    native: Native,
}

#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Native {
    /// Show stderr from native build tools. May contain private package data.
    #[arg(long)]
    verbose: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Action {
    Build,
    Check,
    Test,
    Pack,
}

fn native_command(cwd: &Path, tool: &str) -> Command {
    let mut command = Command::new(tool);
    command
        .current_dir(cwd)
        .env("CARGO_NET_OFFLINE", "true")
        .env("npm_config_offline", "true")
        .env("npm_config_audit", "false")
        .env("npm_config_fund", "false")
        .env_remove("CARGO_REGISTRY_TOKEN")
        .env_remove("NODE_AUTH_TOKEN")
        .env_remove("NPM_TOKEN")
        .env(
            "npm_config_userconfig",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .stdin(Stdio::null());
    command
}

impl Native {
    pub(super) fn capture(
        self,
        cwd: &Path,
        tool: &str,
        args: &[&str],
        stage: &str,
    ) -> Result<Vec<u8>> {
        let mut child = native_command(cwd, tool)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(if self.verbose {
                Stdio::inherit()
            } else {
                Stdio::null()
            })
            .spawn()
            .map_err(|e| format!("{stage}: {tool}: {e}"))?;
        const LIMIT: u64 = 16 * 1024 * 1024;
        let mut buf = Vec::new();
        let output = child
            .stdout
            .take()
            .expect("piped native output")
            .take(LIMIT + 1)
            .read_to_end(&mut buf);
        if output.is_err() || buf.len() as u64 > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{stage}: could not capture bounded {tool} output").into());
        }
        let status = child.wait()?;
        if !status.success() {
            // Native output can contain source, credentials or user payloads.
            return Err(format!(
                "{stage}: {tool} failed ({}). Check the offline dependencies and native manifest.",
                status
            )
            .into());
        }
        Ok(buf)
    }
}

fn native_test(cwd: &Path, tool: &str, args: &[&str], stage: &str) -> Result<()> {
    let status = native_command(cwd, tool)
        .args(args)
        .status()
        .map_err(|e| format!("{stage}: {tool}: {e}"))?;
    if !status.success() {
        return Err(format!("{stage}: {tool} failed ({status})").into());
    }
    Ok(())
}

pub(super) fn sensitive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with('.')
        || name.contains("credential")
        || name.ends_with(".pem")
        || name.ends_with(".key")
        || matches!(
            name.as_str(),
            "id_rsa" | "id_ed25519" | "secrets" | "reference" | "node_modules"
        )
}

fn stage_source(root: &Path, dest: &Path, staging: Option<&Path>) -> Result<String> {
    let mut inputs = BTreeMap::new();
    let mut dirs = vec![PathBuf::new()];
    let mut bytes = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            if staging.is_some_and(|path| entry.path() == path) {
                continue;
            }
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "non-UTF8 source path")?;
            let path = dir.join(&name);
            if entry.file_type()?.is_symlink() {
                return Err(format!("symlink at {}", path.display()).into());
            }
            if entry.file_type()?.is_dir()
                && matches!(
                    name.as_str(),
                    ".git" | "target" | "node_modules" | "dist" | ".svelte-kit" | ".package"
                )
            {
                continue;
            }
            if name == ".gitignore" && entry.file_type()?.is_file() {
                continue;
            }
            if sensitive(&name) || name.contains(['\\', ':']) || name.chars().any(char::is_control)
            {
                return Err(format!("unexpected source path {}", path.display()).into());
            }
            if path.components().count() > 24 || inputs.len() + dirs.len() > 8192 {
                return Err("domain source tree too large".into());
            }
            if entry.file_type()?.is_dir() {
                fs::create_dir(dest.join(&path))?;
                dirs.push(path);
                continue;
            }
            let data = read_bounded_file(&entry.path(), 8 * 1024 * 1024, "domain source")?;
            bytes += data.len();
            if bytes > 64 * 1024 * 1024 {
                return Err("domain source exceeds staging limit".into());
            }
            let key = path.to_string_lossy().replace('\\', "/");
            inputs.insert(key, digest_bytes(&data));
            let staged = dest.join(path);
            fs::write(&staged, data)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = entry.metadata()?.permissions().mode() & 0o777;
                fs::set_permissions(staged, fs::Permissions::from_mode(mode))?;
            }
        }
    }
    Ok(digest_bytes(&serde_json::to_vec(&inputs)?))
}

fn compile_reference(native: Native, source: &Path, domain: &Domain, out: &Path) -> Result<()> {
    if domain.operations.is_empty() {
        return Ok(());
    }
    let reference = domain
        .reference
        .as_ref()
        .ok_or("operations require [reference] example, surface and role")?;
    let data = native.capture(
        &source.join(&domain.rust.path),
        "cargo",
        &[
            "run",
            "--quiet",
            "--locked",
            "--offline",
            "--features",
            "graphql",
            "--example",
            &reference.example,
        ],
        "reference manifest",
    )?;
    let manifest: Value = serde_json::from_slice(&data)?;
    let selector = ClientSurfaceIdentity::application(
        reference.surface.clone(),
        vec![reference.role.clone()],
        vec![reference.role.clone()],
    );
    let mut checked = BTreeSet::new();
    let mut documents = Vec::new();
    for (name, path) in &domain.operations {
        let body = text(&inside(source, path)?)?;
        if let Some(command) = domain.commands.get(name) {
            let declared = manifest["commands"]
                .as_array()
                .and_then(|list| list.iter().find(|c| c["name"] == *command))
                .ok_or_else(|| format!("reference command {command} is missing for {name}"))?;
            if declared["operation"] != body.trim() {
                return Err(format!("command {command} differs from {path}").into());
            }
            checked.insert(name.clone());
        }
        documents.push(ClientDocument::new(path, body));
    }
    let project = compile_client(ClientCompileInput::from_manifest_json(
        manifest, selector, documents,
    )?)?;
    checked.extend(project.operations.iter().map(|op| op.name.clone()));
    if checked != domain.operations.keys().cloned().collect() {
        return Err("compiled operation set differs from declarations".into());
    }
    write_client_project(out, &project)
}

fn dependencies(native: Native, rust: &Path, domain: &Domain) -> Result<BTreeMap<String, String>> {
    let metadata: Value = serde_json::from_slice(&native.capture(
        rust,
        "cargo",
        &[
            "metadata",
            "--format-version",
            "1",
            "--offline",
            "--no-deps",
        ],
        "Cargo metadata",
    )?)?;
    let pkg = metadata["packages"]
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|p| p["name"] == domain.rust.name && p["version"] == domain.version)
        })
        .ok_or("native Cargo identity changed")?;
    let mut versions = BTreeMap::new();
    for dep in pkg["dependencies"]
        .as_array()
        .ok_or("missing Cargo dependencies")?
    {
        let name = dep["name"].as_str().ok_or("missing dependency name")?;
        if dep.get("path").is_some()
            || !dep["source"]
                .as_str()
                .is_some_and(|s| s.starts_with("registry+"))
        {
            return Err(format!("non-registry Rust dependency {name}").into());
        }
        versions.insert(
            format!("cargo:{name}"),
            dep["req"].as_str().ok_or("missing requirement")?.to_owned(),
        );
    }
    Ok(versions)
}

fn client_tests(js: &Path) -> Result<()> {
    for (script, stage) in [
        ("test", "client tests"),
        ("test:preview", "browser stories"),
    ] {
        native_test(
            js,
            "npm",
            &[
                "--offline",
                "--ignore-scripts",
                "run",
                "--if-present",
                script,
            ],
            stage,
        )?;
    }
    Ok(())
}

impl PackageArgs {
    pub(super) fn quick(&self) -> Result<()> {
        let root = self.path.canonicalize()?;
        let package = resolve_domain(&root)?;
        let rust = inside(&root, &package.rust.path)?;
        native_test(
            &rust,
            "cargo",
            &["test", "--locked", "--offline", "--all-features"],
            "Rust tests",
        )?;
        let reference = tempfile::tempdir()?;
        compile_reference(self.native, &root, &package, reference.path())?;
        if let Some(client) = &package.client {
            let js = inside(&root, &client.path)?;
            self.native.capture(
                &js,
                "npm",
                &["--offline", "--ignore-scripts", "run", "build"],
                "client build",
            )?;
            client_tests(&js)?;
        }
        println!("Tested {} {} in place", package.name, package.version);
        Ok(())
    }

    pub(super) fn run(&self, action: Action) -> Result<()> {
        let root = self.path.canonicalize()?;
        let domain = resolve_domain(&root)?;
        let label = format!("{action:?}").to_lowercase();
        let output = self
            .out
            .clone()
            .unwrap_or_else(|| root.join(format!("target/domain-{label}")));
        self.execute(&root, &domain, action, &output)
            .map_err(|e| format!("{} {label}: {e}", domain.name).into())
    }

    fn execute(&self, root: &Path, domain: &Domain, action: Action, output: &Path) -> Result<()> {
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let temp = tempfile::Builder::new()
            .prefix(".domain-stage-")
            .tempdir_in(parent.canonicalize()?)?;
        // npm resolves the SDK, its peers and .bin from ancestors of the
        // staged member. An arbitrary --out must never select those tools.
        // Keep the final product beside --out for atomic promotion.
        let workspace = if let Some(client) = &domain.client {
            let target = inside(root, &format!("{}/target", client.path))?;
            fs::create_dir_all(&target)?;
            Some(
                tempfile::Builder::new()
                    .prefix("domain-build-")
                    .tempdir_in(target)?,
            )
        } else {
            None
        };
        let source = workspace.as_ref().unwrap_or(&temp).path().join("source");
        fs::create_dir(&source)?;
        let revision = stage_source(root, &source, Some(temp.path()))?;
        let copied = resolve_domain(&source)?;
        if &copied != domain {
            return Err("package changed during staging".into());
        }
        let rust = source.join(&domain.rust.path);
        let mut requirements = dependencies(self.native, &rust, domain)?;
        let product = temp.path().join("product");
        fs::create_dir(&product)?;
        let reference = temp.path().join("reference");
        if let Some(client) = &domain.client {
            let js = source.join(&client.path);
            let pkg: Value = serde_json::from_str(&text(&js.join("package.json"))?)?;
            for key in [
                "dependencies",
                "devDependencies",
                "optionalDependencies",
                "peerDependencies",
            ] {
                if let Some(deps) = pkg.get(key) {
                    for (name, version) in deps.as_object().ok_or("invalid npm dependency map")? {
                        let v = version.as_str().ok_or("invalid npm dependency")?;
                        if v.contains([':', '/', '\\']) || v.starts_with('.') {
                            return Err(format!("non-registry npm dependency {name}").into());
                        }
                        requirements.insert(format!("npm:{name}"), v.to_owned());
                    }
                }
            }
            self.native.capture(
                &js,
                "npm",
                &["--offline", "--ignore-scripts", "run", "build"],
                "client build",
            )?;
        }
        if requirements.is_empty()
            && !rust.join("Cargo.lock").exists()
            && !source.join("Cargo.lock").exists()
        {
            self.native.capture(
                &rust,
                "cargo",
                &["generate-lockfile", "--offline"],
                "standalone lock",
            )?;
        }
        let verb = if matches!(action, Action::Check | Action::Test) {
            "test"
        } else {
            "build"
        };
        let args = [verb, "--locked", "--offline", "--all-features"];
        if action == Action::Test {
            native_test(&rust, "cargo", &args, "Rust tests")?;
        } else {
            self.native.capture(&rust, "cargo", &args, "Rust member")?;
        }
        compile_reference(self.native, &source, domain, &reference)?;
        if action == Action::Test {
            if let Some(client) = &domain.client {
                client_tests(&source.join(&client.path))?;
            }
        }
        match action {
            Action::Pack | Action::Test => pack::pack_domain(
                self.native,
                &source,
                &product,
                domain,
                &revision,
                &requirements,
            )?,
            Action::Build => {
                if reference.exists() {
                    fs::rename(reference, product.join("reference"))?;
                }
                if let Some(client) = &domain.client {
                    let dist = inside(&source, &format!("{}/dist", client.path))?;
                    let destination = product.join("dist");
                    fs::create_dir(&destination)?;
                    stage_source(&dist, &destination, None)?;
                }
            }
            Action::Check => {
                println!("Checked {} {}", domain.name, domain.version);
                return Ok(());
            }
        }
        if output.try_exists()? {
            if matches!(action, Action::Pack | Action::Test)
                && text(&output.join("inventory.json"))? == text(&product.join("inventory.json"))?
            {
                return pack::verify(
                    output,
                    &digest_bytes(&fs::read(product.join("inventory.json"))?),
                );
            }
            return Err(
                format!("{} already exists, select a fresh --out", output.display()).into(),
            );
        }
        fs::rename(product, output)?;
        println!("{} {} at {}", domain.name, domain.version, output.display());
        Ok(())
    }
}
