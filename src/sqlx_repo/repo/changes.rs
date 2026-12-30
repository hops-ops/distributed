//! The feed of read-model changes: how live reads hear of a commit.
//!
//! A transaction that writes read-model rows names them in one entry of the
//! table `distributed_read_model_changes`, which commits with them. So what
//! changed can always be read back from the database, whoever wrote it.
//!
//! A change reaches this process's live reads in two ways. A commit made here
//! is published at once. And while someone listens, a follower reads what was
//! committed since it last looked: commits of other processes, and commits
//! made here that never got to publishing (the reply to `COMMIT` was lost).
//! Each entry is published by whichever comes first.

use std::convert::Infallible;
use std::sync::{Mutex, MutexGuard};

use sqlx::ConnectOptions;
use tokio::sync::broadcast;

use super::*;
use crate::read_model::ReadModelChange;

/// Entries kept for a follower that is behind. One that needs an older entry
/// is told that anything may have changed.
const RETAINED: i64 = 1 << 16;

/// Entries deleted at a time, by the commit that makes them too many.
const PRUNED: i64 = 1 << 8;

/// How long a read of the feed may take before its connection counts as
/// lost, and how long to wait before the next one is opened.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const RECONNECT: Duration = Duration::from_secs(1);

/// A change whose entry is written, in a transaction yet to commit.
pub(crate) struct RecordedChange {
    position: i64,
    change: ReadModelChange,
}

/// This process's end of the feed.
pub(super) struct ChangeFeed {
    listeners: broadcast::Sender<ReadModelChange>,
    /// While a follower runs: the entries of this process's commits that it
    /// has yet to reach, and whether each is published.
    own: Mutex<Option<HashMap<i64, bool>>>,
}

impl Default for ChangeFeed {
    fn default() -> Self {
        Self {
            listeners: broadcast::Sender::new(256),
            own: Mutex::default(),
        }
    }
}

impl ChangeFeed {
    fn own(&self) -> MutexGuard<'_, Option<HashMap<i64, bool>>> {
        self.own.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, change: ReadModelChange) {
        // Nobody listening is not an error.
        let _ = self.listeners.send(change);
    }

    /// The entry at `position` is about to commit.
    fn committing(&self, position: i64) {
        if let Some(own) = &mut *self.own() {
            // A follower this far behind has to start over anyway. Those yet
            // to be published stay, or nobody might.
            if own.len() >= RETAINED as usize {
                own.retain(|_, published| !*published);
            }
            own.insert(position, false);
        }
    }

    fn committed(&self, RecordedChange { position, change }: RecordedChange) {
        let publish = match &mut *self.own() {
            // The follower took the entry already, or will.
            Some(own) => own.get_mut(&position).map(|published| *published = true),
            None => Some(()),
        };
        if publish.is_some() {
            self.publish(change);
        }
    }

    /// `COMMIT` failed. If it took effect all the same, the follower finds
    /// the entry.
    fn not_committed(&self, position: i64) {
        if let Some(own) = &mut *self.own() {
            own.remove(&position);
        }
    }

    /// Publish what one read of the feed found, as one change.
    fn followed(&self, entries: Entries) {
        // Held until the change is out, so a commit made here never returns
        // before its change is published.
        let mut own = self.own();
        let Some(own) = &mut *own else { return };
        let mut news = None;
        if !entries.complete {
            // The next read finds whatever this one was too early for.
            own.clear();
            news = Some(ReadModelChange::default());
        }
        for (position, change) in entries.changes {
            if own.remove(&position) != Some(true) {
                // What does not parse may say anything.
                let change = serde_json::from_str(&change).unwrap_or_default();
                news = Some(match news {
                    Some(news) => ReadModelChange::and(news, change),
                    None => change,
                });
            }
        }
        if let Some(change) = news {
            self.publish(change);
        }
    }

    /// Nobody listens any more; the next one to listen starts a follower.
    async fn unheard(&self) {
        loop {
            self.listeners.closed().await;
            let mut own = self.own();
            if self.listeners.receiver_count() == 0 {
                *own = None;
                return;
            }
        }
    }
}

/// One read of the feed.
struct Entries {
    /// Whether these are all entries since the last read. They are not for
    /// the first read, or if entries were deleted before they were read.
    complete: bool,
    /// Where the next read starts.
    cursor: String,
    changes: Vec<(i64, String)>,
}

impl<DB> SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> bool: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> i64: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Option<&'q str>: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    /// Every read-model change from here on, whoever commits it: this
    /// process, or another one on the same database.
    ///
    /// An empty change means that anything may have changed. One comes once
    /// the first receiver's feed is followed, for what was committed until
    /// then, and one whenever the feed no longer holds what is next. A
    /// receiver that lags ([`RecvError::Lagged`](broadcast::error::RecvError::Lagged)) must
    /// assume the same.
    ///
    /// Following takes one connection beside the pool's for as long as a
    /// receiver exists. An in-memory SQLite database is not followed: nobody
    /// else can write it. Call this inside a Tokio runtime.
    pub fn read_model_changes(&self) -> broadcast::Receiver<ReadModelChange> {
        let changes = self.changes.listeners.subscribe();
        let mut own = self.changes.own();
        if own.is_none() && DB::has_other_writers(&self.pool) {
            *own = Some(HashMap::new());
            tokio::spawn(follow(Arc::clone(&self.changes), self.pool.clone()));
        }
        changes
    }
}

impl<DB> SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Encode<'q, DB> + Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> &'q str: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    /// Write `change` to the feed, in the transaction that makes it. One that
    /// changes no read model costs nothing.
    pub(crate) async fn record_change(
        tx: &mut Transaction<'_, DB>,
        change: ReadModelChange,
    ) -> Result<Option<RecordedChange>, sqlx::Error> {
        if change.is_empty() {
            return Ok(None);
        }
        let entry = serde_json::to_string(&change).map_err(|e| sqlx::Error::Encode(e.into()))?;
        let insert = sqlx::query(
            "INSERT INTO distributed_read_model_changes (change) VALUES ($1) RETURNING position",
        );
        let written = insert.bind(entry.as_str()).fetch_one(&mut **tx).await?;
        let position: i64 = written.try_get("position")?;
        if position % PRUNED == 0 {
            let prune = sqlx::query(DB::PRUNE_CHANGES).bind(position - RETAINED);
            prune.execute(&mut **tx).await?;
        }
        Ok(Some(RecordedChange { position, change }))
    }

    /// Commit `tx` and publish the change it `recorded`. Both run in a task
    /// of their own: a caller that goes away while the database commits
    /// leaves neither undone. The task holds the transaction's connection, so
    /// closing the pool waits for it; a runtime that shuts down drops it like
    /// any other task.
    pub(crate) async fn commit_and_publish(
        &self,
        tx: Transaction<'static, DB>,
        recorded: Option<RecordedChange>,
    ) -> Result<(), sqlx::Error> {
        let changes = Arc::clone(&self.changes);
        let committed = async move {
            let Some(recorded) = recorded else {
                return tx.commit().await;
            };
            changes.committing(recorded.position);
            if let Err(error) = tx.commit().await {
                changes.not_committed(recorded.position);
                return Err(error);
            }
            changes.committed(recorded);
            Ok(())
        };
        tokio::spawn(committed.in_current_span())
            .await
            .map_err(|stopped| sqlx::Error::Io(stopped.into()))?
    }
}

impl<DB: sqlx::Database> SqlxRepository<DB> {
    /// Tell this process's live reads of `change`, as if it had committed
    /// here. It is not written to the feed.
    pub fn publish_read_model_change(&self, change: ReadModelChange) {
        if !change.is_empty() {
            self.changes.publish(change);
        }
    }

    #[cfg(all(test, feature = "graphql"))]
    pub(crate) fn is_followed(&self) -> bool {
        self.changes.own().is_some()
    }
}

/// Publish what is committed to the feed until nobody listens or the pool is
/// closed.
async fn follow<DB>(changes: Arc<ChangeFeed>, pool: Pool<DB>)
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> bool: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> i64: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Option<&'q str>: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let mut cursor = None;
    let following = async {
        loop {
            // The cursor outlives the connection, so nothing is missed.
            let Err(error) = follow_connected(&changes, &pool, &mut cursor).await;
            tracing::warn!(%error, "following the read-model changes failed; retrying");
            tokio::time::sleep(RECONNECT).await;
        }
    };
    tokio::select! {
        () = following => {}
        () = changes.unheard() => {}
        () = pool.close_event() => *changes.own() = None,
    }
}

async fn follow_connected<DB>(
    changes: &ChangeFeed,
    pool: &Pool<DB>,
    cursor: &mut Option<String>,
) -> Result<Infallible, sqlx::Error>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> bool: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> i64: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Option<&'q str>: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    // A pool of its own with the settings of the application's, so that the
    // connection finds the same tables and takes none away from it.
    let options = pool.connect_options().as_ref().clone();
    let own = pool.options().clone().min_connections(0).max_connections(1);
    let own = own.connect_lazy_with(options.disable_statement_logging());
    let mut listener = DB::listen_for_changes(&own).await?;
    loop {
        let read = entries_since::<DB>(&mut listener, cursor.as_deref());
        let entries = tokio::time::timeout(READ_TIMEOUT, read)
            .await
            .map_err(|late| sqlx::Error::Io(late.into()))??;
        *cursor = Some(entries.cursor.clone());
        changes.followed(entries);
        DB::changes_may_follow(&mut listener).await?;
    }
}

async fn entries_since<DB>(
    listener: &mut DB::ChangeListener,
    cursor: Option<&str>,
) -> Result<Entries, sqlx::Error>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> bool: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> i64: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> String: Type<DB> + sqlx::Decode<'q, DB>,
    for<'q> Option<&'q str>: Encode<'q, DB> + Type<DB>,
    for<'r> &'r str: sqlx::ColumnIndex<DB::Row>,
{
    let connection = DB::change_connection(listener).await?;
    let rows = sqlx::query(DB::CHANGES_SINCE).bind(cursor);
    let rows = rows.fetch_all(connection).await?;
    // There is always a first row; without news it names no entry.
    let first = rows.first().ok_or(sqlx::Error::RowNotFound)?;
    let mut changes = Vec::new();
    for row in &rows {
        if let Some(position) = row.try_get::<Option<i64>, _>("position")? {
            changes.push((position, row.try_get("change")?));
        }
    }
    Ok(Entries {
        complete: first.try_get("complete")?,
        cursor: first.try_get("cursor")?,
        changes,
    })
}

#[cfg(test)]
mod tests;
