//! Curated command tools, query tools and read-model resources.

use std::future::Future;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;

use crate::principal::SharedPrincipal;
use crate::schema::InputSchema;
use crate::{McpError, McpPrincipal};

/// One MCP resource descriptor returned by `resources/list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceDescriptor {
    /// Resource URI (`resources/read` argument).
    pub uri: String,
    /// Human-readable name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// MIME type, typically `application/json`.
    pub mime_type: Option<String>,
}

/// Body of `resources/read`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceContents {
    /// Resource URI.
    pub uri: String,
    /// MIME type.
    pub mime_type: Option<String>,
    /// UTF-8 body. Read models serialize as JSON text.
    pub text: String,
}

/// Query tool implementation.
#[async_trait]
pub trait QueryHandler: Send + Sync {
    /// Run the query as `principal`.
    async fn call(&self, arguments: Value, principal: SharedPrincipal) -> Result<Value, McpError>;
}

/// Read-model resource implementation.
#[async_trait]
pub trait ResourceHandler: Send + Sync {
    /// Concrete resources this principal may see.
    async fn list(&self, principal: SharedPrincipal) -> Result<Vec<ResourceDescriptor>, McpError>;

    /// Read one resource URI.
    async fn read(
        &self,
        uri: &str,
        principal: SharedPrincipal,
    ) -> Result<ResourceContents, McpError>;
}

/// Command exposed as an MCP tool. Dispatch goes through [`distributed::command_dispatch::CommandHost`].
#[derive(Clone, Debug)]
pub struct CommandTool {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) command: String,
    pub(crate) input_schema: InputSchema,
    pub(crate) permissions: Vec<String>,
    /// GraphQL mutation field, when the tool was registered from a command spec.
    pub(crate) graphql_field: Option<String>,
    /// GraphQL input type name for that mutation.
    pub(crate) graphql_input_type: Option<String>,
    /// Scalar output fields selected from the mutation payload.
    pub(crate) graphql_selection: String,
}

impl CommandTool {
    /// Name the MCP tool and the `distributed` command it dispatches.
    pub fn new(name: impl Into<String>, command: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            command: command.into(),
            input_schema: InputSchema::object(),
            permissions: Vec::new(),
            graphql_field: None,
            graphql_input_type: None,
            graphql_selection: String::new(),
        }
    }

    /// Copy GraphQL mutation identity from the typed command contract.
    #[must_use]
    pub(crate) fn with_command_spec(
        mut self,
        spec: &distributed::application::CommandSpec,
    ) -> Self {
        self.graphql_field = Some(spec.field_name.clone());
        self.graphql_input_type = Some(spec.input.name.clone());
        self.graphql_selection = spec
            .output
            .fields
            .iter()
            .filter(|field| field.nested.is_none())
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        self
    }

    /// Tool description shown to MCP clients.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// JSON Schema for `tools/call` arguments (the command input).
    #[must_use]
    pub fn input_schema(mut self, schema: InputSchema) -> Self {
        self.input_schema = schema;
        self
    }

    /// Require any one of these permissions / scopes / roles.
    #[must_use]
    pub fn require(mut self, permissions: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.permissions = permissions.into_iter().map(Into::into).collect();
        self
    }

    /// Build a command tool whose input schema comes from the typed command contract.
    ///
    /// # Errors
    ///
    /// When the contract input cannot be represented as an object schema.
    pub fn from_spec(
        name: impl Into<String>,
        spec: &distributed::application::CommandSpec,
    ) -> Result<Self, McpError> {
        Ok(Self::new(name, spec.id.clone())
            .input_schema(InputSchema::from_command_input(&spec.input)?)
            .require(spec.roles.clone())
            .with_command_spec(spec))
    }
}

/// Query exposed as an MCP tool. Reads projections / read models; never writes.
pub struct QueryTool {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) input_schema: InputSchema,
    pub(crate) permissions: Vec<String>,
    pub(crate) handler: Arc<dyn QueryHandler>,
}

impl QueryTool {
    /// Name the MCP tool and supply its handler.
    pub fn new(name: impl Into<String>, handler: impl QueryHandler + 'static) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            input_schema: InputSchema::object(),
            permissions: Vec::new(),
            handler: Arc::new(handler),
        }
    }

    /// Tool description shown to MCP clients.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// JSON Schema for `tools/call` arguments.
    #[must_use]
    pub fn input_schema(mut self, schema: InputSchema) -> Self {
        self.input_schema = schema;
        self
    }

    /// Require any one of these permissions / scopes / roles.
    #[must_use]
    pub fn require(mut self, permissions: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.permissions = permissions.into_iter().map(Into::into).collect();
        self
    }
}

/// Read model exposed as MCP resources (`resources/list`, `resources/read`).
pub struct ReadModelResource {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) uri_template: String,
    pub(crate) permissions: Vec<String>,
    pub(crate) handler: Arc<dyn ResourceHandler>,
}

impl ReadModelResource {
    /// Name the resource family, its URI template, and the handler.
    pub fn new(
        name: impl Into<String>,
        uri_template: impl Into<String>,
        handler: impl ResourceHandler + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            uri_template: uri_template.into(),
            permissions: Vec::new(),
            handler: Arc::new(handler),
        }
    }

    /// Resource description shown to MCP clients.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Require any one of these permissions / scopes / roles.
    #[must_use]
    pub fn require(mut self, permissions: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.permissions = permissions.into_iter().map(Into::into).collect();
        self
    }
}

/// Closure adapter for [`QueryHandler`].
pub struct QueryFn<F>(pub F);

#[async_trait]
impl<F, Fut> QueryHandler for QueryFn<F>
where
    F: Fn(Value, SharedPrincipal) -> Fut + Send + Sync,
    Fut: Future<Output = Result<Value, McpError>> + Send,
{
    async fn call(&self, arguments: Value, principal: SharedPrincipal) -> Result<Value, McpError> {
        (self.0)(arguments, principal).await
    }
}

/// Closure adapter for [`ResourceHandler`].
pub struct ResourceFn<L, R> {
    list: L,
    read: R,
}

impl<L, R> ResourceFn<L, R> {
    /// Build a resource handler from list and read closures.
    pub fn new(list: L, read: R) -> Self {
        Self { list, read }
    }
}

#[async_trait]
impl<L, LFut, R, RFut> ResourceHandler for ResourceFn<L, R>
where
    L: Fn(SharedPrincipal) -> LFut + Send + Sync,
    LFut: Future<Output = Result<Vec<ResourceDescriptor>, McpError>> + Send,
    R: Fn(String, SharedPrincipal) -> RFut + Send + Sync,
    RFut: Future<Output = Result<ResourceContents, McpError>> + Send,
{
    async fn list(&self, principal: SharedPrincipal) -> Result<Vec<ResourceDescriptor>, McpError> {
        (self.list)(principal).await
    }

    async fn read(
        &self,
        uri: &str,
        principal: SharedPrincipal,
    ) -> Result<ResourceContents, McpError> {
        (self.read)(uri.to_string(), principal).await
    }
}

pub(crate) enum RegisteredTool {
    Command(CommandTool),
    Query(QueryTool),
}

impl RegisteredTool {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Command(tool) => &tool.name,
            Self::Query(tool) => &tool.name,
        }
    }

    pub(crate) fn description(&self) -> &str {
        match self {
            Self::Command(tool) => &tool.description,
            Self::Query(tool) => &tool.description,
        }
    }

    pub(crate) fn input_schema(&self) -> &InputSchema {
        match self {
            Self::Command(tool) => &tool.input_schema,
            Self::Query(tool) => &tool.input_schema,
        }
    }

    pub(crate) fn permissions(&self) -> &[String] {
        match self {
            Self::Command(tool) => &tool.permissions,
            Self::Query(tool) => &tool.permissions,
        }
    }

    pub(crate) fn visible_to(&self, principal: &dyn McpPrincipal) -> bool {
        principal.allows(self.permissions())
    }
}

pub(crate) fn validate_name(kind: &str, name: &str) -> Result<(), McpError> {
    if name.trim().is_empty() {
        return Err(McpError::Invalid(format!("{kind} name must not be empty")));
    }
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
    {
        return Err(McpError::Invalid(format!(
            "{kind} name `{name}` must be ASCII alphanumeric, `_`, `-` or `.`"
        )));
    }
    Ok(())
}
