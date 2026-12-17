use fs2::FileExt;
use glob::{glob_with, MatchOptions};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::project::{APPLICATION_NODE, CLIENT_NODE};
use super::{
    digest_bytes, validate_content_identity, validate_portable_path, ArtifactNodeReceipt,
    GenerationManifest, LifecycleError, LifecycleProjectPlan, LifecycleStep, ReleaseManifest,
    GENERATED_DIRECTORY_MARKER, LIFECYCLE_CLI_EXECUTABLE_ENV,
};
use crate::contracts::MAX_CATALOG_GLOB_MATCHES;
use crate::process::ProcessGroup;

pub(super) const MAX_HASHED_FILES: usize = 8192;
pub(super) const MAX_HASHED_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const MAX_HASHED_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const MAX_HASH_DEPTH: usize = 64;
const MAX_EXECUTOR_STDERR_BYTES: usize = 64 * 1024;
const MAX_LOCK_TIMEOUT: Duration = Duration::from_secs(60);

/// Per-invocation behavior for an already resolved lifecycle project.
#[derive(Clone, Debug)]
pub struct LifecycleBuildRequest {
    /// Build in an isolated stage and report drift without activation.
    pub check: bool,
    /// Maximum time to wait for a concurrent lifecycle build.
    pub lock_timeout: Duration,
    /// Reuse verified compiler outputs during development. Checks always rebuild.
    pub incremental: bool,
    /// Optional source snapshot that must still match before activation.
    pub activation_inputs: Option<BTreeMap<String, String>>,
    /// Optional cooperative cancellation shared with a supervisor.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Whether this invocation may move the active generation pointer.
    pub activation: LifecycleActivation,
}

/// Activation policy for one coherent build.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LifecycleActivation {
    /// Install the immutable generation and atomically make it active.
    Immediate,
    /// Install the immutable generation but leave the current pointer untouched.
    /// The dev supervisor uses this while it proves replacement processes ready.
    Deferred,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildDrift {
    pub node_id: String,
    pub output: String,
    pub built_identity: String,
    pub workspace_identity: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleBuildReport {
    pub ok: bool,
    pub check: bool,
    pub graph_id: String,
    pub generation_id: String,
    pub release_id: String,
    /// Identity of generated public artifacts, independent of source-only rebuilds.
    pub compatibility_id: String,
    pub order: Vec<String>,
    pub executed: Vec<String>,
    pub drift: Vec<BuildDrift>,
    pub active_generation: Option<String>,
}

/// Stage the application manifest and, when configured, its clients.
pub fn run_lifecycle_project_build(
    project: &LifecycleProjectPlan,
    request: &LifecycleBuildRequest,
) -> Result<LifecycleBuildReport, LifecycleError> {
    build(project, request, None, |_, _| Ok(()))
}

/// The dev server may have accepted several Vite edits without publishing a
/// generation. Only its own active generation can use this newer baseline.
pub(super) struct DevEdit {
    pub serving: String,
    pub paths: BTreeSet<String>,
}

pub(super) fn build(
    project: &LifecycleProjectPlan,
    request: &LifecycleBuildRequest,
    edit: Option<DevEdit>,
    before_install: impl FnOnce(&Path, &[String]) -> Result<(), LifecycleError>,
) -> Result<LifecycleBuildReport, LifecycleError> {
    if request.lock_timeout.is_zero() || request.lock_timeout > MAX_LOCK_TIMEOUT {
        return Err(LifecycleError::new(
            "lifecycle lock timeout must be within 1ms..=60s",
        ));
    }
    let root = project.root.canonicalize().map_err(|error| {
        LifecycleError::new(format!(
            "failed to resolve lifecycle root `{}`: {error}",
            project.root.display()
        ))
    })?;
    if !root.is_dir() {
        return Err(LifecycleError::new("lifecycle root must be a directory"));
    }
    project.validate()?;
    let out = resolve_output(&root, &project.out)?;
    let out_parent = out
        .parent()
        .ok_or_else(|| LifecycleError::new("lifecycle output must have a parent directory"))?;
    if !request.check {
        fs::create_dir_all(out_parent).map_err(io_error("create lifecycle output parent"))?;
    }
    let _lock = if out_parent.exists() {
        Some(BuildLock::acquire(&root, out_parent, request.lock_timeout)?)
    } else {
        None
    };
    let previous = if request.incremental && !request.check {
        read_active_generation(&out)?
            .filter(|id| edit.as_ref().is_none_or(|edit| edit.serving == *id))
            .map(|id| load_generation(&out, project, &id))
            .transpose()?
    } else {
        None
    };
    let stage_parent = (!request.check).then_some(out_parent);
    let stage = match stage_parent {
        Some(parent) => tempfile::Builder::new()
            .prefix(".distributed-stage-")
            .tempdir_in(parent),
        None => tempfile::Builder::new()
            .prefix("distributed-check-")
            .tempdir(),
    }
    .map_err(io_error("create isolated lifecycle stage"))?;

    let mut order = Vec::new();
    let mut executed = Vec::new();
    let mut receipts = BTreeMap::<String, ArtifactNodeReceipt>::new();
    for (id, kind, step) in project.steps() {
        order.push(id.to_string());
        if request
            .cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::SeqCst))
        {
            return Err(LifecycleError::canceled("lifecycle build was canceled"));
        }
        let mut inputs = workspace_inputs(&root, id, step)?;
        let mut dependencies = BTreeMap::new();
        if let Some(app) = receipts.get(APPLICATION_NODE) {
            inputs.extend(app.output_identities.clone());
            dependencies.insert(APPLICATION_NODE.to_string(), app.receipt_id.clone());
        }
        // Client manifests may use Rust entrypoints independent of describe.
        // A fresh application receipt therefore invalidates every surface.
        let prior = previous
            .as_ref()
            .map(|(generation, root)| (&generation.receipts[id], root))
            .filter(|(old, _)| {
                old.executor_identity == step.executor.identity
                    && old.dependency_receipts == dependencies
            });
        let mut changed = None;
        if let Some((old, previous_root)) = prior {
            if old.input_identities == inputs {
                stage_verified_outputs(previous_root, stage.path(), old)?;
                receipts.insert(id.into(), old.clone());
                continue;
            }
            if id == CLIENT_NODE {
                let paths = match &edit {
                    Some(edit) => &edit.paths,
                    None => &changed_paths(&old.input_identities, &inputs),
                };
                let json = serde_json::to_string(paths)
                    .map_err(|error| LifecycleError::new(error.to_string()))?;
                // Fall back to a clean stage for edits that could exceed OS limits.
                if json.len() <= 32 * 1024 {
                    stage_verified_outputs(previous_root, stage.path(), old)?;
                    changed = Some(json);
                }
            }
        }
        execute_node(
            &root,
            stage.path(),
            id,
            step,
            request,
            &project.cli_executable,
            changed.as_deref(),
        )?;
        executed.push(id.to_string());
        let outputs = collect_node_outputs(stage.path(), step)?;
        // Vite has already delivered the markup. Keep the live document if
        // generated code and boundary ownership stayed byte-identical.
        if let (CLIENT_NODE, Some(edit), Some((old, _))) = (id, &edit, prior) {
            if outputs == old.output_identities
                && edit
                    .paths
                    .iter()
                    .all(|path| super::project::vite_edit(path))
            {
                receipts.insert(id.into(), old.clone());
                continue;
            }
        }
        let receipt = ArtifactNodeReceipt::new(id, kind, step, inputs, dependencies, outputs)?;
        receipts.insert(id.to_string(), receipt);
    }
    reject_unowned_stage_files(stage.path(), project)?;
    let generation = GenerationManifest::new(project, receipts)?;
    let release = ReleaseManifest::new(&generation)?;
    let compatibility_id = compatibility_id(&generation)?;

    let drift = if request.check {
        compare_active_outputs(&out, &generation)?
    } else {
        // Keep a failed or superseded dev build inside the disposable stage.
        before_install(&root, &executed)?;
        if request
            .cancel
            .as_ref()
            .is_some_and(|cancel| cancel.load(Ordering::SeqCst))
        {
            return Err(LifecycleError::canceled("lifecycle build was canceled"));
        }
        Vec::new()
    };
    let active_generation = if request.check {
        read_active_generation(&out)?
    } else {
        if let Some(expected) = &request.activation_inputs {
            let observed = lifecycle_input_snapshot(&root, project)?;
            if &observed != expected {
                return Err(LifecycleError::superseded(
                    "lifecycle build was superseded by newer input content before activation",
                ));
            }
        }
        write_manifest(
            stage.path(),
            "generation.json",
            &generation.canonical_bytes(project)?,
        )?;
        write_manifest(stage.path(), "release.json", &release.canonical_bytes()?)?;
        install_generation(stage, &out, &generation.generation_id)?;
        if request.activation == LifecycleActivation::Immediate {
            write_active_generation(&out, &generation.generation_id, &release.release_id)?;
            prune_generations(&out, &generation.generation_id);
            Some(generation.generation_id.clone())
        } else {
            read_active_generation(&out)?
        }
    };

    Ok(LifecycleBuildReport {
        ok: !request.check || drift.is_empty(),
        check: request.check,
        graph_id: generation.lifecycle_graph_id,
        generation_id: generation.generation_id,
        release_id: release.release_id,
        compatibility_id,
        order,
        executed,
        drift,
        active_generation,
    })
}

fn compare_active_outputs(
    out: &Path,
    generation: &GenerationManifest,
) -> Result<Vec<BuildDrift>, LifecycleError> {
    let active = read_active_generation(out)?;
    let active_root = active
        .as_ref()
        .map(|identity| out.join("generations").join(identity));
    let mut drift = Vec::new();
    for receipt in generation.receipts.values() {
        for (output, built_identity) in &receipt.output_identities {
            let active_identity = match &active_root {
                Some(root) => {
                    let path = root.join(output);
                    reject_symlink_components(out, &path, "active generation output")?;
                    match fs::symlink_metadata(&path) {
                        Ok(_) => Some(hash_path(&path, root)?),
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                        Err(error) => {
                            return Err(io_error("inspect active generation output")(error))
                        }
                    }
                }
                None => None,
            };
            if active_identity.as_ref() != Some(built_identity) {
                drift.push(BuildDrift {
                    node_id: receipt.node_id.clone(),
                    output: output.clone(),
                    built_identity: built_identity.clone(),
                    workspace_identity: active_identity,
                });
            }
        }
    }
    Ok(drift)
}

pub(super) fn changed_paths(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> BTreeSet<String> {
    before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .cloned()
        .collect()
}

fn compatibility_id(generation: &GenerationManifest) -> Result<String, LifecycleError> {
    let outputs = generation
        .receipts
        .values()
        .map(|receipt| (&receipt.node_id, &receipt.output_identities))
        .collect::<Vec<_>>();
    let bytes = serde_json::to_vec(&outputs).map_err(|error| {
        LifecycleError::new(format!("serialize compatibility identity: {error}"))
    })?;
    Ok(digest_bytes(&bytes))
}

/// Resolve the generated public contract selected by the UI build. A separate
/// packaging step uses the active generation and verifies its outputs again.
pub(super) fn program_contract(
    plan: &LifecycleProjectPlan,
    report: Option<&LifecycleBuildReport>,
) -> Result<(PathBuf, String), LifecycleError> {
    let out = resolve_output(&plan.root, &plan.out)?;
    if let Some(report) = report {
        return Ok((
            out.join("generations").join(&report.generation_id),
            report.compatibility_id.clone(),
        ));
    }
    let id = read_active_generation(&out)?.ok_or_else(|| {
        LifecycleError::new(
            "an active complete generation is required; run distributed build first",
        )
    })?;
    let (generation, root) = load_generation(&out, plan, &id)?;
    verify_outputs(plan, &root, &generation)?;
    Ok((root, compatibility_id(&generation)?))
}

fn verify_outputs(
    plan: &LifecycleProjectPlan,
    root: &Path,
    generation: &GenerationManifest,
) -> Result<(), LifecycleError> {
    for (id, _, step) in plan.steps() {
        if collect_node_outputs(root, step)? != generation.receipts[id].output_identities {
            return Err(LifecycleError::new(
                "installed generation outputs disagree with their receipts",
            ));
        }
    }
    Ok(())
}

fn load_generation(
    out: &Path,
    plan: &LifecycleProjectPlan,
    id: &str,
) -> Result<(GenerationManifest, PathBuf), LifecycleError> {
    validate_content_identity(id, "generation identity")?;
    let root = out.join("generations").join(id);
    reject_symlink_components(out, &root, "installed generation")?;
    let manifest: GenerationManifest = read_bounded_manifest(
        &root.join("generation.json"),
        "installed generation manifest",
        16,
    )?;
    manifest.validate_against(plan)?;
    if manifest.generation_id != id {
        return Err(LifecycleError::new(
            "generation pointer and manifest identity disagree",
        ));
    }
    Ok((manifest, root))
}

fn stage_verified_outputs(
    root: &Path,
    stage: &Path,
    receipt: &ArtifactNodeReceipt,
) -> Result<(), LifecycleError> {
    for (output, identity) in &receipt.output_identities {
        let source = root.join(output);
        reject_symlink_components(root, &source, "reusable output")?;
        let target = stage.join(output);
        if hash_path(&source, root)? != *identity {
            return Err(LifecycleError::new(format!(
                "active generation output {output} disagrees with its receipt"
            )));
        }
        copy_path(&source, &target)?;
        if hash_path(&target, stage)? != *identity {
            return Err(LifecycleError::new(format!(
                "copied output {output} disagrees with its receipt"
            )));
        }
    }
    Ok(())
}

fn copy_path(source: &Path, target: &Path) -> Result<(), LifecycleError> {
    let metadata = fs::symlink_metadata(source).map_err(io_error("inspect reusable output"))?;
    if metadata.file_type().is_symlink() {
        return Err(LifecycleError::new(format!(
            "reusable output `{}` must not be a symlink",
            source.display()
        )));
    }
    if metadata.is_file() {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_error("create reusable output parent"))?;
        }
        fs::copy(source, target).map_err(io_error("copy reusable output"))?;
        return Ok(());
    }
    if !metadata.is_dir() {
        return Err(LifecycleError::new("reusable output is not a regular path"));
    }
    fs::create_dir_all(target).map_err(io_error("create reusable output directory"))?;
    let mut entries = fs::read_dir(source)
        .map_err(io_error("read reusable output directory"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(io_error("read reusable output entry"))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        copy_path(&entry.path(), &target.join(entry.file_name()))?;
    }
    Ok(())
}

fn execute_node(
    root: &Path,
    stage: &Path,
    node_id: &str,
    step: &LifecycleStep,
    request: &LifecycleBuildRequest,
    cli_executable: &Path,
    changed: Option<&str>,
) -> Result<(), LifecycleError> {
    let executor = &step.executor;
    let cancel = request.cancel.as_deref();
    let root_value = root.to_string_lossy();
    let stage_value = stage.to_string_lossy();
    let args = executor
        .args
        .iter()
        .map(|arg| {
            arg.replace("{root}", &root_value)
                .replace("{stage}", &stage_value)
                .replace("{node}", node_id)
        })
        .collect::<Vec<_>>();
    let stdout = if let Some(stdout) = &executor.stdout {
        let path = stage.join(stdout);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error("create executor stdout parent"))?;
        }
        Stdio::from(File::create(path).map_err(io_error("create executor stdout output"))?)
    } else {
        Stdio::null()
    };
    let mut command = Command::new(&executor.program);
    // Never accept a partial build hint inherited from a parent shell.
    command.env_remove("DISTRIBUTED_LIFECYCLE_CHANGED");
    if let Some(paths) = changed {
        command.env("DISTRIBUTED_LIFECYCLE_CHANGED", paths);
    }
    command
        .args(args)
        .current_dir(stage)
        .env("DISTRIBUTED_LIFECYCLE_ROOT", root)
        .env("DISTRIBUTED_LIFECYCLE_STAGE", stage)
        .env("DISTRIBUTED_LIFECYCLE_NODE", node_id)
        .env(
            "DISTRIBUTED_LIFECYCLE_CHECK",
            if request.check { "1" } else { "0" },
        )
        .env(LIFECYCLE_CLI_EXECUTABLE_ENV, cli_executable)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(Stdio::piped());
    // The executor leads its own process group: `describe` blocks in `cargo
    // run`, so cancelling the leader alone would leave the compiler running.
    let mut executor_group = ProcessGroup::spawn(&mut command).map_err(|error| {
        LifecycleError::new(format!(
            "lifecycle node `{node_id}` failed to start executor `{}`: {error}",
            executor.program
        ))
    })?;
    let stderr = executor_group
        .leader()
        .stderr
        .take()
        .ok_or_else(|| LifecycleError::new("lifecycle executor stderr pipe is unavailable"))?;
    let stderr_reader = std::thread::Builder::new()
        .name(format!("lifecycle-stderr-{node_id}"))
        .spawn(move || forward_executor_stderr(stderr))
        .map_err(io_error("start lifecycle executor stderr reader"))?;
    let status = loop {
        if cancel.is_some_and(|cancel| cancel.load(Ordering::SeqCst)) {
            executor_group
                .kill()
                .map_err(io_error("cancel lifecycle executor"))?;
            let _ = finish_executor_stderr(stderr_reader);
            return Err(LifecycleError::canceled(format!(
                "lifecycle build was canceled while node `{node_id}` was running"
            )));
        }
        if let Some(status) = executor_group
            .leader()
            .try_wait()
            .map_err(io_error("inspect lifecycle executor"))?
        {
            break status;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    // Nothing the executor left running may hold its stderr pipe open.
    executor_group
        .kill()
        .map_err(io_error("stop lifecycle executor descendants"))?;
    let stderr_tail = finish_executor_stderr(stderr_reader)?;
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr_tail);
        let detail = detail.trim();
        return Err(LifecycleError::new(if detail.is_empty() {
            format!("lifecycle node `{node_id}` executor failed with {status}")
        } else {
            format!(
                "lifecycle node `{node_id}` executor failed with {status}; stderr tail:\n{detail}"
            )
        }));
    }
    Ok(())
}

fn workspace_inputs(
    root: &Path,
    id: &str,
    step: &LifecycleStep,
) -> Result<BTreeMap<String, String>, LifecycleError> {
    let mut identities = BTreeMap::new();
    for source in &step.inputs {
        let client_tree =
            id == CLIENT_NODE && super::project::client_source_tree(source, &step.inputs);
        identities.extend(hash_source(root, source, client_tree)?);
    }
    if identities.is_empty() {
        return Err(LifecycleError::new(format!(
            "lifecycle step {id} resolved no inputs"
        )));
    }
    Ok(identities)
}

fn collect_node_outputs(
    stage: &Path,
    step: &LifecycleStep,
) -> Result<BTreeMap<String, String>, LifecycleError> {
    step.outputs
        .iter()
        .map(|output| {
            let path = stage.join(output);
            reject_symlink_components(stage, &path, "generation output")?;
            Ok((output.clone(), hash_path(&path, stage)?))
        })
        .collect()
}

fn hash_source(
    base: &Path,
    source: &str,
    client_tree: bool,
) -> Result<BTreeMap<String, String>, LifecycleError> {
    validate_portable_path(source, "lifecycle source")?;
    if !source.contains(['*', '?', '[']) {
        let path = base.join(source);
        if client_tree {
            reject_symlink_components(base, &path, "client source tree")?;
            return directory_inputs(&path, base, Tree::ClientSources);
        }
        return Ok(BTreeMap::from([(
            source.to_string(),
            hash_tree(&path, base, Tree::Sources)?,
        )]));
    }
    let limit = MAX_CATALOG_GLOB_MATCHES;
    let pattern = base.join(source).to_string_lossy().into_owned();
    let matches = glob_with(
        &pattern,
        MatchOptions {
            case_sensitive: true,
            require_literal_separator: true,
            require_literal_leading_dot: true,
        },
    )
    .map_err(|error| LifecycleError::new(format!("invalid lifecycle glob: {error}")))?;
    let mut identities = BTreeMap::new();
    for result in matches {
        let path = result.map_err(|error| LifecycleError::new(error.to_string()))?;
        if identities.len() >= limit || identities.len() >= MAX_HASHED_FILES {
            return Err(LifecycleError::new(format!(
                "lifecycle source glob `{source}` exceeds its match limit"
            )));
        }
        let relative = portable_relative(base, &path)?;
        identities.insert(relative, hash_tree(&path, base, Tree::Sources)?);
    }
    if identities.is_empty() {
        return Err(LifecycleError::new(format!(
            "lifecycle source glob `{source}` matched no files"
        )));
    }
    Ok(identities)
}

pub(super) fn lifecycle_input_snapshot(
    root: &Path,
    plan: &LifecycleProjectPlan,
) -> Result<BTreeMap<String, String>, LifecycleError> {
    let mut snapshot = BTreeMap::new();
    for (id, _, step) in plan.steps() {
        snapshot.extend(workspace_inputs(root, id, step)?);
    }
    Ok(snapshot)
}

#[derive(Clone, Copy, PartialEq)]
enum Tree {
    Sources,
    ClientSources,
    Output,
}

fn hash_path(path: &Path, base: &Path) -> Result<String, LifecycleError> {
    hash_tree(path, base, Tree::Output)
}

fn hash_tree(path: &Path, base: &Path, tree: Tree) -> Result<String, LifecycleError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        LifecycleError::new(format!(
            "required lifecycle path `{}` is unavailable: {error}",
            path.display()
        ))
    })?;
    if metadata.file_type().is_symlink() {
        return Err(LifecycleError::new(format!(
            "lifecycle path `{}` must not be a symlink",
            path.display()
        )));
    }
    if metadata.is_file() {
        if metadata.len() > MAX_HASHED_FILE_BYTES {
            return Err(LifecycleError::new(format!(
                "lifecycle file `{}` exceeds the 64 MiB hashing bound",
                path.display()
            )));
        }
        let mut file = File::open(path).map_err(io_error("open lifecycle file"))?;
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.read_to_end(&mut bytes)
            .map_err(io_error("read lifecycle file"))?;
        return Ok(digest_bytes(&bytes));
    }
    if !metadata.is_dir() {
        return Err(LifecycleError::new(format!(
            "lifecycle path `{}` is not a regular file or directory",
            path.display()
        )));
    }
    let identities = directory_inputs(path, base, tree)?;
    let bytes =
        serde_json::to_vec(&identities).map_err(|error| LifecycleError::new(error.to_string()))?;
    Ok(digest_bytes(&bytes))
}

fn directory_inputs(
    path: &Path,
    base: &Path,
    tree: Tree,
) -> Result<BTreeMap<String, String>, LifecycleError> {
    let mut files = Vec::new();
    let mut total_bytes = 0;
    collect_regular_files(path, &mut files, &mut total_bytes, 0, tree)?;
    if files.len() > MAX_HASHED_FILES {
        return Err(LifecycleError::new(format!(
            "lifecycle directory `{}` exceeds the file bound",
            path.display()
        )));
    }
    let mut identities = BTreeMap::new();
    for file in files {
        let relative = portable_relative(base, &file)?;
        identities.insert(relative, hash_path(&file, base)?);
    }
    Ok(identities)
}

fn collect_regular_files(
    path: &Path,
    files: &mut Vec<PathBuf>,
    total_bytes: &mut u64,
    depth: usize,
    tree: Tree,
) -> Result<(), LifecycleError> {
    if depth > MAX_HASH_DEPTH {
        return Err(LifecycleError::new(format!(
            "lifecycle directory `{}` exceeds the depth bound",
            path.display()
        )));
    }
    if tree != Tree::Output && path.join(GENERATED_DIRECTORY_MARKER).is_file() {
        return Ok(());
    }
    let mut entries = fs::read_dir(path)
        .map_err(io_error("read lifecycle directory"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(io_error("read lifecycle directory entry"))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let file_type = entry
            .file_type()
            .map_err(io_error("inspect lifecycle entry"))?;
        if file_type.is_symlink() {
            return Err(LifecycleError::new(format!(
                "lifecycle path `{}` must not contain symlinks",
                entry.path().display()
            )));
        }
        if file_type.is_dir() {
            collect_regular_files(&entry.path(), files, total_bytes, depth + 1, tree)?;
        } else if file_type.is_file() {
            if tree == Tree::ClientSources && !super::project::client_source(&entry.path()) {
                continue;
            }
            *total_bytes = total_bytes.saturating_add(
                entry
                    .metadata()
                    .map_err(io_error("inspect lifecycle file"))?
                    .len(),
            );
            if *total_bytes > MAX_HASHED_TOTAL_BYTES {
                return Err(LifecycleError::new(format!(
                    "lifecycle directory `{}` exceeds the total byte bound",
                    path.display()
                )));
            }
            files.push(entry.path());
        } else {
            return Err(LifecycleError::new(format!(
                "lifecycle path `{}` contains a special file",
                entry.path().display()
            )));
        }
        if files.len() > MAX_HASHED_FILES {
            return Err(LifecycleError::new(format!(
                "lifecycle directory `{}` exceeds the file bound",
                path.display()
            )));
        }
    }
    Ok(())
}

fn reject_unowned_stage_files(
    stage: &Path,
    plan: &LifecycleProjectPlan,
) -> Result<(), LifecycleError> {
    let outputs = plan
        .steps()
        .flat_map(|(_, _, step)| step.outputs.iter())
        .map(Path::new)
        .collect::<Vec<_>>();
    let mut files = Vec::new();
    let mut total_bytes = 0;
    collect_regular_files(stage, &mut files, &mut total_bytes, 0, Tree::Output)?;
    for file in files {
        let relative = portable_relative(stage, &file)?;
        let relative_path = Path::new(&relative);
        if !outputs
            .iter()
            .any(|output| relative_path == *output || relative_path.starts_with(output))
        {
            return Err(LifecycleError::new(format!(
                "executor produced unowned staged output `{relative}`"
            )));
        }
    }
    Ok(())
}

fn install_generation(
    stage: tempfile::TempDir,
    out: &Path,
    generation_id: &str,
) -> Result<(), LifecycleError> {
    let generations = out.join("generations");
    reject_symlink_components(out, &generations, "generations directory")?;
    fs::create_dir_all(&generations).map_err(io_error("create generations directory"))?;
    let target = generations.join(generation_id);
    if target.exists() {
        let staged_identity = hash_path(stage.path(), stage.path())?;
        let active_identity = hash_path(&target, &target)?;
        if staged_identity != active_identity {
            return Err(LifecycleError::new(
                "existing generation directory disagrees with its content identity",
            ));
        }
    } else {
        fs::rename(stage.path(), &target).map_err(|error| {
            LifecycleError::new(format!(
                "failed to atomically install generation `{generation_id}`: {error}"
            ))
        })?;
    }
    Ok(())
}

fn write_active_generation(
    out: &Path,
    generation_id: &str,
    release_id: &str,
) -> Result<(), LifecycleError> {
    let active = serde_json::to_vec(&serde_json::json!({
        "schema_version": 1,
        "generation_id": generation_id,
        "release_id": release_id,
        "path": format!("generations/{generation_id}")
    }))
    .map_err(|error| LifecycleError::new(error.to_string()))?;
    fs::create_dir_all(out).map_err(io_error("create lifecycle output"))?;
    let mut pointer = tempfile::NamedTempFile::new_in(out)
        .map_err(io_error("create active generation pointer"))?;
    pointer
        .write_all(&active)
        .map_err(io_error("write active generation pointer"))?;
    pointer
        .as_file()
        .sync_all()
        .map_err(io_error("sync active generation pointer"))?;
    pointer
        .persist(out.join("active.json"))
        .map_err(|error| io_error("activate generation pointer")(error.error))?;
    Ok(())
}

/// Atomically activate an already-installed immutable generation.
///
/// The IDs are checked against both manifests before the pointer can move, so
/// callers cannot relabel an arbitrary directory as a coherent generation.
pub fn activate_lifecycle_project_generation(
    project: &LifecycleProjectPlan,
    report: &LifecycleBuildReport,
    lock_timeout: Duration,
) -> Result<(), LifecycleError> {
    if lock_timeout.is_zero() || lock_timeout > MAX_LOCK_TIMEOUT {
        return Err(LifecycleError::new(
            "lifecycle lock timeout must be within 1ms..=60s",
        ));
    }
    validate_content_identity(&report.release_id, "release identity")?;
    let root = project.root.canonicalize().map_err(|error| {
        LifecycleError::new(format!("failed to resolve lifecycle root: {error}"))
    })?;
    let out = resolve_output(&root, &project.out)?;
    fs::create_dir_all(&out).map_err(io_error("create lifecycle output"))?;
    let out_parent = out
        .parent()
        .ok_or_else(|| LifecycleError::new("lifecycle output must have a parent directory"))?;
    let _lock = BuildLock::acquire(&root, out_parent, lock_timeout)?;
    let (generation, generation_root) = load_generation(&out, project, &report.generation_id)?;
    verify_outputs(project, &generation_root, &generation)?;
    let release: ReleaseManifest = read_bounded_manifest(
        &generation_root.join("release.json"),
        "installed release manifest",
        16,
    )?;
    if release != ReleaseManifest::new(&generation)? || release.release_id != report.release_id {
        return Err(LifecycleError::new(
            "installed lifecycle manifests disagree with the requested activation",
        ));
    }
    ensure_activation_predecessor(
        &out,
        report.active_generation.as_deref(),
        &report.generation_id,
    )?;
    write_active_generation(&out, &report.generation_id, &report.release_id)?;
    prune_generations(&out, &report.generation_id);
    Ok(())
}

/// Remove the installed generations nothing can read any more.
///
/// Kept: the generation that was just activated, and every generation a
/// running `dev` session names in its state file: the one it serves, the one
/// it is switching to, and the one each of its processes was started with (a
/// UI server that is not restarted keeps resolving the generation it started
/// on). Every other generation is unreachable: nothing serves it, and
/// activation refuses a generation built before the pointer last moved.
///
/// The caller holds the build lock and has moved the pointer. A generation
/// that cannot be removed is reported and left for the next activation.
fn prune_generations(out: &Path, active: &str) {
    let Some(mut keep) = super::dev::generations_in_use(out) else {
        return;
    };
    keep.insert(active.to_string());
    let Ok(entries) = fs::read_dir(out.join("generations")) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(generation) = name.to_str() else {
            continue;
        };
        if keep.contains(generation)
            || validate_content_identity(generation, "generation").is_err()
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        if let Err(error) = fs::remove_dir_all(entry.path()) {
            eprintln!("lifecycle: could not remove unused generation `{generation}`: {error}");
        }
    }
}

fn ensure_activation_predecessor(
    out: &Path,
    expected: Option<&str>,
    generation_id: &str,
) -> Result<(), LifecycleError> {
    let observed = read_active_generation(out)?;
    if observed.as_deref() == expected || observed.as_deref() == Some(generation_id) {
        return Ok(());
    }
    Err(LifecycleError::superseded(format!(
        "lifecycle activation for generation `{generation_id}` was superseded: expected active generation `{}`, found `{}`",
        expected.unwrap_or("none"),
        observed.as_deref().unwrap_or("none")
    )))
}

fn read_bounded_manifest<T: for<'de> Deserialize<'de>>(
    path: &Path,
    label: &str,
    max_mib: u64,
) -> Result<T, LifecycleError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| LifecycleError::new(format!("failed to inspect {label}: {error}")))?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() > max_mib * 1024 * 1024
    {
        return Err(LifecycleError::new(format!(
            "{label} must be a regular non-symlink file no larger than {max_mib} MiB"
        )));
    }
    let bytes = fs::read(path)
        .map_err(|error| LifecycleError::new(format!("failed to read {label}: {error}")))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| LifecycleError::new(format!("failed to parse {label}: {error}")))
}

fn write_manifest(stage: &Path, name: &str, bytes: &[u8]) -> Result<(), LifecycleError> {
    fs::write(stage.join(name), bytes).map_err(io_error("write lifecycle manifest"))
}

fn read_active_generation(out: &Path) -> Result<Option<String>, LifecycleError> {
    #[derive(Deserialize)]
    struct Pointer {
        generation_id: String,
    }

    let path = out.join("active.json");
    if !path
        .try_exists()
        .map_err(io_error("inspect active generation pointer"))?
    {
        return Ok(None);
    }
    let pointer: Pointer = read_bounded_manifest(&path, "active generation pointer", 1)?;
    validate_content_identity(&pointer.generation_id, "active generation")?;
    Ok(Some(pointer.generation_id))
}

#[derive(Debug)]
struct BuildLock {
    file: File,
}

impl BuildLock {
    fn acquire(root: &Path, directory: &Path, timeout: Duration) -> Result<Self, LifecycleError> {
        let identity = digest_bytes(root.to_string_lossy().as_bytes());
        let name = format!("distributed-lifecycle-{}.lock", &identity[7..23]);
        let path = directory.join(name);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(io_error("open lifecycle process lock"))?;
        let started = Instant::now();
        loop {
            match file.try_lock_exclusive() {
                Ok(()) => return Ok(Self { file }),
                Err(error) if lock_is_contended(&error) => {
                    if started.elapsed() >= timeout {
                        return Err(LifecycleError::new(format!(
                            "timed out after {}ms waiting for lifecycle process lock",
                            timeout.as_millis()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(io_error("acquire lifecycle process lock")(error)),
            }
        }
    }
}

fn lock_is_contended(error: &std::io::Error) -> bool {
    error.kind() == std::io::ErrorKind::WouldBlock
        || error.raw_os_error() == fs2::lock_contended_error().raw_os_error()
}

impl Drop for BuildLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub(super) fn resolve_output(root: &Path, path: &Path) -> Result<PathBuf, LifecycleError> {
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(LifecycleError::new(
            "lifecycle output must not contain parent-directory components",
        ));
    }
    let output = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    if output == root || !output.starts_with(root) {
        return Err(LifecycleError::new(
            "lifecycle output must be a child of the lifecycle root",
        ));
    }
    reject_symlink_components(root, &output, "lifecycle output")?;
    let mut ancestor = output.as_path();
    while !ancestor.exists() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| LifecycleError::new("lifecycle output has no existing ancestor"))?;
    }
    let resolved_ancestor = ancestor
        .canonicalize()
        .map_err(io_error("resolve lifecycle output ancestor"))?;
    if !resolved_ancestor.starts_with(root) {
        return Err(LifecycleError::new(
            "lifecycle output escapes lifecycle root",
        ));
    }
    Ok(output)
}

fn reject_symlink_components(root: &Path, path: &Path, label: &str) -> Result<(), LifecycleError> {
    let relative = path
        .strip_prefix(root)
        .map_err(|_| LifecycleError::new(format!("{label} escapes lifecycle root")))?;
    let mut candidate = root.to_path_buf();
    for component in relative.components() {
        candidate.push(component);
        match fs::symlink_metadata(&candidate) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(LifecycleError::new(format!(
                    "{label} `{}` crosses a symlink",
                    candidate.display()
                )));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(error) => return Err(io_error("inspect lifecycle path component")(error)),
        }
    }
    Ok(())
}

fn portable_relative(base: &Path, path: &Path) -> Result<String, LifecycleError> {
    let relative = path.strip_prefix(base).map_err(|_| {
        LifecycleError::new(format!("path `{}` escapes lifecycle root", path.display()))
    })?;
    let value = relative.to_str().ok_or_else(|| {
        LifecycleError::new(format!("path `{}` is not valid UTF-8", relative.display()))
    })?;
    validate_portable_path(value, "lifecycle path")?;
    Ok(value.to_string())
}

fn forward_executor_stderr(mut stderr: impl Read) -> std::io::Result<Vec<u8>> {
    let mut tail = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let count = stderr.read(&mut chunk)?;
        if count == 0 {
            return Ok(tail);
        }
        let _ = std::io::stderr().write_all(&chunk[..count]);
        tail.extend_from_slice(&chunk[..count]);
        if tail.len() > MAX_EXECUTOR_STDERR_BYTES {
            tail.drain(..tail.len() - MAX_EXECUTOR_STDERR_BYTES);
        }
    }
}

fn finish_executor_stderr(
    reader: std::thread::JoinHandle<std::io::Result<Vec<u8>>>,
) -> Result<Vec<u8>, LifecycleError> {
    reader
        .join()
        .map_err(|_| LifecycleError::new("lifecycle executor stderr reader panicked"))?
        .map_err(io_error("read lifecycle executor stderr"))
}

fn io_error(label: &'static str) -> impl FnOnce(std::io::Error) -> LifecycleError {
    move |error| LifecycleError::new(format!("{label}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::plan::MAX_EXECUTOR_ARGS;
    use crate::lifecycle::plan::{test_plan, LifecycleErrorReason};
    use crate::lifecycle::{LifecycleDevConfig, LifecycleExecutor};

    #[cfg(unix)]
    #[test]
    fn lifecycle_executor_receives_exact_cli_path_including_spaces() {
        let fixture = tempfile::tempdir().expect("create executor fixture");
        let stage = fixture.path().join("stage");
        fs::create_dir_all(&stage).expect("create executor stage");
        let script = fixture.path().join("print-cli.sh");
        fs::write(
            &script,
            "#!/bin/sh\nprintf '%s' \"$DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE\"\n",
        )
        .expect("write executor script");
        let cli = fixture.path().join("cli with spaces").join("distributed");
        let mut outputs = BTreeSet::new();
        outputs.insert("cli-path.txt".to_string());

        execute_node(
            fixture.path(),
            &stage,
            "clients",
            &LifecycleStep {
                inputs: BTreeSet::new(),
                outputs,
                executor: LifecycleExecutor {
                    identity: "sha256:executor".to_string(),
                    // Run the script through `sh` instead of exec-ing it: a
                    // freshly written executable can fail with ETXTBSY while a
                    // concurrently forked test child still holds its write fd.
                    program: "/bin/sh".to_string(),
                    args: vec![script.to_string_lossy().into_owned()],
                    stdout: Some("cli-path.txt".to_string()),
                },
            },
            &LifecycleBuildRequest {
                check: false,
                incremental: false,
                lock_timeout: Duration::from_secs(1),
                activation_inputs: None,
                cancel: None,
                activation: LifecycleActivation::Immediate,
            },
            &cli,
            None,
        )
        .expect("executor should receive the initiating CLI identity");
        assert_eq!(
            fs::read_to_string(stage.join("cli-path.txt")).unwrap(),
            cli.to_string_lossy()
        );
    }

    #[test]
    fn only_vite_assets_in_implicit_client_trees_skip_invalidation() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let mut provenance = BTreeSet::from(["ui/distributed.clients.json".into()]);
        let hash = |source, sources: &BTreeSet<String>| {
            hash_source(
                root,
                source,
                super::super::project::client_source_tree(source, sources),
            )
            .unwrap()
        };
        for source in ["ui/src/routes", "ui/src/lib"] {
            let dir = root.join(source).join("nested");
            fs::create_dir_all(&dir).unwrap();
            let initial = hash(source, &provenance);
            for name in ["app.css", "font.woff2", "icon.SVG", "video.webm"] {
                fs::write(dir.join(name), name).unwrap();
            }
            assert_eq!(hash(source, &provenance), initial);
            for name in [
                "+page.svelte",
                "a.graphql",
                "b.gql",
                "b.gql.bindings.js",
                "helper.ts",
                "data.json",
            ] {
                let before = hash(source, &provenance);
                fs::write(dir.join(name), name).unwrap();
                assert_ne!(hash(source, &provenance), before, "{name}");
            }
        }
        let file = "ui/src/lib/nested/app.css";
        let declared = [file, "ui/src/lib/nested/*.css", "ui/src/lib/nested"];
        let before = declared.map(|source| hash(source, &provenance));
        provenance.clear();
        let full_tree = hash("ui/src/lib", &provenance);
        fs::write(root.join(file), "updated").unwrap();
        assert_ne!(hash("ui/src/lib", &provenance), full_tree);
        provenance.insert("ui/distributed.clients.json".into());
        for (source, before) in declared.into_iter().zip(before) {
            assert_ne!(hash(source, &provenance), before, "{source}");
        }
    }

    #[test]
    fn a_generated_directory_is_not_a_lifecycle_input() {
        let fixture = tempfile::tempdir().expect("create source fixture");
        let lib = fixture.path().join("lib");
        fs::create_dir_all(lib.join("pkg")).unwrap();
        fs::write(lib.join("app.ts"), "export {};\n").unwrap();
        fs::write(lib.join("pkg/module.wasm"), "first").unwrap();
        let identity = || hash_source(fixture.path(), "lib", false).unwrap();

        let unmarked = identity();
        fs::write(lib.join("pkg/module.wasm"), "second").unwrap();
        assert_ne!(identity(), unmarked, "an ordinary directory is an input");

        fs::write(lib.join("pkg").join(GENERATED_DIRECTORY_MARKER), "").unwrap();
        let marked = identity();
        let output = hash_path(&lib, fixture.path()).unwrap();
        fs::write(lib.join("pkg/module.wasm"), "third").unwrap();
        assert_ne!(
            hash_path(&lib, fixture.path()).unwrap(),
            output,
            "an output must include every generated byte"
        );
        fs::remove_file(lib.join("pkg/module.wasm")).unwrap();
        assert_eq!(identity(), marked, "a generated directory is not");

        fs::write(lib.join("app.ts"), "export const changed = true;\n").unwrap();
        assert_ne!(identity(), marked, "its siblings still are");
    }

    #[test]
    fn activation_removes_the_generations_nothing_reads() {
        let generation = |digit: &str| format!("sha256:{}", digit.repeat(64));
        let installed = |out: &Path| {
            fs::read_dir(out.join("generations"))
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect::<BTreeSet<_>>()
        };
        let fixture = |state: Option<&str>| {
            let fixture = tempfile::tempdir().expect("create generation store");
            for name in ["1", "2", "3", "4"].map(generation) {
                fs::create_dir_all(fixture.path().join("generations").join(name)).unwrap();
            }
            fs::create_dir_all(fixture.path().join("generations/not-a-generation")).unwrap();
            if let Some(state) = state {
                fs::write(fixture.path().join("dev.json"), state).unwrap();
            }
            fixture
        };

        // No session: only the active generation is read.
        let store = fixture(None);
        prune_generations(store.path(), &generation("4"));
        assert_eq!(
            installed(store.path()),
            BTreeSet::from([generation("4"), "not-a-generation".to_string()])
        );

        // A session switching from 2 to 4 whose `ui` process started on 1.
        let state = serde_json::json!({
            "schemaVersion": 1,
            "phase": "preparing",
            "active": { "generationId": generation("2") },
            "pending": { "generationId": generation("4") },
            "members": { "ui": { "instanceId": "member-x", "generationId": generation("1") } },
        })
        .to_string();
        let store = fixture(Some(&state));
        prune_generations(store.path(), &generation("4"));
        assert_eq!(
            installed(store.path()),
            BTreeSet::from([
                generation("1"),
                generation("2"),
                generation("4"),
                "not-a-generation".to_string()
            ])
        );

        // A session whose state cannot be read: nothing is known to be unused.
        let store = fixture(Some("{"));
        prune_generations(store.path(), &generation("4"));
        assert_eq!(installed(store.path()).len(), 5);
    }

    #[test]
    fn activation_rejects_an_advanced_generation() {
        let fixture = tempfile::tempdir().expect("create activation fixture");
        let out = fixture.path();
        let [prior, active, next] = [b"a", b"b", b"c"].map(|name| digest_bytes(name));
        write_active_generation(out, &active, &digest_bytes(b"release-b"))
            .expect("write advanced generation");

        let error = ensure_activation_predecessor(out, Some(&prior), &next)
            .expect_err("a stale deferred activation must be rejected");
        assert_eq!(error.reason(), LifecycleErrorReason::Superseded);
        assert!(error.message().contains(&prior));
        assert!(error.message().contains(&active));

        ensure_activation_predecessor(out, Some(&active), &next)
            .expect("the observed predecessor may advance");
        ensure_activation_predecessor(out, Some(&prior), &active)
            .expect("activating the already-active generation is idempotent");
    }

    #[test]
    fn concurrent_build_lock_wait_is_bounded() {
        let root = tempfile::tempdir().expect("create lock fixture root");
        let _first = BuildLock::acquire(root.path(), root.path(), Duration::from_millis(100))
            .expect("acquire first lifecycle lock");
        assert!(fs::read_dir(root.path()).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".lock")));
        let error = BuildLock::acquire(root.path(), root.path(), Duration::from_millis(20))
            .expect_err("second lifecycle lock should time out");
        assert!(error.message().contains("timed out"));
    }

    #[test]
    fn directory_file_bound_fails_closed_for_every_caller() {
        let root = tempfile::tempdir().expect("create file-bound fixture root");
        fs::write(root.path().join("overflow.txt"), b"overflow").unwrap();
        let mut files = vec![PathBuf::new(); MAX_HASHED_FILES];
        let mut total_bytes = 0;

        let error =
            collect_regular_files(root.path(), &mut files, &mut total_bytes, 0, Tree::Output)
                .expect_err("file bound must reject rather than truncate");
        assert!(error.message().contains("exceeds the file bound"));
    }

    fn executor(plan: &mut LifecycleProjectPlan) -> &mut LifecycleExecutor {
        &mut plan.manifest.executor
    }
    type BuildConfigEdit = fn(&mut LifecycleProjectPlan);

    /// Each rule a build configuration and its executors must satisfy.
    #[test]
    fn a_build_configuration_that_breaks_a_rule_is_refused() {
        test_plan().validate().unwrap();
        let rows: [(&str, BuildConfigEdit, &str); 10] = [
            (
                "reserved output",
                |c| {
                    c.manifest.outputs.insert("generation.json".into());
                },
                "overlapping lifecycle output",
            ),
            (
                "mixed sources",
                |c| c.source.cli = crate::lifecycle::digest_bytes(b"other"),
                "mixed Distributed source identities",
            ),
            (
                "overlapping outputs",
                |c| {
                    c.manifest.outputs.insert("generated/nested".into());
                },
                "overlapping lifecycle output",
            ),
            (
                "recursive input",
                |c| {
                    c.manifest.inputs.insert("src/**/*.rs".into());
                },
                "recursive catalog glob",
            ),
            (
                "identity that is not a digest",
                |c| executor(c).identity = "v1".into(),
                "lifecycle executor identity must be a sha256",
            ),
            (
                "blank program",
                |c| executor(c).program = " ".into(),
                "lifecycle executor program must be",
            ),
            (
                "too many arguments",
                |c| executor(c).args = vec![String::new(); MAX_EXECUTOR_ARGS + 1],
                "exceeds argument bounds",
            ),
            (
                "NUL argument",
                |c| executor(c).args = vec!["a\0".into()],
                "contains a NUL argument",
            ),
            (
                "escaping stdout",
                |c| executor(c).stdout = Some("../out.json".into()),
                "escapes the lifecycle root",
            ),
            (
                "invalid dev section",
                |c| {
                    c.dev = Some(LifecycleDevConfig {
                        poll_ms: 0,
                        debounce_ms: 1,
                        shutdown_ms: 1,
                        prepare_ms: 1,
                        processes: BTreeMap::new(),
                    })
                },
                "poll interval must be within",
            ),
        ];
        for (name, edit, expected) in rows {
            let mut config = test_plan();
            edit(&mut config);
            let error = config.validate().unwrap_err().to_string();
            assert!(error.contains(expected), "{name}: {error}");
        }
    }

    /// Reused outputs are copied as regular files and directories only.
    #[test]
    fn reused_outputs_copy_regular_trees_and_refuse_links() {
        let fixture = tempfile::tempdir().unwrap();
        let source = fixture.path().join("previous/clients");
        fs::create_dir_all(source.join("nested")).unwrap();
        fs::write(source.join("nested/a.ts"), "a").unwrap();
        let target = fixture.path().join("stage/clients");
        copy_path(&source, &target).unwrap();
        assert_eq!(fs::read_to_string(target.join("nested/a.ts")).unwrap(), "a");

        let error = copy_path(&fixture.path().join("absent"), &target).unwrap_err();
        assert!(
            error.to_string().contains("inspect reusable output"),
            "{error}"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(source.join("nested/a.ts"), source.join("link.ts")).unwrap();
            let error = copy_path(&source, &fixture.path().join("again")).unwrap_err();
            assert!(
                error.to_string().contains("must not be a symlink"),
                "{error}"
            );
        }
    }

    /// A build request is checked before anything is staged.
    #[test]
    fn a_build_request_outside_its_bounds_is_refused_before_staging() {
        let fixture = tempfile::tempdir().unwrap();
        let plan = |root: PathBuf| LifecycleProjectPlan {
            root,
            ..test_plan()
        };
        let request = |lock_timeout: Duration| LifecycleBuildRequest {
            check: true,
            lock_timeout,
            incremental: false,
            activation_inputs: None,
            cancel: None,
            activation: LifecycleActivation::Immediate,
        };
        let file = fixture.path().join("file");
        fs::write(&file, "").unwrap();
        for (root, timeout, expected) in [
            (
                fixture.path().to_path_buf(),
                Duration::ZERO,
                "lock timeout must be within",
            ),
            (
                fixture.path().to_path_buf(),
                Duration::from_secs(61),
                "lock timeout must be within",
            ),
            (
                fixture.path().join("absent"),
                Duration::from_secs(1),
                "failed to resolve lifecycle root",
            ),
            (
                file,
                Duration::from_secs(1),
                "lifecycle root must be a directory",
            ),
        ] {
            let error = run_lifecycle_project_build(&plan(root), &request(timeout))
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{error}");
        }
        assert!(!fixture.path().join(".distributed").exists());
    }
}
