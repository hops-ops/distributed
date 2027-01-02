//! The feed of read-model changes: how live reads hear of a commit.
//!
//! A transaction that writes read-model rows names them in one entry of the
//! table `distributed_read_model_changes`, which commits with them. So what
//! changed can always be read back from the database, whoever wrote it.
//!
//! A change reaches this process's live reads in two ways. A commit made here
//! is published at once. And while someone listens, a follower looks for what
//! was committed since it last did: commits of other processes, and commits
//! made here that never got to publishing (the reply to `COMMIT` was lost).
//! Each entry is published by whichever comes first.
//!
//! # What the follower vouches for
//!
//! A look either finds every entry since the last one, or it publishes an
//! empty change, which means that anything may have changed. The second is
//! the answer to everything that the follower cannot rule out, and then it
//! starts over with a new cursor:
//!
//! - It has just started, or entries were deleted before it read them.
//! - It lost its connection. A server that crashed with `synchronous_commit =
//!   off`, or a standby that took over, may have lost its newest
//!   transactions; a cursor from before that would call new ones old.
//! - It cannot read the feed: the role may not, the table is locked, or the
//!   server is a standby. (The snapshots of a standby do not name the
//!   transactions that still run, so only a primary can be followed.)
//!
//! An entry that is not a [`ReadModelChange`] is itself such a change, and is
//! passed like any other.
//!
//! An empty change makes every live read run. So those that come in a row
//! come at growing distances, up to [`LONGEST_PAUSE`].

use std::sync::{Mutex, MutexGuard, Weak};

use tokio::sync::broadcast;

use super::*;
use crate::read_model::ReadModelChange;

/// The time between two looks, and so the most that a commit made elsewhere
/// waits to be heard of. Live reads that a change singles out run no more
/// often than this either. A look that finds nothing costs Postgres about
/// 0.3 ms, most of it planning, so a follower takes a hundredth of a core. The
/// alternative, a notification that commits with the change, makes Postgres run
/// such commits one after the other.
const PAUSE: Duration = Duration::from_millis(25);

/// The most time between two empty changes, while the follower has nothing
/// else to say: how old a live read may be then, against how often all of them
/// run. It is reached after ten in a row.
const LONGEST_PAUSE: Duration = Duration::from_secs(30);

/// Entries kept for a follower that is behind. One that needs an older entry
/// is told that anything may have changed.
const RETAINED: i64 = 1 << 16;

/// A commit whose position is a multiple of this deletes, once it is done, the
/// entries that are too many.
const PRUNE_EVERY: i64 = 1 << 8;

/// The time between two deletions by a follower. Not every writer is a
/// repository, and not every deletion succeeds.
const PRUNE_PAUSE: Duration = Duration::from_secs(10);

/// The most entries that one statement deletes.
const PRUNED_AT_ONCE: i64 = 1 << 10;

/// A change whose entry is written, in a transaction yet to commit.
pub(crate) struct RecordedChange {
    position: i64,
    change: ReadModelChange,
}

/// This process's end of the feed.
pub(super) struct ChangeFeed {
    listeners: broadcast::Sender<ReadModelChange>,
    own: Mutex<Own>,
}

/// The entries of this process's commits that the follower has yet to reach,
/// and whether each is published.
#[derive(Default)]
struct Own {
    /// The follower holds the other end for as long as it runs, however it
    /// ends. Without one, nothing is remembered here.
    follower: Weak<()>,
    published: HashMap<i64, bool>,
}

impl Own {
    fn is_followed(&self) -> bool {
        self.follower.strong_count() > 0
    }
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
    fn own(&self) -> MutexGuard<'_, Own> {
        self.own.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn publish(&self, change: ReadModelChange) {
        // Nobody listening is not an error.
        let _ = self.listeners.send(change);
    }

    /// The entry at `position` is about to commit.
    fn committing(&self, position: i64) {
        let mut own = self.own();
        if own.is_followed() {
            // A follower this far behind has to start over anyway. Those yet
            // to be published stay, or nobody might.
            if own.published.len() >= RETAINED as usize {
                own.published.retain(|_, published| !*published);
            }
            own.published.insert(position, false);
        }
    }

    fn committed(&self, RecordedChange { position, change }: RecordedChange) {
        let mut own = self.own();
        let ours = own.published.get_mut(&position);
        let ours = ours.map(|published| *published = true).is_some();
        // If not, the follower took the entry already, or will.
        if ours || !own.is_followed() {
            self.publish(change);
        }
    }

    /// `COMMIT` failed. If it took effect all the same, the follower finds
    /// the entry.
    fn not_committed(&self, position: i64) {
        self.own().published.remove(&position);
    }

    /// Publish what one look at the feed found, as one change.
    fn followed(&self, entries: Entries) {
        let (complete, mut changes) = (entries.complete, entries.changes);
        // What does not parse may say anything.
        let parse = |change: &[u8]| serde_json::from_slice(change).unwrap_or_default();
        {
            // Commits wait for this lock, so only what is needed is done
            // under it.
            let mut own = self.own();
            if !complete {
                // The next look finds whatever this one was too early for.
                own.published.clear();
            }
            changes.retain(|(position, change)| match own.published.remove(position) {
                None => true,
                Some(true) => false,
                Some(false) => {
                    // A commit made here never returns before its change is
                    // published.
                    self.publish(parse(change));
                    false
                }
            });
        }
        let changes = changes.iter().map(|(_, change)| parse(change));
        let news = if complete {
            changes.reduce(ReadModelChange::and)
        } else {
            Some(ReadModelChange::default())
        };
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
                *own = Own::default();
                return;
            }
        }
    }
}

/// What one look at the feed found.
pub struct Entries {
    /// Whether these are all entries since the last look. If not, there are
    /// none here.
    complete: bool,
    /// Where the next look starts.
    cursor: Option<String>,
    /// The position of each entry, and what it says: JSON, if its writer kept
    /// to the format.
    changes: Vec<(i64, Vec<u8>)>,
}

impl Entries {
    /// From rows of `complete` and `cursor`, the same in each, and `position`
    /// and `change`, which are `NULL` in the only row if there is no entry.
    pub(crate) fn read<Change, R: Row>(rows: Vec<R>) -> Result<Self, sqlx::Error>
    where
        for<'r> bool: Type<R::Database> + sqlx::Decode<'r, R::Database>,
        for<'r> i64: Type<R::Database> + sqlx::Decode<'r, R::Database>,
        for<'r> String: Type<R::Database> + sqlx::Decode<'r, R::Database>,
        for<'r> Change: sqlx::Decode<'r, R::Database> + Into<Vec<u8>>,
        for<'n> &'n str: sqlx::ColumnIndex<R>,
    {
        let first = rows.first().ok_or(sqlx::Error::RowNotFound)?;
        let mut entries = Self {
            complete: first.try_get("complete")?,
            cursor: first.try_get("cursor")?,
            changes: Vec::new(),
        };
        for row in &rows {
            if let Some(position) = row.try_get("position")? {
                // Unchecked: SQLite stores bytes in a column of text.
                let change: Change = row.try_get_unchecked("change")?;
                entries.changes.push((position, change.into()));
            }
        }
        Ok(entries)
    }
}

impl<DB: SqlxRepoBackend> SqlxRepository<DB> {
    /// Every read-model change from here on, whoever commits it: this
    /// process, or another one on the same database.
    ///
    /// An empty change means that anything may have changed. One comes once
    /// the first receiver's feed is followed, for what was committed until
    /// then, and one whenever the follower cannot tell what was committed
    /// since it last looked. A receiver that lags
    /// ([`RecvError::Lagged`](broadcast::error::RecvError::Lagged)) must
    /// assume the same.
    ///
    /// The follower runs on the Tokio runtime this is called in, for as long
    /// as a receiver exists. If the runtime ends first, the next call starts
    /// another. On Postgres it takes one connection beside the pool's, to a
    /// primary; on SQLite it looks through the pool. An in-memory SQLite
    /// database is not followed: nobody else can write it.
    pub fn read_model_changes(&self) -> broadcast::Receiver<ReadModelChange> {
        let changes = self.changes.listeners.subscribe();
        let running = Arc::new(());
        {
            let mut own = self.changes.own();
            if own.is_followed() || !DB::has_other_writers(&self.pool) {
                return changes;
            }
            *own = Own {
                follower: Arc::downgrade(&running),
                published: HashMap::new(),
            };
        }
        let feed = Arc::clone(&self.changes);
        tokio::spawn(follow(running, feed, self.pool.clone()));
        changes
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
        let Self { changes, pool, .. } = self.clone();
        let committed = async move {
            let Some(recorded) = recorded else {
                return tx.commit().await;
            };
            let position = recorded.position;
            changes.committing(position);
            if let Err(error) = tx.commit().await {
                changes.not_committed(position);
                return Err(error);
            }
            changes.committed(recorded);
            if position % PRUNE_EVERY == 0 {
                tokio::spawn(async move { prune(&pool).await });
            }
            Ok(())
        };
        tokio::spawn(committed.in_current_span())
            .await
            .map_err(|stopped| sqlx::Error::Io(stopped.into()))?
    }
}

impl<DB> SqlxRepository<DB>
where
    DB: SqlxRepoBackend,
    for<'c> &'c mut DB::Connection: Executor<'c, Database = DB>,
    DB::Arguments: IntoArguments<DB>,
    for<'q> i64: Type<DB> + sqlx::Decode<'q, DB>,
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
        let position = written.try_get("position")?;
        Ok(Some(RecordedChange { position, change }))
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

    /// The changes of the commits made here, and no others. Without a follower
    /// nothing ever says that anything may have changed.
    #[cfg(test)]
    pub(crate) fn own_changes(&self) -> broadcast::Receiver<ReadModelChange> {
        self.changes.listeners.subscribe()
    }

    #[cfg(test)]
    pub(crate) fn is_followed(&self) -> bool {
        self.changes.own().is_followed()
    }
}

/// Publish what is committed to the feed, and keep it short, until nobody
/// listens or the pool is closed. The feed counts as followed for as long as
/// `_running` exists.
async fn follow<DB: SqlxRepoBackend>(_running: Arc<()>, changes: Arc<ChangeFeed>, pool: Pool<DB>) {
    let following = async {
        let mut pause = PAUSE;
        let mut last = None;
        loop {
            let first = last.is_none();
            // A look that fails leaves neither follower nor cursor behind.
            match look_again(last.take(), &pool).await {
                Ok((follower, entries)) => {
                    pause = if entries.complete {
                        PAUSE
                    } else {
                        longer(pause)
                    };
                    last = Some((follower, entries.cursor.clone()));
                    changes.followed(entries);
                }
                Err(error) => {
                    tracing::warn!(%error, "following the read-model changes failed; retrying");
                    pause = longer(pause);
                    // If only the connection was lost, the first look over the
                    // next one says so. And while the database is away live
                    // reads could but fail.
                    if first && pool.acquire().await.is_ok() {
                        changes.publish(ReadModelChange::default());
                    }
                }
            }
            tokio::time::sleep(pause).await;
        }
    };
    let pruning = async {
        loop {
            prune(&pool).await;
            tokio::time::sleep(PRUNE_PAUSE).await;
        }
    };
    tokio::select! {
        () = following => {}
        () = pruning => {}
        () = changes.unheard() => {}
        () = pool.close_event() => {}
    }
}

fn longer(pause: Duration) -> Duration {
    (pause * 2).min(LONGEST_PAUSE)
}

/// Look past the `last` look's cursor, or start over if there was none.
async fn look_again<DB: SqlxRepoBackend>(
    last: Option<(DB::Follower, Option<String>)>,
    pool: &Pool<DB>,
) -> Result<(DB::Follower, Entries), sqlx::Error> {
    let (mut follower, cursor) = match last {
        Some(last) => last,
        None => (DB::follower(pool).await?, None),
    };
    let entries = DB::look(&mut follower, cursor.as_deref()).await?;
    Ok((follower, entries))
}

/// Delete the entries that are too many. Not in the transaction of a commit,
/// which would wait for it, and fail with it where the isolation level says
/// so. What a busy database or an open transaction keeps here goes next time.
async fn prune<DB: SqlxRepoBackend>(pool: &Pool<DB>) {
    loop {
        match DB::prune(pool, RETAINED, PRUNED_AT_ONCE).await {
            Ok(pruned) if pruned == PRUNED_AT_ONCE as u64 => tokio::time::sleep(PAUSE).await,
            Ok(_) => return,
            Err(error) => {
                tracing::warn!(%error, "deleting old read-model changes failed");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
