//! Dead letters kept as records in the service database.
//!
//! A consumer that gives up on a message publishes it as a
//! [`DEAD_LETTER_EVENT`] ([`PublishDeadLetters`](crate::bus::PublishDeadLetters)).
//! [`Service::run`](crate::microsvc::Service::run) consumes that event with an
//! ordinary event handler that writes one row per death to the
//! `dead_letters` table of its event store, through [`DeadLetterStore`]. An
//! operator lists rows and discards those that need nothing more.
//!
//! Recording is idempotent: the row's key is [`DeadLetter::id`], so a dead
//! letter delivered twice is one row, and a message that dies twice (at two
//! times) is two.
//!
//! A row's [`reason`](DeadLetter::reason) is the failure's own text and can
//! carry payload or tenant data. It is stored for the operator and never
//! logged or used as a metric label.

use std::future::Future;
use std::time::SystemTime;

pub use crate::bus::{DeadLetter, DEAD_LETTER_EVENT};
use crate::repository::RepositoryError;

/// Where a recorded dead letter stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeadLetterStatus {
    /// Recorded; nobody has acted on it yet.
    Dead,
    /// Its message was handed back to the consumer, at least once.
    Redriven,
    /// An operator decided it needs nothing more. Terminal.
    Discarded,
}

impl DeadLetterStatus {
    /// The stored token: `dead`, `redriven` or `discarded`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dead => "dead",
            Self::Redriven => "redriven",
            Self::Discarded => "discarded",
        }
    }
}

impl std::str::FromStr for DeadLetterStatus {
    type Err = RepositoryError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "dead" => Ok(Self::Dead),
            "redriven" => Ok(Self::Redriven),
            "discarded" => Ok(Self::Discarded),
            other => Err(RepositoryError::Model(format!(
                "dead letter status `{other}` is invalid"
            ))),
        }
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
    /// The dead letter as the consumer published it: the message unchanged,
    /// the consumer and subscriber, the error kind and text, the attempts and
    /// the time it failed.
    pub dead_letter: DeadLetter,
    /// Where it stands.
    pub status: DeadLetterStatus,
    /// When the row was written.
    pub recorded_at: SystemTime,
    /// How many times it was redriven.
    pub redrives: u32,
    /// When it was last redriven.
    pub redriven_at: Option<SystemTime>,
    /// When it was discarded.
    pub discarded_at: Option<SystemTime>,
}

/// The `dead_letters` table of a service's event store.
///
/// Implemented by the in-memory, SQLite and Postgres outbox stores, the
/// stores a service's event handlers commit through.
pub trait DeadLetterStore: Send + Sync {
    /// Record `dead` unless a row with its [`id`](DeadLetter::id) exists.
    /// Returns whether a row was written.
    fn record_dead_letter<'a>(
        &'a self,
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

    /// Mark the dead letter discarded: it stays recorded. Discarding a discarded record changes nothing.
    ///
    /// # Errors
    /// [`RepositoryError::NotFound`] for an unknown id.
    fn discard_dead_letter<'a>(
        &'a self,
        id: &'a str,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a;
}

/// A repository that keeps a `dead_letters` table: the leaf in-memory, SQLite
/// and Postgres repositories. Routes built from service stores
/// ([`Routes::for_aggregate`](crate::microsvc::Routes::for_aggregate),
/// [`Routes::for_stores`](crate::microsvc::Routes::for_stores)) carry it to
/// the service, which records its dead letters there.
pub trait HasDeadLetterStore {
    /// The store.
    type DeadLetterStore: DeadLetterStore + Clone + 'static;

    /// A handle to the store.
    fn dead_letter_store(&self) -> Self::DeadLetterStore;
}

impl HasDeadLetterStore for crate::InMemoryRepository {
    type DeadLetterStore = crate::InMemoryOutboxStore;
    fn dead_letter_store(&self) -> Self::DeadLetterStore {
        self.outbox_store()
    }
}

#[cfg(feature = "sqlite")]
impl HasDeadLetterStore for crate::SqliteRepository {
    type DeadLetterStore = crate::SqliteOutboxStore;
    fn dead_letter_store(&self) -> Self::DeadLetterStore {
        self.outbox_store()
    }
}

#[cfg(feature = "postgres")]
impl HasDeadLetterStore for crate::PostgresRepository {
    type DeadLetterStore = crate::PostgresOutboxStore;
    fn dead_letter_store(&self) -> Self::DeadLetterStore {
        self.outbox_store()
    }
}
