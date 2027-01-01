//! A native gateway that shares live reads in front of a remote origin, and may
//! keep the answers to queries.

use crate::{reply, Failure};
use distributed::gateway::delivery::{LiveLimits, SnapshotLimits};
use distributed::gateway::native::{
    GraphqlBinding, NativeAuth, NativeBinding, NativeDelivery, NativeDeliveryOptions,
    NativeGateway, NativeOptions, RemoteGraphql,
};
use distributed::gateway::{
    AuthProvider, Binding, BindingKind, DeliveryCapabilities, GatewayConfig, GraphqlCapabilities,
    GraphqlExecutor, Route, RoutePath,
};
use distributed::graphql::OidcGatewayProvider;
use spec::{App, Reply};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};

pub async fn serve(app: &App, origin: &str, address: &str, snapshots: bool) -> Result<(), Failure> {
    let gateway = GatewayConfig {
        bindings: vec![Binding::new(
            "graphql",
            BindingKind::Graphql {
                executor: GraphqlExecutor::Remote {
                    origin: origin.to_owned(),
                },
                capabilities: GraphqlCapabilities {
                    queries: true,
                    live: true,
                    commands: false,
                },
                delivery: DeliveryCapabilities {
                    live_sharing: true,
                    snapshots,
                    ..Default::default()
                },
                schema_extensions: vec![],
            },
        )],
        routes: vec![Route::new("api", RoutePath::prefix("/graphql"), "graphql")],
    }
    .build()?;
    let delivery = Arc::new(NativeDelivery::new(NativeDeliveryOptions {
        live: Some(LiveLimits::default()),
        snapshots: snapshots.then(SnapshotLimits::default),
        ..Default::default()
    })?);
    let remote = GraphqlBinding::Remote(RemoteGraphql::default());
    let binding = NativeBinding::GraphqlWithDelivery(remote, delivery.clone());
    // The one provider of every route: it lets the same tokens in as the origin.
    let provider = Arc::new(OidcGatewayProvider::new(crate::oidc(app), "check-v1"));
    let auth = NativeAuth::new(move |credentials| {
        let provider = provider.clone();
        async move { provider.authenticate(&credentials).await }
    });
    let router = NativeGateway::new(
        gateway,
        NativeOptions::new("https://checker.example.invalid"),
        [("graphql".into(), binding)],
        auth,
    )?
    .router();
    let listener = tokio::net::TcpListener::bind(address).await?;
    reply(&Reply::Ready(format!("http://{}", listener.local_addr()?)));
    tokio::select! {
        served = axum::serve(listener, router) => Ok(served?),
        ended = counts(&delivery) => ended,
    }
}

/// Answer each line of stdin with how many upstreams serve how many consumers.
async fn counts(delivery: &NativeDelivery) -> Result<(), Failure> {
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while lines.next_line().await?.is_some() {
        let (groups, consumers, ..) = delivery.live_counts();
        reply(&Reply::Ready(format!("{groups} {consumers}")));
    }
    Ok(())
}
