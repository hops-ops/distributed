//! The `dead_letters` table, on every store that keeps one: recording is
//! idempotent per death, the message is kept unchanged, and discarding is
//! terminal and repeatable.

use distributed::bus::{DeadLetter, Message, MessageKind, TransportErrorKind};
use distributed::dead_letters::{DeadLetterStatus, DeadLetterStore};
use distributed::outbox::OutboxMessage;
use distributed::RepositoryError;

/// A message exactly as an outbox publishes it.
fn published(id: &str) -> Message {
    let mut row = OutboxMessage::create(id, "order.placed", br#"{"order":"o-1"}"#.to_vec())
        .expect("outbox row");
    row.set_correlation_id("corr-1");
    Message::from(row)
}

fn dead_letter(message: Message, failed_at_ms: u64) -> DeadLetter {
    DeadLetter {
        message,
        reason: "order o-1 cannot be placed for tenant t-9".into(),
        consumer: "orders".into(),
        subscriber: None,
        error_kind: TransportErrorKind::Permanent,
        attempts: 3,
        failed_at_ms,
    }
}

async fn exercise<S: DeadLetterStore>(store: S) {
    let message = published("evt-1");
    let first = dead_letter(message.clone(), 1_000);

    // A dead letter delivered twice is one row.
    assert!(store.record_dead_letter(&first).await.unwrap());
    assert!(!store.record_dead_letter(&first).await.unwrap());
    // The same message dying again later is a second row.
    let second = dead_letter(message.clone(), 2_000);
    assert!(store.record_dead_letter(&second).await.unwrap());

    let all = store.dead_letters(None, 10).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        [first.id(), second.id()],
        "oldest failure first"
    );
    let record = store.dead_letter(&first.id()).await.unwrap().unwrap();
    assert_eq!(record.status, DeadLetterStatus::Dead);
    assert_eq!(record.redrives, 0);
    let stored = &record.dead_letter;
    assert_eq!(stored.reason, first.reason);
    assert_eq!(stored.consumer, "orders");
    assert_eq!(stored.subscriber, None);
    assert_eq!(stored.error_kind, TransportErrorKind::Permanent);
    assert_eq!(stored.attempts, 3);
    assert_eq!(stored.failed_at_ms, 1_000);
    assert_eq!(stored.message.id(), Some("evt-1"));
    assert_eq!(stored.message.name(), "order.placed");
    assert_eq!(stored.message.kind, MessageKind::Event);
    assert_eq!(stored.message.payload, message.payload);
    assert_eq!(stored.message.content_type, message.content_type);
    assert_eq!(stored.message.metadata, message.metadata, "order kept");
    assert!(store.dead_letter("missing").await.unwrap().is_none());

    // Discarded: kept, terminal.
    store.discard_dead_letter(&second.id()).await.unwrap();
    store.discard_dead_letter(&second.id()).await.unwrap();
    let record = store.dead_letter(&second.id()).await.unwrap().unwrap();
    assert_eq!(record.status, DeadLetterStatus::Discarded);
    assert!(record.discarded_at.is_some());
    assert!(matches!(
        store.discard_dead_letter("missing").await,
        Err(RepositoryError::NotFound { .. })
    ));
    assert_eq!(
        store
            .dead_letters(Some(DeadLetterStatus::Dead), 10)
            .await
            .unwrap()
            .iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        [first.id()]
    );

    // A projector's dead letter keeps its subscriber.
    let mut projector = dead_letter(published("evt-2"), 3_000);
    projector.subscriber = Some("order_summary".into());
    projector.consumer = "orders-order_summary".into();
    assert!(store.record_dead_letter(&projector).await.unwrap());
    let record = store.dead_letter(&projector.id()).await.unwrap().unwrap();
    assert_eq!(
        record.dead_letter.subscriber.as_deref(),
        Some("order_summary")
    );
    assert_eq!(record.dead_letter.consumer, "orders-order_summary");
}

#[tokio::test]
async fn in_memory() {
    exercise(distributed::InMemoryRepository::new().outbox_store()).await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite() {
    let repository = distributed::SqliteRepository::connect_and_migrate("sqlite::memory:")
        .await
        .unwrap();
    exercise(repository.outbox_store()).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn postgres() {
    let Some(schema) =
        common::postgres::PostgresTestSchema::create_from_env("dead_letters", "dead letter store")
            .await
    else {
        return;
    };
    let repository = schema.repository().await;
    exercise(repository.outbox_store()).await;
}
