//! Portable mounts declare shards so `CelldCommandHost::route_aggregate` can
//! address PlaySession, ContentReview, and ContentRelease cells.

use std::sync::Arc;

use distributed::microsvc::cell_host::{CelldCommandHost, InternalHttpSecret};
use distributed::microsvc::{Routes, Service};
use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_game_toolkit::content_release::{ContentRelease, Promote};
use distributed_game_toolkit::content_review::{Approve, ContentReview, Reject, Submit};
use distributed_game_toolkit::play_session::{Disconnect, Heartbeat, Login, PlaySession};

fn secret() -> InternalHttpSecret {
    InternalHttpSecret::new("test-only-internal-secret-32-bytes").unwrap()
}

#[test]
fn play_session_commands_declare_session_id_shards() {
    let service = Arc::new(
        Service::new().named("game-toolkit").routes(
            Routes::new()
                .with_repo(InMemoryRepository::new().aggregate::<PlaySession>())
                .mount(Login)
                .mount(Heartbeat)
                .mount(Disconnect),
        ),
    );
    CelldCommandHost::new("http://127.0.0.1:9", service, secret())
        .unwrap()
        .route_aggregate::<PlaySession>()
        .expect("play session commands declare session_id shards");
}

#[test]
fn content_review_commands_declare_review_id_shards() {
    let service = Arc::new(
        Service::new().named("game-toolkit").routes(
            Routes::new()
                .with_repo(InMemoryRepository::new().aggregate::<ContentReview>())
                .mount(Submit)
                .mount(Approve)
                .mount(Reject),
        ),
    );
    CelldCommandHost::new("http://127.0.0.1:9", service, secret())
        .unwrap()
        .route_aggregate::<ContentReview>()
        .expect("content review commands declare review_id shards");
}

#[test]
fn content_release_commands_declare_channel_shards() {
    let service = Arc::new(
        Service::new().named("game-toolkit").routes(
            Routes::new()
                .with_repo(InMemoryRepository::new().aggregate::<ContentRelease>())
                .mount(Promote),
        ),
    );
    CelldCommandHost::new("http://127.0.0.1:9", service, secret())
        .unwrap()
        .route_aggregate::<ContentRelease>()
        .expect("content release commands declare channel shards");
}
