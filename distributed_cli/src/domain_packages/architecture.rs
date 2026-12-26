//! Fill a compiled package preview with its authored Rust and GraphQL sources.

use super::build::{Native, Result};
use super::manifest::{inside, text, Domain};
use serde_json::{json, Map, Value};
use std::{collections::BTreeSet, fs, path::Path};
use syn::punctuated::Punctuated;
use syn::{Expr, ImplItem, Item, LitStr, Meta, Token, Type};

pub(super) fn describe(root: &Path, package: &Domain, native: Native) -> Result<Option<Value>> {
    let rust = inside(root, &package.rust.path)?;
    let example = format!("{}_architecture", package.name.replace('-', "_"));
    if !inside(
        root,
        &format!("{}/examples/{example}.rs", package.rust.path),
    )?
    .is_file()
    {
        return Ok(None);
    }
    let mut args = vec!["run", "--quiet", "--locked", "--offline", "--package"];
    args.extend([package.rust.name.as_str(), "--example", example.as_str()]);
    let workspace = std::env::var("CARGO_MANIFEST").ok();
    if let Some(manifest) = &workspace {
        args.extend(["--manifest-path", manifest.as_str()]);
    }
    if package.reference.is_some() {
        args.extend(["--features", "graphql"]);
    }
    let output = native.capture(&rust, "cargo", &args, "package architecture")?;
    let mut architecture: Value = serde_json::from_slice(&output)?;
    let (mut aggregates, mut sagas, mut process_managers) = (Vec::new(), Vec::new(), Vec::new());
    let src = inside(root, &format!("{}/src", package.rust.path))?;
    for entry in walk_rust(&src)? {
        let path = entry.strip_prefix(root)?.to_string_lossy();
        let syntax = syn::parse_file(&text(&entry)?)
            .map_err(|error| format!("Could not inspect Rust source {path}: {error}"))?;
        inspect_items(
            &syntax.items,
            &path,
            &mut aggregates,
            &mut sagas,
            &mut process_managers,
        )?;
    }
    if let Some(definitions) = architecture["processManagers"].as_array() {
        process_managers.extend(definitions.iter().cloned());
    }
    aggregates.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    sagas.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    process_managers.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut paths = BTreeSet::new();
    paths.extend(architecture["readModelSource"].as_str().map(str::to_owned));
    for key in ["projections", "handlers"] {
        if let Some(items) = architecture[key].as_array() {
            for item in items {
                paths.extend(item["source"].as_str().map(str::to_owned));
                if let Some(mutations) = item["mutations"].as_array() {
                    paths.extend(
                        mutations
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned),
                    );
                }
            }
        }
    }
    for item in aggregates.iter().chain(&sagas).chain(&process_managers) {
        paths.extend(item["source"].as_str().map(str::to_owned));
    }
    let mut sources = Map::new();
    for path in paths {
        let source = text(&inside(root, &path)?)?;
        sources.insert(path, json!(source));
    }
    architecture["sourceFiles"] = json!(sources);
    architecture["aggregates"] = json!(aggregates);
    architecture["sagas"] = json!(sagas);
    architecture["processManagers"] = json!(process_managers);
    Ok(Some(architecture))
}

fn walk_rust(dir: &Path) -> Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            paths.extend(walk_rust(&entry.path())?);
        } else if kind.is_file() && entry.path().extension().is_some_and(|ext| ext == "rs") {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

fn inspect_items(
    items: &[Item],
    path: &str,
    aggregates: &mut Vec<Value>,
    sagas: &mut Vec<Value>,
    process_managers: &mut Vec<Value>,
) -> Result<()> {
    for item in items {
        match item {
            Item::Mod(module) if !module.attrs.iter().any(is_test) => {
                if let Some((_, items)) = &module.content {
                    inspect_items(items, path, aggregates, sagas, process_managers)?;
                }
            }
            Item::Impl(item) if !item.attrs.iter().any(is_test) => {
                if let Some((_, definition, _)) = &item.trait_ {
                    let name = match item.self_ty.as_ref() {
                        Type::Path(ty) => ty.path.segments.last().map(|segment| &segment.ident),
                        _ => None,
                    };
                    if let (Some(name), Some(definition)) = (name, definition.segments.last()) {
                        if definition.ident == "SagaDefinition" {
                            sagas.push(json!({ "name": name.to_string(), "source": path }));
                        } else if definition.ident == "ProcessManager" {
                            process_managers
                                .push(json!({ "name": name.to_string(), "source": path }));
                        }
                    }
                }
                if let Some(sourced) = item
                    .attrs
                    .iter()
                    .find(|attr| attr.path().is_ident("sourced"))
                {
                    let args =
                        sourced.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
                    let name = args.iter().find_map(|arg| match arg {
                        Meta::NameValue(arg) if arg.path.is_ident("aggregate_type") => {
                            match &arg.value {
                                Expr::Lit(value) => match &value.lit {
                                    syn::Lit::Str(name) => Some(name.value()),
                                    _ => None,
                                },
                                _ => None,
                            }
                        }
                        _ => None,
                    });
                    if let Some(name) = name {
                        let mut events = Vec::new();
                        for method in &item.items {
                            if let ImplItem::Fn(method) = method {
                                for attr in method
                                    .attrs
                                    .iter()
                                    .filter(|attr| attr.path().is_ident("event"))
                                {
                                    events.push(attr.parse_args_with(read_event)?);
                                }
                            }
                        }
                        aggregates.push(json!({ "name": name, "source": path, "events": events }));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_test(attr: &syn::Attribute) -> bool {
    attr.path().is_ident("cfg")
        && attr
            .parse_args::<syn::Ident>()
            .is_ok_and(|ident| ident == "test")
}

fn read_event(input: syn::parse::ParseStream<'_>) -> syn::Result<Value> {
    let name: LitStr = input.parse()?;
    let mut version = 1u64;
    let mut published = false;
    while !input.is_empty() {
        input.parse::<Token![,]>()?;
        if input.is_empty() {
            break;
        }
        let option: syn::Ident = input.parse()?;
        if input.peek(Token![=]) {
            input.parse::<Token![=]>()?;
            if option == "version" {
                version = input.parse::<syn::LitInt>()?.base10_parse()?;
            } else if option == "domain" {
                input.parse::<syn::Ident>()?;
                if input.peek(syn::token::Paren) {
                    let arguments;
                    syn::parenthesized!(arguments in input);
                    arguments.parse::<Type>()?;
                    arguments.parse::<Token![,]>()?;
                    arguments.parse::<syn::Path>()?;
                }
            } else {
                input.parse::<Expr>()?;
            }
        } else if input.peek(syn::token::Paren) {
            let arguments;
            syn::parenthesized!(arguments in input);
            while !arguments.is_empty() {
                arguments.parse::<syn::Ident>()?;
                arguments.parse::<Token![:]>()?;
                arguments.parse::<Expr>()?;
                if !arguments.is_empty() {
                    arguments.parse::<Token![,]>()?;
                }
            }
        }
        published |= option == "domain";
    }
    Ok(json!({ "name": name.value(), "version": version, "published": published }))
}
