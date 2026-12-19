//! Shared cell-dispatch helpers for toolkit integration tests.

#![allow(dead_code)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use distributed::clock::ManualClock;
use distributed::microsvc::cell_host::{AggregateCell, CellCommandIdentity, CellStreamStore};
use distributed::microsvc::CausalDispatchError;
use distributed::microsvc::{Session, ROLE_KEY, USER_ID_KEY};
use distributed::{Aggregate, StreamIdentity};
use serde_json::Value;

static NEXT: AtomicU64 = AtomicU64::new(1);

/// Frozen start used with [`ManualClock`].
pub const T0: u64 = 1_700_000_000_000;

/// Manual clock at [`T0`].
pub fn clock() -> ManualClock {
    ManualClock::new(SystemTime::UNIX_EPOCH + Duration::from_millis(T0))
}

/// In-process cell with an injectable clock.
pub fn cell<A: Aggregate + Send + Sync + 'static>(
    kind: &str,
    shard: &str,
    clock: &ManualClock,
) -> AggregateCell<A> {
    let store = CellStreamStore::for_identity(StreamIdentity::new(kind, shard).unwrap())
        .with_clock(clock.clone());
    AggregateCell::from_store(store).unwrap()
}

/// Session with a principal and comma-separated roles.
pub fn session(user: &str, roles: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, user);
    session.set(ROLE_KEY, roles);
    session
}

fn next_command_id() -> String {
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("0190a000-0000-7000-8000-{next:012}")
}

/// Dispatch one command with a fresh ledger id.
pub async fn dispatch<A: Aggregate + Send + Sync + 'static>(
    cell: &AggregateCell<A>,
    command: &str,
    input: Value,
    session: Session,
) -> Result<Value, CausalDispatchError> {
    dispatch_id(cell, command, &next_command_id(), input, session).await
}

/// Dispatch with a caller-chosen command id (idempotent replay).
pub async fn dispatch_id<A: Aggregate + Send + Sync + 'static>(
    cell: &AggregateCell<A>,
    command: &str,
    command_id: &str,
    input: Value,
    session: Session,
) -> Result<Value, CausalDispatchError> {
    let identity = CellCommandIdentity::new(
        "game-toolkit",
        session.user_id().unwrap_or("anonymous"),
        command_id,
    )?;
    cell.dispatch_idempotent(command, &identity, input, session)
        .await
        .map(|result| result.payload().clone())
}

/// True when the error is a domain rejection whose message contains `needle`.
pub fn rejected_with(error: &CausalDispatchError, needle: &str) -> bool {
    matches!(error, CausalDispatchError::Rejected { message, .. } if message.contains(needle))
}
