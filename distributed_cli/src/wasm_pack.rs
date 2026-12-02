//! Where the browser WASM compiler, `wasm-pack`, comes from.
//!
//! One resolution order, used only when an application declares browser WASM
//! pures:
//!
//! 1. the `wasm-pack` on `PATH`, used as-is (any version);
//! 2. otherwise [`WASM_PACK_VERSION`] in the CLI's tool directory, which the
//!    CLI installs there on first need with `cargo install --locked` from
//!    crates.io. A Rust toolchain is already required, and crates.io is not the
//!    GitHub release host whose downloads failed in CI.
//!
//! The installed copy lives at `<cache>/distributed/tools/wasm-pack/<version>`,
//! where `<cache>` is `$XDG_CACHE_HOME`, else `~/.cache` (`%LOCALAPPDATA%` on
//! Windows). It is installed into a staging directory and renamed into place,
//! so a concurrent or interrupted install never leaves a half-written tool.
//! CI caches that directory under a key that includes this file's hash.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;

/// The `wasm-pack` the CLI installs when none is on `PATH`.
pub(crate) const WASM_PACK_VERSION: &str = "0.15.0";

const BINARY: &str = if cfg!(windows) {
    "wasm-pack.exe"
} else {
    "wasm-pack"
};

/// The `wasm-pack` to compile browser WASM pures with, installing the pinned
/// version on first need. Prints which one it uses.
pub(crate) fn wasm_pack(stop: Option<&AtomicBool>) -> Result<PathBuf, Box<dyn Error>> {
    resolve(on_path(), tools_dir().as_deref(), |root| {
        cargo_install(root, stop)
    })
}

/// The resolution order, with the `PATH` lookup, the tool directory and the
/// installer supplied by the caller. `install` puts `bin/wasm-pack` under the
/// root it is given.
fn resolve(
    on_path: Option<PathBuf>,
    tools: Option<&Path>,
    install: impl FnOnce(&Path) -> Result<(), Box<dyn Error>>,
) -> Result<PathBuf, Box<dyn Error>> {
    if let Some(found) = on_path {
        eprintln!("distributed: using wasm-pack on PATH: {}", found.display());
        return Ok(found);
    }
    let manual = format!(
        "or install it yourself: `cargo install --locked wasm-pack --version {WASM_PACK_VERSION}` \
         and put it on PATH"
    );
    let tools = tools.ok_or_else(|| {
        format!(
            "browser WASM pures need `wasm-pack`, which is not on PATH, and no cache directory \
             is known to install it into (set XDG_CACHE_HOME or HOME), {manual}"
        )
    })?;
    let parent = tools.join("wasm-pack");
    let root = parent.join(WASM_PACK_VERSION);
    let binary = root.join("bin").join(BINARY);
    if binary.is_file() {
        eprintln!(
            "distributed: using wasm-pack {WASM_PACK_VERSION} installed by distributed: {}",
            binary.display()
        );
        return Ok(binary);
    }
    eprintln!(
        "distributed: wasm-pack is not on PATH; installing wasm-pack {WASM_PACK_VERSION} from \
         crates.io into {} (once; compiling it takes a minute or two)",
        root.display()
    );
    fs::create_dir_all(&parent)?;
    let staging = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&parent)?;
    install(staging.path()).map_err(|error| {
        format!("could not install wasm-pack {WASM_PACK_VERSION}: {error}; {manual}")
    })?;
    if !staging.path().join("bin").join(BINARY).is_file() {
        return Err(format!(
            "installing wasm-pack {WASM_PACK_VERSION} produced no `bin/{BINARY}`; {manual}"
        )
        .into());
    }
    // Another build may have finished the same install first; its copy is
    // the same version, so either one is fine.
    if let Err(error) = fs::rename(staging.path(), &root) {
        if !binary.is_file() {
            return Err(format!(
                "failed to move wasm-pack into `{}`: {error}",
                root.display()
            )
            .into());
        }
    }
    eprintln!(
        "distributed: installed wasm-pack {WASM_PACK_VERSION}: {}",
        binary.display()
    );
    Ok(binary)
}

/// The first `wasm-pack` file on `PATH`.
fn on_path() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(BINARY))
        .find(|candidate| candidate.is_file())
}

/// `<cache>/distributed/tools`, or `None` when no cache directory is known.
fn tools_dir() -> Option<PathBuf> {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let cache = absolute("XDG_CACHE_HOME").or_else(|| {
        if cfg!(windows) {
            absolute("LOCALAPPDATA")
        } else {
            absolute("HOME").map(|home| home.join(".cache"))
        }
    })?;
    Some(cache.join("distributed/tools"))
}

fn cargo_install(root: &Path, stop: Option<&AtomicBool>) -> Result<(), Box<dyn Error>> {
    let mut cargo = Command::new("cargo");
    cargo
        .args(["install", "--locked", "wasm-pack", "--version"])
        .arg(format!("={WASM_PACK_VERSION}"))
        .arg("--root")
        .arg(root)
        // Cargo's progress goes to stderr. It also warns that `--root` is not
        // on PATH: intended, since the CLI runs the binary by its path.
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let status = crate::process::run(&mut cargo, stop)
        .map_err(|error| format!("failed to run `cargo install`: {error}"))?
        .ok_or("stopped")?;
    if !status.success() {
        return Err(format!("`cargo install` failed with {status}").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn installs_binary(root: &Path) -> Result<(), Box<dyn Error>> {
        fs::create_dir_all(root.join("bin"))?;
        fs::write(root.join("bin").join(BINARY), "")?;
        Ok(())
    }

    #[test]
    fn wasm_pack_on_path_is_used_as_is() {
        let tools = tempfile::tempdir().unwrap();
        let on_path = tools.path().join("elsewhere/wasm-pack");
        let found = resolve(Some(on_path.clone()), Some(tools.path()), |_| {
            panic!("nothing is installed when wasm-pack is on PATH")
        })
        .unwrap();
        assert_eq!(found, on_path);
        assert!(!tools.path().join("wasm-pack").exists());
    }

    #[test]
    fn the_pinned_version_is_installed_once_then_reused() {
        let tools = tempfile::tempdir().unwrap();
        let expected = tools
            .path()
            .join("wasm-pack")
            .join(WASM_PACK_VERSION)
            .join("bin")
            .join(BINARY);
        let installs = Cell::new(0);
        let install = |root: &Path| {
            installs.set(installs.get() + 1);
            installs_binary(root)
        };
        assert_eq!(
            resolve(None, Some(tools.path()), install).unwrap(),
            expected
        );
        assert_eq!(installs.get(), 1);
        assert_eq!(
            resolve(None, Some(tools.path()), install).unwrap(),
            expected
        );
        assert_eq!(installs.get(), 1, "a second build does not reinstall");
        // Only the installed version remains: the staging directory was moved.
        let entries = fs::read_dir(tools.path().join("wasm-pack"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(entries, [WASM_PACK_VERSION]);
    }

    #[test]
    fn a_failed_install_leaves_nothing_and_names_the_manual_command() {
        let tools = tempfile::tempdir().unwrap();
        for install in [
            (|_: &Path| Err("offline".into())) as fn(&Path) -> Result<(), Box<dyn Error>>,
            |_: &Path| Ok(()),
        ] {
            let error = resolve(None, Some(tools.path()), install)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains("cargo install --locked wasm-pack --version"),
                "{error}"
            );
            assert_eq!(
                fs::read_dir(tools.path().join("wasm-pack"))
                    .unwrap()
                    .count(),
                0,
                "no partial install is left behind"
            );
        }
    }

    #[test]
    fn without_a_cache_directory_the_manual_command_is_named() {
        let error = resolve(None, None, |_| panic!("no directory to install into"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("not on PATH"), "{error}");
        assert!(
            error.contains("cargo install --locked wasm-pack --version"),
            "{error}"
        );
    }
}
