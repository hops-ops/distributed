//! Dead letters kept as records in the service database, and redriven by the
//! consumer that gave up on them.
//!
//! A consumer that gives up on a message publishes it as a
//! [`DEAD_LETTER_EVENT`] ([`PublishDeadLetters`](crate::bus::PublishDeadLetters)).
//! [`Service::run`](crate::microsvc::Service::run) consumes that event with an
//! ordinary event handler that writes one row per death to the
//! `dead_letters` table of its event store, through [`DeadLetterStore`].
//!
//! Recording is idempotent: the row's key is the dead-letter event's id,
//! [`DeadLetter::id`] for a message with an id, so a dead letter delivered
//! twice is one row, and a message that dies twice on the bus (at two times)
//! is two.
//!
//! # Redrive
//!
//! A dead letter is the record that one consumer gave up on one message. A
//! redrive is that consumer trying that message again; nothing goes back on
//! the bus (which would drop the repeated id, and hand the message to every
//! other subscriber again). An operator only changes the row
//! ([`request_redrive`](DeadLetterStore::request_redrive)); the running
//! service that owns the consumer claims it, dispatches the stored message,
//! unchanged and with its original id, to that consumer in-process, and
//! settles the row:
//!
//! ```text
//! dead ──request──▶ redrive_requested ──claim──▶ redriving ──handled──▶ redriven
//!  ▲                      │                         │  ▲
//!  │                      │                         │  └─ an expired claim is
//!  └──────────── failed again (new reason, ◀────────┘     taken by another replica
//!                attempts + 1)
//! dead | redrive_requested | redriving with an expired claim ──discard──▶ discarded
//! redriven | discarded ──prune──▶ deleted
//! ```
//!
//! Every transition is a conditional update, so requesting twice, or two
//! replicas claiming, gives one dispatch at a time. A replica claims one row
//! at a time for a lease longer than the time it gives the dispatch, so a
//! claim it still acts on cannot have expired. A projector's dead letter
//! is never redriven: its consumer is an ordered route, which a repair
//! restarts ([`Service::repair_projection`](crate::microsvc::Service::repair_projection)).
//!
//! A row's [`reason`](DeadLetter::reason) is the failure's own text and can
//! carry payload or tenant data. It is shown to an operator and logged, never
//! used in a metric.

use std::future::Future;
use std::time::{Duration, SystemTime};

use crate::bus::TransportErrorKind;
pub use crate::bus::{DeadLetter, DEAD_LETTER_EVENT};
use crate::repository::RepositoryError;

/// Where a recorded dead letter stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeadLetterStatus {
    /// Its consumer gave up on it; nobody has acted on it since, or its last
    /// redrive failed too.
    Dead,
    /// An operator asked for a redrive; the consumer's service has not
    /// claimed it yet.
    RedriveRequested,
    /// A replica of the consumer's service is dispatching it.
    Redriving,
    /// A redrive dispatched it and the consumer handled it. Terminal.
    Redriven,
    /// An operator decided it needs nothing more. Terminal.
    Discarded,
}

impl DeadLetterStatus {
    /// Every status, in lifecycle order.
    pub const ALL: [Self; 5] = [
        Self::Dead,
        Self::RedriveRequested,
        Self::Redriving,
        Self::Redriven,
        Self::Discarded,
    ];

    /// The stored token.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dead => "dead",
            Self::RedriveRequested => "redrive_requested",
            Self::Redriving => "redriving",
            Self::Redriven => "redriven",
            Self::Discarded => "discarded",
        }
    }
}

impl std::str::FromStr for DeadLetterStatus {
    type Err = RepositoryError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| {
                RepositoryError::Model(format!("dead letter status `{value}` is invalid"))
            })
    }
}

impl std::fmt::Display for DeadLetterStatus {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One recorded dead letter and what was done about it.
#[derive(Clone, Debug)]
pub struct DeadLetterRecord {
    /// [`DeadLetter::id`] of the recorded dead letter.
    pub id: String,
    /// The dead letter: the message unchanged, the consumer and subscriber,
    /// and its latest failure (a failed redrive replaces the reason, error
    /// kind and time, and adds an attempt).
    pub dead_letter: DeadLetter,
    /// Where it stands.
    pub status: DeadLetterStatus,
    /// When the row was written.
    pub recorded_at: SystemTime,
    /// When a redrive was last requested.
    pub redrive_requested_at: Option<SystemTime>,
    /// How many redrives were dispatched.
    pub redrives: u32,
    /// When a redrive handled it.
    pub redriven_at: Option<SystemTime>,
    /// When it was discarded.
    pub discarded_at: Option<SystemTime>,
}

/// What [`request_redrive`](DeadLetterStore::request_redrive) did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RedriveRequest {
    /// The row is now [`RedriveRequested`](DeadLetterStatus::RedriveRequested).
    Requested,
    /// A redrive was already requested or running; nothing changed.
    AlreadyRequested,
}

/// How a claimed redrive ended.
#[derive(Clone, Debug)]
pub enum RedriveOutcome {
    /// The consumer handled the message.
    Handled,
    /// The consumer failed again.
    Failed {
        /// The failure's text.
        reason: String,
        /// Whether it was retryable or permanent.
        error_kind: TransportErrorKind,
    },
}

/// The `dead_letters` table of a service's event store.
///
/// Implemented by the in-memory, SQLite and Postgres outbox stores, the
/// stores a service's event handlers commit through: a repository's
/// [`outbox_store`](crate::microsvc::HasOutboxStore::outbox_store) is its
/// dead-letter store. Routes built from service stores
/// ([`Routes::for_aggregate`](crate::microsvc::Routes::for_aggregate),
/// [`Routes::for_stores`](crate::microsvc::Routes::for_stores)) carry it to
/// the service, which records and redrives its dead letters there.
pub trait DeadLetterStore: Send + Sync {
    /// Record `dead` as `id` unless a row with that id exists. Returns
    /// whether a row was written. The service's recorder passes the id of
    /// the dead-letter event, which is [`DeadLetter::id`] when the message
    /// has one.
    fn record_dead_letter<'a>(
        &'a self,
        id: &'a str,
        dead: &'a DeadLetter,
    ) -> impl Future<Output = Result<bool, RepositoryError>> + Send + 'a;

    /// Up to `limit` recorded dead letters, oldest failure first; only those
    /// in `status` when it is given.
    fn dead_letters(
        &self,
        status: Option<DeadLetterStatus>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<DeadLetterRecord>, RepositoryError>> + Send + '_;

    /// The dead letter recorded as `id`, if any.
    fn dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<Option<DeadLetterRecord>, RepositoryError>> + Send + 'a;

    /// Ask the consumer's service to redrive a [`Dead`](DeadLetterStatus::Dead)
    /// row. Asking again while it is requested or running changes nothing.
    ///
    /// # Errors
    /// [`RepositoryError::NotFound`] for an unknown id;
    /// [`RepositoryError::InvalidState`] for a projector's dead letter, a
    /// discarded one, one a redrive already handled, and a command the
    /// service's command ledger already answered (a redrive would replay
    /// that answer, not run the command).
    fn request_redrive<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<RedriveRequest, RepositoryError>> + Send + 'a;

    /// Mark a [`Dead`](DeadLetterStatus::Dead) or
    /// [`RedriveRequested`](DeadLetterStatus::RedriveRequested) row
    /// discarded: it stays recorded until pruned. So is a
    /// [`Redriving`](DeadLetterStatus::Redriving) row whose claim expired (its
    /// replica stopped mid-redrive). Discarding a discarded row changes
    /// nothing.
    ///
    /// # Errors
    /// [`RepositoryError::NotFound`] for an unknown id;
    /// [`RepositoryError::InvalidState`] for a row a replica is redriving
    /// under a live claim, and one already redriven.
    fn discard_dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a;

    /// Delete the [`Redriven`](DeadLetterStatus::Redriven) and
    /// [`Discarded`](DeadLetterStatus::Discarded) rows settled before
    /// `settled_before`, with their payloads. Rows still to act on (dead,
    /// requested, redriving) are never deleted. Returns how many were.
    fn prune_dead_letters(
        &self,
        settled_before: SystemTime,
    ) -> impl Future<Output = Result<u64, RepositoryError>> + Send + '_;

    /// Claim the oldest requested row of `consumer` to redrive, for `lease`:
    /// a [`RedriveRequested`](DeadLetterStatus::RedriveRequested) row, or a
    /// [`Redriving`](DeadLetterStatus::Redriving) one whose claim has
    /// expired. One conditional update claims it, so a row is claimed by one
    /// `worker` at a time. The service that owns `consumer` calls this; an
    /// operator does not.
    fn claim_redrive<'a>(
        &'a self,
        consumer: &'a str,
        worker: &'a str,
        lease: Duration,
    ) -> impl Future<Output = Result<Option<DeadLetterRecord>, RepositoryError>> + Send + 'a;

    /// Settle a redrive `worker` claimed: [`Redriven`](DeadLetterStatus::Redriven)
    /// when handled, [`Dead`](DeadLetterStatus::Dead) with the new failure
    /// and one more attempt when not. Returns `false`, changing nothing, when
    /// the claim is no longer `worker`'s (it expired and another replica took
    /// it).
    fn settle_redrive<'a>(
        &'a self,
        id: &'a str,
        worker: &'a str,
        outcome: &'a RedriveOutcome,
    ) -> impl Future<Output = Result<bool, RepositoryError>> + Send + 'a;
}

/// Why `record` cannot be asked for a redrive, or `None` if it can. A
/// request for a row already requested or running is not a refusal.
pub(crate) fn redrive_refusal(record: &DeadLetterRecord) -> Option<RepositoryError> {
    let refuse = |expected: &'static str, actual: String| {
        Some(RepositoryError::InvalidState {
            id: record.id.clone(),
            expected,
            actual,
        })
    };
    if let Some(projector) = &record.dead_letter.subscriber {
        return refuse(
            "a dead letter of a handler consumer",
            format!(
                "a dead letter of projector `{projector}`, an ordered route that is never \
                 redriven: repair the stopped projection instead"
            ),
        );
    }
    match record.status {
        DeadLetterStatus::Discarded => {
            refuse("a dead letter that was not discarded", "discarded".into())
        }
        DeadLetterStatus::Redriven => refuse(
            "a dead letter not yet handled",
            "redriven: a redrive already handled it".into(),
        ),
        DeadLetterStatus::Dead
        | DeadLetterStatus::RedriveRequested
        | DeadLetterStatus::Redriving => None,
    }
}

/// The command ledger row a redrive of `record` would meet: the consumer's
/// service and the ledger command id a bus delivery of its message derives
/// (see `dispatch_transport_command`). Only a handler consumer's command
/// with an id has one.
pub(crate) fn ledger_command(record: &DeadLetterRecord) -> Option<(&str, String)> {
    let dead = &record.dead_letter;
    let message = &dead.message;
    let id = message.id().filter(|id| !id.is_empty())?;
    (message.kind == crate::bus::MessageKind::Command
        && dead.subscriber.is_none()
        && !dead.consumer.is_empty())
    .then(|| {
        (
            dead.consumer.as_str(),
            crate::command_ledger::transport_command_id(&dead.consumer, message.name(), id),
        )
    })
}

/// The ledger states whose stored answer a redrive would replay instead of
/// running the command.
#[cfg(any(feature = "sqlite", feature = "postgres"))]
pub(crate) fn replayed_ledger_states() -> impl Iterator<Item = &'static str> {
    crate::command_ledger::CommandLedgerState::REPLAYABLE
        .into_iter()
        .map(|state| state.as_str())
}

/// The refusal of a redrive whose command the ledger already answered.
pub(crate) fn ledger_refusal(record: &DeadLetterRecord, state: &str) -> RepositoryError {
    RepositoryError::InvalidState {
        id: record.id.clone(),
        expected: "a command the command ledger has not answered",
        actual: format!(
            "the command ledger already holds a `{state}` answer for this message, which \
             a redrive would replay instead of running the command; discard it"
        ),
    }
}

/// Why `record` cannot be discarded, or `None` if it can. A row being
/// redriven can be once its claim has expired.
pub(crate) fn discard_refusal(
    record: &DeadLetterRecord,
    claim_expired: bool,
) -> Option<RepositoryError> {
    let refuse = |actual: &str| {
        Some(RepositoryError::InvalidState {
            id: record.id.clone(),
            expected: "a dead letter not being or already redriven",
            actual: actual.into(),
        })
    };
    match record.status {
        DeadLetterStatus::Redriving if !claim_expired => {
            refuse("redriving: a replica holds a live claim on it")
        }
        DeadLetterStatus::Redriven => refuse("redriven"),
        _ => None,
    }
}
