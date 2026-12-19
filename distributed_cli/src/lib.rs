//! The `distributed` CLI for Distributed applications — both a binary and a library.
//!
//! It bundles pure generation (`atlas`, `skills`), the build/dev lifecycle
//! (`lifecycle`), and the clap
//! command surface (`cli`). The binary parses [`DistributedArgs`] and
//! dispatches with [`run`].

mod atlas;
mod cli;
mod client_compiler;
pub mod contracts;
mod game_client;
mod game_wasm;
mod generated_dir;
#[cfg(test)]
#[path = "../tests/support/golden.rs"]
mod golden;
mod js_framework;
pub mod lifecycle;
mod manifest_harness;
pub mod operations;
mod process;
mod skills;
mod wasm_pack;
mod wasm_pures;

pub use atlas::{render_atlas_schema, AtlasDatabaseUrl, AtlasSchemaError, AtlasSchemaSpec};
pub use cli::{
    run, AgentHarness, BuildArgs, ClientArgs, ClientManifestArgs, DescribeArgs, DevArgs,
    DistributedArgs, DistributedCommands, GameClientArgs, GameManifestArgs, GameWasmArgs,
    JavascriptWatchArgs, LifecycleOutput, ManifestFormat, ProbeArgs, SchemaArgs, SchemaDialect,
    SchemaFormat, SealArgs, SkillsArgs, SkillsCommands, SkillsInitArgs,
};
pub use client_compiler::{
    compile_client, ClientCompileError, ClientCompileInput, ClientDocument, ClientSourceLocation,
    ClientSurfaceIdentity, DistributedClientManifest, GeneratedClientFile, GeneratedClientProject,
    GeneratedIslandDirectives, GeneratedIslandLiveCoverage, GeneratedIslandPlan,
    GeneratedIslandSource, GeneratedIslandVariable, GeneratedIslandVariableSchema,
    GeneratedOperationSummary,
};
pub use game_client::{generate_game_client, validate_game_surface, ImportExtension};
pub use lifecycle::{
    activate_lifecycle_project_generation, discover_lifecycle_project, run_lifecycle_project_build,
    run_lifecycle_project_dev, ArtifactNodeReceipt, BuildDrift, DiscoveredLifecycleProject,
    DistributedSourceIdentity, GenerationManifest, LifecycleActivation, LifecycleBuildReport,
    LifecycleBuildRequest, LifecycleDevConfig, LifecycleDevProbe, LifecycleDevProcess,
    LifecycleDevReport, LifecycleError, LifecycleExecutor, LifecycleProjectDevOptions,
    LifecycleProjectPlan, LifecycleStep, ReleaseManifest, ReleaseMember, UiAdapter,
    GENERATION_MANIFEST_SCHEMA_VERSION, NODE_RECEIPT_SCHEMA_VERSION,
    RELEASE_MANIFEST_SCHEMA_VERSION,
};
pub use skills::{embedded_skills, generate_skills, EmbeddedFile, EmbeddedSkill, SkillsInitSpec};

/// Generated files to write, plus advisory warnings. Filesystem-agnostic.
#[derive(Clone, Debug, Default)]
pub struct GeneratedProject {
    /// Files to write, with paths relative to the project directory.
    pub files: Vec<GeneratedFile>,
    /// Non-fatal advisory messages.
    pub warnings: Vec<String>,
}

/// A single generated file: a relative path and its contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedFile {
    /// Path relative to the project directory (forward slashes).
    pub path: String,
    /// File contents. For [`FileMode::Symlink`] entries this is the link
    /// target (a relative path), not file data.
    pub contents: String,
    /// Optional file mode hint. `None` = default text file.
    pub mode: Option<FileMode>,
}

/// File mode hint for a [`GeneratedFile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    /// The entry is a symbolic link; `contents` holds the relative target.
    Symlink,
}

pub(crate) fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub(crate) fn sha256_reader(mut reader: impl std::io::Read) -> std::io::Result<(u64, [u8; 32])> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut buf = [0u8; 8192];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        total += n as u64;
    }
    Ok((total, hash.finalize().into()))
}
