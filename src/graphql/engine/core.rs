use super::*;

#[derive(Clone)]
pub enum GraphqlPool {
    #[cfg(feature = "postgres")]
    Postgres(sqlx::PgPool),
    #[cfg(feature = "sqlite")]
    Sqlite(sqlx::SqlitePool),
}

#[cfg(feature = "postgres")]
impl From<sqlx::PgPool> for GraphqlPool {
    fn from(pool: sqlx::PgPool) -> Self {
        GraphqlPool::Postgres(pool)
    }
}

#[cfg(feature = "sqlite")]
impl From<sqlx::SqlitePool> for GraphqlPool {
    fn from(pool: sqlx::SqlitePool) -> Self {
        GraphqlPool::Sqlite(pool)
    }
}

/// Database source for a GraphQL engine.
///
/// Passing a Distributed repository handle instead of its raw pool preserves
/// the opaque storage identity required to prove that `Projected` commands
/// update the same database read by GraphQL.
#[derive(Clone)]
pub struct GraphqlPoolSource {
    pub(crate) pool: GraphqlPool,
    pub(crate) causal_storage_identity: Option<crate::command_ledger::CausalStorageIdentity>,
}

impl GraphqlPoolSource {
    /// The pool queries read through.
    pub fn pool(&self) -> &GraphqlPool {
        &self.pool
    }
}

impl From<GraphqlPool> for GraphqlPoolSource {
    fn from(pool: GraphqlPool) -> Self {
        Self {
            pool,
            causal_storage_identity: None,
        }
    }
}

#[cfg(feature = "postgres")]
impl From<sqlx::PgPool> for GraphqlPoolSource {
    fn from(pool: sqlx::PgPool) -> Self {
        GraphqlPool::from(pool).into()
    }
}

#[cfg(feature = "sqlite")]
impl From<sqlx::SqlitePool> for GraphqlPoolSource {
    fn from(pool: sqlx::SqlitePool) -> Self {
        GraphqlPool::from(pool).into()
    }
}

#[cfg(feature = "postgres")]
impl From<&crate::PostgresRepository> for GraphqlPoolSource {
    fn from(repository: &crate::PostgresRepository) -> Self {
        Self {
            pool: GraphqlPool::Postgres(repository.pool().clone()),
            causal_storage_identity: Some(repository.causal_storage_identity()),
        }
    }
}

#[cfg(feature = "sqlite")]
impl From<&crate::SqliteRepository> for GraphqlPoolSource {
    fn from(repository: &crate::SqliteRepository) -> Self {
        Self {
            pool: GraphqlPool::Sqlite(repository.pool().clone()),
            causal_storage_identity: Some(repository.causal_storage_identity()),
        }
    }
}

#[cfg(all(test, feature = "sqlite"))]
mod graphql_pool_source_identity_tests {
    use super::GraphqlPoolSource;

    fn pool() -> sqlx::SqlitePool {
        sqlx::sqlite::SqlitePoolOptions::new()
            .connect_lazy("sqlite::memory:")
            .expect("lazy SQLite pool")
    }

    #[tokio::test]
    async fn raw_pool_has_no_causal_storage_identity() {
        let source = GraphqlPoolSource::from(pool());

        assert!(source.causal_storage_identity.is_none());
    }

    #[tokio::test]
    async fn repository_reference_carries_its_opaque_storage_identity() {
        let repository = crate::SqliteRepository::new(pool());
        let source = GraphqlPoolSource::from(&repository);

        assert_eq!(
            source.causal_storage_identity,
            Some(repository.causal_storage_identity())
        );
    }

    #[tokio::test]
    async fn repository_and_pool_source_clones_preserve_storage_identity() {
        let repository = crate::SqliteRepository::new(pool());
        let repository_clone = repository.clone();
        let source = GraphqlPoolSource::from(&repository);
        let source_clone = source.clone();

        assert_eq!(
            GraphqlPoolSource::from(&repository_clone).causal_storage_identity,
            source.causal_storage_identity
        );
        assert_eq!(
            source_clone.causal_storage_identity,
            source.causal_storage_identity
        );
    }

    #[tokio::test]
    async fn independent_repositories_over_the_same_pool_have_distinct_identities() {
        let pool = pool();
        let first = crate::SqliteRepository::new(pool.clone());
        let second = crate::SqliteRepository::new(pool);

        assert_ne!(
            GraphqlPoolSource::from(&first).causal_storage_identity,
            GraphqlPoolSource::from(&second).causal_storage_identity
        );
    }
}

/// Why [`GraphqlEngineBuilder::build`] refused an engine configuration. The
/// builder reports the first invalid setting it met.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphqlBuildError {
    /// The engine's service ID and the executable service's ID differ, in
    /// either call order of [`GraphqlEngineBuilder::service_id`] and
    /// [`GraphqlEngineBuilder::service`].
    ServiceIdMismatch {
        configured: String,
        executable: String,
    },
    /// The service's typed command inventory is invalid.
    Command(crate::command::TypedCommandError),
    /// The read-model catalog or command inventory does not form a valid
    /// [`Surface`](crate::graphql::Surface).
    Surface(crate::graphql::SurfaceError),
    /// Any other invalid configuration; the message names it.
    Invalid(String),
}

impl std::fmt::Display for GraphqlBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ServiceIdMismatch {
                configured,
                executable,
            } => write!(
                f,
                "GraphQL service ID `{configured}` does not match executable service ID `{executable}`"
            ),
            Self::Command(error) => write!(f, "{error}"),
            Self::Surface(error) => write!(f, "{error}"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for GraphqlBuildError {}

impl From<crate::command::TypedCommandError> for GraphqlBuildError {
    fn from(error: crate::command::TypedCommandError) -> Self {
        Self::Command(error)
    }
}

/// A command inventory failure keeps one shape whether the service binding
/// or the Surface found it.
impl From<crate::graphql::SurfaceError> for GraphqlBuildError {
    fn from(error: crate::graphql::SurfaceError) -> Self {
        match error {
            crate::graphql::SurfaceError::Command(error) => Self::Command(error),
            error => Self::Surface(error),
        }
    }
}

impl From<String> for GraphqlBuildError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

impl From<&str> for GraphqlBuildError {
    fn from(message: &str) -> Self {
        Self::Invalid(message.to_string())
    }
}

#[derive(Clone)]
pub(crate) struct CatalogEntry {
    pub schema: Arc<TableSchema>,
    pub exposed: bool,
}

#[derive(Clone)]
pub(crate) struct ProtocolSurfaceInfo {
    pub(crate) export: DistributedClientSurfaceExport,
    pub(crate) schema_fingerprint: String,
    pub(crate) protocol_fingerprint: String,
    pub(crate) trusted_presets: Vec<ClientTrustedPresetDescriptor>,
}

#[derive(Clone)]
pub(crate) struct ProtocolRoleInfo {
    pub(crate) surface: ProtocolSurfaceInfo,
    pub(crate) authorization_fingerprint: String,
    pub(crate) claim_keys: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct ProtocolApplicationInfo {
    /// Eligible wire roles (who may open).
    pub(crate) eligible_roles: Vec<String>,
    /// Privilege packs for portable schema + server execution grants.
    pub(crate) schema_roles: Vec<String>,
    /// Privilege role key used for SQL grants / prebuilt schema lookup.
    /// Single-privilege apps use that role name; multi-privilege apps use
    /// `app:{name}` with synthetic grants.
    pub(crate) privilege_key: String,
    pub(crate) surface: ProtocolSurfaceInfo,
    pub(crate) authorization_fingerprint: String,
    pub(crate) claim_keys: Vec<String>,
}

/// Request-scoped execution authority (surface privilege, not identity primary).
///
/// Injected into GraphQL request data so compile/live paths authorize with the
/// opened surface's privilege pack rather than a session primary role.
#[derive(Clone, Debug)]
pub struct ExecutionAuthority {
    /// Role pack key for `schemas` / `role_surfaces`.
    pub privilege_role: String,
    /// Asserted identity set (`x-roles`).
    pub asserted_roles: Vec<String>,
    /// Named client surface when the request opened one via protocol extensions.
    pub surface: ClientSurfaceIdentity,
}

#[derive(Clone)]
pub(crate) struct ProtocolRuntime {
    pub(crate) codec: ProtocolTokenCodec,
    pub(crate) projection_programs:
        Arc<crate::graphql::projection_delta::runtime::ProtocolProjectionProgramRegistry>,
    pub(crate) namespace: String,
    pub(crate) service_id: String,
    pub(crate) roles: BTreeMap<String, ProtocolRoleInfo>,
    pub(crate) applications: BTreeMap<String, ProtocolApplicationInfo>,
}

pub(crate) struct EngineInner {
    /// Stable service identity used by client manifest hashes and cache scopes.
    /// Manifest-built engines populate this automatically; manual builders may
    /// opt in with [`GraphqlEngineBuilder::service_id`].
    pub service_id: Option<String>,
    pub command_binding: Option<TypedServiceCommandBinding>,
    /// The bound service's gate: closed, the engine refuses mutations.
    pub lifecycle: crate::microsvc::LifecycleGate,
    pub client_contract: Option<String>,
    pub causal_storage_identity: Option<crate::command_ledger::CausalStorageIdentity>,
    pub pool: GraphqlPool,
    #[cfg(feature = "gateway")]
    pub read_routing: Option<super::ReadRouting>,
    #[cfg(feature = "gateway")]
    pub gateway_versions: Option<crate::graphql::delivery::GatewayVersionStore>,
    pub catalog: BTreeMap<String, CatalogEntry>,
    pub by_table: BTreeMap<String, String>,
    pub anonymous_role: String,
    pub default_limit: u64,
    pub max_limit: u64,
    pub max_depth: usize,
    /// Rows one root field may produce (`crate::graphql::cost`).
    pub max_rows: u64,
    pub max_in_list: usize,
    /// Max length of a single `_and` / `_or` list in client `where` (breadth DoS).
    pub max_bool_width: usize,
    /// The cost limits above as client manifests export them.
    pub client_execution: ClientExecutionLimits,
    /// When true (default), unknown/ungranted client `where` and `order_by`
    /// keys fail the request instead of soft-skipping.
    pub strict_where: bool,
    pub statement_timeout: Duration,
    pub graphiql: bool,
    pub(crate) typed_commands: TypedCommandInventory,
    pub role_surfaces: BTreeMap<String, Arc<Surface>>,
    pub application_surfaces: BTreeMap<String, Arc<Surface>>,
    pub schemas: HashMap<String, async_graphql::dynamic::Schema>,
    /// Relaxed schemas selected only for pure introspection while GraphiQL is
    /// enabled. Application operations always use `schemas` and its exact
    /// manifest-fingerprinted execution limits.
    pub graphiql_schemas: HashMap<String, async_graphql::dynamic::Schema>,
    pub change_hub: crate::graphql::subscribe::ChangeHub,
    /// Shared live reads ([`crate::graphql::subscribe`]).
    pub(crate) live: crate::graphql::subscribe::LiveRegistries,
    pub dialect: SqlDialect,
    /// How HTTP and WebSocket requests become sessions (see `identity` module).
    pub(crate) identity: IdentityResolver,
    pub(crate) websocket: WebsocketLimits,
    pub(crate) protocol: Option<ProtocolRuntime>,
    pub(crate) query_protocol: QueryProtocolRuntime,
    pub(crate) read_stores: BTreeMap<String, crate::graphql::read_store::ReadStoreKind>,
    pub(crate) cell_getters:
        BTreeMap<String, std::sync::Arc<dyn crate::graphql::read_store::CellByKeyGetter>>,
    /// External read executors by (section, source name)
    /// ([`GraphqlEngineBuilder::external_read_source`]).
    pub(crate) external_executors:
        BTreeMap<(String, String), Arc<dyn crate::graphql::surface::ExternalReadExecutor>>,
}

/// Bounds on one origin GraphQL WebSocket connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WebsocketLimits {
    /// A connection is closed after this long, or when the bearer token it
    /// authenticated with expires, whichever comes first.
    pub max_lifetime: Duration,
    /// The server pings a connection three times in this long, and closes one
    /// that leaves three pings in a row unanswered.
    pub idle_timeout: Duration,
    /// Subscriptions one connection may hold open at once.
    pub max_live_queries: usize,
}

impl Default for WebsocketLimits {
    fn default() -> Self {
        Self {
            max_lifetime: Duration::from_secs(12 * 60 * 60),
            idle_timeout: Duration::from_secs(60),
            max_live_queries: 100,
        }
    }
}

pub struct GraphqlEngine {
    pub(crate) inner: Arc<EngineInner>,
}

/// Registration for one named application surface.
///
/// `eligible_roles` is the wire/protocol role list (who may open the contract).
/// `schema_roles` is the grant-intersection set used to build the portable
/// client schema; it must be a non-empty subset of `eligible_roles`.
#[derive(Clone, Debug)]
pub(crate) struct ClientApplicationRegistration {
    pub(crate) eligible_roles: Vec<String>,
    pub(crate) schema_roles: Vec<String>,
}

pub struct GraphqlEngineBuilder {
    pub(crate) service_id: Option<String>,
    pub(crate) protocol_token_key: Option<[u8; 32]>,
    pub(crate) protocol_namespace: Option<String>,
    pub(crate) client_applications: BTreeMap<String, ClientApplicationRegistration>,
    pub(crate) command_binding: Option<TypedServiceCommandBinding>,
    pub(crate) lifecycle: crate::microsvc::LifecycleGate,
    pub(crate) client_contract: Option<String>,
    pub(crate) causal_storage_identity: Option<crate::command_ledger::CausalStorageIdentity>,
    pub(crate) pool: GraphqlPool,
    #[cfg(feature = "gateway")]
    pub(crate) read_routing: Option<super::ReadRouting>,
    #[cfg(feature = "gateway")]
    pub(crate) gateway_versions: Option<crate::graphql::delivery::GatewayVersionStore>,
    pub(crate) catalog: BTreeMap<String, CatalogEntry>,
    pub(crate) by_table: BTreeMap<String, String>,
    /// Authored grants: role → model → permission.
    pub(crate) permissions: BTreeMap<String, BTreeMap<String, ReadPermission>>,
    pub(crate) roles: Option<BTreeSet<String>>,
    pub(crate) anonymous_role: String,
    pub(crate) default_limit: u64,
    pub(crate) max_limit: u64,
    pub(crate) max_depth: usize,
    pub(crate) max_fields: usize,
    pub(crate) max_rows: u64,
    pub(crate) max_in_list: usize,
    pub(crate) max_bool_width: usize,
    pub(crate) strict_where: bool,
    pub(crate) introspection_for_anonymous: bool,
    pub(crate) statement_timeout: Duration,
    pub(crate) graphiql: bool,
    pub(crate) subscriptions: bool,
    pub(crate) typed_commands: TypedCommandInventory,
    pub(crate) projectors: Vec<SurfaceProjectionOwner>,
    pub(crate) change_rx: Option<tokio::sync::broadcast::Receiver<ReadModelChange>>,
    pub(crate) pending_error: Option<GraphqlBuildError>,
    pub(crate) identity: Option<IdentityConfig>,
    pub(crate) websocket: WebsocketLimits,
    pub(crate) live_concurrency: usize,
    pub(crate) read_stores: BTreeMap<String, crate::graphql::read_store::ReadStore>,
    pub(crate) external: Vec<Arc<dyn crate::graphql::surface::ExternalReadExecutor>>,
}
