use std::future::Future;
use std::time::Duration;

use crate::in_memory_repo::InMemoryOutboxStore;
use crate::outbox::{OutboxMessage, OutboxMessageStatus};
use crate::repository::RepositoryError;

use super::{
    claim_order_ids, ensure_active_claim, sort_by_claim_order, ClaimOutboxMessages,
    OutboxBacklogStats, OutboxClaimRef, OutboxStore,
};

impl InMemoryOutboxStore {
    fn update_outbox_message<T>(
        &self,
        message_id: &str,
        update: impl FnOnce(&mut OutboxMessage) -> Result<T, RepositoryError>,
    ) -> Result<T, RepositoryError> {
        let mut storage = self
            .storage
            .write()
            .map_err(|_| RepositoryError::LockPoisoned("outbox write"))?;

        let message = storage
            .get_mut(message_id)
            .ok_or_else(|| RepositoryError::NotFound {
                id: message_id.to_string(),
            })?;

        update(message)
    }
}

impl OutboxStore for InMemoryOutboxStore {
    fn messages_by_status(
        &self,
        status: OutboxMessageStatus,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<OutboxMessage>, RepositoryError>> + Send + '_ {
        async move {
            let storage = self
                .storage
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("outbox read"))?;

            let mut messages = storage
                .values()
                .filter(|message| message.status == status)
                .cloned()
                .collect::<Vec<_>>();
            sort_by_claim_order(&mut messages);
            messages.truncate(limit);
            Ok(messages)
        }
    }

    fn backlog_stats(
        &self,
    ) -> impl Future<Output = Result<OutboxBacklogStats, RepositoryError>> + Send + '_ {
        async move {
            let storage = self
                .storage
                .read()
                .map_err(|_| RepositoryError::LockPoisoned("outbox read"))?;

            let mut stats = OutboxBacklogStats::default();
            for message in storage
                .values()
                .filter(|message| message.status == OutboxMessageStatus::Pending)
            {
                stats.pending += 1;
                stats.oldest_created_at = Some(
                    stats
                        .oldest_created_at
                        .map_or(message.created_at, |oldest| oldest.min(message.created_at)),
                );
            }
            Ok(stats)
        }
    }

    fn claim<'a>(
        &'a self,
        request: ClaimOutboxMessages,
    ) -> impl Future<Output = Result<Vec<OutboxMessage>, RepositoryError>> + Send + 'a {
        async move {
            let mut storage = self
                .storage
                .write()
                .map_err(|_| RepositoryError::LockPoisoned("outbox write"))?;

            if request.batch_size == 0 {
                return Ok(Vec::new());
            }

            let now = crate::time::now();
            // In rounds, as the SQL stores: a row of a stream is claimable
            // once every earlier row of its stream has left the outbox or is
            // held by this claim.
            let mut claimed: Vec<OutboxMessage> = Vec::new();
            loop {
                let mut more = false;
                for id in claim_order_ids(storage.values()) {
                    if claimed.len() >= request.batch_size {
                        break;
                    }
                    if !request.selects(&id) || claimed.iter().any(|held| held.id() == id) {
                        continue;
                    }
                    let Some(message) = storage.get(&id) else {
                        continue;
                    };
                    if !message.is_claimable_at(now)
                        || request.destination.as_deref().is_some_and(|destination| {
                            message.destination.as_deref() != Some(destination)
                        })
                        || storage.values().any(|other| {
                            other.precedes_in_stream(message)
                                && !claimed.iter().any(|held| held.id() == other.id())
                        })
                    {
                        continue;
                    }
                    let message = storage.get_mut(&id).expect("the row was just read");
                    message.claim_at(&request.worker_id, request.lease, now)?;
                    more |= message.source_aggregate_type.is_some();
                    claimed.push(message.clone());
                }
                if !more || claimed.len() >= request.batch_size {
                    break;
                }
            }

            Ok(claimed)
        }
    }

    fn complete<'a>(
        &'a self,
        claim: &'a OutboxClaimRef,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move { self.complete_many(std::slice::from_ref(claim)).await }
    }

    /// Batched complete under a single write lock instead of one lock
    /// acquisition per claim. Same per-claim validation as [`complete`];
    /// claims before a failing one stay completed, like the serial loop.
    ///
    /// [`complete`]: OutboxStore::complete
    fn complete_many<'a>(
        &'a self,
        claims: &'a [OutboxClaimRef],
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move {
            if claims.is_empty() {
                return Ok(());
            }
            let mut storage = self
                .storage
                .write()
                .map_err(|_| RepositoryError::LockPoisoned("outbox write"))?;
            let now = crate::time::now();
            for claim in claims {
                let message = storage.get_mut(&claim.message_id).ok_or_else(|| {
                    RepositoryError::NotFound {
                        id: claim.message_id.clone(),
                    }
                })?;
                ensure_active_claim(message, Some(claim), now)?;
                storage.remove(&claim.message_id);
            }
            Ok(())
        }
    }

    fn release<'a>(
        &'a self,
        claim: &'a OutboxClaimRef,
        error: &'a str,
        retry_after: Duration,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move {
            self.update_outbox_message(&claim.message_id, |message| {
                let now = crate::time::now();
                ensure_active_claim(message, Some(claim), now)?;
                message.release(error.to_string(), now + retry_after)?;
                Ok(())
            })
        }
    }

    fn hand_back<'a>(
        &'a self,
        claim: &'a OutboxClaimRef,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move {
            self.update_outbox_message(&claim.message_id, |message| {
                let now = crate::time::now();
                ensure_active_claim(message, Some(claim), now)?;
                message.hand_back(now)?;
                Ok(())
            })
        }
    }

    fn requeue_failed<'a>(
        &'a self,
        message_id: &'a str,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move {
            self.update_outbox_message(message_id, |message| {
                if message.status != OutboxMessageStatus::Failed {
                    return Err(RepositoryError::InvalidState {
                        id: message.id().to_string(),
                        expected: "failed",
                        actual: format!("{:?}", message.status),
                    });
                }
                message.requeue()?;
                Ok(())
            })
        }
    }

    fn discard_failed<'a>(
        &'a self,
        message_id: &'a str,
    ) -> impl Future<Output = Result<String, RepositoryError>> + Send + 'a {
        async move { self.discard_failed_row(message_id) }
    }

    fn fail<'a>(
        &'a self,
        claim: &'a OutboxClaimRef,
        error: &'a str,
    ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
        async move {
            self.update_outbox_message(&claim.message_id, |message| {
                ensure_active_claim(message, Some(claim), crate::time::now())?;
                message.fail(error.to_string())?;
                Ok(())
            })
        }
    }
}

pub(crate) mod dead_letters {
    use std::future::Future;
    use std::sync::RwLockWriteGuard;
    use std::time::{Duration, SystemTime};

    use crate::dead_letters::{
        discard_refusal, ledger_command, ledger_refusal, redrive_refusal, DeadLetter,
        DeadLetterRecord, DeadLetterStatus, DeadLetterStore, RedriveOutcome, RedriveRequest,
    };
    use crate::in_memory_repo::InMemoryOutboxStore;
    use crate::repository::RepositoryError;

    /// A row of the in-memory `dead_letters` table: the record and, while it
    /// is being redriven, who holds the claim and until when.
    #[derive(Clone, Debug)]
    pub(crate) struct StoredDeadLetter {
        record: DeadLetterRecord,
        claim: Option<(String, SystemTime)>,
    }

    type Rows<'a> = RwLockWriteGuard<'a, std::collections::HashMap<String, StoredDeadLetter>>;

    impl InMemoryOutboxStore {
        fn rows(&self) -> Result<Rows<'_>, RepositoryError> {
            self.dead_letters
                .write()
                .map_err(|_| RepositoryError::LockPoisoned("dead letters"))
        }

        /// [`OutboxStore::discard_failed`] under both locks, outbox first.
        ///
        /// [`OutboxStore::discard_failed`]: crate::outbox_worker::OutboxStore::discard_failed
        pub(super) fn discard_failed_row(
            &self,
            message_id: &str,
        ) -> Result<String, RepositoryError> {
            let mut storage = self
                .storage
                .write()
                .map_err(|_| RepositoryError::LockPoisoned("outbox write"))?;
            let message = storage
                .get(message_id)
                .ok_or_else(|| RepositoryError::NotFound {
                    id: message_id.to_string(),
                })?;
            if message.status != crate::outbox::OutboxMessageStatus::Failed {
                return Err(RepositoryError::InvalidState {
                    id: message_id.to_string(),
                    expected: "failed",
                    actual: format!("{:?}", message.status),
                });
            }
            let now = crate::time::now();
            let (id, dead) = crate::outbox_worker::discarded_dead_letter(message, now);
            let mut rows = self.rows()?;
            let row = rows.entry(id.clone()).or_insert_with(|| StoredDeadLetter {
                record: DeadLetterRecord {
                    id: id.clone(),
                    dead_letter: dead,
                    status: DeadLetterStatus::Dead,
                    recorded_at: now,
                    redrive_requested_at: None,
                    redrives: 0,
                    redriven_at: None,
                    discarded_at: None,
                },
                claim: None,
            });
            let expired = row.claim.as_ref().is_some_and(|(_, until)| *until < now);
            if let Some(refusal) = discard_refusal(&row.record, expired) {
                return Err(refusal);
            }
            if row.record.status != DeadLetterStatus::Discarded {
                row.claim = None;
                row.record.status = DeadLetterStatus::Discarded;
                row.record.discarded_at = Some(now);
            }
            storage.remove(message_id);
            Ok(id)
        }
    }

    fn found<'a>(
        rows: &'a mut Rows<'_>,
        id: &str,
    ) -> Result<&'a mut StoredDeadLetter, RepositoryError> {
        rows.get_mut(id)
            .ok_or_else(|| RepositoryError::NotFound { id: id.into() })
    }

    fn claimable(row: &StoredDeadLetter, consumer: &str, now: SystemTime) -> bool {
        row.record.dead_letter.consumer == consumer
            && match row.record.status {
                DeadLetterStatus::RedriveRequested => true,
                DeadLetterStatus::Redriving => {
                    row.claim.as_ref().is_some_and(|(_, until)| *until < now)
                }
                _ => false,
            }
    }

    impl DeadLetterStore for InMemoryOutboxStore {
        fn record_dead_letter<'a>(
            &'a self,
            id: &'a str,
            dead: &'a DeadLetter,
        ) -> impl Future<Output = Result<bool, RepositoryError>> + Send + 'a {
            async move {
                let mut rows = self.rows()?;
                if rows.contains_key(id) {
                    return Ok(false);
                }
                let record = DeadLetterRecord {
                    id: id.to_owned(),
                    dead_letter: dead.clone(),
                    status: DeadLetterStatus::Dead,
                    recorded_at: crate::time::now(),
                    redrive_requested_at: None,
                    redrives: 0,
                    redriven_at: None,
                    discarded_at: None,
                };
                rows.insert(
                    id.to_owned(),
                    StoredDeadLetter {
                        record,
                        claim: None,
                    },
                );
                Ok(true)
            }
        }

        fn dead_letters(
            &self,
            status: Option<DeadLetterStatus>,
            limit: usize,
        ) -> impl Future<Output = Result<Vec<DeadLetterRecord>, RepositoryError>> + Send + '_
        {
            async move {
                let mut records = self
                    .rows()?
                    .values()
                    .map(|row| &row.record)
                    .filter(|record| status.is_none_or(|status| record.status == status))
                    .cloned()
                    .collect::<Vec<_>>();
                records.sort_by(|a, b| {
                    (a.dead_letter.failed_at_ms, &a.id).cmp(&(b.dead_letter.failed_at_ms, &b.id))
                });
                records.truncate(limit);
                Ok(records)
            }
        }

        fn dead_letter<'a>(
            &'a self,
            id: &'a str,
        ) -> impl Future<Output = Result<Option<DeadLetterRecord>, RepositoryError>> + Send + 'a
        {
            async move { Ok(self.rows()?.get(id).map(|row| row.record.clone())) }
        }

        fn request_redrive<'a>(
            &'a self,
            id: &'a str,
        ) -> impl Future<Output = Result<RedriveRequest, RepositoryError>> + Send + 'a {
            async move {
                let mut rows = self.rows()?;
                let record = &mut found(&mut rows, id)?.record;
                if let Some(refusal) = redrive_refusal(record) {
                    return Err(refusal);
                }
                if record.status != DeadLetterStatus::Dead {
                    return Ok(RedriveRequest::AlreadyRequested);
                }
                if let Some((service, command)) = ledger_command(record) {
                    let ledger = self
                        .command_ledger
                        .read()
                        .map_err(|_| RepositoryError::LockPoisoned("command ledger read"))?;
                    let answered = ledger.values().find(|row| {
                        row.key.service_id() == service
                            && row.key.command_id() == command
                            && row.state.is_replayable()
                    });
                    if let Some(row) = answered {
                        return Err(ledger_refusal(record, row.state.as_str()));
                    }
                }
                record.status = DeadLetterStatus::RedriveRequested;
                record.redrive_requested_at = Some(crate::time::now());
                Ok(RedriveRequest::Requested)
            }
        }

        fn discard_dead_letter<'a>(
            &'a self,
            id: &'a str,
        ) -> impl Future<Output = Result<(), RepositoryError>> + Send + 'a {
            async move {
                let now = crate::time::now();
                let mut rows = self.rows()?;
                let row = found(&mut rows, id)?;
                let expired = row.claim.as_ref().is_some_and(|(_, until)| *until < now);
                if let Some(refusal) = discard_refusal(&row.record, expired) {
                    return Err(refusal);
                }
                if row.record.status != DeadLetterStatus::Discarded {
                    row.claim = None;
                    row.record.status = DeadLetterStatus::Discarded;
                    row.record.discarded_at = Some(now);
                }
                Ok(())
            }
        }

        fn prune_dead_letters(
            &self,
            settled_before: SystemTime,
        ) -> impl Future<Output = Result<u64, RepositoryError>> + Send + '_ {
            async move {
                let mut rows = self.rows()?;
                let before = rows.len();
                rows.retain(|_, row| {
                    let settled = match row.record.status {
                        DeadLetterStatus::Redriven => row.record.redriven_at,
                        DeadLetterStatus::Discarded => row.record.discarded_at,
                        _ => None,
                    };
                    !settled.is_some_and(|at| at < settled_before)
                });
                Ok((before - rows.len()) as u64)
            }
        }

        fn claim_redrive<'a>(
            &'a self,
            consumer: &'a str,
            worker: &'a str,
            lease: Duration,
        ) -> impl Future<Output = Result<Option<DeadLetterRecord>, RepositoryError>> + Send + 'a
        {
            async move {
                let now = crate::time::now();
                let mut rows = self.rows()?;
                let Some(id) = rows
                    .values()
                    .filter(|row| claimable(row, consumer, now))
                    .map(|row| (row.record.redrive_requested_at, &row.record.id))
                    .min()
                    .map(|(_, id)| id.clone())
                else {
                    return Ok(None);
                };
                let row = found(&mut rows, &id)?;
                row.record.status = DeadLetterStatus::Redriving;
                row.claim = Some((worker.to_owned(), now + lease));
                Ok(Some(row.record.clone()))
            }
        }

        fn settle_redrive<'a>(
            &'a self,
            id: &'a str,
            worker: &'a str,
            outcome: &'a RedriveOutcome,
        ) -> impl Future<Output = Result<bool, RepositoryError>> + Send + 'a {
            async move {
                let mut rows = self.rows()?;
                let row = found(&mut rows, id)?;
                let holds = row.record.status == DeadLetterStatus::Redriving
                    && row
                        .claim
                        .as_ref()
                        .is_some_and(|(holder, _)| holder == worker);
                if !holds {
                    return Ok(false);
                }
                let now = crate::time::now();
                row.claim = None;
                row.record.redrives += 1;
                match outcome {
                    RedriveOutcome::Handled => {
                        row.record.status = DeadLetterStatus::Redriven;
                        row.record.redriven_at = Some(now);
                    }
                    RedriveOutcome::Failed { reason, error_kind } => {
                        let dead = &mut row.record.dead_letter;
                        row.record.status = DeadLetterStatus::Dead;
                        dead.reason = reason.clone();
                        dead.error_kind = *error_kind;
                        dead.failed_at_ms = now
                            .duration_since(SystemTime::UNIX_EPOCH)
                            .map_or(0, |since| since.as_millis() as u64);
                        dead.attempts += 1;
                    }
                }
                Ok(true)
            }
        }
    }
}
