use super::build::{Native, Result};
use super::manifest::{inside, text};
use super::{architecture, resolve_domain};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) fn workbench(path: Option<&Path>, native: Native) -> Result<()> {
    let root = match path {
        Some(path) => path.to_path_buf(),
        None => default_workbench_package()?,
    };
    run(&root, native)
}

fn default_workbench_package() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    if cwd.join("distributed.toml").is_file() {
        return Ok(cwd);
    }
    let mut cursor = cwd;
    loop {
        let sample = cursor.join("examples/domain-inbox");
        if sample.join("distributed.toml").is_file() {
            return Ok(sample);
        }
        if !cursor.pop() {
            break;
        }
    }
    Err(
        "no package directory given and examples/domain-inbox was not found; pass a package path"
            .into(),
    )
}

pub(super) fn run(path: &Path, native: Native) -> Result<()> {
    let root = path.canonicalize()?;
    let package = resolve_domain(&root)?;
    let js = match &package.client {
        Some(client) => inside(&root, &client.path)?,
        None => root.clone(),
    };
    if js.join("preview/stories.mjs").is_file() {
        native.capture(
            &js,
            "npm",
            &["--offline", "--ignore-scripts", "run", "build"],
            "client build",
        )?;
    }
    let architecture = if js.join("preview/host.mjs").is_file() {
        None
    } else {
        architecture::describe(&root, &package, native)?
    };
    let workflow = inside(&root, "preview.json")?;
    let workflow = if workflow.is_file() {
        Some(serde_json::from_str::<serde_json::Value>(&text(
            &workflow,
        )?)?)
    } else {
        None
    };

    let operations = package
        .operations
        .iter()
        .map(|(name, path)| {
            Ok(json!({
                "name": name,
                "source": text(&inside(&root, path)?)?,
                "command": package.commands.get(name),
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    let mut contract = tempfile::NamedTempFile::new()?;
    serde_json::to_writer(
        &mut contract,
        &json!({
            "title": package.name,
            "operations": operations,
            "architecture": architecture,
            "workflow": workflow,
            "directory": std::env::var("DISTRIBUTED_PREVIEW_DIRECTORY").ok(),
        }),
    )?;
    contract.flush()?;

    let status = Command::new("node")
        .args([
            "--input-type=module",
            "-e",
            "import { readFile } from 'node:fs/promises'; import { serve } from '@hops-ops/distributed-domain-sdk/preview'; await serve({ contract: JSON.parse(await readFile(process.argv[1], 'utf8')) });",
        ])
        .arg(contract.path())
        .current_dir(&js)
        .status()?;
    if !status.success() {
        return Err(format!("package preview exited with {status}").into());
    }
    Ok(())
}
