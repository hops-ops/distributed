//! Local inbox runtime for the workbench live mode.
//!
//! ```bash
//! cargo run --manifest-path examples/domain-inbox/rust/Cargo.toml --bin inbox-preview
//! ```

use std::sync::Arc;

use distributed::graphql::{GraphqlEngine, IdentityConfig};
use distributed::microsvc::{spawn_service_consumer_loop, SqlStores, SqliteStores};
use distributed_domain_inbox::{build_service, projections, read_models, APPLICATION};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt().init();
    let database_url =
        std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite:inbox-preview.db?mode=rwc".into());
    let bind = std::env::var("BIND").unwrap_or_else(|_| "127.0.0.1:4010".into());

    let stores = SqliteStores::connect(&database_url).await?;
    stores
        .bootstrap_read_models(read_models().catalog())
        .await?;

    let service = build_service(&stores).with_bus(stores.bus(APPLICATION));
    let engine = GraphqlEngine::builder(stores.graphql_pool())
        .protocol_token_key([0x51; 32])
        .roles(&["user"])
        .read_models(&read_models())
        .service(&service)
        .client_projection_owners(projections().all_owners())
        .change_stream(stores.read_model_changes())
        .identity(IdentityConfig::dev_headers())
        .graphiql(true)
        .build()?;
    let service = Arc::new(service.try_with_graphql(engine)?);

    spawn_service_consumer_loop(move || build_service(&stores).with_bus(stores.bus(APPLICATION)));

    println!("PREVIEW http://{bind}");
    distributed::microsvc::serve(service, &bind).await?;
    Ok(())
}
