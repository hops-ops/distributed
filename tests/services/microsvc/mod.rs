//! microsvc integration tests.

use common::commands;

mod basic;
mod convention;
mod handlers;
mod models;
mod session;
mod transport_listen;
mod transport_subscribe;

#[cfg(feature = "http")]
mod rate_limit_http;
#[cfg(feature = "http")]
mod transport_http;
#[cfg(feature = "http")]
mod transport_http_edge;

#[cfg(feature = "grpc")]
mod transport_grpc;

#[cfg(all(
    feature = "http",
    feature = "grpc",
    feature = "sqlite",
    feature = "postgres",
    feature = "kafka",
    feature = "nats",
    feature = "rabbitmq",
    feature = "redis-streams"
))]
mod load;
