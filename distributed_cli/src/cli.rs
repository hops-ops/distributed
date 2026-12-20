//! The `distributed` command surface: clap types plus the [`run`] dispatcher.
//! Generation lives in the crate's `generate`/`atlas` modules and the
//! `describe`/`schema` harness in `manifest_harness`; this module maps flags
//! onto those types and owns filesystem / process side effects.

use clap::{ArgGroup, Args, Subcommand, ValueEnum};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use distributed::application::{ApplicationManifest, APPLICATION_MANIFEST_SCHEMA_VERSION};

use crate::client_compiler::{
    check_client_project, compile_client, write_client_project, ClientCompileInput, ClientDocument,
    ClientSurfaceIdentity,
};
use crate::generate::{component_document_glob, generate, parse_name, GenerateKind};
use crate::js_framework::watch_local_javascript;
use crate::lifecycle::program::{self, UiOutput};
use crate::lifecycle::{
    activate_lifecycle_project_generation, discover_lifecycle_project, run_lifecycle_project_build,
    run_lifecycle_project_dev, DiscoveredLifecycleProject, LifecycleActivation,
    LifecycleBuildRequest, LifecycleProjectDevOptions, UiAdapter,
};
use crate::manifest_harness::{
    resolve_target_manifest_path, run_manifest_harness, HarnessMode, HarnessOptions,
};
use crate::skills::{embedded_skills, generate_skills, SkillsInitSpec, AGENTS_MD_FILE};
use crate::wasm_pures::build_declared_wasm_pures;
use crate::{render_atlas_schema, AtlasDatabaseUrl, AtlasSchemaSpec, FileMode, GeneratedFile};

/// The `distributed` command tree.
#[derive(Args, Debug)]
pub struct DistributedArgs {
    #[command(subcommand)]
    pub command: DistributedCommands,
}

#[derive(Subcommand, Debug)]
pub enum DistributedCommands {
    /// Build one coherent application generation
    Build(BuildArgs),
    /// Seal a finished UI for production hot code reload
    Seal(SealArgs),
    /// Run one coherent local application supervisor
    Dev(DevArgs),
    /// Print a service's explicit ApplicationManifest as JSON
    Describe(DescribeArgs),
    /// Compile role/application-scoped GraphQL operations into client artifacts
    Client(ClientArgs),
    /// Compile the service's authorized client Surface manifest as JSON
    ClientManifest(ClientManifestArgs),
    /// Print a distributed_game zone's GameSurface (kinds, input, events) as JSON
    GameManifest(GameManifestArgs),
    /// Generate typed TypeScript for a distributed_game zone from its GameSurface
    GameClient(GameClientArgs),
    /// Compile a distributed_game zone's `#[predict]` step and `#[game_pure]` functions to WebAssembly for its generated client
    GameWasm(GameWasmArgs),
    /// Render schema artifacts (SQL or an Atlas Operator resource) from a read-model catalog
    Schema(SchemaArgs),
    /// Extract the embedded Distributed agent skills into a project
    Skills(SkillsArgs),
    /// Scaffold an aggregate, saga, projection, route, or SvelteKit component
    #[command(visible_alias = "g")]
    Generate(GenerateArgs),
    /// Inspect, redrive and discard a service's dead letters
    DeadLetters(crate::operations::DeadLettersArgs),
    /// List a service's stopped projections and their repair handles
    Projections(crate::operations::ProjectionsArgs),
    /// List and requeue a service's failed outbox rows
    Outbox(crate::operations::OutboxArgs),
    /// Internal bounded readiness probe used by `dev`.
    #[command(name = "__probe", hide = true)]
    Probe(ProbeArgs),
    /// Internal local Distributed JavaScript source watcher.
    #[command(name = "__js-watch", hide = true)]
    JavascriptWatch(JavascriptWatchArgs),
}

#[derive(Args, Debug)]
/// Arguments for the supervisor's hidden bounded TCP readiness probe.
pub struct ProbeArgs {
    /// TCP address to connect to.
    #[arg(long)]
    pub address: String,
}

#[derive(Args, Debug)]
/// Arguments for the supervisor's hidden local JavaScript builder.
pub struct JavascriptWatchArgs {
    #[arg(long)]
    pub package_root: PathBuf,
    #[arg(long)]
    pub project_root: PathBuf,
}

#[derive(Args, Debug)]
pub struct BuildArgs {
    /// Project to build; defaults to the current directory
    #[arg(value_name = "PROJECT")]
    pub project: Option<PathBuf>,
    /// Advanced generation-store override, relative to the project
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Rebuild in isolation and report drift without activating
    #[arg(long)]
    pub check: bool,
    /// Maximum wait for another lifecycle build process
    #[arg(long, default_value_t = 10_000)]
    pub lock_timeout_ms: u64,
    /// Output format
    #[arg(long, value_enum, default_value = "human")]
    pub output: LifecycleOutput,
}

#[derive(Args, Debug)]
pub struct SealArgs {
    /// Project with an active generation, defaults to the current directory
    pub project: Option<PathBuf>,
    /// SvelteKit adapter-node output containing client/ (defaults to the project's UI build/)
    #[arg(long, conflicts_with = "assets")]
    pub build: Option<PathBuf>,
    /// Static Vite output directory
    #[arg(long)]
    pub assets: Option<PathBuf>,
    /// Package without a project using an explicit application name and contract
    #[arg(long, requires = "contract_id", conflicts_with = "project")]
    pub application: Option<String>,
    /// Generated contract SHA-256 as 64 lowercase hex digits
    #[arg(long, requires = "application")]
    pub contract_id: Option<String>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum LifecycleOutput {
    Human,
    Json,
}

#[derive(Args, Debug)]
pub struct DevArgs {
    /// Project to run; defaults to the current directory
    #[arg(value_name = "PROJECT")]
    pub project: Option<PathBuf>,
    /// Advanced generation-store override, relative to the project
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Maximum wait for another lifecycle build process
    #[arg(long, default_value_t = 10_000)]
    pub lock_timeout_ms: u64,
}

#[derive(Args, Debug)]
pub struct GenerateArgs {
    #[command(subcommand)]
    pub command: GenerateCommands,
}

#[derive(Subcommand, Debug)]
pub enum GenerateCommands {
    /// Scaffold a `#[sourced]` aggregate with snapshot, commands, events, and tests
    Aggregate(GenerateTargetArgs),
    /// Scaffold a `SagaDefinition` process manager with compensation and tests
    Saga(GenerateTargetArgs),
    /// Scaffold a snapshot read model, `projection!` descriptor, and tests
    Projection(GenerateTargetArgs),
    /// Scaffold a `Routes::for_aggregate` module
    Route(GenerateTargetArgs),
    /// Pilot: scaffold a SvelteKit query, bindings, island declaration, and view
    Component(GenerateComponentArgs),
}

#[derive(Args, Debug)]
pub struct GenerateComponentArgs {
    #[command(flatten)]
    pub target: GenerateTargetArgs,
    /// Client manifest used to validate the selected surface. Does not write generated client output.
    #[arg(long)]
    pub manifest: PathBuf,
    /// Role surface to validate.
    #[arg(long)]
    pub role: Option<String>,
    /// Application surface to validate.
    #[arg(long)]
    pub surface: Option<String>,
}

#[derive(Args, Debug)]
pub struct GenerateTargetArgs {
    /// Type name (`Order`, `order`, or `order-item`)
    pub name: String,
    /// Project root that will receive `src/...` files
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
    /// Print the files that would be written; do not touch the filesystem
    #[arg(long)]
    pub dry_run: bool,
    /// Overwrite files whose on-disk content differs from the generator output
    #[arg(long)]
    pub force: bool,
}

#[derive(Args, Debug)]
pub struct SkillsArgs {
    #[command(subcommand)]
    pub command: SkillsCommands,
}

#[derive(Subcommand, Debug)]
pub enum SkillsCommands {
    /// Materialize the embedded agent skills into .distributed/skills/ and wire
    /// them for discovery by agent harnesses
    Init(SkillsInitArgs),
    /// Print the name and description of every embedded skill
    List,
}

#[derive(Args, Debug)]
pub struct SkillsInitArgs {
    /// Directory that will contain the skills/ folder. Harness wiring
    /// (.claude/, .agents/, AGENTS.md) lands in its parent directory.
    #[arg(long, default_value = ".distributed")]
    pub path: PathBuf,
    /// Harnesses to wire for native skill discovery (comma-delimited).
    /// `auto` detects from the project; `none` writes canonical files only.
    #[arg(long, value_enum, value_delimiter = ',', default_value = "auto")]
    pub agents: Vec<AgentHarness>,
    /// Overwrite skill files whose on-disk content differs from the embedded
    /// content, and replace non-link entries at harness locations with
    /// symlinks. Without it, such paths are skipped with a warning.
    #[arg(long)]
    pub force: bool,
}

/// Which agent harnesses to wire. `codex`/`grok`/`openai`/`gemini`/`pi` are
/// aliases for `agents` — they all discover `.agents/skills/` — and exist so
/// users can name their tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum AgentHarness {
    /// Wire every harness with evidence in the project root; both when fresh.
    Auto,
    /// Canonical `.distributed/skills/` files only; no harness wiring.
    None,
    /// Claude Code: per-skill links under `.claude/skills/`.
    Claude,
    Codex,
    Grok,
    Openai,
    Gemini,
    Pi,
    /// The shared `.agents/skills/` convention + AGENTS.md managed block.
    Agents,
}

#[derive(Args, Debug)]
pub struct DescribeArgs {
    /// Service project directory. Defaults to the current directory.
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
    /// Cargo.toml for the target service. Overrides --path.
    #[arg(long)]
    pub manifest_path: Option<PathBuf>,
    /// Cargo package to inspect when the manifest belongs to a workspace.
    #[arg(long)]
    pub package: Option<String>,
    /// Comma-delimited feature list for the target service.
    #[arg(long, value_delimiter = ',')]
    pub features: Vec<String>,
    /// Disable default features on the target service dependency.
    #[arg(long)]
    pub no_default_features: bool,
    /// Application manifest function to call. Defaults to <crate>::application_manifest.
    #[arg(long)]
    pub entrypoint: Option<String>,
    /// Output format.
    #[arg(long, value_enum, default_value = "json")]
    pub format: ManifestFormat,
    /// Path to the local Distributed crate.
    #[arg(long)]
    pub distributed_path: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct ClientManifestArgs {
    /// Service project directory. Defaults to the current directory.
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
    /// Cargo.toml for the target service. Overrides --path.
    #[arg(long)]
    pub manifest_path: Option<PathBuf>,
    /// Cargo package to inspect when the manifest belongs to a workspace.
    #[arg(long)]
    pub package: Option<String>,
    /// Comma-delimited feature list for the target service.
    #[arg(long, value_delimiter = ',')]
    pub features: Vec<String>,
    /// Disable default features on the target service dependency.
    #[arg(long)]
    pub no_default_features: bool,
    /// Surface export function. Defaults to
    /// `<crate>::distributed_client_surface`.
    #[arg(long)]
    pub entrypoint: Option<String>,
    /// Path to the local Distributed crate.
    #[arg(long)]
    pub distributed_path: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct GameManifestArgs {
    /// Game crate directory. Defaults to the current directory.
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
    /// Cargo.toml of the game crate. Overrides --path.
    #[arg(long)]
    pub manifest_path: Option<PathBuf>,
    /// Cargo package to inspect when the manifest belongs to a workspace.
    #[arg(long)]
    pub package: Option<String>,
    /// Comma-delimited feature list for the game crate.
    #[arg(long, value_delimiter = ',')]
    pub features: Vec<String>,
    /// Disable default features on the game crate dependency.
    #[arg(long)]
    pub no_default_features: bool,
    /// Surface export function returning `distributed_game::GameSurface`.
    /// Defaults to `<crate>::game_surface`; e.g. `game_demos::arena::game_surface`.
    #[arg(long)]
    pub entrypoint: Option<String>,
    /// Write the JSON here instead of stdout.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum GameImportExtension {
    /// `./schema.ts` (Vite, Node type stripping, `allowImportingTsExtensions`)
    Ts,
    /// `./schema.js` (tsc NodeNext emit)
    Js,
    /// `./schema` (bundler resolution)
    None,
}

#[derive(Args, Debug)]
pub struct GameClientArgs {
    /// GameSurface JSON (from `distributed game-manifest`).
    #[arg(long)]
    pub manifest: PathBuf,
    /// Generated TypeScript directory (owned by the generator).
    #[arg(long)]
    pub out: PathBuf,
    /// Verify the generated files are current without writing anything.
    #[arg(long)]
    pub check: bool,
    /// Import specifier extension between generated files.
    #[arg(long, value_enum, default_value = "ts")]
    pub import_extension: GameImportExtension,
}

#[derive(Args, Debug)]
pub struct GameWasmArgs {
    /// GameSurface JSON (from `distributed game-manifest`) with a predicted step or pure functions.
    #[arg(long)]
    pub manifest: PathBuf,
    /// Generated client directory; the module is written to `<out>/wasm/<surface>.wasm`.
    #[arg(long)]
    pub out: PathBuf,
    /// Cargo project containing the package that declares the step.
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
    /// Cargo.toml of that project. Overrides --path.
    #[arg(long)]
    pub manifest_path: Option<PathBuf>,
    /// Verify the module is current without compiling.
    #[arg(long)]
    pub check: bool,
}

#[derive(Args, Debug)]
#[command(group(
    ArgGroup::new("client_surface")
        .required(true)
        .multiple(false)
        .args(["role", "surface"])
))]
pub struct ClientArgs {
    /// Role/application-selected Distributed client manifest v7.
    #[arg(long)]
    pub manifest: PathBuf,
    /// Verify that the manifest is selected for this concrete role.
    #[arg(long)]
    pub role: Option<String>,
    /// Verify that the manifest is selected for this named application surface.
    #[arg(long)]
    pub surface: Option<String>,
    /// Explicit eligible application roles (repeat for each role).
    #[arg(long, value_name = "ROLE", requires = "surface")]
    pub eligible_role: Vec<String>,
    /// Explicit schema application roles (repeat for each role).
    #[arg(long, value_name = "ROLE", requires = "surface")]
    pub schema_role: Vec<String>,
    /// GraphQL document glob. Repeat for multiple source roots.
    #[arg(long, required = true, value_name = "GLOB")]
    pub documents: Vec<String>,
    /// Generated artifact directory.
    #[arg(long, default_value = "src/generated/distributed")]
    pub out: PathBuf,
    /// Verify generated bytes and file set without writing anything.
    #[arg(long)]
    pub check: bool,
}

#[derive(Args, Debug)]
pub struct SchemaArgs {
    /// Service project directory. Defaults to the current directory.
    #[arg(long, default_value = ".")]
    pub path: PathBuf,
    /// Cargo.toml for the target service. Overrides --path.
    #[arg(long)]
    pub manifest_path: Option<PathBuf>,
    /// Cargo package to inspect when the manifest belongs to a workspace.
    #[arg(long)]
    pub package: Option<String>,
    /// Comma-delimited feature list for the target service.
    #[arg(long, value_delimiter = ',')]
    pub features: Vec<String>,
    /// Disable default features on the target service dependency.
    #[arg(long)]
    pub no_default_features: bool,
    /// Read-model catalog function to call. Defaults to <crate>::read_model_catalog.
    #[arg(long)]
    pub entrypoint: Option<String>,
    /// SQL dialect to render.
    #[arg(long, value_enum, default_value = "postgres")]
    pub dialect: SchemaDialect,
    /// Output artifact format.
    #[arg(long, value_enum, default_value = "sql")]
    pub format: SchemaFormat,
    /// AtlasSchema metadata.name (required for --format atlas).
    #[arg(long)]
    pub name: Option<String>,
    /// AtlasSchema metadata.namespace (--format atlas).
    #[arg(long)]
    pub namespace: Option<String>,
    /// Kubernetes Secret holding the database URL (--format atlas, GitOps-friendly).
    #[arg(long, value_name = "SECRET")]
    pub db_secret: Option<String>,
    /// Key within --db-secret that holds the database URL.
    #[arg(long, default_value = "url")]
    pub db_secret_key: String,
    /// Inline database URL (--format atlas; prefer --db-secret for GitOps).
    #[arg(long)]
    pub db_url: Option<String>,
    /// Atlas devURL — a scratch database used to plan changes (--format atlas).
    #[arg(long)]
    pub dev_url: Option<String>,
    /// Output file. Defaults to stdout.
    #[arg(long, alias = "output", visible_alias = "output")]
    pub out: Option<PathBuf>,
    /// Path to the local Distributed crate.
    #[arg(long)]
    pub distributed_path: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ManifestFormat {
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SchemaDialect {
    Postgres,
    Sqlite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SchemaFormat {
    /// Raw migration SQL.
    Sql,
    /// An Atlas Operator `AtlasSchema` resource wrapping the desired-state SQL.
    Atlas,
    /// Dialect-independent GraphQL SDL (`schema.graphql` artifact).
    /// When set, `--dialect` is silently ignored (SDL has no dialect).
    Graphql,
}

/// Dispatch a parsed command.
pub fn run(args: &DistributedArgs) -> Result<(), Box<dyn Error>> {
    match &args.command {
        DistributedCommands::Build(build) => run_build(build),
        DistributedCommands::Seal(seal) => run_seal(seal),
        DistributedCommands::Dev(dev) => run_dev(dev),
        DistributedCommands::Describe(describe) => run_describe(describe),
        DistributedCommands::Client(client) => run_client(client),
        DistributedCommands::ClientManifest(client) => run_client_manifest(client),
        DistributedCommands::GameManifest(game) => run_game_manifest(game),
        DistributedCommands::GameClient(game) => run_game_client(game),
        DistributedCommands::GameWasm(game) => run_game_wasm(game),
        DistributedCommands::Schema(schema) => run_schema(schema),
        DistributedCommands::Skills(skills) => match &skills.command {
            SkillsCommands::Init(init) => run_skills_init(init),
            SkillsCommands::List => run_skills_list(),
        },
        DistributedCommands::Generate(generate) => run_generate(generate),
        DistributedCommands::DeadLetters(args) => print(crate::operations::run_dead_letters(args)),
        DistributedCommands::Projections(args) => print(crate::operations::run_projections(args)),
        DistributedCommands::Outbox(args) => print(crate::operations::run_outbox(args)),
        DistributedCommands::Probe(probe) => run_probe(probe),
        DistributedCommands::JavascriptWatch(watch) => run_javascript_watch(watch),
    }
}

fn print(output: Result<String, Box<dyn Error>>) -> Result<(), Box<dyn Error>> {
    println!("{}", output?);
    Ok(())
}

fn run_javascript_watch(args: &JavascriptWatchArgs) -> Result<(), Box<dyn Error>> {
    watch_local_javascript(&args.package_root, &args.project_root).map_err(Into::into)
}

fn run_probe(args: &ProbeArgs) -> Result<(), Box<dyn Error>> {
    use std::net::{TcpStream, ToSocketAddrs};

    let addresses = args.address.to_socket_addrs()?.collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err(format!("probe address `{}` resolved no endpoints", args.address).into());
    }
    let timeout = Duration::from_millis(200);
    let mut last_error = None;
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(_) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
    }
    Err(format!(
        "probe could not connect to `{}`: {}",
        args.address,
        last_error.expect("at least one resolved probe endpoint")
    )
    .into())
}

/// The project a `build` or `dev` invocation names, discovered from its Cargo
/// workspace. The project's `.env` files are loaded first: discovery reads the
/// addresses they may set.
fn resolve_lifecycle_project(
    project: Option<&Path>,
    out: Option<&Path>,
) -> Result<DiscoveredLifecycleProject, Box<dyn Error>> {
    let requested = project.unwrap_or_else(|| Path::new("."));
    let project = requested.canonicalize().map_err(|error| {
        format!(
            "failed to resolve lifecycle project `{}`: {error}",
            requested.display()
        )
    })?;
    if !project.is_dir() {
        return Err(format!(
            "lifecycle project `{}` is not a directory",
            project.display()
        )
        .into());
    }
    load_project_environment(&project)?;
    let executable = std::env::current_exe()?;
    Ok(discover_lifecycle_project(&project, executable, out)?)
}

fn load_project_environment(project: &Path) -> Result<(), Box<dyn Error>> {
    let project_name = project
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty());
    let candidates = project_name
        .map(|name| vec![project.join(format!("{name}.env")), project.join(".env")])
        .unwrap_or_else(|| vec![project.join(".env")]);
    for candidate in candidates {
        if candidate.is_file() {
            dotenvy::from_path(&candidate).map_err(|error| {
                format!(
                    "failed to load project environment `{}`: {error}",
                    candidate.display()
                )
            })?;
        }
    }
    Ok(())
}

/// The flag a `build` or `dev` session polls to stop.
///
/// SIGINT, SIGTERM and SIGHUP all set it (on Windows: Ctrl-C, Ctrl-Break and
/// the console closing), so the session ends the same way for each: it stops
/// its process groups and returns. The session's children do not share its
/// process group, so this handler is the only thing that stops them.
fn stop_on_signals() -> Result<Arc<AtomicBool>, Box<dyn Error>> {
    let stop = Arc::new(AtomicBool::new(false));
    let signaled = Arc::clone(&stop);
    ctrlc::set_handler(move || signaled.store(true, Ordering::SeqCst))?;
    Ok(stop)
}

fn run_seal(args: &SealArgs) -> Result<(), Box<dyn Error>> {
    let output = args
        .build
        .clone()
        .map(UiOutput::Adapter)
        .or_else(|| args.assets.clone().map(UiOutput::Static));
    if let (Some(application), Some(contract_id)) = (&args.application, &args.contract_id) {
        let output = output.ok_or("provide --build or --assets when sealing without a project")?;
        program::seal(&output, application, contract_id)
    } else {
        let project = resolve_lifecycle_project(args.project.as_deref(), None)?;
        let output = output
            .or_else(|| {
                project
                    .ui
                    .as_ref()
                    .map(|ui| UiOutput::Adapter(ui.root.join("build")))
            })
            .ok_or("project has no UI, provide --build or --assets")?;
        program::seal_project(&output, &project.plan, None)
    }
}

fn run_build(args: &BuildArgs) -> Result<(), Box<dyn Error>> {
    let project = resolve_lifecycle_project(args.project.as_deref(), args.out.as_deref())?;
    let project = &project;
    let stop = stop_on_signals()?;
    if args.check {
        prepare_project_javascript(project, true, &stop)?;
    } else {
        build_project_runtime(project, &stop)?;
        prepare_project_javascript(project, false, &stop)?;
        if let Some(ui) = &project.ui {
            prepare_ui_dependencies(project, ui, &stop)?;
        }
    }
    eprintln!(
        "distributed build: introspecting typed application {} (the first run may compile its harness)",
        project.application_package
    );
    let report = run_lifecycle_project_build(
        &project.plan,
        &LifecycleBuildRequest {
            check: args.check,
            lock_timeout: Duration::from_millis(args.lock_timeout_ms),
            incremental: false,
            activation_inputs: None,
            cancel: Some(Arc::clone(&stop)),
            activation: LifecycleActivation::Deferred,
        },
    )
    .map_err(|error| contextualize_project_generation_error(project, error))?;
    if !args.check {
        build_project_ui(project, &report, &stop)?;
        if let Some(ui) = &project.ui {
            let build = ui.root.join("build");
            if !ui.build.is_empty() && build.join("client").try_exists()? {
                program::seal_project(&UiOutput::Adapter(build), &project.plan, Some(&report))?;
            }
        }
        activate_lifecycle_project_generation(
            &project.plan,
            &report,
            Duration::from_millis(args.lock_timeout_ms),
        )?;
    }
    match args.output {
        LifecycleOutput::Json => println!("{}", serde_json::to_string(&report)?),
        LifecycleOutput::Human => {
            let mode = if report.check { "check" } else { "build" };
            println!(
                "distributed {mode}: project={} application={} runtime={}{}",
                project.name,
                project.application_package,
                project.runtime_binary,
                project
                    .ui
                    .as_ref()
                    .map(|ui| format!(" ui={}", ui.root.display()))
                    .unwrap_or_default()
            );
            println!(
                "lifecycle graph: {} generation={} release={} nodes={}",
                if report.ok { "ok" } else { "drift" },
                report.generation_id,
                report.release_id,
                report.order.len()
            );
            for drift in &report.drift {
                println!(
                    "drift node={} output={} workspace={} built={}",
                    drift.node_id,
                    drift.output,
                    drift.workspace_identity.as_deref().unwrap_or("missing"),
                    drift.built_identity
                );
            }
        }
    }
    if !report.ok {
        return Err("lifecycle build check detected drift".into());
    }
    Ok(())
}

fn build_project_runtime(
    project: &DiscoveredLifecycleProject,
    stop: &AtomicBool,
) -> Result<(), Box<dyn Error>> {
    eprintln!(
        "distributed build: compiling Rust runtime {} ({})",
        project.runtime_binary, project.runtime_package
    );
    let mut command = crate::lifecycle::runtime::runtime_build(
        &project.cargo_root,
        &project.runtime_package,
        &project.runtime_binary,
    );
    finish_project_command(
        crate::process::run(&mut command, Some(stop))?,
        "Rust runtime build",
    )
}

fn contextualize_project_generation_error(
    project: &DiscoveredLifecycleProject,
    error: impl std::fmt::Display,
) -> Box<dyn Error> {
    let error = error.to_string();
    if is_application_introspection_failure(&error) {
        return format!(
            "typed application `{}` could not be introspected through `{}`; the selected application crate must publicly export a zero-argument function returning `distributed::application::ApplicationManifest` (or select another export with `[package.metadata.distributed.application] entrypoint = \"...\"`):\n{error}",
            project.application_package, project.application_entrypoint
        )
        .into();
    }
    format!(
        "coherent application generation failed for `{}`:\n{error}",
        project.name
    )
    .into()
}

fn is_application_introspection_failure(error: &str) -> bool {
    error.contains("lifecycle node `application`")
}

fn build_project_ui(
    project: &DiscoveredLifecycleProject,
    generation: &crate::lifecycle::LifecycleBuildReport,
    stop: &AtomicBool,
) -> Result<(), Box<dyn Error>> {
    if let Some(ui) = &project.ui {
        prepare_ui_dependencies(project, ui, stop)?;
        for (step, args) in [("check", &ui.check), ("build", &ui.build)] {
            if args.is_empty() {
                continue;
            }
            eprintln!("distributed build: UI {step} in {}", ui.root.display());
            run_project_ui_command(project, generation, ui, step, args, stop)?;
        }
    }
    Ok(())
}

fn run_project_ui_command(
    project: &DiscoveredLifecycleProject,
    generation: &crate::lifecycle::LifecycleBuildReport,
    ui: &UiAdapter,
    step: &str,
    args: &[String],
    stop: &AtomicBool,
) -> Result<(), Box<dyn Error>> {
    let lifecycle_dir = if project.plan.out.is_absolute() {
        project.plan.out.clone()
    } else {
        project.plan.root.join(&project.plan.out)
    };
    let mut command = Command::new(&ui.package_manager);
    command
        .args(args)
        .current_dir(&ui.root)
        .env("DISTRIBUTED_LIFECYCLE_OWNS_CLIENT_COMPILE", "1")
        .env("DISTRIBUTED_LIFECYCLE_PROJECT_ROOT", &project.plan.root)
        .env("DISTRIBUTED_LIFECYCLE_DIR", lifecycle_dir)
        .env(
            "DISTRIBUTED_LIFECYCLE_GENERATION_ID",
            &generation.generation_id,
        )
        .env(
            crate::lifecycle::LIFECYCLE_CLI_EXECUTABLE_ENV,
            &project.plan.cli_executable,
        );
    finish_project_command(
        crate::process::run(&mut command, Some(stop))?,
        &format!("UI {step}"),
    )
}

fn prepare_ui_dependencies(
    project: &DiscoveredLifecycleProject,
    ui: &UiAdapter,
    stop: &AtomicBool,
) -> Result<(), Box<dyn Error>> {
    if !ui.root.join("node_modules").is_dir() {
        install_ui_dependencies(ui, stop)?;
    }
    let Some(javascript) = &project.javascript else {
        return Ok(());
    };
    if let Err(error) = javascript.verify_installed(&ui.root) {
        eprintln!("distributed: refreshing UI dependencies because {error}");
        install_ui_dependencies(ui, stop)?;
        javascript.verify_installed(&ui.root)?;
    }
    Ok(())
}

fn prepare_project_javascript(
    project: &DiscoveredLifecycleProject,
    check: bool,
    stop: &AtomicBool,
) -> Result<(), Box<dyn Error>> {
    if let Some(javascript) = &project.javascript {
        javascript.prepare(&project.cargo_root, check, Some(stop))?;
        if check {
            let ui = project
                .ui
                .as_ref()
                .ok_or("Distributed JavaScript package resolved without a UI root")?;
            javascript.verify_installed(&ui.root)?;
        }
    }
    Ok(())
}

fn install_ui_dependencies(ui: &UiAdapter, stop: &AtomicBool) -> Result<(), Box<dyn Error>> {
    let install = ui.install.clone().unwrap_or_else(|| {
        let locked = ui.root.join("package-lock.json").is_file();
        vec![if locked { "ci" } else { "install" }.to_string()]
    });
    eprintln!(
        "distributed: installing UI dependencies with `{} {}` in {}",
        ui.package_manager,
        install.join(" "),
        ui.root.display()
    );
    let mut command = Command::new(&ui.package_manager);
    command.args(install).current_dir(&ui.root);
    finish_project_command(
        crate::process::run(&mut command, Some(stop))?,
        "UI dependency install",
    )
}

fn finish_project_command(
    status: Option<std::process::ExitStatus>,
    label: &str,
) -> Result<(), Box<dyn Error>> {
    match status {
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(format!("{label} failed with {status}").into()),
        None => Err(format!("{label} was stopped").into()),
    }
}

fn run_dev(args: &DevArgs) -> Result<(), Box<dyn Error>> {
    let project = resolve_lifecycle_project(args.project.as_deref(), args.out.as_deref())?;
    let stop = stop_on_signals()?;
    prepare_project_javascript(&project, false, &stop)?;
    if let Some(ui) = &project.ui {
        prepare_ui_dependencies(&project, ui, &stop)?;
    }
    eprintln!(
        "distributed dev: project={} api={} ui={} (Ctrl-C to stop)",
        project.name,
        project.runtime_binary,
        project
            .ui
            .as_ref()
            .map(|ui| ui.root.display().to_string())
            .unwrap_or_else(|| "none".to_string())
    );
    let report = run_lifecycle_project_dev(&LifecycleProjectDevOptions {
        project: project.plan,
        build: LifecycleBuildRequest {
            check: false,
            lock_timeout: Duration::from_millis(args.lock_timeout_ms),
            incremental: false,
            activation_inputs: None,
            cancel: Some(Arc::clone(&stop)),
            activation: LifecycleActivation::Immediate,
        },
        stop: Arc::clone(&stop),
        progress: true,
    })?;
    println!(
        "lifecycle dev: stopped initial={} final={} rebuilds={}",
        report.initial_generation, report.final_generation, report.rebuilds
    );
    for (process, count) in report.restarts {
        println!("process={process} restarts={count}");
    }
    Ok(())
}

fn run_skills_list() -> Result<(), Box<dyn Error>> {
    let width = embedded_skills()
        .iter()
        .map(|skill| skill.name.len())
        .max()
        .unwrap_or(0);
    for skill in embedded_skills() {
        println!("{:width$}  {}", skill.name, skill.description);
    }
    Ok(())
}

fn run_generate(args: &GenerateArgs) -> Result<(), Box<dyn Error>> {
    let (kind, target) = match &args.command {
        GenerateCommands::Aggregate(target) => (GenerateKind::Aggregate, target),
        GenerateCommands::Saga(target) => (GenerateKind::Saga, target),
        GenerateCommands::Projection(target) => (GenerateKind::Projection, target),
        GenerateCommands::Route(target) => (GenerateKind::Route, target),
        GenerateCommands::Component(component) => (GenerateKind::Component, &component.target),
    };
    let name = parse_name(&target.name)?;
    let mut project = generate(kind, &name);
    let root = absolute_path(&target.path)?;
    if kind == GenerateKind::Component {
        let GenerateCommands::Component(component) = &args.command else {
            unreachable!("component generate args");
        };
        validate_component_surface(component, &project)?;
        let inventory = component_clients_inventory(&root, component, &name)?;
        project.files.push(crate::GeneratedFile {
            path: "distributed.clients.json".into(),
            contents: inventory,
            mode: None,
        });
    }
    if target.dry_run {
        println!(
            "dry-run: {} {} would write {} file(s) under {}",
            kind.as_str(),
            name.pascal,
            project.files.len(),
            display_path(&root)
        );
        for file in &project.files {
            println!("  {}", file.path);
            println!("{}", file.contents);
        }
        return Ok(());
    }
    if !root.exists() {
        return Err(format!("project path {} does not exist", root.display()).into());
    }
    if !root.is_dir() {
        return Err(format!("project path {} is not a directory", root.display()).into());
    }
    for file in &project.files {
        let dest = root.join(&file.path);
        if dest.exists() && !target.force {
            let existing = fs::read_to_string(&dest).unwrap_or_default();
            if existing == file.contents {
                println!("unchanged {}", display_path(&dest));
                continue;
            }
            return Err(format!(
                "{} already exists; re-run with --force to overwrite or --dry-run to preview",
                dest.display()
            )
            .into());
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, &file.contents)?;
        println!("created {}", display_path(&dest));
    }
    Ok(())
}

fn validate_component_surface(
    args: &GenerateComponentArgs,
    project: &crate::GeneratedProject,
) -> Result<(), Box<dyn Error>> {
    let manifest_path = if args.manifest.is_absolute() {
        args.manifest.clone()
    } else {
        absolute_path(&args.target.path)?.join(&args.manifest)
    };
    let manifest_source =
        read_utf8_bounded(&manifest_path, MAX_CLIENT_MANIFEST_BYTES, "client manifest")?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest_source)
        .map_err(|error| format!("parse client manifest {}: {error}", manifest_path.display()))?;
    let selector = match (&args.role, &args.surface) {
        (Some(role), None) => ClientSurfaceIdentity::role(role.clone()),
        (None, Some(surface)) => {
            let (eligible_roles, schema_roles) =
                application_roles_from_manifest(&manifest, surface)?;
            ClientSurfaceIdentity::application(surface.clone(), eligible_roles, schema_roles)
        }
        _ => {
            return Err(
                "generate component requires exactly one of --role <name> or --surface <name>"
                    .into(),
            );
        }
    };
    let documents = project
        .files
        .iter()
        .filter(|file| file.path.ends_with(".query.graphql"))
        .map(|file| ClientDocument::new(file.path.clone(), file.contents.clone()))
        .collect::<Vec<_>>();
    compile_client(ClientCompileInput::from_manifest_json(
        manifest, selector, documents,
    )?)?;
    Ok(())
}

fn component_clients_inventory(
    root: &Path,
    args: &GenerateComponentArgs,
    name: &crate::generate::GenerateName,
) -> Result<String, Box<dyn Error>> {
    let glob = component_document_glob(name);
    let surface = args
        .surface
        .clone()
        .or_else(|| args.role.clone())
        .ok_or("generate component requires --role or --surface")?;
    let path = root.join("distributed.clients.json");
    let mut inventory = if path.exists() {
        let source = fs::read_to_string(&path)?;
        serde_json::from_str::<serde_json::Value>(&source)
            .map_err(|error| format!("parse {}: {error}", path.display()))?
    } else {
        serde_json::json!({
            "schema_version": 1,
            "clients": []
        })
    };
    let clients = inventory
        .get_mut("clients")
        .and_then(|value| value.as_array_mut())
        .ok_or("distributed.clients.json must contain a clients array")?;
    if let Some(client) = clients.iter_mut().find(|client| {
        client.get("module").and_then(|value| value.as_str()) == Some("$distributed")
    }) {
        let documents = client
            .get_mut("documents")
            .and_then(|value| value.as_array_mut())
            .ok_or("distributed.clients.json client documents must be an array")?;
        if !documents
            .iter()
            .any(|value| value.as_str() == Some(glob.as_str()))
        {
            documents.push(serde_json::Value::String(glob));
        }
    } else {
        clients.push(serde_json::json!({
            "module": "$distributed",
            "surface": surface,
            "documents": [glob],
            "output": "src/lib/generated/distributed"
        }));
    }
    let mut rendered = serde_json::to_string_pretty(&inventory)?;
    rendered.push('\n');
    Ok(rendered)
}

fn run_skills_init(args: &SkillsInitArgs) -> Result<(), Box<dyn Error>> {
    let container = absolute_path(&args.path)?;
    if container.exists() && !container.is_dir() {
        return Err(format!("{} exists and is not a directory", container.display()).into());
    }
    let (Some(anchor), Some(container_name)) = (container.parent(), container.file_name()) else {
        return Err(format!("--path {} has no parent directory", container.display()).into());
    };
    let anchor = anchor.to_path_buf();

    let wiring = resolve_agent_wiring(&args.agents, &anchor)?;
    let agents_md = if wiring.agents {
        read_optional(&anchor.join(AGENTS_MD_FILE))?
    } else {
        None
    };

    let project = generate_skills(&SkillsInitSpec {
        container: container_name.to_string_lossy().into_owned(),
        wire_claude: wiring.claude,
        wire_agents: wiring.agents,
        agents_md,
    });

    for file in &project.files {
        let target = anchor.join(&file.path);
        let (action, skip_reason) = if file.mode == Some(FileMode::Symlink) {
            (
                decide_symlink_write(&target, Path::new(&file.contents), args.force)?,
                "existing path; --force to replace with a symlink",
            )
        } else if file.path == AGENTS_MD_FILE {
            // AGENTS.md contents are a merge of the on-disk file, so "differs"
            // means "update the managed block" — never skip, never need --force.
            (
                decide_managed_write(read_optional(&target)?.as_deref(), &file.contents),
                "",
            )
        } else {
            (
                decide_write(
                    read_optional(&target)?.as_deref(),
                    &file.contents,
                    args.force,
                ),
                "local edits; --force to overwrite",
            )
        };
        let shown = display_path(&target);
        match action {
            WriteAction::Created | WriteAction::Updated => {
                write_generated_file(&anchor, file)?;
                if file.mode == Some(FileMode::Symlink) {
                    println!("{} {shown} -> {}", action.verb(), file.contents);
                } else {
                    println!("{} {shown}", action.verb());
                }
            }
            WriteAction::Unchanged => println!("unchanged {shown}"),
            WriteAction::Skipped => {
                eprintln!("warning: skipped {shown} ({skip_reason})");
            }
        }
    }
    for warning in &project.warnings {
        eprintln!("warning: {warning}");
    }

    let wired = match (wiring.claude, wiring.agents) {
        (true, true) => "claude, agents",
        (true, false) => "claude",
        (false, true) => "agents",
        (false, false) => "none",
    };
    println!(
        "Initialized {} skills at {} (wired: {wired})",
        embedded_skills().len(),
        display_path(&container.join("skills")),
    );
    Ok(())
}

/// Which discovery adapters to wire, resolved from `--agents`.
struct AgentWiring {
    claude: bool,
    agents: bool,
}

fn resolve_agent_wiring(
    values: &[AgentHarness],
    anchor: &Path,
) -> Result<AgentWiring, Box<dyn Error>> {
    let auto = values.contains(&AgentHarness::Auto);
    let none = values.contains(&AgentHarness::None);
    if (auto || none) && values.len() > 1 {
        return Err("--agents auto and none cannot be combined with other values".into());
    }
    if none {
        return Ok(AgentWiring {
            claude: false,
            agents: false,
        });
    }
    if auto {
        let claude = anchor.join(".claude").is_dir();
        let agents = anchor.join(AGENTS_MD_FILE).is_file()
            || anchor.join(".agents").is_dir()
            || anchor.join(".gemini").is_dir()
            || anchor.join(".pi").is_dir();
        if !claude && !agents {
            // Fresh project: being discoverable by default beats being minimal.
            return Ok(AgentWiring {
                claude: true,
                agents: true,
            });
        }
        return Ok(AgentWiring { claude, agents });
    }

    let mut wiring = AgentWiring {
        claude: false,
        agents: false,
    };
    for value in values {
        match value {
            AgentHarness::Claude => wiring.claude = true,
            AgentHarness::Codex
            | AgentHarness::Grok
            | AgentHarness::Openai
            | AgentHarness::Gemini
            | AgentHarness::Pi
            | AgentHarness::Agents => wiring.agents = true,
            AgentHarness::Auto | AgentHarness::None => unreachable!("handled above"),
        }
    }
    Ok(wiring)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WriteAction {
    Created,
    Unchanged,
    Skipped,
    Updated,
}

impl WriteAction {
    fn verb(self) -> &'static str {
        match self {
            WriteAction::Created => "created",
            WriteAction::Unchanged => "unchanged",
            WriteAction::Skipped => "skipped",
            WriteAction::Updated => "updated",
        }
    }
}

/// Per-file drift decision for skill files: never silently clobber local edits.
fn decide_write(on_disk: Option<&str>, contents: &str, force: bool) -> WriteAction {
    match on_disk {
        None => WriteAction::Created,
        Some(existing) if existing == contents => WriteAction::Unchanged,
        Some(_) if force => WriteAction::Updated,
        Some(_) => WriteAction::Skipped,
    }
}

/// Drift decision for symlink entries: a link already pointing at the right
/// target is unchanged; anything else at the path (a stale link, or a real
/// file/directory such as a user's own skill) is only replaced with --force.
fn decide_symlink_write(
    path: &Path,
    target: &Path,
    force: bool,
) -> Result<WriteAction, Box<dyn Error>> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(WriteAction::Created),
        Err(err) => Err(format!("inspect {}: {err}", path.display()).into()),
        Ok(meta) if meta.file_type().is_symlink() => {
            if fs::read_link(path)? == target {
                Ok(WriteAction::Unchanged)
            } else if force {
                Ok(WriteAction::Updated)
            } else {
                Ok(WriteAction::Skipped)
            }
        }
        Ok(_) if force => Ok(WriteAction::Updated),
        Ok(_) => Ok(WriteAction::Skipped),
    }
}

/// Drift decision for merged files (AGENTS.md): a difference is the managed
/// block converging, so it is always written.
fn decide_managed_write(on_disk: Option<&str>, contents: &str) -> WriteAction {
    match on_disk {
        None => WriteAction::Created,
        Some(existing) if existing == contents => WriteAction::Unchanged,
        Some(_) => WriteAction::Updated,
    }
}

fn read_optional(path: &Path) -> Result<Option<String>, Box<dyn Error>> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("read {}: {err}", path.display()).into()),
    }
}

/// Prefer a cwd-relative path in status output; fall back to the full path.
fn display_path(path: &Path) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(&cwd).ok())
        .unwrap_or(path)
        .display()
        .to_string()
}

fn run_describe(args: &DescribeArgs) -> Result<(), Box<dyn Error>> {
    match args.format {
        ManifestFormat::Json => {
            let json = run_manifest_harness(
                &HarnessOptions {
                    path: args.path.clone(),
                    manifest_path: args.manifest_path.clone(),
                    package: args.package.clone(),
                    features: args.features.clone(),
                    no_default_features: args.no_default_features,
                    entrypoint: args.entrypoint.clone(),
                    distributed_path: args.distributed_path.clone(),
                },
                HarnessMode::DescribeJson,
                None,
            )?;
            let envelope: serde_json::Value = serde_json::from_str(&json)?;
            validate_manifest_json(&envelope)?;
            if std::env::var_os("DISTRIBUTED_LIFECYCLE_ROOT").is_some()
                && std::env::var_os("DISTRIBUTED_LIFECYCLE_CHECK").as_deref()
                    != Some(std::ffi::OsStr::new("1"))
            {
                let cargo_manifest =
                    resolve_target_manifest_path(&args.path, args.manifest_path.as_deref())?;
                build_declared_wasm_pures(&envelope, &cargo_manifest, None)?;
            }
            println!("{}", serde_json::to_string_pretty(&envelope)?);
            Ok(())
        }
    }
}

const MAX_CLIENT_MANIFEST_BYTES: usize = 16 * 1024 * 1024;
const MAX_CLIENT_DOCUMENT_BYTES: usize = 1024 * 1024;

fn run_client(args: &ClientArgs) -> Result<(), Box<dyn Error>> {
    let manifest_source =
        read_utf8_bounded(&args.manifest, MAX_CLIENT_MANIFEST_BYTES, "client manifest")?;
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest_source).map_err(|error| -> Box<dyn Error> {
            format!("parse client manifest {}: {error}", args.manifest.display()).into()
        })?;
    let selector = match (&args.role, &args.surface) {
        (Some(role), None) => ClientSurfaceIdentity::role(role.clone()),
        (None, Some(surface)) => {
            // Prefer explicit CLI roles when both lists are provided; otherwise
            // take eligible/schema roles from the application surface in the
            // manifest (one source of truth — no dual inventory config).
            let (eligible_roles, schema_roles) = if !args.eligible_role.is_empty()
                && !args.schema_role.is_empty()
            {
                (args.eligible_role.clone(), args.schema_role.clone())
            } else if !args.eligible_role.is_empty() || !args.schema_role.is_empty() {
                return Err(
                        "pass both --eligible-role and --schema-role, or neither (to use the manifest surface)"
                            .into(),
                    );
            } else {
                application_roles_from_manifest(&manifest, surface)?
            };
            ClientSurfaceIdentity::application(surface.clone(), eligible_roles, schema_roles)
        }
        _ => {
            return Err("pass exactly one of --role <name> or --surface <application-name>".into());
        }
    };
    let documents = collect_client_documents(&args.documents)?;
    let project = compile_client(ClientCompileInput::from_manifest_json(
        manifest, selector, documents,
    )?)?;

    if args.check {
        check_client_project(&args.out, &project)?;
        println!(
            "Distributed client artifacts are current ({} files)",
            project.files.len()
        );
    } else {
        write_client_project(&args.out, &project)?;
        println!(
            "Generated {} Distributed client artifacts at {}",
            project.files.len(),
            args.out.display()
        );
    }
    Ok(())
}

fn read_utf8_bounded(path: &Path, limit: usize, label: &str) -> Result<String, Box<dyn Error>> {
    let bytes =
        fs::read(path).map_err(|error| format!("read {label} {}: {error}", path.display()))?;
    if bytes.len() > limit {
        return Err(format!(
            "{label} {} is {} bytes; maximum supported size is {limit}",
            path.display(),
            bytes.len()
        )
        .into());
    }
    String::from_utf8(bytes)
        .map_err(|error| format!("{label} {} is not UTF-8: {error}", path.display()).into())
}

/// Read application eligible/schema roles from the client manifest surface.
///
/// Application surfaces already declare these on the exported manifest; the
/// client compiler should not require them again on the CLI when `--surface`
/// is used.
///
/// Kind/name mismatches deliberately return empty role lists so
/// `compile_client` can emit the shared `client.manifest.surface_mismatch`
/// diagnostic (one validation path for CLI and library callers).
fn application_roles_from_manifest(
    manifest: &serde_json::Value,
    surface_name: &str,
) -> Result<(Vec<String>, Vec<String>), Box<dyn Error>> {
    let Some(surface) = manifest.get("surface") else {
        return Ok((Vec::new(), Vec::new()));
    };
    let kind = surface
        .get("kind")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    let name = surface
        .get("name")
        .and_then(|value| value.as_str())
        .unwrap_or("");
    if kind != "application" || name != surface_name {
        return Ok((Vec::new(), Vec::new()));
    }
    let roles = |field: &str| -> Result<Vec<String>, Box<dyn Error>> {
        let values = surface
            .get(field)
            .and_then(|value| value.as_array())
            .ok_or_else(|| format!("client manifest surface is missing non-empty `{field}`"))?;
        let roles = values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("client manifest surface `{field}` must be strings"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if roles.is_empty() {
            return Err(format!("client manifest surface `{field}` must not be empty").into());
        }
        Ok(roles)
    };
    Ok((roles("eligible_roles")?, roles("schema_roles")?))
}

fn collect_client_documents(patterns: &[String]) -> Result<Vec<ClientDocument>, Box<dyn Error>> {
    let project_root = fs::canonicalize(std::env::current_dir()?)?;
    let mut matched = BTreeMap::<PathBuf, String>::new();
    for pattern in patterns {
        if pattern.trim().is_empty() {
            return Err("--documents glob must not be empty".into());
        }

        // Exact existing files must not go through glob expansion. Paths can
        // contain SvelteKit route params such as `[[gameId]]`, which are valid
        // path characters but glob metacharacters.
        let direct = PathBuf::from(pattern);
        if direct.is_file() {
            insert_client_document_path(&project_root, &mut matched, &direct)?;
            continue;
        }

        let mut pattern_matches = 0usize;
        let entries = glob::glob(pattern)
            .map_err(|error| format!("invalid --documents glob `{pattern}`: {error}"))?;
        for entry in entries {
            let path =
                entry.map_err(|error| format!("expand --documents glob `{pattern}`: {error}"))?;
            insert_client_document_path(&project_root, &mut matched, &path)?;
            pattern_matches += 1;
        }
        if pattern_matches == 0 {
            return Err(format!("--documents glob `{pattern}` matched no files").into());
        }
    }

    matched
        .into_iter()
        .map(|(path, source_path)| {
            Ok(ClientDocument::new(
                source_path,
                read_utf8_bounded(&path, MAX_CLIENT_DOCUMENT_BYTES, "GraphQL document")?,
            ))
        })
        .collect()
}

fn insert_client_document_path(
    project_root: &Path,
    matched: &mut BTreeMap<PathBuf, String>,
    path: &Path,
) -> Result<(), Box<dyn Error>> {
    let canonical = fs::canonicalize(path)
        .map_err(|error| format!("resolve GraphQL document {}: {error}", path.display()))?;
    if !canonical.is_file() {
        return Err(format!("GraphQL document {} is not a file", path.display()).into());
    }
    let relative = canonical.strip_prefix(project_root).map_err(|_| {
        format!(
            "GraphQL document {} resolves outside project root {}",
            path.display(),
            project_root.display()
        )
    })?;
    let source_path = portable_relative_path(relative)?;
    matched.entry(canonical).or_insert(source_path);
    Ok(())
}

fn portable_relative_path(path: &Path) -> Result<String, Box<dyn Error>> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(value) => parts.push(value.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => {
                return Err(
                    format!("path {} is not a portable relative path", path.display()).into(),
                )
            }
        }
    }
    if parts.is_empty() {
        return Err(format!("path {} has no file name", path.display()).into());
    }
    Ok(parts.join("/"))
}

fn run_client_manifest(args: &ClientManifestArgs) -> Result<(), Box<dyn Error>> {
    let json = run_manifest_harness(
        &HarnessOptions {
            path: args.path.clone(),
            manifest_path: args.manifest_path.clone(),
            package: args.package.clone(),
            features: args.features.clone(),
            no_default_features: args.no_default_features,
            entrypoint: args.entrypoint.clone(),
            distributed_path: args.distributed_path.clone(),
        },
        HarnessMode::ClientManifest,
        None,
    )?;
    let manifest: serde_json::Value = serde_json::from_str(&json)?;
    validate_client_manifest_json(&manifest)?;
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

fn run_game_manifest(args: &GameManifestArgs) -> Result<(), Box<dyn Error>> {
    let json = run_manifest_harness(
        &HarnessOptions {
            path: args.path.clone(),
            manifest_path: args.manifest_path.clone(),
            package: args.package.clone(),
            features: args.features.clone(),
            no_default_features: args.no_default_features,
            entrypoint: args.entrypoint.clone(),
            distributed_path: None,
        },
        HarnessMode::GameManifest,
        None,
    )?;
    crate::game_client::validate_game_surface(&json)?;
    let value: serde_json::Value = serde_json::from_str(&json)?;
    let pretty = serde_json::to_string_pretty(&value)? + "\n";
    match &args.out {
        Some(path) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, pretty)
                .map_err(|error| format!("write game surface {}: {error}", path.display()))?;
        }
        None => print!("{pretty}"),
    }
    Ok(())
}

fn run_game_client(args: &GameClientArgs) -> Result<(), Box<dyn Error>> {
    let source = read_utf8_bounded(&args.manifest, MAX_CLIENT_MANIFEST_BYTES, "game surface")?;
    let ext = match args.import_extension {
        GameImportExtension::Ts => crate::game_client::ImportExtension::Ts,
        GameImportExtension::Js => crate::game_client::ImportExtension::Js,
        GameImportExtension::None => crate::game_client::ImportExtension::None,
    };
    let files = crate::game_client::generate_game_client(&source, ext)
        .map_err(|error| format!("{}: {error}", args.manifest.display()))?;
    if args.check {
        crate::game_client::check_game_client(&args.out, &files)?;
        println!(
            "Game client for {} is current ({} files)",
            args.manifest.display(),
            files.len()
        );
    } else {
        crate::game_client::write_game_client(&args.out, &files)?;
        println!(
            "Generated {} game client files at {}",
            files.len(),
            args.out.display()
        );
    }
    Ok(())
}

fn run_game_wasm(args: &GameWasmArgs) -> Result<(), Box<dyn Error>> {
    let source = read_utf8_bounded(&args.manifest, MAX_CLIENT_MANIFEST_BYTES, "game surface")?;
    let cargo_manifest = args
        .manifest_path
        .clone()
        .unwrap_or_else(|| args.path.join("Cargo.toml"));
    let outcome = crate::game_wasm::run_game_wasm(&crate::game_wasm::GameWasmOptions {
        surface: &source,
        cargo_manifest: &cargo_manifest,
        out: &args.out,
        check: args.check,
    })
    .map_err(|error| format!("{}: {error}", args.manifest.display()))?;
    match outcome {
        crate::game_wasm::GameWasmOutcome::Current(path) => {
            println!("Compiled game module {} is current", path.display())
        }
        crate::game_wasm::GameWasmOutcome::Built(path) => {
            println!("Compiled game module to {}", path.display())
        }
    }
    Ok(())
}

fn run_schema(args: &SchemaArgs) -> Result<(), Box<dyn Error>> {
    let mode = match args.format {
        SchemaFormat::Graphql => HarnessMode::SchemaGraphql,
        _ => HarnessMode::SchemaSql(args.dialect),
    };
    let rendered = run_manifest_harness(
        &HarnessOptions {
            path: args.path.clone(),
            manifest_path: args.manifest_path.clone(),
            package: args.package.clone(),
            features: args.features.clone(),
            no_default_features: args.no_default_features,
            entrypoint: args.entrypoint.clone(),
            distributed_path: args.distributed_path.clone(),
        },
        mode,
        None,
    ).map_err(|err| -> Box<dyn Error> {
        let msg = err.to_string();
        if msg.contains("graphql_sdl") || msg.contains("no method named `graphql_sdl`") {
            format!(
                "target service's distributed version predates read-model GraphQL schema support — upgrade distributed to a version that provides graphql_sdl_for_tables(): {msg}"
            ).into()
        } else {
            err
        }
    })?;

    let content = match args.format {
        SchemaFormat::Sql => rendered,
        SchemaFormat::Atlas => render_atlas_schema(&atlas_spec_from_flags(args, rendered)?)?,
        SchemaFormat::Graphql => rendered,
    };

    if let Some(out) = &args.out {
        if let Some(parent) = out.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::write(out, content)?;
    } else {
        print!("{content}");
    }
    Ok(())
}

/// Build an [`AtlasSchemaSpec`] from `--format atlas` flags plus the rendered
/// desired-state SQL. The database reference must be given explicitly (a Secret
/// reference for GitOps, or an inline URL for dev).
fn atlas_spec_from_flags(
    args: &SchemaArgs,
    sql: String,
) -> Result<AtlasSchemaSpec, Box<dyn Error>> {
    let name = args
        .name
        .clone()
        .ok_or("--name is required for --format atlas")?;

    let database = match (&args.db_url, &args.db_secret) {
        (Some(_), Some(_)) => {
            return Err("pass either --db-url or --db-secret, not both".into());
        }
        (Some(url), None) => AtlasDatabaseUrl::Inline(url.clone()),
        (None, Some(secret)) => AtlasDatabaseUrl::SecretKeyRef {
            name: secret.clone(),
            key: args.db_secret_key.clone(),
        },
        (None, None) => {
            return Err(
                "--format atlas needs a database: pass --db-secret <name> (GitOps) or --db-url <url> (dev)"
                    .into(),
            );
        }
    };

    Ok(AtlasSchemaSpec {
        name,
        namespace: args.namespace.clone(),
        database,
        dev_url: args.dev_url.clone(),
        sql,
    })
}

/// Write one generated file under `output_dir`, creating parent directories and
/// honoring the optional mode hint (a symlink whose `contents` is the
/// relative target).
fn write_generated_file(output_dir: &Path, file: &GeneratedFile) -> Result<(), Box<dyn Error>> {
    let path = output_dir.join(&file.path);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if file.mode == Some(FileMode::Symlink) {
        return replace_with_symlink(&path, Path::new(&file.contents));
    }
    fs::write(&path, &file.contents)?;
    Ok(())
}

/// Point `path` at `target`, replacing whatever is there. Only reached after a
/// write decision said to write, so removal of an existing entry is deliberate
/// (a stale link, or an old copy being converted with --force).
#[cfg(unix)]
fn replace_with_symlink(path: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path)?,
        Ok(_) => fs::remove_file(path)?,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(format!("inspect {}: {err}", path.display()).into()),
    }
    std::os::unix::fs::symlink(target, path)?;
    Ok(())
}

#[cfg(not(unix))]
fn replace_with_symlink(path: &Path, _target: &Path) -> Result<(), Box<dyn Error>> {
    // generate_skills emits copies instead of symlinks off unix; reaching this
    // means a generator bug, not a user error.
    Err(format!(
        "symlink generation is unsupported on this platform: {}",
        path.display()
    )
    .into())
}

/// The harness printed an application manifest that the runtime this CLI
/// links accepts; the runtime also refuses one compiled by another framework
/// release.
fn validate_manifest_json(envelope: &serde_json::Value) -> Result<(), Box<dyn Error>> {
    let manifest =
        serde_json::from_value::<ApplicationManifest>(envelope.clone()).map_err(|error| {
            let version = envelope
                .get("schema_version")
                .unwrap_or(&serde_json::Value::Null);
            format!(
                "invalid Distributed application manifest (schema_version {version}; \
                 this CLI reads {APPLICATION_MANIFEST_SCHEMA_VERSION}): {error}"
            )
        })?;
    manifest
        .validate()
        .map_err(|error| format!("invalid Distributed application manifest: {error}").into())
}

/// The harness printed exactly the client manifest this CLI was built with.
fn validate_client_manifest_json(manifest: &serde_json::Value) -> Result<(), Box<dyn Error>> {
    serde_json::from_value::<crate::DistributedClientManifest>(manifest.clone())
        .map(drop)
        .map_err(|error| format!("invalid Distributed client manifest: {error}").into())
}

pub(crate) fn resolve_distributed_path(
    provided: Option<&Path>,
    anchor: &Path,
) -> Result<PathBuf, Box<dyn Error>> {
    if let Some(path) = provided {
        return validate_distributed_path(path);
    }
    if let Ok(path) = std::env::var("DISTRIBUTED_PATH") {
        return validate_distributed_path(Path::new(&path));
    }

    let current = std::env::current_dir()?;
    find_distributed_crate(anchor.ancestors().chain(current.ancestors()))
}

/// The first `root` or `root/distributed` holding the `distributed` crate,
/// searching `roots` in order.
fn find_distributed_crate<'a>(
    roots: impl IntoIterator<Item = &'a Path>,
) -> Result<PathBuf, Box<dyn Error>> {
    for root in roots {
        for candidate in [root.to_path_buf(), root.join("distributed")] {
            if candidate.join("Cargo.toml").exists()
                && cargo_toml_package_name(&candidate.join("Cargo.toml")).as_deref()
                    == Some("distributed")
            {
                return Ok(candidate.canonicalize()?);
            }
        }
    }

    Err("unable to find local Distributed crate; pass --distributed-path".into())
}

fn validate_distributed_path(path: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let path = path.canonicalize()?;
    let manifest = path.join("Cargo.toml");
    if !manifest.exists() {
        return Err(format!("{} does not contain Cargo.toml", path.display()).into());
    }
    if cargo_toml_package_name(&manifest).as_deref() != Some("distributed") {
        return Err(format!("{} is not the Distributed crate", path.display()).into());
    }
    Ok(path)
}

fn cargo_toml_package_name(path: &Path) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let mut in_package = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed == "[package]" {
            in_package = true;
            continue;
        }
        if trimmed.starts_with('[') {
            in_package = false;
        }
        if in_package {
            if let Some(value) = trimmed.strip_prefix("name") {
                let value = value.trim_start();
                if let Some(value) = value.strip_prefix('=') {
                    return value.trim().trim_matches('"').to_string().into();
                }
            }
        }
    }
    None
}

fn absolute_path(path: &Path) -> Result<PathBuf, Box<dyn Error>> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

pub(crate) fn path_for_toml(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema_args() -> SchemaArgs {
        SchemaArgs {
            path: PathBuf::from("."),
            manifest_path: None,
            package: None,
            features: Vec::new(),
            no_default_features: false,
            entrypoint: None,
            dialect: SchemaDialect::Postgres,
            format: SchemaFormat::Atlas,
            name: Some("orders".to_string()),
            namespace: None,
            db_secret: Some("orders-db".to_string()),
            db_secret_key: "url".to_string(),
            db_url: None,
            dev_url: None,
            out: None,
            distributed_path: None,
        }
    }

    #[test]
    fn write_decisions_cover_absent_identical_and_drift() {
        for force in [false, true] {
            assert_eq!(decide_write(None, "new", force), WriteAction::Created);
            assert_eq!(
                decide_write(Some("same"), "same", force),
                WriteAction::Unchanged
            );
        }
        assert_eq!(
            decide_write(Some("edited"), "new", false),
            WriteAction::Skipped
        );
        assert_eq!(
            decide_write(Some("edited"), "new", true),
            WriteAction::Updated
        );

        // Merged files converge without --force.
        assert_eq!(decide_managed_write(None, "new"), WriteAction::Created);
        assert_eq!(
            decide_managed_write(Some("same"), "same"),
            WriteAction::Unchanged
        );
        assert_eq!(
            decide_managed_write(Some("old"), "new"),
            WriteAction::Updated
        );
    }

    #[test]
    fn agent_wiring_maps_aliases_and_rejects_mixed_auto() {
        let anchor = Path::new("/nonexistent-anchor-for-wiring-test");
        // Aliases collapse onto the agents adapter; claude stays separate.
        for alias in [
            AgentHarness::Codex,
            AgentHarness::Grok,
            AgentHarness::Openai,
            AgentHarness::Gemini,
            AgentHarness::Pi,
            AgentHarness::Agents,
        ] {
            let wiring = resolve_agent_wiring(&[alias], anchor).unwrap();
            assert!(!wiring.claude);
            assert!(wiring.agents);
        }
        let wiring =
            resolve_agent_wiring(&[AgentHarness::Claude, AgentHarness::Codex], anchor).unwrap();
        assert!(wiring.claude && wiring.agents);

        let wiring = resolve_agent_wiring(&[AgentHarness::None], anchor).unwrap();
        assert!(!wiring.claude && !wiring.agents);

        // Auto on a project with no harness evidence wires both.
        let wiring = resolve_agent_wiring(&[AgentHarness::Auto], anchor).unwrap();
        assert!(wiring.claude && wiring.agents);

        assert!(resolve_agent_wiring(&[AgentHarness::Auto, AgentHarness::Claude], anchor).is_err());
        assert!(resolve_agent_wiring(&[AgentHarness::None, AgentHarness::Agents], anchor).is_err());
    }

    #[test]
    fn client_manifest_validator_rejects_other_versions() {
        let error = validate_client_manifest_json(&serde_json::json!({"manifest_version": 3}))
            .expect_err("pre-release v3 manifests must be rejected");
        assert!(
            error.to_string().contains("version 3; expected 2"),
            "{error}"
        );
    }

    #[test]
    fn project_generation_errors_preserve_the_failing_phase() {
        let harness_error = "manifest harness failed for package `client-surface`";
        assert!(!is_application_introspection_failure(harness_error));
        assert!(is_application_introspection_failure(
            "lifecycle node `application` executor failed"
        ));
    }

    #[test]
    fn atlas_spec_uses_secret_ref_by_default() {
        let spec = atlas_spec_from_flags(&schema_args(), "CREATE TABLE orders (id text);".into())
            .expect("secret ref spec");
        assert_eq!(
            spec.database,
            AtlasDatabaseUrl::SecretKeyRef {
                name: "orders-db".to_string(),
                key: "url".to_string(),
            }
        );
        assert_eq!(spec.name, "orders");
    }

    #[test]
    fn atlas_inline_url_when_db_url_given() {
        let mut args = schema_args();
        args.db_secret = None;
        args.db_url = Some("postgres://localhost/orders".to_string());
        let spec = atlas_spec_from_flags(&args, "CREATE TABLE orders (id text);".into()).unwrap();
        assert_eq!(
            spec.database,
            AtlasDatabaseUrl::Inline("postgres://localhost/orders".to_string())
        );
    }

    #[test]
    fn atlas_requires_name_and_a_database() {
        let mut no_name = schema_args();
        no_name.name = None;
        assert!(atlas_spec_from_flags(&no_name, "sql".into()).is_err());

        let mut no_db = schema_args();
        no_db.db_secret = None;
        assert!(atlas_spec_from_flags(&no_db, "sql".into()).is_err());

        let mut both = schema_args();
        both.db_url = Some("postgres://localhost/orders".to_string());
        assert!(atlas_spec_from_flags(&both, "sql".into()).is_err());
    }

    fn application_envelope() -> serde_json::Value {
        serde_json::json!({
            "schema_version": APPLICATION_MANIFEST_SCHEMA_VERSION,
            "name": "orders",
            "modules": [],
            "surfaces": [],
            "extensions": [{
                "id": "distributed.framework",
                "version": 1,
                "value": { "release": env!("CARGO_PKG_VERSION") }
            }]
        })
    }

    type EnvelopeEdit = fn(&mut serde_json::Value);

    /// What `describe` accepts from the harness, and each reason it refuses
    /// an envelope: the runtime's own decoding and validation, then the
    /// framework release.
    #[test]
    fn application_manifest_envelopes_are_checked_by_the_runtime() {
        validate_manifest_json(&application_envelope()).unwrap();
        let rows: [(EnvelopeEdit, &str); 10] = [
            (
                |v| v["schema_version"] = "3".into(),
                "(schema_version \"3\"; this CLI reads 3): invalid type: string \"3\", expected u32",
            ),
            (
                |v| {
                    v["schema_version"] = 2.into();
                    v["retired"] = true.into();
                },
                "(schema_version 2; this CLI reads 3): unknown field `retired`",
            ),
            (
                |v| v["schema_version"] = 2.into(),
                "unsupported application manifest schema version 2; expected 3",
            ),
            (
                |v| v["name"] = "".into(),
                "invalid application identity ``",
            ),
            (
                |v| v["surfaces"] = 1.into(),
                "invalid type: integer `1`, expected a sequence",
            ),
            (
                |v| v["models"] = serde_json::json!([]),
                "unknown field `models`",
            ),
            (
                |v| v["extensions"] = serde_json::json!([]),
                "missing framework compatibility",
            ),
            (
                |v| v["extensions"][0]["version"] = 2.into(),
                "framework compatibility extension version must be 1",
            ),
            (
                |v| v["extensions"][0]["value"]["release"] = "".into(),
                "invalid framework release identity ``",
            ),
            (
                |v| v["extensions"][0]["value"]["release"] = "0.0.0-other".into(),
                "framework release `0.0.0-other` does not match compiling framework",
            ),
        ];
        for (edit, expected) in rows {
            let mut envelope = application_envelope();
            edit(&mut envelope);
            let error = validate_manifest_json(&envelope).unwrap_err().to_string();
            assert!(error.contains(expected), "expected `{expected}`: {error}");
        }
    }

    /// Roles come from the matching application surface; any other surface
    /// yields none so the compiler reports the mismatch, and a matching
    /// surface with unusable roles is an error.
    #[test]
    fn client_roles_come_from_the_matching_application_surface() {
        let manifest = |surface: serde_json::Value| serde_json::json!({ "surface": surface });
        let application = serde_json::json!({
            "kind": "application",
            "name": "orders",
            "eligible_roles": ["user", "admin"],
            "schema_roles": ["user"]
        });
        assert_eq!(
            application_roles_from_manifest(&manifest(application.clone()), "orders").unwrap(),
            (
                vec!["user".to_string(), "admin".to_string()],
                vec!["user".to_string()]
            )
        );
        let none = (Vec::new(), Vec::new());
        assert_eq!(
            application_roles_from_manifest(&serde_json::json!({}), "orders").unwrap(),
            none
        );
        assert_eq!(
            application_roles_from_manifest(&manifest(application.clone()), "billing").unwrap(),
            none
        );
        let mut role = application.clone();
        role["kind"] = "role".into();
        assert_eq!(
            application_roles_from_manifest(&manifest(role), "orders").unwrap(),
            none
        );

        let rows = [
            (
                "schema_roles",
                serde_json::Value::Null,
                "missing non-empty `schema_roles`",
            ),
            (
                "eligible_roles",
                serde_json::json!([1]),
                "`eligible_roles` must be strings",
            ),
            (
                "schema_roles",
                serde_json::json!([]),
                "`schema_roles` must not be empty",
            ),
        ];
        for (field, value, expected) in rows {
            let mut surface = application.clone();
            surface[field] = value;
            let error = application_roles_from_manifest(&manifest(surface), "orders")
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{field}: {error}");
        }
    }

    /// The crate search takes the first root holding the `distributed`
    /// package, directly or in a `distributed` child, and reads the package
    /// name only from `[package]`.
    #[test]
    fn the_distributed_crate_is_found_by_its_package_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let write = |path: &str, contents: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        };
        write(
            "app/Cargo.toml",
            "[workspace]\nname = \"distributed\"\n[package]\nname = \"app\"\n",
        );
        write(
            "app/distributed/Cargo.toml",
            "[package]\nname=\"distributed\"\n",
        );
        write(
            "other/Cargo.toml",
            "[dependencies]\nname = \"distributed\"\n",
        );
        write("no-name/Cargo.toml", "[package]\nversion = \"1\"\n");

        let app = root.join("app");
        assert_eq!(
            find_distributed_crate([app.as_path(), root.as_path()]).unwrap(),
            app.join("distributed")
        );
        let error =
            find_distributed_crate([root.join("other").as_path(), root.join("no-name").as_path()])
                .unwrap_err();
        assert!(
            error.to_string().contains("pass --distributed-path"),
            "{error}"
        );

        assert_eq!(
            resolve_distributed_path(Some(&app.join("distributed")), &root).unwrap(),
            app.join("distributed")
        );
        for (path, expected) in [
            (root.clone(), "does not contain Cargo.toml"),
            (app.clone(), "is not the Distributed crate"),
        ] {
            let error = resolve_distributed_path(Some(&path), &root)
                .unwrap_err()
                .to_string();
            assert!(error.contains(expected), "{}: {error}", path.display());
        }
        assert!(resolve_distributed_path(Some(&root.join("absent")), &root).is_err());
    }

    /// Small path and input decisions shared by several commands.
    #[test]
    fn path_and_input_helpers_refuse_what_they_cannot_represent() {
        assert_eq!(
            portable_relative_path(Path::new("./src/routes/q.graphql")).unwrap(),
            "src/routes/q.graphql"
        );
        for path in ["../q.graphql", "/abs/q.graphql", "."] {
            assert!(portable_relative_path(Path::new(path)).is_err(), "{path}");
        }

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("input.json");
        fs::write(&file, "four").unwrap();
        assert_eq!(read_utf8_bounded(&file, 4, "manifest").unwrap(), "four");
        let error = read_utf8_bounded(&file, 3, "manifest")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("is 4 bytes; maximum supported size is 3"),
            "{error}"
        );
        fs::write(&file, [0xff, 0xfe]).unwrap();
        let error = read_utf8_bounded(&file, 4, "manifest")
            .unwrap_err()
            .to_string();
        assert!(error.contains("is not UTF-8"), "{error}");
        assert!(read_utf8_bounded(&dir.path().join("absent"), 4, "manifest").is_err());
    }
}
