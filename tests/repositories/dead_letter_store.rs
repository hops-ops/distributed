//! The `dead_letters` table, on every store that keeps one: recording is
//! idempotent per death, the message is kept unchanged, and every redrive
//! and discard transition is a conditional one, so repeating it or racing
//! it changes nothing twice.

use distributed::bus::{DeadLetter, Message, MessageKind, TransportErrorKind};
use std::time::Duration;

use distributed::dead_letters::{
    DeadLetterStatus, DeadLetterStore, RedriveOutcome, RedriveRequest,
};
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
    assert!(store.record_dead_letter(&first.id(), &first).await.unwrap());
    assert!(!store.record_dead_letter(&first.id(), &first).await.unwrap());
    // The same message dying again later is a second row.
    let second = dead_letter(message.clone(), 2_000);
    assert!(store
        .record_dead_letter(&second.id(), &second)
        .await
        .unwrap());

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

    // A projector's dead letter keeps its subscriber and is never redriven.
    let mut projector = dead_letter(published("evt-2"), 3_000);
    projector.subscriber = Some("order_summary".into());
    projector.consumer = "orders-order_summary".into();
    assert!(store
        .record_dead_letter(&projector.id(), &projector)
        .await
        .unwrap());
    let record = store.dead_letter(&projector.id()).await.unwrap().unwrap();
    assert_eq!(
        record.dead_letter.subscriber.as_deref(),
        Some("order_summary")
    );
    let refused = store.request_redrive(&projector.id()).await.unwrap_err();
    assert!(
        matches!(&refused, RepositoryError::InvalidState { actual, .. } if actual.contains("repair")),
        "{refused}"
    );
    assert!(
        matches!(
            store.request_redrive(&second.id()).await,
            Err(RepositoryError::InvalidState { .. })
        ),
        "a discarded dead letter is not redriven"
    );
    assert!(matches!(
        store.request_redrive("missing").await,
        Err(RepositoryError::NotFound { .. })
    ));
}

/// dead -> redrive_requested -> redriving -> dead (failed again) ->
/// redrive_requested -> redriving (claim expired, taken over) -> redriven.
async fn redrive<S: DeadLetterStore>(store: S) {
    let first = dead_letter(published("evt-1"), 1_000);
    store.record_dead_letter(&first.id(), &first).await.unwrap();
    let other = DeadLetter {
        consumer: "billing".into(),
        ..dead_letter(published("evt-9"), 1_500)
    };
    store.record_dead_letter(&other.id(), &other).await.unwrap();
    let id = first.id();
    let lease = Duration::from_secs(60);

    assert!(
        store
            .claim_redrives("orders", "w1", lease, 10)
            .await
            .unwrap()
            .is_empty(),
        "nothing requested"
    );
    assert_eq!(
        store.request_redrive(&id).await.unwrap(),
        RedriveRequest::Requested
    );
    assert_eq!(
        store.request_redrive(&id).await.unwrap(),
        RedriveRequest::AlreadyRequested
    );
    store.request_redrive(&other.id()).await.unwrap();
    let requested = store.dead_letter(&id).await.unwrap().unwrap();
    assert_eq!(requested.status, DeadLetterStatus::RedriveRequested);
    assert!(requested.redrive_requested_at.is_some());

    // One claim at a time, of the consumer's own rows only.
    let claimed = store
        .claim_redrives("orders", "w1", lease, 10)
        .await
        .unwrap();
    assert_eq!(
        claimed.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        [id.as_str()]
    );
    assert_eq!(claimed[0].status, DeadLetterStatus::Redriving);
    assert_eq!(claimed[0].dead_letter.message.id(), Some("evt-1"));
    assert!(store
        .claim_redrives("orders", "w2", lease, 10)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        store.request_redrive(&id).await.unwrap(),
        RedriveRequest::AlreadyRequested
    );
    assert!(
        matches!(
            store.discard_dead_letter(&id).await,
            Err(RepositoryError::InvalidState { .. })
        ),
        "not discarded while a replica redrives it"
    );

    // Failed again: dead, with the new failure and one more attempt.
    let failed = RedriveOutcome::Failed {
        reason: "still broken".into(),
        error_kind: TransportErrorKind::Retryable,
    };
    assert!(
        !store.settle_redrive(&id, "w2", &failed).await.unwrap(),
        "not w2's claim"
    );
    assert!(store.settle_redrive(&id, "w1", &failed).await.unwrap());
    assert!(
        !store.settle_redrive(&id, "w1", &failed).await.unwrap(),
        "settled once"
    );
    let dead = store.dead_letter(&id).await.unwrap().unwrap();
    assert_eq!(dead.status, DeadLetterStatus::Dead);
    assert_eq!(dead.dead_letter.reason, "still broken");
    assert_eq!(dead.dead_letter.error_kind, TransportErrorKind::Retryable);
    assert_eq!(dead.dead_letter.attempts, 4);
    assert!(dead.dead_letter.failed_at_ms > 1_000);
    assert_eq!(dead.redrives, 1);
    assert_eq!(
        store.dead_letters(None, 10).await.unwrap().len(),
        2,
        "still one row each"
    );

    // A claim that expires is taken by another replica; the first one's
    // outcome is then not recorded.
    store.request_redrive(&id).await.unwrap();
    assert_eq!(
        store
            .claim_redrives("orders", "w1", Duration::ZERO, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert_eq!(
        store
            .claim_redrives("orders", "w2", lease, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(!store
        .settle_redrive(&id, "w1", &RedriveOutcome::Handled)
        .await
        .unwrap());
    assert!(store
        .settle_redrive(&id, "w2", &RedriveOutcome::Handled)
        .await
        .unwrap());
    let handled = store.dead_letter(&id).await.unwrap().unwrap();
    assert_eq!(handled.status, DeadLetterStatus::Redriven);
    assert_eq!(handled.redrives, 2);
    assert!(handled.redriven_at.is_some());
    assert_eq!(
        handled.dead_letter.attempts, 4,
        "a handled redrive adds no failure"
    );

    // Handled is terminal.
    assert!(matches!(
        store.request_redrive(&id).await,
        Err(RepositoryError::InvalidState { .. })
    ));
    assert!(matches!(
        store.discard_dead_letter(&id).await,
        Err(RepositoryError::InvalidState { .. })
    ));

    // A requested redrive nobody claims can still be discarded.
    store.discard_dead_letter(&other.id()).await.unwrap();
    assert_eq!(
        store
            .dead_letter(&other.id())
            .await
            .unwrap()
            .unwrap()
            .status,
        DeadLetterStatus::Discarded
    );
    assert!(store
        .claim_redrives("billing", "w1", lease, 10)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn in_memory() {
    exercise(distributed::InMemoryRepository::new().outbox_store()).await;
    redrive(distributed::InMemoryRepository::new().outbox_store()).await;
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite() {
    for scenario in [0, 1] {
        let repository = distributed::SqliteRepository::connect_and_migrate("sqlite::memory:")
            .await
            .unwrap();
        match scenario {
            0 => exercise(repository.outbox_store()).await,
            _ => redrive(repository.outbox_store()).await,
        }
    }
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
    let Some(schema) =
        common::postgres::PostgresTestSchema::create_from_env("dead_letters", "dead letter store")
            .await
    else {
        return;
    };
    redrive(schema.repository().await.outbox_store()).await;
}
