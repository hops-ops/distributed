//! Application build plan, generation records and development supervisor.

mod build;
mod dev;
mod plan;
pub(crate) mod program;
mod project;
mod receipt;
mod release;
pub(crate) mod runtime;

/// Internal process contract carrying the canonical CLI that initiated a
/// discovered lifecycle. It is deliberately not part of user-authored
/// lifecycle configuration.
pub(crate) const LIFECYCLE_CLI_EXECUTABLE_ENV: &str = "DISTRIBUTED_LIFECYCLE_CLI_EXECUTABLE";

/// A file the CLI puts in a directory it generates inside the application
/// source tree. Such a directory is a build product, never a lifecycle input:
/// hashing and watching skip it, so writing it does not start another build.
pub(crate) const GENERATED_DIRECTORY_MARKER: &str = ".distributed-generated";

pub use build::{
    activate_lifecycle_project_generation, run_lifecycle_project_build, BuildDrift,
    LifecycleActivation, LifecycleBuildReport, LifecycleBuildRequest,
};
pub use dev::{
    run_lifecycle_project_dev, LifecycleDevConfig, LifecycleDevProbe, LifecycleDevProcess,
    LifecycleDevReport, LifecycleProjectDevOptions,
};
pub use plan::{
    DistributedSourceIdentity, LifecycleError, LifecycleExecutor, LifecycleProjectPlan,
    LifecycleStep,
};
pub(crate) use project::discover_ui;
pub use project::{discover_lifecycle_project, DiscoveredLifecycleProject, UiAdapter};
pub use receipt::{
    ArtifactNodeReceipt, GenerationManifest, GENERATION_MANIFEST_SCHEMA_VERSION,
    NODE_RECEIPT_SCHEMA_VERSION,
};
pub use release::{ReleaseManifest, ReleaseMember, RELEASE_MANIFEST_SCHEMA_VERSION};

pub(crate) fn digest_bytes(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    format!("sha256:{}", crate::hex_lower(&Sha256::digest(bytes)))
}

pub(crate) fn validate_stable_value(value: &str, label: &str) -> Result<(), LifecycleError> {
    if value.is_empty() || value != value.trim() || value.len() > 4096 {
        return Err(LifecycleError::new(format!(
            "{label} must be a non-empty bounded stable value"
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(LifecycleError::new(format!(
            "{label} contains control characters"
        )));
    }
    Ok(())
}

pub(crate) fn validate_content_identity(value: &str, label: &str) -> Result<(), LifecycleError> {
    let hex = value
        .strip_prefix("sha256:")
        .ok_or_else(|| LifecycleError::new(format!("{label} must be a sha256 content identity")))?;
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err(LifecycleError::new(format!(
            "{label} must contain exactly 64 lowercase hexadecimal digits"
        )));
    }
    Ok(())
}

pub(crate) fn validate_portable_path(value: &str, label: &str) -> Result<(), LifecycleError> {
    use std::path::{Component, Path};

    if value.is_empty() || value.starts_with('/') || value.contains(['\\', '\0']) {
        return Err(LifecycleError::new(format!(
            "{label} `{value}` is not a portable relative path"
        )));
    }
    if Path::new(value).components().any(|component| {
        matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(LifecycleError::new(format!(
            "{label} `{value}` escapes the lifecycle root"
        )));
    }
    Ok(())
}
