//! Resolve explicit installed GraphQL exports in the host's client inventory.
//! No package discovery, code loading or use of the reference surface.
use super::manifest::{inside, text, Npm};
use crate::client_compiler::{
    compile_client, ClientCompileInput, ClientDocument, ClientSurfaceIdentity,
    GeneratedClientProject,
};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn package_root(document: &str) -> Option<&str> {
    let rest = document.strip_prefix("node_modules/")?;
    let (end, _) = rest
        .match_indices('/')
        .nth(usize::from(rest.starts_with('@')))?;
    Some(&document[..document.len() - rest.len() + end])
}

fn check_export(root: &Path, dir: &str, document: &str) -> Result<(), String> {
    let path = inside(root, &format!("{dir}/package.json"))?;
    let pkg: Npm = serde_json::from_str(&text(&path)?)
        .map_err(|_| "invalid package.json for selected export")?;
    if pkg.name != dir["node_modules/".len()..] || semver::Version::parse(&pkg.version).is_err() {
        return Err("installed name or version is invalid".into());
    }
    let target = format!(".{}", &document[dir.len()..]);
    // Reverse the same exact or single-star export that 'distributed add' resolved.
    for (key, value) in &pkg.exports {
        let Some(pattern) = value.as_str() else {
            continue;
        };
        if !key.starts_with("./graphql/") || !key.ends_with(".graphql") {
            continue;
        }
        if key == "./graphql/*.graphql" {
            if let Some((start, end)) = pattern.split_once('*') {
                if let Some(stem) = target.strip_prefix(start).and_then(|s| s.strip_suffix(end)) {
                    let exact = format!("./graphql/{stem}.graphql");
                    if !stem.is_empty() && !stem.contains('/') && !pkg.exports.contains_key(&exact)
                    {
                        return Ok(());
                    }
                }
            }
        } else if !key.contains('*') && pattern == target {
            return Ok(());
        }
    }
    Err("selected file is not a public GraphQL export".into())
}

pub(super) fn diagnostic_context(
    host: &str,
    package: &str,
    doc: &ClientDocument,
) -> Result<String, String> {
    let context = format!("host {host}, package {package}");
    let parsed = async_graphql_parser::parse_query(&doc.source)
        .map_err(|_| format!("{context}: invalid GraphQL in {}", doc.path))?;
    let mut ops = parsed.operations.iter();
    match (ops.next(), ops.next()) {
        (Some((Some(name), _)), None) => Ok(format!("{context}, operation {name}")),
        _ => Err(format!(
            "{context}: expected one named operation in {}",
            doc.path
        )),
    }
}

pub(crate) fn resolve_selected_documents(
    root: &Path,
    input: ClientCompileInput,
) -> Result<GeneratedClientProject, String> {
    let host = match &input.selector {
        ClientSurfaceIdentity::Role { name } | ClientSurfaceIdentity::Application { name, .. } => {
            name
        }
    };
    let mut origins = BTreeMap::new();
    for doc in &input.documents {
        let Some(dir) = package_root(&doc.path) else {
            continue;
        };
        let package = &dir["node_modules/".len()..];
        let context = diagnostic_context(host, package, doc)?;
        check_export(root, dir, &doc.path).map_err(|e| format!("{context}: {e}"))?;
        origins.insert(doc.path.clone(), context);
    }
    compile_client(input).map_err(|error| {
        if let Some(origin) = error.source.as_ref().and_then(|s| origins.get(&s.path)) {
            if error.code == "client.operation.query_required" {
                format!(
                    "{origin}: expected a query or an exact command on this host surface [{code}]",
                    code = error.code
                )
            } else {
                format!("{origin}: {error}")
            }
        } else if !origins.is_empty() && error.source.is_none() {
            format!(
                "{}: {error}",
                origins.into_values().collect::<Vec<_>>().join(", ")
            )
        } else {
            error.to_string()
        }
    })
}

pub(crate) fn check_document_path(root: &Path, path: &Path) -> Result<(), String> {
    let relative = path.strip_prefix(root).unwrap_or(path);
    if relative.starts_with("node_modules") {
        inside(root, relative.to_str().ok_or("non-UTF8 package path")?)?;
    }
    Ok(())
}
