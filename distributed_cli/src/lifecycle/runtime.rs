//! Build the local API before its serving process gives up the listener.

use super::{LifecycleDevProcess, LifecycleError};
use std::fs;
use std::io::{BufRead, BufReader, Seek};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

pub(crate) fn runtime_build(cwd: &Path, package: &str, binary: &str) -> Command {
    let mut command = Command::new("cargo");
    command
        .current_dir(cwd)
        .args(["build", "--package", package, "--bin", binary]);
    command
}

/// Only the native API command produced by discovery is split into a build
/// and a launch. Other process commands (including a Cargo UI) run as given.
pub(super) fn compile_api(
    cwd: &Path,
    api: &LifecycleDevProcess,
    cancel: Option<&AtomicBool>,
) -> Result<Option<tempfile::TempPath>, LifecycleError> {
    let [run, package_flag, package, bin_flag, binary] = api.args.as_slice() else {
        return Ok(None);
    };
    if api.program != "cargo" || run != "run" || package_flag != "--package" || bin_flag != "--bin"
    {
        return Ok(None);
    }
    let failure = |error| LifecycleError::new(format!("failed to prepare API {binary}: {error}"));
    // Keep Cargo diagnostics live on stderr. Its JSON output includes every
    // dependency, so spool it instead of holding the whole stream in memory.
    let mut messages = tempfile::tempfile().map_err(failure)?;
    let mut command = runtime_build(cwd, package, binary);
    command
        .envs(&api.env)
        .arg("--message-format=json-render-diagnostics")
        .stdout(messages.try_clone().map_err(failure)?);
    match crate::process::run(&mut command, cancel).map_err(failure)? {
        None => return Err(LifecycleError::canceled("API compilation canceled")),
        Some(status) if !status.success() => {
            return Err(LifecycleError::new(format!(
                "API build for {binary} failed with {status}"
            )));
        }
        _ => {}
    }
    // Cargo chooses the target directory, profile and platform suffix.
    messages.rewind().map_err(failure)?;
    let artifact = BufReader::new(messages)
        .lines()
        .map_while(Result::ok)
        .find_map(|line| {
            let msg: serde_json::Value = serde_json::from_str(&line).ok()?;
            (msg["reason"] == "compiler-artifact"
                && msg["target"]["name"] == *binary
                && msg["target"]["kind"][0] == "bin")
                .then(|| msg["executable"].as_str().map(PathBuf::from))?
        })
        .ok_or_else(|| {
            LifecycleError::new(format!("Cargo did not produce an executable for {binary}"))
        })?;

    // Keep the rollback executable independent of Cargo's next write. Close
    // the temporary file before exec and keep it on the target filesystem.
    let copy = tempfile::Builder::new()
        .prefix(".distributed-api-")
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile_in(artifact.parent().unwrap_or(cwd))
        .map_err(failure)?
        .into_temp_path();
    fs::copy(artifact, &copy).map_err(failure)?;
    Ok(Some(copy))
}
