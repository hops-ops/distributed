//! `distributed game-wasm`: compile a zone's client-predicted step
//! (`#[predict]`) and pure functions (`#[game_pure]`), recorded in its
//! `GameSurface`, to one WebAssembly module next to the generated client.
//!
//! The surface names the Cargo package that declares them. The command
//! builds that package's library as a `cdylib` for `wasm32-unknown-unknown`
//! (`cargo rustc --release`), checks the module speaks the ABI (no imports;
//! exports `memory`, `dg_predict_buffer`, `dg_predict_abi`, the step's
//! `dg_predict_<step>` and every `dg_pure_<fn>`) and writes it to
//! `<out>/wasm/<surface>.wasm`, which the generated `predict.ts` and
//! `pures.ts` load. No wasm-bindgen glue, no JSON: the SDK instantiates the
//! module directly.
//!
//! A stamp next to the module (`<surface>.stamp.json`) records the source
//! fingerprint of the package and its local dependencies (the same one the
//! browser WASM pures use), the compiler and the module's hash, so an
//! unchanged step is not rebuilt and `--check` can verify a build is current
//! without compiling.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::game_client::{predict_wasm_path, surface_module};
use crate::wasm_pures::{cargo_metadata, ensure_real_directory_path, package_source_identity};

const TARGET: &str = "wasm32-unknown-unknown";
const STAMP_VERSION: u32 = 3;
const MAX_MODULE_BYTES: u64 = 64 * 1024 * 1024;

/// What to build.
pub(crate) struct GameWasmOptions<'a> {
    /// Surface JSON text.
    pub(crate) surface: &'a str,
    /// Cargo.toml of the project containing the declaring package.
    pub(crate) cargo_manifest: &'a Path,
    /// Generated client directory.
    pub(crate) out: &'a Path,
    /// Verify only.
    pub(crate) check: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stamp {
    version: u32,
    package: String,
    exports: Vec<String>,
    abi: u32,
    source_identity: String,
    assets: BTreeMap<PathBuf, String>,
    compiler_identity: String,
    module_sha256: String,
}

/// Outcome of a run.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GameWasmOutcome {
    /// The module on disk matches the sources.
    Current(PathBuf),
    /// The module was (re)built.
    Built(PathBuf),
}

pub(crate) fn run_game_wasm(
    options: &GameWasmOptions<'_>,
) -> Result<GameWasmOutcome, Box<dyn Error>> {
    let (surface, plan) = surface_module(options.surface)?;
    let plan = plan.ok_or_else(|| {
        format!(
            "game surface `{surface}` declares nothing to compile; add `.predict::<Step>()` (a `#[predict]` fn) or `.pure::<Fn>()` (a `#[game_pure]` fn) to its GameSurface"
        )
    })?;
    let metadata = cargo_metadata(options.cargo_manifest)?;
    let mut candidates = metadata
        .packages
        .iter()
        .filter(|p| p.name == plan.package && p.source.is_none());
    let package = candidates.next().ok_or_else(|| {
        format!(
            "the WebAssembly functions of game surface `{surface}` are declared by Cargo package `{}`, which is not a local package of {}",
            plan.package,
            options.cargo_manifest.display()
        )
    })?;
    if candidates.next().is_some() {
        return Err(format!(
            "more than one local Cargo package is named `{}`",
            plan.package
        )
        .into());
    }
    let lib = package
        .targets
        .iter()
        .find(|t| {
            t.kind
                .iter()
                .any(|k| matches!(k.as_str(), "lib" | "rlib" | "cdylib"))
        })
        .ok_or_else(|| format!("Cargo package `{}` has no library target", package.name))?;
    let lib_name = lib.name.replace('-', "_");

    let module_rel = predict_wasm_path(&surface);
    let module_path = options.out.join(&module_rel);
    let stamp_path = module_path.with_extension("stamp.json");
    let mut expected = Stamp {
        version: STAMP_VERSION,
        package: plan.package.clone(),
        exports: plan.exports.clone(),
        abi: plan.abi,
        source_identity: package_source_identity(&metadata, &package.id)?,
        assets: BTreeMap::new(),
        compiler_identity: compiler_identity()?,
        module_sha256: String::new(),
    };
    if stamp_is_current(&stamp_path, &module_path, &expected)? {
        return Ok(GameWasmOutcome::Current(module_path));
    }
    if options.check {
        return Err(format!(
            "compiled module {} is missing or stale; run `distributed game-wasm` without --check",
            module_path.display()
        )
        .into());
    }

    eprintln!(
        "distributed: compiling {} (Cargo package {}) to WebAssembly",
        plan.exports.join(", "),
        plan.package
    );
    let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .arg("rustc")
        .arg("--manifest-path")
        .arg(options.cargo_manifest)
        .args([
            "-p",
            &plan.package,
            "--lib",
            "--release",
            "--target",
            TARGET,
        ])
        .args(["--crate-type", "cdylib"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .status()
        .map_err(|error| format!("failed to run cargo for the WebAssembly module: {error}"))?;
    if !status.success() {
        return Err(format!(
            "compiling Cargo package `{}` for {TARGET} failed ({status}); is the target installed (`rustup target add {TARGET}`)?",
            plan.package
        )
        .into());
    }
    let artifact = metadata
        .target_directory
        .join(TARGET)
        .join("release")
        .join(format!("{lib_name}.wasm"));
    let size = fs::metadata(&artifact)
        .map_err(|error| format!("cargo produced no {}: {error}", artifact.display()))?
        .len();
    if size > MAX_MODULE_BYTES {
        return Err(format!(
            "{} is larger than {MAX_MODULE_BYTES} bytes",
            artifact.display()
        )
        .into());
    }
    let module = fs::read(&artifact)?;
    check_module(&module, &plan.exports)
        .map_err(|error| format!("{}: {error}", artifact.display()))?;
    expected.module_sha256 = format!("{:x}", Sha256::digest(&module));
    expected.assets = compiled_assets(&artifact)?;

    let wasm_dir = module_path.parent().expect("module path has a directory");
    fs::create_dir_all(options.out)?;
    let out_root = options.out.canonicalize()?;
    ensure_real_directory_path(&out_root, &out_root.join("wasm"))?;
    let staged = wasm_dir.join(format!(".{surface}.wasm.tmp"));
    fs::write(&staged, &module)?;
    fs::rename(&staged, &module_path)?;
    fs::write(&stamp_path, serde_json::to_string_pretty(&expected)? + "\n")?;
    Ok(GameWasmOutcome::Built(module_path))
}

// Cargo records include_bytes!, include_str! and include! inputs in the
// artifact's dep-info, even when they live outside the Rust workspace.
fn compiled_assets(artifact: &Path) -> Result<BTreeMap<PathBuf, String>, Box<dyn Error>> {
    let deps = fs::read_to_string(artifact.with_extension("d"))?;
    let (_, files) = deps
        .split_once(": ")
        .ok_or("missing WASM dep-info target")?;
    let mut assets = BTreeMap::new();
    // Cargo escapes spaces in its Makefile rule. NUL cannot occur in a path.
    for file in files.replace("\\ ", "\0").split_ascii_whitespace() {
        if file.ends_with(".rs") {
            continue;
        }
        let path = Path::new(&file.replace('\0', " ")).canonicalize()?;
        let hash = asset_hash(&path)?;
        assets.insert(path, hash);
    }
    Ok(assets)
}

fn asset_hash(path: &Path) -> Result<String, Box<dyn Error>> {
    if !path.is_file() {
        return Err(format!("WASM asset {} must be a regular file", path.display()).into());
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn stamp_is_current(
    stamp_path: &Path,
    module_path: &Path,
    expected: &Stamp,
) -> Result<bool, Box<dyn Error>> {
    let Ok(text) = fs::read_to_string(stamp_path) else {
        return Ok(false);
    };
    let Ok(mut stamp) = serde_json::from_str::<Stamp>(&text) else {
        return Ok(false);
    };
    let Ok(module) = fs::read(module_path) else {
        return Ok(false);
    };
    let assets = std::mem::take(&mut stamp.assets);
    let hash = std::mem::take(&mut stamp.module_sha256);
    Ok(stamp == *expected
        && hash == format!("{:x}", Sha256::digest(&module))
        && assets
            .iter()
            .all(|(path, hash)| asset_hash(path).is_ok_and(|actual| actual == *hash)))
}

/// `rustc -vV` (the toolchain cargo will use, including rustup overrides).
fn compiler_identity() -> Result<String, Box<dyn Error>> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .map_err(|error| format!("failed to run `rustc -vV`: {error}"))?;
    if !output.status.success() {
        return Err("`rustc -vV` failed".into());
    }
    // Vite enables incremental release compilation for the dev server.
    // A packaging build must not reuse a module built under that override.
    let mut digest = Sha256::new();
    digest.update(output.stdout);
    for key in ["CARGO_INCREMENTAL", "CARGO_PROFILE_RELEASE_INCREMENTAL"] {
        if let Ok(value) = std::env::var(key) {
            digest.update(format!("\n{key}={value}"));
        }
    }
    Ok(format!("sha256:{:x}", digest.finalize()))
}

/// The module imports nothing and exports the ABI plus every function in
/// `functions` (`dg_predict_<step>`, `dg_pure_<fn>`).
pub(crate) fn check_module(module: &[u8], functions: &[String]) -> Result<(), String> {
    let sections = wasm_sections(module)?;
    let mut exports = Vec::new();
    for (id, body) in sections {
        match id {
            2 => {
                let mut r = WasmReader::new(body);
                if r.u32()? != 0 {
                    return Err("the module imports functions or memory; compiled game functions must be self-contained (no wasm-bindgen, no host calls)".into());
                }
            }
            7 => {
                let mut r = WasmReader::new(body);
                for _ in 0..r.u32()? {
                    let name = r.name()?;
                    let kind = r.byte()?;
                    let _index = r.u32()?;
                    exports.push((name, kind));
                }
            }
            _ => {}
        }
    }
    let required = [
        ("memory", 2u8),
        ("dg_predict_buffer", 0),
        ("dg_predict_abi", 0),
    ]
    .into_iter()
    .chain(functions.iter().map(|f| (f.as_str(), 0)));
    for (name, kind) in required {
        if !exports.iter().any(|(n, k)| n == name && *k == kind) {
            return Err(format!(
                "the module does not export `{name}` (is it declared with `#[predict]` / `#[game_pure]` in this package?)"
            ));
        }
    }
    Ok(())
}

fn wasm_sections(module: &[u8]) -> Result<Vec<(u8, &[u8])>, String> {
    if module.len() < 8 || &module[..4] != b"\0asm" || module[4..8] != [1, 0, 0, 0] {
        return Err("not a WebAssembly v1 module".into());
    }
    let mut r = WasmReader::new(&module[8..]);
    let mut sections = Vec::new();
    while !r.done() {
        let id = r.byte()?;
        let len = r.u32()? as usize;
        sections.push((id, r.take(len)?));
    }
    Ok(sections)
}

struct WasmReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> WasmReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    fn byte(&mut self) -> Result<u8, String> {
        let b = *self.bytes.get(self.at).ok_or("truncated module")?;
        self.at += 1;
        Ok(b)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.byte()?;
            value |= u32::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err("malformed LEB128".into())
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(len).filter(|e| *e <= self.bytes.len());
        let end = end.ok_or("truncated section")?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn name(&mut self) -> Result<String, String> {
        let len = self.u32()? as usize;
        String::from_utf8(self.take(len)?.to_vec()).map_err(|_| "export name is not UTF-8".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leb(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                return;
            }
            out.push(b | 0x80);
        }
    }

    fn module(imports: u32, exports: &[(&str, u8)]) -> Vec<u8> {
        let mut out = b"\0asm\x01\0\0\0".to_vec();
        let mut body = Vec::new();
        leb(imports, &mut body);
        out.push(2);
        leb(body.len() as u32, &mut out);
        out.extend(&body);
        let mut body = Vec::new();
        leb(exports.len() as u32, &mut body);
        for (name, kind) in exports {
            leb(name.len() as u32, &mut body);
            body.extend(name.as_bytes());
            body.push(*kind);
            leb(0, &mut body);
        }
        out.push(7);
        leb(body.len() as u32, &mut out);
        out.extend(&body);
        out
    }

    const ABI: [(&str, u8); 4] = [
        ("memory", 2),
        ("dg_predict_buffer", 0),
        ("dg_predict_abi", 0),
        ("dg_predict_arena_step", 0),
    ];

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn cargo_assets_invalidate_a_module_without_rust_edits() {
        let temp = tempfile::tempdir().unwrap();
        let wasm = temp.path().join("sim.wasm");
        let stamp = wasm.with_extension("stamp.json");
        let asset = temp.path().join("shared map.bin");
        fs::write(&asset, [0, 1]).unwrap();
        fs::write(&wasm, b"module").unwrap();
        let escaped = asset.to_string_lossy().replace(' ', "\\ ");
        fs::write(
            wasm.with_extension("d"),
            format!("sim.wasm: src/lib.rs {escaped}\n"),
        )
        .unwrap();
        let expected = Stamp {
            version: STAMP_VERSION,
            package: "sim".into(),
            exports: vec![],
            abi: 1,
            source_identity: String::new(),
            assets: BTreeMap::new(),
            compiler_identity: String::new(),
            module_sha256: String::new(),
        };
        let built = Stamp {
            assets: compiled_assets(&wasm).unwrap(),
            module_sha256: format!("{:x}", Sha256::digest(b"module")),
            ..expected.clone()
        };
        fs::write(&stamp, serde_json::to_vec(&built).unwrap()).unwrap();
        assert!(stamp_is_current(&stamp, &wasm, &expected).unwrap());
        fs::write(&asset, [0, 2]).unwrap();
        assert!(!stamp_is_current(&stamp, &wasm, &expected).unwrap());
        fs::remove_file(asset).unwrap();
        assert!(!stamp_is_current(&stamp, &wasm, &expected).unwrap());
    }

    #[test]
    fn accepts_a_self_contained_module_with_the_abi() {
        check_module(&module(0, &ABI), &names(&["dg_predict_arena_step"])).unwrap();
        let mut with_pure = ABI.to_vec();
        with_pure.push(("dg_pure_grid_cell", 0));
        check_module(
            &module(0, &with_pure),
            &names(&["dg_predict_arena_step", "dg_pure_grid_cell"]),
        )
        .unwrap();
    }

    #[test]
    fn rejects_imports_missing_exports_and_garbage() {
        let step = names(&["dg_predict_arena_step"]);
        let error = check_module(&module(1, &ABI), &step).unwrap_err();
        assert!(error.contains("imports"), "{error}");
        let error = check_module(&module(0, &ABI), &names(&["dg_predict_grid_step"])).unwrap_err();
        assert!(error.contains("dg_predict_grid_step"), "{error}");
        let error = check_module(&module(0, &ABI), &names(&["dg_pure_grid_cell"])).unwrap_err();
        assert!(error.contains("dg_pure_grid_cell"), "{error}");
        assert!(check_module(b"nope", &step).is_err());
        let mut truncated = module(0, &ABI);
        truncated.truncate(truncated.len() - 3);
        assert!(check_module(&truncated, &step).is_err());
    }
}
