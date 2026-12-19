//! [`McpServer`] and [`McpServerBuilder`].

use std::sync::Arc;

use distributed::command_dispatch::SharedCommandHost;
use serde_json::Value;

use crate::auth::McpAuthenticator;
use crate::catalog::{validate_name, CommandTool, QueryTool, ReadModelResource, RegisteredTool};
use crate::principal::SharedPrincipal;
use crate::protocol::{handle_bytes, handle_message, templates_overlap};
use crate::schema::InputSchema;
use crate::McpError;

/// Built MCP server: curated catalog, authenticator, optional command host.
#[derive(Clone)]
pub struct McpServer {
    name: String,
    version: String,
    authenticator: Arc<dyn McpAuthenticator>,
    command_host: Option<SharedCommandHost>,
    #[cfg(feature = "graphql")]
    graphql_engine: Option<Arc<distributed::graphql::GraphqlEngine>>,
    tools: Arc<Vec<RegisteredTool>>,
    resources: Arc<Vec<ReadModelResource>>,
    allowed_origins: Arc<Vec<String>>,
}

impl McpServer {
    /// Start a builder named `name` (`serverInfo.name`).
    pub fn builder(name: impl Into<String>) -> McpServerBuilder {
        McpServerBuilder::new(name)
    }

    /// Server name advertised on `initialize`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Server version advertised on `initialize`.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Authenticator used by HTTP (stdio supplies its own principal).
    pub fn authenticator(&self) -> &dyn McpAuthenticator {
        self.authenticator.as_ref()
    }

    pub(crate) fn tools(&self) -> &[RegisteredTool] {
        &self.tools
    }

    pub(crate) fn resources(&self) -> &[ReadModelResource] {
        &self.resources
    }

    /// Browser origins allowed on the HTTP transport. Empty means any request
    /// that sends `Origin` is rejected; native clients omit the header.
    pub fn allowed_origins(&self) -> &[String] {
        &self.allowed_origins
    }

    /// Handle one JSON-RPC value as `principal`. Notifications return `None`.
    pub async fn handle_message(
        &self,
        principal: SharedPrincipal,
        message: Value,
    ) -> Option<Value> {
        handle_message(self, principal, message).await
    }

    /// Parse and handle one JSON-RPC payload as `principal`.
    pub async fn handle_bytes(&self, principal: SharedPrincipal, bytes: &[u8]) -> Option<Value> {
        handle_bytes(self, principal, bytes).await
    }

    pub(crate) async fn dispatch_command(
        &self,
        tool: &CommandTool,
        arguments: Value,
        command_id: &str,
        principal: SharedPrincipal,
    ) -> Result<Value, McpError> {
        let host = self
            .command_host
            .as_ref()
            .ok_or_else(|| McpError::Failed("command tools require a command host".into()))?;
        let input = command_input(arguments)?;
        #[cfg(feature = "graphql")]
        if let Some(engine) = &self.graphql_engine {
            if tool.graphql_field.is_some() {
                return crate::graphql::dispatch_command(
                    engine,
                    Arc::clone(host),
                    tool,
                    input,
                    command_id,
                    principal,
                )
                .await;
            }
        }
        let session = principal.session();
        let verified = principal
            .verified_principal()
            .map_err(|_| McpError::Unauthorized)?;
        let result = host
            .invoke(&tool.command, command_id, input, session, verified, None)
            .await
            .map_err(McpError::from_dispatch)?;
        Ok(result.payload().clone())
    }
}

fn command_input(arguments: Value) -> Result<Value, McpError> {
    if arguments.is_null() {
        return Ok(Value::Object(Default::default()));
    }
    if arguments.is_object() {
        Ok(arguments)
    } else {
        Err(McpError::InvalidParams(
            "command tool arguments must be a JSON object".into(),
        ))
    }
}

/// Collects curated tools and resources, then builds an [`McpServer`].
pub struct McpServerBuilder {
    name: String,
    version: String,
    authenticator: Option<Arc<dyn McpAuthenticator>>,
    command_host: Option<SharedCommandHost>,
    #[cfg(feature = "graphql")]
    graphql_engine: Option<Arc<distributed::graphql::GraphqlEngine>>,
    tools: Vec<RegisteredTool>,
    resources: Vec<ReadModelResource>,
    allowed_origins: Vec<String>,
}

impl McpServerBuilder {
    /// Start a builder named `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            authenticator: None,
            command_host: None,
            #[cfg(feature = "graphql")]
            graphql_engine: None,
            tools: Vec::new(),
            resources: Vec::new(),
            allowed_origins: Vec::new(),
        }
    }

    /// Dispatch curated command tools through this GraphQL engine.
    ///
    /// The engine attaches protocol authority and modeled projection metadata,
    /// so eventual commands complete the same way they do on `/graphql`.
    /// Tools registered from a service contract use that contract's mutation
    /// field. Other command tools still go through [`Self::command_host`].
    #[cfg(feature = "graphql")]
    #[must_use]
    pub fn graphql_commands(
        mut self,
        engine: impl Into<Arc<distributed::graphql::GraphqlEngine>>,
    ) -> Self {
        self.graphql_engine = Some(engine.into());
        self
    }

    /// Allow these browser `Origin` values on the HTTP transport.
    ///
    /// Requests without `Origin` (native MCP clients) stay allowed. A present
    /// `Origin` that is not in this list is rejected with HTTP 403.
    #[must_use]
    pub fn allowed_origins(mut self, origins: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allowed_origins = origins
            .into_iter()
            .map(Into::into)
            .map(|origin| origin.trim().to_string())
            .filter(|origin| !origin.is_empty())
            .collect();
        self
    }

    /// Override `serverInfo.version`.
    #[must_use]
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    /// Authenticator for HTTP requests.
    #[must_use]
    pub fn authenticator(mut self, authenticator: impl McpAuthenticator + 'static) -> Self {
        self.authenticator = Some(Arc::new(authenticator));
        self
    }

    /// Host that runs command tools (`Service`, `HttpCommandHost`, …).
    #[must_use]
    pub fn command_host(
        mut self,
        host: impl distributed::command_dispatch::CommandHost + 'static,
    ) -> Self {
        self.command_host = Some(Arc::new(host));
        self
    }

    /// Host already behind an [`Arc`].
    #[must_use]
    pub fn shared_command_host(mut self, host: SharedCommandHost) -> Self {
        self.command_host = Some(host);
        self
    }

    /// Register a command tool. The matching `distributed` command is not
    /// exposed unless it is registered here.
    #[must_use]
    pub fn command(mut self, tool: CommandTool) -> Self {
        self.tools.push(RegisteredTool::Command(tool));
        self
    }

    /// Register a command tool whose schema and roles come from `service`.
    ///
    /// # Errors
    ///
    /// When the service has no command named `command`, or its contract cannot
    /// be compiled.
    pub fn command_from_service(
        mut self,
        service: &distributed::microsvc::Service,
        name: impl Into<String>,
        command: &str,
    ) -> Result<Self, McpError> {
        let specs = service
            .command_specs()
            .map_err(|error| McpError::Invalid(error.to_string()))?;
        let spec = specs
            .iter()
            .find(|spec| spec.id == command)
            .ok_or_else(|| McpError::Invalid(format!("service has no command `{command}`")))?;
        self.tools
            .push(RegisteredTool::Command(CommandTool::from_spec(name, spec)?));
        Ok(self)
    }

    /// Register a command tool and require its schema to match the service contract.
    ///
    /// A tool that still has the default open object schema receives the
    /// contract schema. A caller-supplied schema must equal that contract.
    ///
    /// # Errors
    ///
    /// When the command is missing, or the tool schema does not match it.
    pub fn command_matching_service(
        mut self,
        service: &distributed::microsvc::Service,
        mut tool: CommandTool,
    ) -> Result<Self, McpError> {
        let specs = service
            .command_specs()
            .map_err(|error| McpError::Invalid(error.to_string()))?;
        let spec = specs
            .iter()
            .find(|spec| spec.id == tool.command)
            .ok_or_else(|| {
                McpError::Invalid(format!("service has no command `{}`", tool.command))
            })?;
        let derived = InputSchema::from_command_input(&spec.input)?;
        if tool.input_schema == InputSchema::object() {
            tool.input_schema = derived;
        } else if tool.input_schema != derived {
            return Err(McpError::Invalid(format!(
                "tool `{}` schema does not match command `{}`",
                tool.name, tool.command
            )));
        }
        if tool.permissions.is_empty() {
            tool.permissions = spec.roles.clone();
        }
        tool = tool.with_command_spec(spec);
        self.tools.push(RegisteredTool::Command(tool));
        Ok(self)
    }

    /// Register a query tool.
    #[must_use]
    pub fn query(mut self, tool: QueryTool) -> Self {
        self.tools.push(RegisteredTool::Query(tool));
        self
    }

    /// Register a read-model resource family.
    #[must_use]
    pub fn resource(mut self, resource: ReadModelResource) -> Self {
        self.resources.push(resource);
        self
    }

    /// Validate registrations and build the server.
    ///
    /// # Errors
    ///
    /// Duplicate or invalid names, a missing authenticator, or a command tool
    /// without a command host.
    pub fn build(self) -> Result<McpServer, McpError> {
        if self.name.trim().is_empty() {
            return Err(McpError::Invalid("server name must not be empty".into()));
        }
        let authenticator = self
            .authenticator
            .ok_or_else(|| McpError::Invalid("McpServer requires an authenticator".into()))?;
        let mut tool_names = Vec::new();
        let mut has_command = false;
        for tool in &self.tools {
            validate_name("tool", tool.name())?;
            if tool_names.iter().any(|name| name == tool.name()) {
                return Err(McpError::Invalid(format!(
                    "duplicate tool `{}`",
                    tool.name()
                )));
            }
            tool_names.push(tool.name().to_string());
            if matches!(tool, RegisteredTool::Command(_)) {
                has_command = true;
            }
        }
        if has_command && self.command_host.is_none() {
            return Err(McpError::Invalid(
                "command tools require a command host".into(),
            ));
        }
        let mut resource_names = Vec::new();
        for resource in &self.resources {
            validate_name("resource", &resource.name)?;
            if resource.uri_template.trim().is_empty() {
                return Err(McpError::Invalid(format!(
                    "resource `{}` needs a URI template",
                    resource.name
                )));
            }
            if resource_names.iter().any(|name| name == &resource.name) {
                return Err(McpError::Invalid(format!(
                    "duplicate resource `{}`",
                    resource.name
                )));
            }
            if self.resources.iter().any(|other| {
                other.name != resource.name
                    && templates_overlap(&other.uri_template, &resource.uri_template)
            }) {
                return Err(McpError::Invalid(format!(
                    "resource `{}` URI template overlaps another resource",
                    resource.name
                )));
            }
            resource_names.push(resource.name.clone());
        }
        Ok(McpServer {
            name: self.name,
            version: self.version,
            authenticator,
            command_host: self.command_host,
            #[cfg(feature = "graphql")]
            graphql_engine: self.graphql_engine,
            tools: Arc::new(self.tools),
            resources: Arc::new(self.resources),
            allowed_origins: Arc::new(self.allowed_origins),
        })
    }
}
