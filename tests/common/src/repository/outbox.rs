use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use distributed::bus::{Message, MessagePublisher, TransportError};
use distributed::dead_letters::{DeadLetterStatus, DeadLetterStore};
use distributed::outbox::{OutboxMessage, OutboxMessageStatus};
use distributed::outbox_worker::{
    ClaimOutboxMessages, OutboxClaimRef, OutboxDispatcher, OutboxPublishFailureAction, OutboxStore,
    OUTBOX_RETRY,
};
use distributed::{
    Aggregate, AggregateBuilder, GetStream, RepositoryError, StreamIdentity, TransactionalCommit,
};

use super::scenario::unique_id;
use super::seat::Seat;
use crate::outbox::find_outbox_by_id;

struct FlakyPublisher {
    fail_first: usize,
    attempts: Mutex<usize>,
    delivered: Mutex<Vec<String>>,
}

impl FlakyPublisher {
    fn new(fail_first: usize) -> Self {
        Self {
            fail_first,
            attempts: Mutex::new(0),
            delivered: Mutex::new(Vec::new()),
        }
    }

    fn delivered(&self) -> Vec<String> {
        self.delivered.lock().expect("delivered lock").clone()
    }

    fn attempts(&self) -> usize {
        *self.attempts.lock().expect("attempts lock")
    }
}

impl MessagePublisher for FlakyPublisher {
    async fn publish(&self, message: Message) -> Result<(), TransportError> {
        let attempt = {
            let mut attempts = self.attempts.lock().expect("attempts lock");
            *attempts += 1;
            *attempts
        };
        if attempt <= self.fail_first {
            return Err(TransportError::retryable(
                "simulated transient publish failure",
            ));
        }
        self.delivered
            .lock()
            .expect("delivered lock")
            .push(message.id().unwrap_or_default().to_string());
        Ok(())
    }
}

pub async fn high_level_outbox_commit_persists_row_without_stream<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let seat_id = unique_id("outbox-seat");
    let message_id = unique_id("outbox-message");
    commit_outbox_for_seat(&repo, seat_id.clone(), &message_id, "seat.added").await;

    let stored = find_outbox_by_id(&outbox, &message_id)
        .await
        .expect("outbox message should be stored");
    assert_eq!(stored.status, OutboxMessageStatus::Pending);
    assert_eq!(
        stored.source_aggregate_type.as_deref(),
        Some(Seat::aggregate_type())
    );
    assert_eq!(
        stored.source_aggregate_id.as_deref(),
        Some(seat_id.as_str())
    );
    assert_eq!(stored.source_sequence, Some(1));

    let old_outbox_stream =
        StreamIdentity::new("distributed::outbox::message::OutboxMessage", stored.id())
            .expect("old outbox stream identity should be syntactically valid");
    assert!(repo
        .get_stream(&old_outbox_stream)
        .await
        .expect("old outbox stream lookup should succeed")
        .is_none());
}

pub async fn duplicate_outbox_insert_rolls_back_aggregate<R>(repo: R)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
{
    let duplicate_message_id = unique_id("duplicate-outbox");
    commit_outbox_for_seat(
        &repo,
        unique_id("existing-seat"),
        &duplicate_message_id,
        "seat.added",
    )
    .await;

    let rollback_seat_id = unique_id("rollback-seat");
    let rollback_identity = StreamIdentity::new(Seat::aggregate_type(), &rollback_seat_id)
        .expect("seat stream identity should be valid");
    let mut rollback_seat = added_seat(&rollback_seat_id);
    let duplicate_message =
        OutboxMessage::create(&duplicate_message_id, "seat.added_again", b"{}".to_vec())
            .expect("duplicate outbox message should be valid");

    let err = repo
        .clone()
        .aggregate::<Seat>()
        .outbox(duplicate_message)
        .commit(&mut rollback_seat)
        .await
        .expect_err("duplicate outbox id should reject the batch");

    assert!(matches!(
        err,
        RepositoryError::DuplicateOutboxMessage { .. }
    ));
    assert!(repo
        .get_stream(&rollback_identity)
        .await
        .expect("rollback stream lookup should succeed")
        .is_none());
    assert_eq!(rollback_seat.entity.committed_version(), 0);
}

/// A message enqueued again under its stored id is the same message when
/// its content is identical (an external fact two commands relay): the
/// second commit succeeds and leaves the row, delivery state included, as it
/// is, unless the row failed: then it is queued again. A different message
/// under that id is still refused.
pub async fn the_same_outbox_message_enqueued_twice_is_one_row<R, S>(repo: R, outbox: S)
where
    R: TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let message_id = unique_id("relayed-fact");
    let message = outbox_message(&message_id, "fact.relayed");
    let enqueue = |message: OutboxMessage| {
        let repo = repo.clone();
        async move {
            let mut batch = distributed::CommitBatch::new(Vec::new());
            batch.outbox_messages.push(message);
            repo.commit_batch(batch).await
        }
    };
    enqueue(message.clone())
        .await
        .expect("the first enqueue commits");
    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids(
            "relay-worker",
            vec![message_id.clone()],
            Duration::from_secs(60),
        ),
    )
    .await;

    let mut again = message.clone();
    again.created_at = message.created_at + Duration::from_secs(5);
    enqueue(again)
        .await
        .expect("the same message enqueued again is no change");
    let stored = find_outbox_by_id(&outbox, &message_id)
        .await
        .expect("the message is stored");
    assert_eq!(stored.status, OutboxMessageStatus::InFlight);
    assert_eq!(stored.created_at, claimed.created_at);
    assert_eq!(stored.payload, message.payload);

    // A row that gave up publishing is queued again when the producer
    // offers the message again, with a fresh attempt count.
    let claim = OutboxClaimRef::from_message(&claimed).expect("claim should be valid");
    assert_eq!(
        outbox
            .record_failure(&claim, "the broker refused it", false, 1)
            .await
            .expect("the failure is recorded"),
        OutboxPublishFailureAction::Failed
    );
    enqueue(message.clone())
        .await
        .expect("the same message offered again over a failed row commits");
    let requeued = find_outbox_by_id(&outbox, &message_id)
        .await
        .expect("the message is stored");
    assert_eq!(requeued.status, OutboxMessageStatus::Pending);
    assert_eq!(requeued.attempts, 0);
    assert_eq!(requeued.created_at, claimed.created_at);

    let mut different = message;
    different.payload = b"{\"other\":true}".to_vec();
    assert!(matches!(
        enqueue(different).await,
        Err(RepositoryError::DuplicateOutboxMessage { id }) if id == message_id
    ));
}

pub async fn aggregate_conflict_rolls_back_outbox<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let seat_id = unique_id("conflict-outbox-seat");
    let seat_repo = repo.clone().aggregate::<Seat>();
    let mut original = added_seat(&seat_id);
    seat_repo
        .commit(&mut original)
        .await
        .expect("initial seat commit should succeed");

    let mut stale = seat_repo
        .get(&seat_id)
        .await
        .expect("stale load should succeed")
        .expect("stale seat should exist");
    // The winner is the committed original, not a second load: a second
    // load of the stream would wait on a queued repository's lock.
    let mut winner = original;
    stale
        .reserve(
            unique_id("stale-checkout"),
            seat_id.clone(),
            stale.category.clone(),
        )
        .expect("stale reservation should be valid locally");
    winner
        .reserve(
            unique_id("winner-checkout"),
            seat_id.clone(),
            winner.category.clone(),
        )
        .expect("winner reservation should be valid locally");
    seat_repo
        .commit(&mut winner)
        .await
        .expect("winner commit should succeed");

    let message_id = unique_id("rollback-outbox-message");
    let err = repo
        .clone()
        .aggregate::<Seat>()
        .outbox(outbox_message(&message_id, "seat.reserved"))
        .commit(&mut stale)
        .await
        .expect_err("stale aggregate should reject the batch");

    assert!(matches!(err, RepositoryError::ConcurrentWrite { .. }));
    assert!(find_outbox_by_id(&outbox, &message_id).await.is_none());
}

pub async fn worker_claim_complete_and_retry_lifecycle<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let complete_message_id = unique_id("complete-outbox");
    commit_outbox_for_seat(
        &repo,
        unique_id("complete-seat"),
        &complete_message_id,
        "seat.added",
    )
    .await;

    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-a", 1, Duration::from_secs(60)),
    )
    .await;
    assert_eq!(claimed.id(), complete_message_id);

    let wrong_claim = OutboxClaimRef {
        message_id: claimed.id().to_string(),
        worker_id: "worker-b".into(),
        leased_until: claimed.leased_until.expect("claim should have lease"),
        attempt: claimed.attempts,
    };
    let stale_err = outbox
        .complete(&wrong_claim)
        .await
        .expect_err("wrong worker should not complete a claim");
    assert!(matches!(stale_err, RepositoryError::InvalidState { .. }));

    let claim = OutboxClaimRef::from_message(&claimed).expect("claim should be valid");
    outbox
        .complete(&claim)
        .await
        .expect("owning worker should complete the claim");
    assert!(find_outbox_by_id(&outbox, &complete_message_id)
        .await
        .is_none());

    let retry_message_id = unique_id("retry-outbox");
    commit_outbox_for_seat(
        &repo,
        unique_id("retry-seat"),
        &retry_message_id,
        "seat.added",
    )
    .await;

    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-r", 1, Duration::from_secs(60)),
    )
    .await;
    let claim = OutboxClaimRef::from_message(&claimed).expect("claim should be valid");
    let action = outbox
        .record_failure(&claim, "first failure", false, 2)
        .await
        .expect("first failure should be recorded");
    assert_eq!(action, OutboxPublishFailureAction::Released);

    let released = find_outbox_by_id(&outbox, &retry_message_id)
        .await
        .expect("released message should exist");
    assert_eq!(released.status, OutboxMessageStatus::Pending);
    assert_eq!(released.attempts, 1);
    assert_eq!(released.last_error.as_deref(), Some("first failure"));

    // The released row waits out its backoff before it is claimable.
    tokio::time::sleep(OUTBOX_RETRY.delay(1) + Duration::from_millis(30)).await;
    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-r", 1, Duration::from_secs(60)),
    )
    .await;
    let stale_err = outbox
        .complete(&claim)
        .await
        .expect_err("stale attempt should not complete a later claim");
    assert!(matches!(stale_err, RepositoryError::InvalidState { .. }));
    let claim = OutboxClaimRef::from_message(&claimed).expect("claim should be valid");
    let action = outbox
        .record_failure(&claim, "second failure", false, 2)
        .await
        .expect("second failure should be recorded");
    assert_eq!(action, OutboxPublishFailureAction::Failed);

    let failed = find_outbox_by_id(&outbox, &retry_message_id)
        .await
        .expect("failed message should exist");
    assert_eq!(failed.status, OutboxMessageStatus::Failed);
    assert_eq!(failed.attempts, 2);
    assert_eq!(failed.last_error.as_deref(), Some("second failure"));
}

pub async fn worker_claim_by_ids_claims_only_requested<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let wanted_id = unique_id("wanted-outbox");
    let other_id = unique_id("other-outbox");
    for (message_id, seat_id) in [(&wanted_id, "wanted-seat"), (&other_id, "other-seat")] {
        commit_outbox_for_seat(&repo, unique_id(seat_id), message_id, "seat.added").await;
    }

    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids(
            "immediate-worker",
            vec![wanted_id.clone()],
            Duration::from_secs(60),
        ),
    )
    .await;
    assert_eq!(claimed.id(), wanted_id);

    let other = find_outbox_by_id(&outbox, &other_id)
        .await
        .expect("other message should exist");
    assert_eq!(other.status, OutboxMessageStatus::Pending);

    let empty = outbox
        .claim(ClaimOutboxMessages::for_ids(
            "immediate-worker",
            vec![unique_id("never-stored")],
            Duration::from_secs(60),
        ))
        .await
        .expect("claiming a missing id should not error");
    assert!(empty.is_empty());

    let leased = outbox
        .claim(ClaimOutboxMessages::for_ids(
            "worker-b",
            vec![wanted_id.clone()],
            Duration::from_secs(60),
        ))
        .await
        .expect("claiming a live-leased id should not error");
    assert!(
        leased.is_empty(),
        "by-id claim must not steal a row already leased by another worker"
    );
    let still_owned = find_outbox_by_id(&outbox, &wanted_id)
        .await
        .expect("leased message should exist");
    assert_eq!(still_owned.status, OutboxMessageStatus::InFlight);
    assert_eq!(still_owned.worker_id.as_deref(), Some("immediate-worker"));
}

pub async fn worker_completes_claims_in_one_batch<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let message_ids: Vec<String> = (0..3)
        .map(|index| unique_id(&format!("batch-complete-{index}")))
        .collect();
    for (index, message_id) in message_ids.iter().enumerate() {
        commit_outbox_for_seat(
            &repo,
            unique_id(&format!("batch-complete-seat-{index}")),
            message_id,
            "seat.added",
        )
        .await;
    }

    let claimed = outbox
        .claim(ClaimOutboxMessages::for_ids(
            "batch-worker",
            message_ids.clone(),
            Duration::from_secs(60),
        ))
        .await
        .expect("claiming the staged rows should succeed");
    assert_eq!(claimed.len(), message_ids.len());
    let claims = claimed
        .iter()
        .map(OutboxClaimRef::from_message)
        .collect::<Result<Vec<_>, _>>()
        .expect("claims should be valid");

    outbox
        .complete_many(&claims)
        .await
        .expect("batched complete should settle every active claim");
    for message_id in &message_ids {
        assert!(find_outbox_by_id(&outbox, message_id).await.is_none());
    }

    // Re-settling deleted delivery rows is NotFound, as with serial completion.
    let stale_err = outbox
        .complete_many(&claims)
        .await
        .expect_err("stale batch should not complete again");
    assert!(matches!(stale_err, RepositoryError::NotFound { .. }));

    // An empty batch is a no-op, not an error.
    outbox
        .complete_many(&[])
        .await
        .expect("empty batch should be a no-op");
}

pub async fn expired_outbox_lease_is_reclaimed_by_second_worker<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let message_id = unique_id("crash-lease-outbox");
    commit_outbox_for_seat(
        &repo,
        unique_id("crash-lease-seat"),
        &message_id,
        "seat.added",
    )
    .await;

    let lease = Duration::from_secs(1);
    let claimed_a = claim_one(&outbox, ClaimOutboxMessages::new("worker-a", 1, lease)).await;
    assert_eq!(claimed_a.id(), message_id);
    let stale_claim_a = OutboxClaimRef::from_message(&claimed_a).expect("A's claim is valid");

    let live = outbox
        .claim(ClaimOutboxMessages::new("worker-b", 1, lease))
        .await
        .expect("worker B poll should not error while the lease is live");
    assert!(
        live.is_empty(),
        "an unexpired lease must not be reclaimable by another worker"
    );

    tokio::time::sleep(Duration::from_millis(1_200)).await;

    let claimed_b = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-b", 1, Duration::from_secs(60)),
    )
    .await;
    assert_eq!(claimed_b.id(), message_id);
    assert_eq!(claimed_b.worker_id.as_deref(), Some("worker-b"));
    assert!(
        claimed_b.attempts > claimed_a.attempts,
        "reclaim increments the attempt counter (fences A's stale claim)"
    );
    let claim_b = OutboxClaimRef::from_message(&claimed_b).expect("B's claim is valid");

    let late_complete = outbox
        .complete(&stale_claim_a)
        .await
        .expect_err("A's late complete must be fenced");
    assert!(
        matches!(late_complete, RepositoryError::InvalidState { .. }),
        "stale-worker complete should be InvalidState, got {late_complete:?}"
    );
    let late_release = outbox
        .release(&stale_claim_a, "A woke up late", Duration::ZERO)
        .await
        .expect_err("A's late release must be fenced");
    assert!(
        matches!(late_release, RepositoryError::InvalidState { .. }),
        "stale-worker release should be InvalidState, got {late_release:?}"
    );

    outbox
        .complete(&claim_b)
        .await
        .expect("the reclaiming worker should complete the row");
    assert!(find_outbox_by_id(&outbox, &message_id).await.is_none());
}

pub async fn publish_failure_after_commit_retains_outbox_row_until_delivered<R, S>(
    repo: R,
    outbox: S,
) where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync + Clone,
{
    let message_id = unique_id("publish-retry-outbox");
    commit_outbox_for_seat(
        &repo,
        unique_id("publish-retry-seat"),
        &message_id,
        "seat.added",
    )
    .await;

    let dispatcher = OutboxDispatcher::new(
        outbox.clone(),
        FlakyPublisher::new(2),
        "immediate:publish-retry",
        Duration::from_secs(60),
        10,
    );
    let ids = [message_id.clone()];

    let pass1 = dispatcher
        .dispatch_ids(&ids)
        .await
        .expect("dispatch pass should not surface a transport error");
    assert_eq!(pass1.published, 0);
    assert_eq!(pass1.released, 1);
    assert_eq!(pass1.failed, 0);
    let after_1 = find_outbox_by_id(&outbox, &message_id)
        .await
        .expect("row survives the first failure");
    assert_eq!(
        after_1.status,
        OutboxMessageStatus::Pending,
        "a failed publish releases the row back to Pending (still owed)"
    );
    assert_eq!(after_1.attempts, 1);

    tokio::time::sleep(OUTBOX_RETRY.delay(1) + Duration::from_millis(30)).await;
    let pass2 = dispatcher.dispatch_ids(&ids).await.expect("second pass");
    assert_eq!(pass2.published, 0);
    assert_eq!(pass2.released, 1);
    let after_2 = find_outbox_by_id(&outbox, &message_id)
        .await
        .expect("row survives the second failure");
    assert_eq!(after_2.status, OutboxMessageStatus::Pending);
    assert_eq!(after_2.attempts, 2);

    tokio::time::sleep(OUTBOX_RETRY.delay(2) + Duration::from_millis(30)).await;
    let pass3 = dispatcher.dispatch_ids(&ids).await.expect("third pass");
    assert_eq!(pass3.published, 1);
    assert_eq!(pass3.released, 0);
    assert_eq!(pass3.failed, 0);
    assert!(find_outbox_by_id(&outbox, &message_id).await.is_none());

    assert_eq!(
        dispatcher.publisher().attempts(),
        3,
        "publisher was invoked once per pass (two failures + one success)"
    );
    assert_eq!(
        dispatcher.publisher().delivered(),
        vec![message_id],
        "the message was delivered exactly once, only on the successful pass"
    );
}

/// A publisher that is down: every publish fails as retryable.
struct DownPublisher;

impl MessagePublisher for DownPublisher {
    async fn publish(&self, _message: Message) -> Result<(), TransportError> {
        Err(TransportError::retryable("broker unreachable"))
    }
}

/// With the broker down, a backlog stays pending however often it is tried,
/// and each failure pushes the next attempt further out.
///
/// Every store claims and releases against the wall clock, recording the next
/// attempt as release time plus `OUTBOX_RETRY.delay(attempts)`. The test
/// checks that recorded instant against timestamps taken around each pass and
/// waits for it, so no assertion depends on how long a pass takes.
pub async fn broker_outage_keeps_the_backlog_pending_with_growing_delay<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync + Clone,
{
    let mut ids = Vec::new();
    for _ in 0..4 {
        let id = unique_id("outage-outbox");
        commit_outbox_for_seat(&repo, unique_id("outage-seat"), &id, "seat.added").await;
        ids.push(id);
    }
    // A ceiling of one: before this change the first failure was terminal.
    let dispatcher = OutboxDispatcher::new(
        outbox.clone(),
        DownPublisher,
        "immediate:outage",
        Duration::from_secs(60),
        1,
    );

    let before = SystemTime::now();
    let first = dispatcher.dispatch_ids(&ids).await.expect("first pass");
    let after = SystemTime::now();
    assert_eq!((first.released, first.failed), (4, 0));
    let first_retry = next_attempts(&outbox, &ids, 1, before, after).await;

    // Released rows are not claimable before their next attempt, so a pass
    // right away does not spin on them: it may claim only rows that were
    // already due when it returned (none, unless the pass itself was slow).
    let at_once = dispatcher.dispatch_ids(&ids).await.expect("immediate pass");
    let probed_by = SystemTime::now();
    let due = first_retry.iter().filter(|at| **at <= probed_by).count();
    assert!(
        at_once.claimed <= due,
        "claimed {} rows before their next attempt ({due} were due)",
        at_once.claimed
    );
    assert_eq!(at_once.released, at_once.claimed);

    // The rows the immediate pass left alone (all of them, unless it was
    // slow) are tried again once their next attempt has passed, and released
    // with the next, longer delay.
    let mut untouched = Vec::new();
    for (id, at) in ids.iter().zip(&first_retry) {
        let row = find_outbox_by_id(&outbox, id)
            .await
            .expect("the row is still owed");
        if row.attempts == 1 {
            untouched.push((id.clone(), *at));
        }
    }
    assert_eq!(untouched.len(), ids.len() - at_once.claimed);
    let retry_ids: Vec<String> = untouched.iter().map(|(id, _)| id.clone()).collect();
    sleep_until(
        untouched
            .iter()
            .map(|(_, at)| *at)
            .max()
            .unwrap_or(probed_by),
    )
    .await;
    let before = SystemTime::now();
    let second = dispatcher
        .dispatch_ids(&retry_ids)
        .await
        .expect("second pass");
    let after = SystemTime::now();
    assert_eq!((second.released, second.failed), (retry_ids.len(), 0));
    let second_retry = next_attempts(&outbox, &retry_ids, 2, before, after).await;
    assert!(OUTBOX_RETRY.delay(2) > OUTBOX_RETRY.delay(1));
    for ((_, first), second) in untouched.iter().zip(&second_retry) {
        assert!(
            *second >= *first + OUTBOX_RETRY.delay(2),
            "the delay grows with each failure"
        );
    }
}

/// The recorded next attempt of each row, checked to be its release time
/// (between `before` and `after`) plus the backoff for `attempts`.
async fn next_attempts<S: OutboxStore>(
    outbox: &S,
    ids: &[String],
    attempts: u32,
    before: SystemTime,
    after: SystemTime,
) -> Vec<SystemTime> {
    let mut next = Vec::new();
    for id in ids {
        let row = find_outbox_by_id(outbox, id)
            .await
            .expect("the row is still owed");
        assert_eq!(row.status, OutboxMessageStatus::Pending);
        assert_eq!(row.attempts, attempts);
        let at = row
            .available_at()
            .expect("a released row records its next attempt");
        assert_retry_between(at, attempts, before, after);
        next.push(at);
    }
    next
}

fn assert_retry_between(at: SystemTime, attempts: u32, before: SystemTime, after: SystemTime) {
    // Stores keep timestamps to the microsecond (Postgres) or as a float
    // (SQLite): allow a millisecond of rounding either way.
    let slack = Duration::from_millis(1);
    let delay = OUTBOX_RETRY.delay(attempts);
    assert!(
        at + slack >= before + delay && at <= after + delay + slack,
        "next attempt {at:?} is not release time + {delay:?} (released between {before:?} and {after:?})"
    );
}

/// Sleep until the wall clock (what every store claims against) passes `at`.
async fn sleep_until(at: SystemTime) {
    let remaining = at.duration_since(SystemTime::now()).unwrap_or_default();
    tokio::time::sleep(remaining + Duration::from_millis(5)).await;
}

/// A failed row goes back in the queue with a fresh attempt count, and only
/// a failed row can be requeued.
pub async fn failed_row_is_requeued_and_delivered<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync + Clone,
{
    let id = unique_id("requeue-outbox");
    commit_outbox_for_seat(&repo, unique_id("requeue-seat"), &id, "seat.added").await;

    let pending = outbox
        .requeue_failed(&id)
        .await
        .expect_err("a pending row is not requeued");
    assert!(matches!(pending, RepositoryError::InvalidState { .. }));
    let missing = outbox
        .requeue_failed("no-such-outbox-row")
        .await
        .expect_err("a missing row is reported");
    assert!(matches!(missing, RepositoryError::NotFound { .. }));

    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids("worker-q", vec![id.clone()], Duration::from_secs(60)),
    )
    .await;
    let claim = OutboxClaimRef::from_message(&claimed).expect("claim");
    let action = outbox
        .record_failure(&claim, "rejected by the broker", false, 1)
        .await
        .expect("record failure");
    assert_eq!(action, OutboxPublishFailureAction::Failed);

    outbox.requeue_failed(&id).await.expect("requeue");
    let row = find_outbox_by_id(&outbox, &id).await.expect("row exists");
    assert_eq!(row.status, OutboxMessageStatus::Pending);
    assert_eq!(row.attempts, 0);

    let dispatcher = OutboxDispatcher::new(
        outbox.clone(),
        FlakyPublisher::new(0),
        "immediate:requeue",
        Duration::from_secs(60),
        1,
    );
    let pass = dispatcher
        .dispatch_ids(std::slice::from_ref(&id))
        .await
        .expect("dispatch");
    assert_eq!(pass.published, 1);
    assert!(find_outbox_by_id(&outbox, &id).await.is_none());
}

/// A stream's rows reach the bus in its order across passes: a row released
/// for a retry holds the rows behind it against an after-commit hint and a
/// poll, and the pass after its backoff publishes it, then them. Rows of
/// other streams are not held.
///
/// The backoff is short (250 ms) and a slow run may outlast it between
/// passes, so each pass is checked for what holds either way: the stream is
/// never published out of its order, and the other stream is never held.
pub async fn a_released_row_holds_its_stream_across_passes<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync + Clone,
{
    let stream = unique_id("released-stream");
    let rows = commit_stream_rows(&repo, &stream, &[(1, 0), (2, 0)]).await;
    let other = unique_id("released-other");
    commit_outbox_for_seat(&repo, unique_id("released-seat"), &other, "seat.added").await;
    let dispatcher = OutboxDispatcher::new(
        outbox.clone(),
        FlakyPublisher::new(1),
        "immediate:released-stream",
        Duration::from_secs(60),
        10,
    );

    let first = dispatcher
        .dispatch_ids(&rows[..1])
        .await
        .expect("first pass");
    assert_eq!((first.claimed, first.released), (1, 1));
    // The after-commit hint of the next row claims nothing while it waits.
    let hinted = dispatcher.dispatch_ids(&rows[1..]).await.expect("hint");
    assert_eq!(
        hinted.claimed, 0,
        "a hint must not overtake the released row"
    );
    dispatcher.dispatch_batch(10).await.expect("poll");
    let delivered = dispatcher.publisher().delivered();
    assert!(
        delivered.contains(&other),
        "the other stream is not held: {delivered:?}"
    );
    assert_stream_order(&delivered, &rows);

    tokio::time::sleep(OUTBOX_RETRY.delay(1) + Duration::from_millis(30)).await;
    dispatcher.dispatch_batch(10).await.expect("retry pass");
    let delivered = dispatcher.publisher().delivered();
    assert_eq!(delivered.len(), 3, "{delivered:?}");
    assert_stream_order(&delivered, &rows);
}

/// `rows` appear in `delivered` in their order, each after the one before
/// it, and none before an earlier one is delivered.
fn assert_stream_order(delivered: &[String], rows: &[String]) {
    let positions: Vec<Option<usize>> = rows
        .iter()
        .map(|row| delivered.iter().position(|id| id == row))
        .collect();
    let published = positions.iter().take_while(|at| at.is_some()).count();
    assert!(
        positions[published..].iter().all(Option::is_none)
            && positions[..published]
                .windows(2)
                .all(|pair| pair[0] < pair[1]),
        "the stream {rows:?} was delivered out of order: {delivered:?}"
    );
}

/// More rows of a stream than one claim takes: the rows past the limit are
/// not claimable while the claimed one waits out a retry, and a claim takes a
/// stream in its order, publication ordinals included, whatever order the
/// rows were enqueued in.
pub async fn rows_past_the_claim_limit_wait_for_their_stream<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let stream = unique_id("limit-stream");
    let rows = commit_stream_rows(&repo, &stream, &[(1, 0), (2, 0), (3, 0)]).await;
    let head = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-l", 1, Duration::from_secs(60)),
    )
    .await;
    assert_eq!(head.id(), rows[0]);
    // Released with a backoff no run outlasts, so the check below is not a
    // race against it.
    outbox
        .release(
            &OutboxClaimRef::from_message(&head).expect("claim"),
            "broker hiccup",
            Duration::from_secs(600),
        )
        .await
        .expect("release");
    for batch_size in [1, 10] {
        let claimed = outbox
            .claim(ClaimOutboxMessages::new(
                "worker-l",
                batch_size,
                Duration::from_secs(60),
            ))
            .await
            .expect("claim");
        assert!(
            claimed.is_empty(),
            "rows behind a released row are not claimable: {:?}",
            claimed.iter().map(OutboxMessage::id).collect::<Vec<_>>()
        );
    }

    let stream = unique_id("unordered-stream");
    // Enqueued out of order: the claim orders by stream version.
    let rows = commit_stream_rows(&repo, &stream, &[(2, 1), (1, 0), (2, 0)]).await;
    let in_order = [rows[1].clone(), rows[2].clone(), rows[0].clone()];
    let claimed = outbox
        .claim(ClaimOutboxMessages::new(
            "worker-l",
            10,
            Duration::from_secs(60),
        ))
        .await
        .expect("claim");
    let ids: Vec<&str> = claimed.iter().map(OutboxMessage::id).collect();
    assert_eq!(ids, in_order.iter().map(String::as_str).collect::<Vec<_>>());
}

/// A worker that dies holding a stream's row holds the stream until its lease
/// runs out; then another worker takes the row and the rows behind it, in
/// order. A failed row holds its stream until it is requeued.
///
/// The held stream keeps a long lease, so the check that nothing behind it
/// is claimable cannot outlast the lease on a slow run; the lapse is shown
/// on a second stream, whose short lease is only waited out.
pub async fn a_held_or_failed_row_holds_its_stream<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let held_stream = unique_id("still-held-stream");
    let held = commit_stream_rows(&repo, &held_stream, &[(1, 0), (2, 0)]).await;
    let dead = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids("worker-dead", held[..1].to_vec(), Duration::from_secs(600)),
    )
    .await;
    assert_eq!(dead.id(), held[0]);
    for request in [
        ClaimOutboxMessages::for_ids("worker-b", held[1..].to_vec(), Duration::from_secs(60)),
        ClaimOutboxMessages::new("worker-b", 10, Duration::from_secs(60)),
    ] {
        let claimed = outbox.claim(request).await.expect("claim");
        assert!(
            claimed.is_empty(),
            "rows behind a held row are not claimable: {:?}",
            claimed.iter().map(OutboxMessage::id).collect::<Vec<_>>()
        );
    }

    let stream = unique_id("held-stream");
    let rows = commit_stream_rows(&repo, &stream, &[(1, 0), (2, 0), (3, 0)]).await;
    let lease = Duration::from_secs(1);
    let dead = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids("worker-dead", rows[..1].to_vec(), lease),
    )
    .await;
    assert_eq!(dead.id(), rows[0]);
    tokio::time::sleep(lease + Duration::from_millis(200)).await;
    let claimed = outbox
        .claim(ClaimOutboxMessages::new(
            "worker-b",
            2,
            Duration::from_secs(60),
        ))
        .await
        .expect("claim after the lease");
    let ids: Vec<&str> = claimed.iter().map(OutboxMessage::id).collect();
    assert_eq!(ids, [rows[0].as_str(), rows[1].as_str()]);

    // The head fails for good; the row behind it is released.
    let head = OutboxClaimRef::from_message(&claimed[0]).expect("claim");
    let action = outbox
        .record_failure(&head, "rejected by the broker", false, 1)
        .await
        .expect("record failure");
    assert_eq!(action, OutboxPublishFailureAction::Failed);
    let next = OutboxClaimRef::from_message(&claimed[1]).expect("claim");
    outbox
        .release(&next, "held back", Duration::ZERO)
        .await
        .expect("release");
    let held = outbox
        .claim(ClaimOutboxMessages::new(
            "worker-b",
            10,
            Duration::from_secs(60),
        ))
        .await
        .expect("claim");
    assert!(held.is_empty(), "a failed row holds its stream");

    outbox.requeue_failed(&rows[0]).await.expect("requeue");
    let claimed = outbox
        .claim(ClaimOutboxMessages::new(
            "worker-b",
            10,
            Duration::from_secs(60),
        ))
        .await
        .expect("claim after the requeue");
    let ids: Vec<&str> = claimed.iter().map(OutboxMessage::id).collect();
    assert_eq!(ids, rows.iter().map(String::as_str).collect::<Vec<_>>());
}

/// A failed row that will never publish is discarded: recorded as a
/// discarded dead letter naming the stream it held, and removed, so the
/// stream's later rows are claimed. Only a failed row is discarded.
pub async fn a_discarded_failed_row_is_recorded_and_frees_its_stream<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + DeadLetterStore + Send + Sync,
{
    let stream = unique_id("discard-stream");
    let rows = commit_stream_rows(&repo, &stream, &[(1, 0), (2, 0)]).await;
    let head = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids("worker-d", rows[..1].to_vec(), Duration::from_secs(60)),
    )
    .await;
    let claim = OutboxClaimRef::from_message(&head).expect("claim");
    let action = outbox
        .record_failure(&claim, "message too large", false, 1)
        .await
        .expect("record failure");
    assert_eq!(action, OutboxPublishFailureAction::Failed);

    let pending = outbox
        .discard_failed(&rows[1])
        .await
        .expect_err("a pending row is not discarded");
    assert!(
        matches!(pending, RepositoryError::InvalidState { .. }),
        "{pending:?}"
    );
    let missing = outbox
        .discard_failed("no-such-outbox-row")
        .await
        .expect_err("a missing row is reported");
    assert!(
        matches!(missing, RepositoryError::NotFound { .. }),
        "{missing:?}"
    );

    let id = outbox.discard_failed(&rows[0]).await.expect("discard");
    assert_eq!(id, format!("outbox-discard:{}", rows[0]));
    assert!(find_outbox_by_id(&outbox, &rows[0]).await.is_none());
    let record = outbox
        .dead_letter(&id)
        .await
        .expect("read the dead letter")
        .expect("the discarded row is a dead letter");
    assert_eq!(record.status, DeadLetterStatus::Discarded);
    assert_eq!(record.dead_letter.consumer, "outbox");
    assert_eq!(record.dead_letter.message.id(), Some(rows[0].as_str()));
    assert!(
        record.dead_letter.reason.contains("message too large")
            && record.dead_letter.reason.contains(&format!(
                "it held stream conformance.stream/{stream} from 1.0"
            )),
        "{}",
        record.dead_letter.reason
    );

    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-d", 10, Duration::from_secs(60)),
    )
    .await;
    assert_eq!(claimed.id(), rows[1], "the stream goes on without the row");
    let again = outbox
        .discard_failed(&rows[0])
        .await
        .expect_err("a discarded row is gone");
    assert!(
        matches!(again, RepositoryError::NotFound { .. }),
        "{again:?}"
    );
}

/// A stream is the rows of one source with one destination. A worker of
/// one destination is never held by a row bound for another, and a send
/// that fails for good holds only the later rows to its own queue: the
/// source's events and its sends elsewhere go on.
pub async fn a_send_holds_only_rows_to_its_own_destination<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let stream = unique_id("destination-stream");
    let (x, y) = (unique_id("queue-x"), unique_id("queue-y"));
    let send_x = commit_stream_row(&repo, &stream, Some(1), 0, Some(&x)).await;
    let event = commit_stream_row(&repo, &stream, Some(2), 0, None).await;
    let send_y = commit_stream_row(&repo, &stream, Some(3), 0, Some(&y)).await;
    let later_x = commit_stream_row(&repo, &stream, Some(4), 0, Some(&x)).await;

    // A worker of queue y, with the earlier send to x pending.
    let claimed = outbox
        .claim(ClaimOutboxMessages::new("worker-y", 10, Duration::from_secs(60)).to_destination(&y))
        .await
        .expect("claim for queue y");
    let ids: Vec<&str> = claimed.iter().map(OutboxMessage::id).collect();
    assert_eq!(ids, [send_y.as_str()], "a row to x holds no row to y");
    outbox
        .complete(&OutboxClaimRef::from_message(&claimed[0]).expect("claim"))
        .await
        .expect("complete");

    // The send to x fails for good.
    let head = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids("worker-x", vec![send_x.clone()], Duration::from_secs(60)),
    )
    .await;
    let action = outbox
        .record_failure(
            &OutboxClaimRef::from_message(&head).expect("claim"),
            "no such queue",
            false,
            1,
        )
        .await
        .expect("record failure");
    assert_eq!(action, OutboxPublishFailureAction::Failed);
    let claimed = outbox
        .claim(ClaimOutboxMessages::new(
            "worker",
            10,
            Duration::from_secs(60),
        ))
        .await
        .expect("claim");
    let ids: Vec<&str> = claimed.iter().map(OutboxMessage::id).collect();
    assert_eq!(
        ids,
        [event.as_str()],
        "the failed send holds the later send to x ({later_x}), not the event"
    );
}

/// A row handed back behind a head that is retrying was never offered to
/// the bus, so it is not an attempt: when the head publishes, the row behind
/// it goes out on its first attempt.
pub async fn a_row_behind_a_retrying_head_is_not_attempted<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync + Clone,
{
    let stream = unique_id("attempts-stream");
    let rows = commit_stream_rows(&repo, &stream, &[(1, 0), (2, 0)]).await;
    let dispatcher = OutboxDispatcher::new(
        outbox.clone(),
        FlakyPublisher::new(2),
        "immediate:attempts-stream",
        Duration::from_secs(60),
        10,
    );
    for attempt in 1..=2 {
        let pass = dispatcher.dispatch_batch(10).await.expect("failing pass");
        assert_eq!(
            (pass.claimed, pass.released, pass.published),
            (2, 2, 0),
            "pass {attempt}"
        );
        let head = find_outbox_by_id(&outbox, &rows[0]).await.expect("head");
        let behind = find_outbox_by_id(&outbox, &rows[1])
            .await
            .expect("row behind");
        assert_eq!((head.attempts, behind.attempts), (attempt, 0));
        tokio::time::sleep(OUTBOX_RETRY.delay(attempt) + Duration::from_millis(30)).await;
    }
    let pass = dispatcher
        .dispatch_batch(10)
        .await
        .expect("publishing pass");
    assert_eq!(pass.published, 2);
    assert_eq!(dispatcher.publisher().delivered(), rows);
}

/// A row with no source sequence is in no stream, as in the SQL stores: it
/// neither holds nor waits for the rows of its source.
pub async fn a_row_without_a_source_sequence_is_in_no_stream<R, S>(repo: R, outbox: S)
where
    R: GetStream + TransactionalCommit + Clone + Send + Sync + 'static,
    S: OutboxStore + Send + Sync,
{
    let stream = unique_id("unsequenced-stream");
    let unsequenced = commit_stream_row(&repo, &stream, None, 0, None).await;
    let first = commit_stream_row(&repo, &stream, Some(1), 0, None).await;
    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::for_ids("worker-u", vec![first.clone()], Duration::from_secs(60)),
    )
    .await;
    assert_eq!(claimed.id(), first, "an unsequenced row holds nothing");
    let claimed = claim_one(
        &outbox,
        ClaimOutboxMessages::new("worker-u", 10, Duration::from_secs(60)),
    )
    .await;
    assert_eq!(
        claimed.id(),
        unsequenced,
        "an unsequenced row waits for nothing"
    );
    assert_eq!(claimed.source_stream(), None);
}

/// Commits one outbox row of stream `conformance.stream/{stream}` per
/// `(sequence, ordinal)`, each in its own commit, in the given order, and
/// returns their ids.
async fn commit_stream_rows<R>(repo: &R, stream: &str, versions: &[(u64, u32)]) -> Vec<String>
where
    R: TransactionalCommit + Clone + Send + Sync + 'static,
{
    let mut ids = Vec::new();
    for (sequence, ordinal) in versions {
        ids.push(commit_stream_row(repo, stream, Some(*sequence), *ordinal, None).await);
    }
    ids
}

/// Commits one outbox row of source `conformance.stream/{stream}` at
/// `sequence` and `ordinal`, bound for `destination`, and returns its id.
async fn commit_stream_row<R>(
    repo: &R,
    stream: &str,
    sequence: Option<u64>,
    ordinal: u32,
    destination: Option<&str>,
) -> String
where
    R: TransactionalCommit + Clone + Send + Sync + 'static,
{
    let place = sequence.map_or_else(|| "none".to_string(), |sequence| sequence.to_string());
    let id = unique_id(&format!("{stream}-{place}-{ordinal}"));
    let mut message = outbox_message(&id, "stream.changed");
    message.source_aggregate_type = Some("conformance.stream".into());
    message.source_aggregate_id = Some(stream.into());
    message.source_sequence = sequence;
    message.source_ordinal = ordinal;
    message.destination = destination.map(str::to_string);
    let mut seat = added_seat(&unique_id("stream-seat"));
    repo.clone()
        .aggregate::<Seat>()
        .outbox(message)
        .commit(&mut seat)
        .await
        .expect("a stream row should commit");
    id
}

async fn commit_outbox_for_seat<R>(repo: &R, seat_id: String, message_id: &str, event_type: &str)
where
    R: TransactionalCommit + Clone + Send + Sync + 'static,
{
    let mut seat = added_seat(&seat_id);
    repo.clone()
        .aggregate::<Seat>()
        .outbox(outbox_message(message_id, event_type))
        .commit(&mut seat)
        .await
        .expect("aggregate and outbox should commit atomically");
}

fn outbox_message(id: &str, event_type: &str) -> OutboxMessage {
    OutboxMessage::create(id, event_type, b"{}".to_vec()).expect("outbox message should be valid")
}

async fn claim_one<S>(outbox: &S, request: ClaimOutboxMessages) -> OutboxMessage
where
    S: OutboxStore + Send + Sync,
{
    let claimed = outbox.claim(request).await.expect("claim should succeed");
    assert_eq!(claimed.len(), 1);
    claimed.into_iter().next().expect("one claimed message")
}

fn added_seat(id: &str) -> Seat {
    let mut seat = Seat::default();
    seat.add(id.to_string(), "floor".to_string())
        .expect("seat should be valid");
    seat
}
