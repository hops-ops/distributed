use super::diagnostic::is_secret_like;
use super::ContractDiagnosticCode;
use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Component, Path};

/// Version of the declarative client inventory wire format.
const CLIENT_DECLARATION_SCHEMA_VERSION: u32 = 1;
/// Maximum accepted client-inventory source size.
const MAX_CATALOG_BYTES: usize = 1024 * 1024;
const MAX_ARRAY_ITEMS: usize = 8192;
/// Maximum matches permitted for one catalog source glob.
pub const MAX_CATALOG_GLOB_MATCHES: usize = 2_048;

const MAX_CATALOG_STRING_BYTES: usize = 4 * 1024;
/// Maximum JSON nesting depth accepted before typed catalog deserialization.
const MAX_CATALOG_JSON_DEPTH: usize = 24;
const MAX_CLIENT_DECLARATIONS: usize = 64;
const MAX_CLIENT_DOCUMENTS: usize = 64;

/// A typed, deterministic catalog validation error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractError {
    code: ContractDiagnosticCode,
    message: String,
}

impl ContractError {
    pub(crate) fn new(code: ContractDiagnosticCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Stable diagnostic classification for this error.
    pub fn code(&self) -> ContractDiagnosticCode {
        self.code
    }

    /// Safe explanatory message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ContractError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ContractError {}

/// One stable client declaration shared by Rust validation and the Vite config.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClientDeclaration {
    /// Virtual module exposed to the application.
    pub module: String,
    /// Rust-declared application surface.
    pub surface: String,
    /// Co-located GraphQL files or bounded globs.
    #[serde(deserialize_with = "deserialize_documents")]
    pub documents: BTreeSet<String>,
    /// Compiler-owned output directory, relative to the UI root.
    pub output: String,
    /// Optional Rust surface export for non-default clients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_entrypoint: Option<String>,
}

/// Versioned application-owned client inventory.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClientInventory {
    /// Inventory schema version.
    pub schema_version: u32,
    /// Stable client declarations.
    pub clients: Vec<ClientDeclaration>,
}

impl ClientInventory {
    /// Parse and validate the shared client inventory without executing anything.
    pub fn from_json_str(input: &str) -> Result<Self, ContractError> {
        let value = parse_json_document(input, "client inventory")?;
        let inventory: Self = serde_json::from_value(value).map_err(|error| {
            ContractError::new(
                ContractDiagnosticCode::CatalogInvalid,
                format!("parse client inventory JSON: {error}"),
            )
        })?;
        inventory.validate()?;
        Ok(inventory)
    }

    /// Read and validate a client inventory file.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, ContractError> {
        let bytes = read_bounded_file(path.as_ref(), MAX_CATALOG_BYTES, "client inventory")?;
        let input = std::str::from_utf8(&bytes).map_err(|_| {
            ContractError::new(
                ContractDiagnosticCode::CatalogInvalid,
                "client inventory is not UTF-8",
            )
        })?;
        Self::from_json_str(input)
    }

    /// Validate the declaration schema and uniqueness constraints.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.schema_version != CLIENT_DECLARATION_SCHEMA_VERSION {
            return Err(ContractError::new(
                ContractDiagnosticCode::CatalogInvalid,
                format!(
                    "unsupported client inventory schema version {}; expected {}",
                    self.schema_version, CLIENT_DECLARATION_SCHEMA_VERSION
                ),
            ));
        }
        if self.clients.is_empty() || self.clients.len() > MAX_CLIENT_DECLARATIONS {
            return Err(ContractError::new(
                ContractDiagnosticCode::CatalogInputLimit,
                format!("client inventory must contain 1..={MAX_CLIENT_DECLARATIONS} declarations"),
            ));
        }
        let mut modules = BTreeSet::new();
        let mut surfaces = BTreeSet::new();
        let mut outputs = BTreeSet::new();
        for client in &self.clients {
            validate_client_module(&client.module)?;
            validate_identifier(&client.surface, "client surface")?;
            validate_catalog_path(&client.output, false)?;
            if contains_glob(&client.output) {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogUnboundedGlob,
                    format!("client output `{}` may not contain a glob", client.output),
                ));
            }
            if client.documents.is_empty() || client.documents.len() > MAX_CLIENT_DOCUMENTS {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogInputLimit,
                    format!(
                        "client `{}` must contain 1..={MAX_CLIENT_DOCUMENTS} documents",
                        client.module
                    ),
                ));
            }
            for document in &client.documents {
                validate_client_document(document)?;
            }
            if let Some(entrypoint) = &client.manifest_entrypoint {
                validate_entrypoint(entrypoint)?;
            }
            if !modules.insert(&client.module) {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogDuplicateScope,
                    format!(
                        "client module `{}` is declared more than once",
                        client.module
                    ),
                ));
            }
            if !surfaces.insert(&client.surface) {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogDuplicateScope,
                    format!(
                        "client surface `{}` is declared more than once",
                        client.surface
                    ),
                ));
            }
            if !outputs.insert(&client.output) {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogDuplicateOutput,
                    format!(
                        "client output `{}` is declared more than once",
                        client.output
                    ),
                ));
            }
        }
        Ok(())
    }
}

fn deserialize_documents<'de, D>(deserializer: D) -> Result<BTreeSet<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let documents = Vec::<String>::deserialize(deserializer)?;
    let mut unique_documents = BTreeSet::new();
    for document in documents {
        if !unique_documents.insert(document.clone()) {
            return Err(D::Error::custom(format!(
                "duplicate client document `{document}`"
            )));
        }
    }
    Ok(unique_documents)
}

fn parse_json_document(input: &str, label: &str) -> Result<Value, ContractError> {
    if input.len() > MAX_CATALOG_BYTES {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInputLimit,
            format!(
                "{label} is {} bytes; maximum supported size is {MAX_CATALOG_BYTES}",
                input.len()
            ),
        ));
    }
    let value: Value = serde_json::from_str(input).map_err(|error| {
        ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("parse {label} JSON: {error}"),
        )
    })?;
    validate_json_value(&value, 0, "$", label)?;
    Ok(value)
}

fn validate_json_value(
    value: &Value,
    depth: usize,
    path: &str,
    label: &str,
) -> Result<(), ContractError> {
    if depth > MAX_CATALOG_JSON_DEPTH {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInputLimit,
            format!("{label} exceeds maximum JSON nesting depth"),
        ));
    }
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                if is_forbidden_field(key) {
                    return Err(ContractError::new(
                        ContractDiagnosticCode::EnvironmentValue,
                        format!("{label} field `{key}` is not permitted in portable metadata"),
                    ));
                }
                validate_json_value(child, depth + 1, &format!("{path}.{key}"), label)?;
            }
        }
        Value::Array(array) => {
            if array.len() > MAX_ARRAY_ITEMS {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogInputLimit,
                    format!("{label} array at {path} is too large"),
                ));
            }
            for (index, child) in array.iter().enumerate() {
                validate_json_value(child, depth + 1, &format!("{path}[{index}]"), label)?;
            }
        }
        Value::String(string) => {
            if string.len() > MAX_CATALOG_STRING_BYTES {
                return Err(ContractError::new(
                    ContractDiagnosticCode::CatalogInputLimit,
                    format!("{label} string at {path} is too large"),
                ));
            }
            if is_secret_like(string) {
                return Err(ContractError::new(
                    ContractDiagnosticCode::EnvironmentValue,
                    format!("{label} contains a credential-like value at {path}"),
                ));
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
    Ok(())
}

fn is_forbidden_field(field: &str) -> bool {
    matches!(
        field.to_ascii_lowercase().as_str(),
        "credential"
            | "credentials"
            | "connection_string"
            | "connectionstring"
            | "password"
            | "token"
            | "secret"
            | "secrets"
            | "private_key"
            | "privatekey"
            | "header"
            | "headers"
            | "environment"
            | "environment_value"
            | "environment_values"
            | "raw_environment"
            | "raw_environment_values"
            | "env"
            | "key"
    )
}

fn validate_identifier(value: &str, label: &str) -> Result<(), ContractError> {
    if value.is_empty() || value.trim() != value {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("{label} must be a non-empty trimmed value"),
        ));
    }
    if is_secret_like(value) {
        return Err(ContractError::new(
            ContractDiagnosticCode::EnvironmentValue,
            format!("{label} contains credential-like material"),
        ));
    }
    if value.len() > MAX_CATALOG_STRING_BYTES
        || value.contains('\0')
        || value.contains('\\')
        || value.contains("..")
    {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInputLimit,
            format!("{label} is too long or not portable"),
        ));
    }
    if !value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._:/-".contains(&byte))
    {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("{label} contains unsupported characters"),
        ));
    }
    Ok(())
}

pub(crate) fn validate_catalog_path(value: &str, allow_glob: bool) -> Result<(), ContractError> {
    if is_secret_like(value) {
        return Err(ContractError::new(
            ContractDiagnosticCode::EnvironmentValue,
            "catalog metadata contains credential-like path material",
        ));
    }
    if value.is_empty()
        || value.trim() != value
        || value.len() > MAX_CATALOG_STRING_BYTES
        || value.contains('\0')
        || value.contains('\\')
        || value.starts_with('/')
        || value.starts_with('~')
        || (value.len() >= 2 && value.as_bytes()[1] == b':')
    {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogPath,
            format!("catalog path `{value}` is absolute or not portable"),
        ));
    }
    for component in Path::new(value).components() {
        if !matches!(component, Component::Normal(_)) {
            return Err(ContractError::new(
                ContractDiagnosticCode::CatalogPath,
                format!("catalog path `{value}` contains parent or root traversal"),
            ));
        }
    }
    if !allow_glob && contains_glob(value) {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogUnboundedGlob,
            format!("catalog path `{value}` contains an unbounded glob"),
        ));
    }
    Ok(())
}

fn validate_client_module(value: &str) -> Result<(), ContractError> {
    if is_secret_like(value) {
        return Err(ContractError::new(
            ContractDiagnosticCode::EnvironmentValue,
            "client module contains credential-like material",
        ));
    }
    if value.len() > MAX_CATALOG_STRING_BYTES
        || value.trim() != value
        || value.contains('\0')
        || value.contains('\\')
        || value.contains("..")
    {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("client module `{value}` is not portable"),
        ));
    }
    let mut segments = value.split('/');
    if segments.next() != Some("$distributed") {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("client module `{value}` must start with $distributed"),
        ));
    }
    if segments.any(|segment| {
        segment.is_empty()
            || !segment
                .as_bytes()
                .first()
                .is_some_and(|byte| byte.is_ascii_alphanumeric())
            || !segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    }) {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("client module `{value}` contains an unsupported segment"),
        ));
    }
    Ok(())
}

fn validate_client_document(value: &str) -> Result<(), ContractError> {
    validate_catalog_path(value, true)?;
    if !value.ends_with(".graphql") && !value.ends_with(".gql") {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("client document `{value}` must end in .graphql or .gql"),
        ));
    }
    if value.contains("**")
        || value.starts_with('*')
        || value.starts_with('?')
        || value.starts_with('[')
        || value.starts_with(']')
        || value.starts_with('{')
    {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogUnboundedGlob,
            format!("client document glob `{value}` is unbounded"),
        ));
    }
    Ok(())
}

fn validate_entrypoint(value: &str) -> Result<(), ContractError> {
    if is_secret_like(value) {
        return Err(ContractError::new(
            ContractDiagnosticCode::EnvironmentValue,
            "client manifest entrypoint contains credential-like material",
        ));
    }
    if value.is_empty()
        || value.len() > MAX_CATALOG_STRING_BYTES
        || value.split("::").any(|segment| {
            segment.is_empty()
                || !segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
    {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInvalid,
            format!("client manifest entrypoint `{value}` is not a Rust path"),
        ));
    }
    Ok(())
}

fn contains_glob(value: &str) -> bool {
    value
        .bytes()
        .any(|byte| matches!(byte, b'*' | b'?' | b'[' | b']' | b'{'))
}

pub(crate) fn validate_bounded_glob(value: &str) -> Result<(), ContractError> {
    if value.contains("**") {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogUnboundedGlob,
            format!("recursive catalog glob `{value}` is not bounded by a match limit"),
        ));
    }
    let components = value.split('/').collect::<Vec<_>>();
    let glob_components = components
        .iter()
        .enumerate()
        .filter(|(_, component)| contains_glob(component))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if glob_components.len() != 1 || glob_components[0] != components.len() - 1 {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogUnboundedGlob,
            format!("catalog glob `{value}` must match entries in one bounded directory"),
        ));
    }
    Ok(())
}

pub(crate) fn read_bounded_file(
    path: &Path,
    limit: usize,
    label: &str,
) -> Result<Vec<u8>, ContractError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        ContractError::new(
            ContractDiagnosticCode::CatalogPath,
            format!("read {label}: {error}"),
        )
    })?;
    if metadata.file_type().is_symlink() {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogSymlinkEscape,
            format!("{label} must not be a symlink"),
        ));
    }
    if !metadata.is_file() {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogSpecialFile,
            format!("{label} must be a regular file"),
        ));
    }
    let file_size = metadata.len();
    if file_size > limit as u64 {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInputLimit,
            format!("{label} is {file_size} bytes; maximum supported size is {limit}"),
        ));
    }
    let read_limit = limit.saturating_add(1);
    let file = fs::File::open(path).map_err(|error| {
        ContractError::new(
            ContractDiagnosticCode::CatalogPath,
            format!("read {label}: {error}"),
        )
    })?;
    let opened_metadata = file.metadata().map_err(|error| {
        ContractError::new(
            ContractDiagnosticCode::CatalogPath,
            format!("inspect opened {label}: {error}"),
        )
    })?;
    if !opened_metadata.is_file() {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogSpecialFile,
            format!("opened {label} is not a regular file"),
        ));
    }
    let opened_size = opened_metadata.len();
    if opened_size > limit as u64 {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInputLimit,
            format!("opened {label} is {opened_size} bytes; maximum supported size is {limit}"),
        ));
    }
    let mut bytes = Vec::with_capacity(opened_size as usize);
    file.take(read_limit as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            ContractError::new(
                ContractDiagnosticCode::CatalogPath,
                format!("read {label}: {error}"),
            )
        })?;
    if bytes.len() > limit {
        return Err(ContractError::new(
            ContractDiagnosticCode::CatalogInputLimit,
            format!(
                "{label} is {} bytes; maximum supported size is {limit}",
                bytes.len()
            ),
        ));
    }
    Ok(bytes)
}
