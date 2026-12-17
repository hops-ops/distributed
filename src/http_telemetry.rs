//! Shared telemetry middleware for Distributed-owned HTTP routers.

#[cfg(feature = "metrics")]
use std::time::Instant;

use axum::extract::MatchedPath;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;

pub(crate) fn instrument<S: Clone + Send + Sync + 'static>(
    router: axum::Router<S>,
    service: Option<&str>,
) -> axum::Router<S> {
    router.layer(axum::middleware::from_fn_with_state(
        service.map(std::sync::Arc::<str>::from),
        middleware,
    ))
}

async fn middleware(
    State(service): State<Option<std::sync::Arc<str>>>,
    req: Request,
    next: Next,
) -> Response {
    #[cfg(not(feature = "metrics"))]
    let _ = service;
    let method = normalize_method(req.method());
    let route = route_label(req.extensions().get::<MatchedPath>());
    #[cfg(feature = "metrics")]
    let started = Instant::now();

    #[cfg(feature = "otel")]
    let span = http_server_span(method, route);
    #[cfg(feature = "otel")]
    crate::trace_context::set_span_parent_from_headers_if_no_current_span(&span, req.headers());

    #[cfg(feature = "otel")]
    let response = {
        use tracing::Instrument as _;

        next.run(req).instrument(span.clone()).await
    };
    #[cfg(not(feature = "otel"))]
    let response = next.run(req).await;

    let status = response.status();
    #[cfg(feature = "otel")]
    span.record("http.response.status_code", i64::from(status.as_u16()));
    #[cfg(feature = "metrics")]
    crate::metrics::registry().http_request(
        service.as_deref(),
        method,
        route,
        status.as_u16(),
        started.elapsed(),
    );

    response
}

fn normalize_method(method: &Method) -> &'static str {
    match method.as_str() {
        "GET" => "GET",
        "HEAD" => "HEAD",
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        "OPTIONS" => "OPTIONS",
        "TRACE" => "TRACE",
        "CONNECT" => "CONNECT",
        _ => "_OTHER",
    }
}

fn route_label(matched_path: Option<&MatchedPath>) -> &'static str {
    // Axum includes the mount prefix. Concrete command edges also have
    // literal matched paths. Only ever emit framework templates.
    match matched_path.map(|p| p.as_str().rsplit('/').next().unwrap_or_default()) {
        Some("health") => "/health",
        Some("metrics") => "/metrics",
        Some("graphql") => "/graphql",
        Some("ws") => "/graphql/ws",
        Some("dead-letter") => "/dead-letter",
        Some("") => "/",
        Some("{type}") => "/cloudevent/{type}",
        Some(_) => "/{command}",
        None => "unmatched",
    }
}

#[cfg(feature = "otel")]
fn http_server_span(method: &'static str, route: &'static str) -> tracing::Span {
    let span_name = format!("{method} {route}");
    tracing::info_span!(
        "distributed.http.server",
        otel.name = span_name.as_str(),
        otel.kind = "server",
        http.request.method = method,
        http.route = route,
        http.response.status_code = tracing::field::Empty,
        network.protocol.name = "http",
    )
}
