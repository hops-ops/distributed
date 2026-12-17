use super::project::{APPLICATION_NODE, CLIENT_NODE};
use super::{
    digest_bytes, validate_content_identity, validate_portable_path, validate_stable_value,
    LifecycleDevConfig,
};
use crate::contracts::{validate_bounded_glob, validate_catalog_path, ContractArtifactKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LifecycleError {
    message: String,
    reason: LifecycleErrorReason,
    diagnostic: Option<serde_json::Value>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LifecycleErrorReason {
    Other,
    Canceled,
    Superseded,
}

impl LifecycleError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: LifecycleErrorReason::Other,
            diagnostic: None,
        }
    }

    pub(crate) fn canceled(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: LifecycleErrorReason::Canceled,
            diagnostic: None,
        }
    }

    pub(crate) fn superseded(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            reason: LifecycleErrorReason::Superseded,
            diagnostic: None,
        }
    }

    pub(crate) fn with_diagnostic(mut self, diagnostic: serde_json::Value) -> Self {
        self.diagnostic = Some(diagnostic);
        self
    }

    pub(crate) fn reason(&self) -> LifecycleErrorReason {
        self.reason
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    /// Stable structured diagnostic supplied by errors that expose one.
    pub fn diagnostic(&self) -> Option<&serde_json::Value> {
        self.diagnostic.as_ref()
    }
}

impl fmt::Display for LifecycleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for LifecycleError {}

/// The one Distributed source identity selected for a lifecycle.
///
/// The fields name independently resolved consumers so diagnostics can expose
/// cross-checkout drift. A coherent lifecycle requires all three values to be
/// exactly equal before either compiler runs.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DistributedSourceIdentity {
    pub rust: String,
    pub cli: String,
    pub javascript: String,
}

impl DistributedSourceIdentity {
    pub fn validate(&self) -> Result<(), LifecycleError> {
        validate_content_identity(&self.rust, "Distributed Rust source identity")?;
        validate_content_identity(&self.cli, "Distributed CLI source identity")?;
        validate_content_identity(&self.javascript, "Distributed JavaScript source identity")?;
        if self.rust != self.cli || self.rust != self.javascript {
            return Err(LifecycleError::new(format!(
                "mixed Distributed source identities: rust=`{}`, cli=`{}`, javascript=`{}`",
                self.rust, self.cli, self.javascript
            )));
        }
        Ok(())
    }

    pub fn resolved(&self) -> Result<&str, LifecycleError> {
        self.validate()?;
        Ok(&self.rust)
    }
}

pub(super) const MAX_EXECUTOR_ARGS: usize = 256;
const MAX_EXECUTOR_ARG_BYTES: usize = 16 * 1024;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleExecutor {
    /// Stable tool identity (for example a compiler version plus config digest).
    pub identity: String,
    /// Executable name or path. Commands are invoked directly, never by a shell.
    pub program: String,
    /// Argument vector. `{root}`, `{stage}`, and `{node}` are expanded per invocation.
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional declared node output that receives the executor's stdout bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout: Option<String>,
}

impl LifecycleExecutor {
    fn validate(&self, name: &str) -> Result<(), LifecycleError> {
        validate_stable_value(name, "lifecycle executor name")?;
        validate_content_identity(&self.identity, "lifecycle executor identity")?;
        validate_stable_value(&self.program, "lifecycle executor program")?;
        if self.args.len() > MAX_EXECUTOR_ARGS
            || self.args.iter().map(String::len).sum::<usize>() > MAX_EXECUTOR_ARG_BYTES
        {
            return Err(LifecycleError::new(format!(
                "executor `{name}` exceeds argument bounds"
            )));
        }
        if self.args.iter().any(|arg| arg.contains('\0')) {
            return Err(LifecycleError::new(format!(
                "executor `{name}` contains a NUL argument"
            )));
        }
        if let Some(stdout) = &self.stdout {
            validate_portable_path(stdout, "lifecycle executor stdout")?;
        }
        Ok(())
    }
}

/// One compiler and its workspace inputs and stage-relative outputs.
/// The manifest is always an implicit input to the client compiler.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LifecycleStep {
    pub inputs: BTreeSet<String>,
    pub outputs: BTreeSet<String>,
    pub executor: LifecycleExecutor,
}

#[derive(Clone, Debug)]
pub struct LifecycleProjectPlan {
    pub root: PathBuf,
    pub application: String,
    pub source: DistributedSourceIdentity,
    pub manifest: LifecycleStep,
    pub clients: Option<LifecycleStep>,
    pub dev: Option<LifecycleDevConfig>,
    pub out: PathBuf,
    pub cli_executable: PathBuf,
}

impl LifecycleProjectPlan {
    pub(super) fn steps(
        &self,
    ) -> impl Iterator<Item = (&'static str, ContractArtifactKind, &LifecycleStep)> {
        use ContractArtifactKind::*;
        std::iter::once((APPLICATION_NODE, ApplicationManifest, &self.manifest)).chain(
            self.clients
                .as_ref()
                .map(|step| (CLIENT_NODE, GeneratedClientTree, step)),
        )
    }

    // Topology is portable. Executable paths and runtime settings stay local.
    pub(super) fn topology_id(&self) -> Result<String, LifecycleError> {
        let steps = self
            .steps()
            .map(|(id, kind, step)| (id, kind, &step.inputs, &step.outputs))
            .collect::<Vec<_>>();
        let bytes = serde_json::to_vec(&(&self.application, self.source.resolved()?, steps))
            .map_err(|error| LifecycleError::new(error.to_string()))?;
        Ok(digest_bytes(&bytes))
    }

    pub fn validate(&self) -> Result<(), LifecycleError> {
        validate_stable_value(&self.application, "application identity")?;
        self.source.validate()?;
        if let Some(dev) = &self.dev {
            dev.validate()?;
        }
        let mut outputs = vec![Path::new("generation.json"), Path::new("release.json")];
        for (name, _, step) in self.steps() {
            step.executor.validate(name)?;
            if step.inputs.is_empty() || step.outputs.is_empty() || step.outputs.len() > 256 {
                return Err(LifecycleError::new(
                    "lifecycle step requires inputs and 1..=256 outputs",
                ));
            }
            for input in &step.inputs {
                validate_catalog_path(input, true)
                    .map_err(|error| LifecycleError::new(error.to_string()))?;
                if input.contains(['*', '?', '[']) {
                    validate_bounded_glob(input)
                        .map_err(|error| LifecycleError::new(error.to_string()))?;
                }
            }
            for output in &step.outputs {
                validate_catalog_path(output, false)
                    .map_err(|error| LifecycleError::new(error.to_string()))?;
                let path = Path::new(output);
                if outputs
                    .iter()
                    .any(|other| path.starts_with(other) || other.starts_with(path))
                {
                    return Err(LifecycleError::new(format!(
                        "overlapping lifecycle output {output}"
                    )));
                }
                outputs.push(path);
            }
            if step
                .executor
                .stdout
                .as_ref()
                .is_some_and(|path| !step.outputs.contains(path))
            {
                return Err(LifecycleError::new(
                    "executor stdout is not a declared node output",
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn test_plan() -> LifecycleProjectPlan {
    let source = digest_bytes(b"source");
    let step = |input: &str, output: &str| LifecycleStep {
        inputs: BTreeSet::from([input.to_string()]),
        outputs: BTreeSet::from([output.to_string()]),
        executor: LifecycleExecutor {
            identity: digest_bytes(b"describe"),
            program: "distributed".into(),
            args: vec!["describe".into()],
            stdout: Some(output.into()),
        },
    };
    LifecycleProjectPlan {
        root: PathBuf::from("."),
        application: "orders".into(),
        source: DistributedSourceIdentity {
            rust: source.clone(),
            cli: source.clone(),
            javascript: source,
        },
        manifest: step("src/lib.rs", "application.json"),
        clients: Some(step("src/routes", "generated")),
        dev: None,
        out: PathBuf::from(".distributed/lifecycle"),
        cli_executable: PathBuf::from("distributed"),
    }
}
