use super::build::{native, Result};
use super::manifest::{inside, text};
use super::resolve_domain;
use serde_json::json;
use std::io::Write;
use std::path::Path;
use std::process::Command;

pub(super) fn run(path: &Path) -> Result<()> {
    let root = path.canonicalize()?;
    let package = resolve_domain(&root)?;
    let client = package.client.ok_or(
        "this package has no npm member. Use distributed package inspect to see its Rust contract",
    )?;
    let js = inside(&root, &client.path)?;
    native(
        &js,
        "npm",
        &["--offline", "--ignore-scripts", "run", "build"],
        "client build",
    )?;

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
        &json!({ "title": package.name, "operations": operations }),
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
