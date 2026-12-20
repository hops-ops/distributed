//! One-screen host bootstrap for the e2e-ui application.
//!
//! This playground is a single backend process plus the SvelteKit UI. Do not
//! add extra e2e-ui process topologies here. Optional celld+NATS is
//! `tests/e2e-ui/celld-nats-profile/` (`DCS-DEC-001`).
//!
//! Backend selection and identity remain here; the host body is written once
//! against [`SqlStores`]. The consumer loop is a framework worker helper.

use std::sync::Arc;

use distributed::gateway::DeliveryCapabilities;
use distributed::graphql::delivery::GatewayVersionStore;
use distributed::graphql::IdentityConfig;
use distributed::microsvc::{
    spawn_service_consumer_loop, LifecycleGate, PostgresStores, ServiceStores, SqlStores,
    SqliteStores, Stores,
};

use crate::analytics::{spawn_forwarder, start as start_analytics};
use crate::modules::graphql::build_graphql_engine_with_delivery;
use crate::{
    build_service, read_models, serve, spawn_read_model_cache_invalidation, spawn_scrape_from_env,
    with_cached_read_models, E2E_UI_APPLICATION,
};

const BUS_GROUP: &str = "e2e-ui";

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Bind address and identity for one local process host.
pub struct HostOptions {
    pub bind: String,
    pub identity: IdentityConfig,
    pub public_origin: String,
    pub ui_origin: String,
    pub delivery: DeliveryCapabilities,
}

/// Start the e2e-ui full-local process for SQLite or Postgres from `DATABASE_URL`.
pub async fn run(database_url: &str, options: HostOptions) -> Result<(), BoxError> {
    eprintln!(
        "e2e-ui host application=`{}` bind={}",
        E2E_UI_APPLICATION, options.bind
    );
    if database_url.starts_with("postgres://") || database_url.starts_with("postgresql://") {
        host(
            "postgres",
            PostgresStores::connect(database_url).await?,
            options,
        )
        .await
    } else {
        host(
            "sqlite",
            SqliteStores::connect(database_url).await?,
            options,
        )
        .await
    }
}

/// One host path for every SQL backend: the stores, the bus and the GraphQL
/// pool all come from the one database. `backend` names it in the listening
/// line, which CI waits for.
async fn host<R, L>(
    backend: &str,
    stores: Stores<R, L, R>,
    options: HostOptions,
) -> Result<(), BoxError>
where
    Stores<R, L, R>: SqlStores,
    <Stores<R, L, R> as SqlStores>::Bus: Clone,
    Stores<R, L, distributed::read_model::CachedReadModelStore<R>>: ServiceStores,
    R: Clone + ReadModelChangeSource,
{
    let read_models = read_models();
    stores.bootstrap_read_models(read_models.catalog()).await?;

    let change_rx = stores.read_model_changes();
    let graphql_pool = stores.graphql_pool();
    let bus = stores.bus(BUS_GROUP);
    let broadcast_bus = stores.bus("e2e-ui-broadcast");
    let stores = with_cached_read_models(stores);
    spawn_read_model_cache_invalidation(
        stores.read_models.cache().clone(),
        stores.read_models.inner().read_model_changes(),
    );
    // Under `distributed dev`, only the active generation may write.
    let lifecycle = LifecycleGate::from_env();
    let analytics = start_analytics();
    spawn_forwarder(bus.clone(), analytics.client.clone());
    let service = build_service(&stores)
        .with_lifecycle(lifecycle.clone())
        .with_bus(bus.clone())
        .with_analytics(analytics.client);
    let versions = if options.delivery != DeliveryCapabilities::default() {
        Some(
            GatewayVersionStore::install(
                graphql_pool.pool(),
                "e2e-ui-gateway-v1",
                read_models.table_names(),
            )
            .await?,
        )
    } else {
        None
    };
    let gql = build_graphql_engine_with_delivery(
        graphql_pool,
        &service,
        options.identity.clone(),
        Some(change_rx),
        versions,
    )?;
    let service = Arc::new(service.try_with_graphql(gql)?);

    // `with_bus` also drains the outbox, so the consumer is the only loop.
    let consumer_stores = stores.clone();
    spawn_service_consumer_loop(move || {
        build_service(&consumer_stores)
            .with_lifecycle(lifecycle.clone())
            .with_bus(bus.clone())
    });
    spawn_scrape_from_env(service.clone());

    let hub = crate::broadcast_hub();
    crate::spawn_broadcast_subscriber(broadcast_bus, Arc::clone(&hub));

    eprintln!("e2e-ui ({backend}) listening on http://{}", options.bind);
    serve(service, &options, hub).await?;
    Ok(())
}

/// SQL repositories publish committed read-model changes.
trait ReadModelChangeSource {
    fn read_model_changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<distributed::read_model::ReadModelChange>;
}

impl ReadModelChangeSource for distributed::SqliteRepository {
    fn read_model_changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<distributed::read_model::ReadModelChange> {
        distributed::SqliteRepository::read_model_changes(self)
    }
}

impl ReadModelChangeSource for distributed::PostgresRepository {
    fn read_model_changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<distributed::read_model::ReadModelChange> {
        distributed::PostgresRepository::read_model_changes(self)
    }
}
