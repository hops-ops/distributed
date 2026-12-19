//! Spot interruption failover: checkpoint, allocate a replacement, bump
//! generation, issue fresh join tickets. The coordinator is meant to finish
//! well inside [`SPOT_INTERRUPTION_BUDGET_MS`] (the EC2 120-second notice).
//! Allocation happens before the match leaves [`MatchPhase::Active`], so a
//! failed allocate can be retried; a match already [`MatchPhase::FailingOver`]
//! resumes the same handoff.

use super::allocator::{AllocationRequest, AllocatorError, MatchAllocator};
use super::instance::{MatchCheckpoint, MatchError, MatchEvent, MatchInstance, MatchPhase};
use super::ticket::{JoinTicket, JoinTicketClaims, JoinTicketKey};

/// EC2 Spot interruption notice window (milliseconds).
pub const SPOT_INTERRUPTION_BUDGET_MS: u64 = 120_000;

/// Default lifetime of a reconnect ticket issued during failover.
pub const DEFAULT_RECONNECT_TTL_MS: u64 = 60_000;

/// Why Spot failover failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpotFailoverError {
    /// Aggregate refused a command.
    Match(MatchError),
    /// Replacement allocation failed. The match stays [`MatchPhase::Active`]
    /// (or [`MatchPhase::FailingOver`] when resuming), so [`SpotFailover::execute`]
    /// can be retried.
    Allocate(AllocatorError),
    /// Match is neither [`MatchPhase::Active`] nor [`MatchPhase::FailingOver`].
    NotActive(MatchPhase),
}

impl std::fmt::Display for SpotFailoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Match(e) => write!(f, "{e}"),
            Self::Allocate(e) => write!(f, "{e}"),
            Self::NotActive(phase) => {
                write!(
                    f,
                    "spot failover requires an active or failing-over match, not {phase:?}"
                )
            }
        }
    }
}

impl std::error::Error for SpotFailoverError {}

impl From<MatchError> for SpotFailoverError {
    fn from(value: MatchError) -> Self {
        Self::Match(value)
    }
}

/// Tickets issued to the roster after a successful failover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotFailoverResult {
    /// Events recorded on the aggregate (checkpoint, failover, reconnects).
    pub events: Vec<MatchEvent>,
    /// Fresh tickets, one per roster player, bound to the new generation.
    pub tickets: Vec<(String, JoinTicket)>,
    /// Generation clients must present from now on.
    pub generation: u64,
    /// Replacement allocation id (the previous one should be released).
    pub allocation_id: String,
    /// Previous allocation id, if any.
    pub previous_allocation_id: Option<String>,
}

/// Runs the Spot `SIGTERM` / 120-second notice handoff.
#[derive(Clone, Debug)]
pub struct SpotFailover {
    /// How long a reconnect ticket stays valid (ms).
    pub ticket_ttl_ms: u64,
}

impl Default for SpotFailover {
    fn default() -> Self {
        Self {
            ticket_ttl_ms: DEFAULT_RECONNECT_TTL_MS,
        }
    }
}

impl SpotFailover {
    /// Coordinator with the default reconnect TTL.
    pub fn new() -> Self {
        Self::default()
    }

    /// Save `checkpoint`, allocate a replacement via `allocator`, bump
    /// generation and mint join tickets for every roster player.
    ///
    /// Failover intent and a stable attempt id are recorded **before** the
    /// provider is called. A failed or cancelled allocation leaves the match
    /// [`MatchPhase::FailingOver`] with that attempt, so a retry reuses the
    /// same idempotent allocator key.
    pub async fn execute<A: MatchAllocator>(
        &self,
        instance: &mut MatchInstance,
        allocator: &A,
        ticket_key: &JoinTicketKey,
        checkpoint: MatchCheckpoint,
        now_ms: u64,
    ) -> Result<SpotFailoverResult, SpotFailoverError> {
        match instance.phase() {
            MatchPhase::Active | MatchPhase::FailingOver => {}
            phase => return Err(SpotFailoverError::NotActive(phase)),
        }
        let previous_allocation_id = instance
            .endpoint()
            .map(|endpoint| endpoint.allocation_id.clone());
        let mut events = Vec::new();
        if checkpoint.generation == instance.generation() {
            events.extend(instance.save_checkpoint(checkpoint)?);
        } else if instance.phase() == MatchPhase::Active {
            return Err(MatchError::StaleCheckpoint {
                expected: instance.generation(),
                got: checkpoint.generation,
            }
            .into());
        }

        events.extend(instance.initiate_failover("spot_interruption")?);
        let attempt_id = instance.allocation_attempt().unwrap_or("").to_string();

        let request = AllocationRequest {
            match_id: instance.match_id().clone(),
            fleet_tier: instance.fleet_tier(),
            region: instance
                .endpoint()
                .map(|endpoint| endpoint.region.clone())
                .unwrap_or_default(),
            labels: Default::default(),
            attempt_id,
        };
        let endpoint = allocator
            .allocate(request)
            .await
            .map_err(SpotFailoverError::Allocate)?;
        let allocation_id = endpoint.allocation_id.clone();
        match instance.complete_failover(endpoint.clone()) {
            Ok(completed) => events.extend(completed),
            Err(error) => {
                let _ = allocator.release(&allocation_id).await;
                return Err(error.into());
            }
        }

        let generation = instance.generation();
        let expires_at_ms = now_ms.saturating_add(self.ticket_ttl_ms);
        let mut tickets = Vec::with_capacity(instance.roster().len());
        for entry in instance.roster() {
            let ticket = ticket_key.sign(&JoinTicketClaims {
                match_id: instance.match_id().clone(),
                player_id: entry.player_id.clone(),
                play_session_id: entry.play_session_id.clone(),
                endpoint: endpoint.clone(),
                generation,
                issued_at_ms: now_ms,
                expires_at_ms,
            });
            tickets.push((entry.player_id.clone(), ticket));
        }

        Ok(SpotFailoverResult {
            events,
            tickets,
            generation,
            allocation_id,
            previous_allocation_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::match_handoff::{
        FleetTier, InMemoryAllocator, JoinTicketError, MatchId, RequestMatch, RosterEntry,
    };

    fn block<T>(f: impl std::future::Future<Output = T>) -> T {
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        let mut f = std::pin::pin!(f);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    fn active_match() -> MatchInstance {
        let mut m = MatchInstance::new();
        m.request_match(RequestMatch {
            match_id: MatchId::new("m-1"),
            zone_id: "chunk.1.0".into(),
            party_id: None,
            fleet_tier: FleetTier::SpotStandard,
            roster: vec![
                RosterEntry {
                    player_id: "alice".into(),
                    play_session_id: "s-a".into(),
                },
                RosterEntry {
                    player_id: "bob".into(),
                    play_session_id: "s-b".into(),
                },
            ],
            requested_at: 1,
        })
        .unwrap();
        m.begin_allocating().unwrap();
        m.record_allocation(crate::match_handoff::AllocatedEndpoint {
            allocation_id: "old".into(),
            host: "10.0.0.1".into(),
            port: 7000,
            protocol: "udp".into(),
            region: "local".into(),
            fleet_tier: FleetTier::SpotStandard,
        })
        .unwrap();
        m
    }

    #[test]
    fn spot_failover_bumps_generation_and_old_tickets_fail() {
        let mut instance = active_match();
        let key = JoinTicketKey::new("secret");
        let old = key.sign(&JoinTicketClaims {
            match_id: MatchId::new("m-1"),
            player_id: "alice".into(),
            play_session_id: "s-a".into(),
            endpoint: instance.endpoint().unwrap().clone(),
            generation: 1,
            issued_at_ms: 1_000,
            expires_at_ms: 50_000,
        });
        assert!(key
            .verify(old.as_str(), &MatchId::new("m-1"), 1, 2_000)
            .is_ok());

        let allocator = InMemoryAllocator::new("local");
        let result = block(SpotFailover::new().execute(
            &mut instance,
            &allocator,
            &key,
            MatchCheckpoint {
                generation: 1,
                tick: 12,
                state_blob: b"state".to_vec(),
                saved_at: 2_000,
            },
            2_000,
        ))
        .unwrap();

        assert_eq!(instance.phase(), MatchPhase::Active);
        assert_eq!(result.generation, 2);
        assert_eq!(instance.generation(), 2);
        assert_eq!(result.previous_allocation_id.as_deref(), Some("old"));
        assert_eq!(result.tickets.len(), 2);
        assert!(result
            .events
            .iter()
            .any(|e| matches!(e, MatchEvent::MatchCheckpointSaved { .. })));
        assert_eq!(
            result
                .events
                .iter()
                .filter(|e| matches!(e, MatchEvent::MatchReconnectIssued { .. }))
                .count(),
            2
        );

        assert_eq!(
            key.verify(
                old.as_str(),
                &MatchId::new("m-1"),
                instance.generation(),
                2_000
            ),
            Err(JoinTicketError::StaleGeneration {
                expected: 2,
                got: 1
            })
        );
        for (_, ticket) in &result.tickets {
            key.verify(ticket.as_str(), &MatchId::new("m-1"), 2, 2_000)
                .unwrap();
        }
        assert_eq!(SPOT_INTERRUPTION_BUDGET_MS, 120_000);
        const { assert!(DEFAULT_RECONNECT_TTL_MS < SPOT_INTERRUPTION_BUDGET_MS) };
    }

    struct FailOnceAllocator {
        inner: InMemoryAllocator,
        fail_next: std::sync::atomic::AtomicBool,
    }

    impl FailOnceAllocator {
        fn new() -> Self {
            Self {
                inner: InMemoryAllocator::new("local"),
                fail_next: std::sync::atomic::AtomicBool::new(true),
            }
        }
    }

    impl MatchAllocator for FailOnceAllocator {
        fn allocate<'a>(
            &'a self,
            request: AllocationRequest,
        ) -> crate::facts::BoxFuture<
            'a,
            Result<crate::match_handoff::AllocatedEndpoint, AllocatorError>,
        > {
            Box::pin(async move {
                if self
                    .fail_next
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    return Err(AllocatorError("no warm ready pod".into()));
                }
                self.inner.allocate(request).await
            })
        }

        fn release<'a>(
            &'a self,
            allocation_id: &'a str,
        ) -> crate::facts::BoxFuture<'a, Result<(), AllocatorError>> {
            self.inner.release(allocation_id)
        }
    }

    fn checkpoint() -> MatchCheckpoint {
        MatchCheckpoint {
            generation: 1,
            tick: 12,
            state_blob: b"state".to_vec(),
            saved_at: 2_000,
        }
    }

    #[test]
    fn allocation_failure_leaves_the_match_retryable() {
        let mut instance = active_match();
        let key = JoinTicketKey::new("secret");
        let allocator = FailOnceAllocator::new();
        let first = block(SpotFailover::new().execute(
            &mut instance,
            &allocator,
            &key,
            checkpoint(),
            2_000,
        ));
        assert!(matches!(first, Err(SpotFailoverError::Allocate(_))));
        assert_eq!(instance.phase(), MatchPhase::FailingOver);
        assert_eq!(instance.generation(), 1);
        assert_eq!(instance.allocation_attempt(), Some("m-1:2"));
        assert_eq!(instance.checkpoint().unwrap().tick, 12);

        let result = block(SpotFailover::new().execute(
            &mut instance,
            &allocator,
            &key,
            checkpoint(),
            2_100,
        ))
        .unwrap();
        assert_eq!(instance.phase(), MatchPhase::Active);
        assert_eq!(result.generation, 2);
        assert_eq!(result.tickets.len(), 2);
    }

    #[test]
    fn execute_resumes_a_match_already_failing_over() {
        let mut instance = active_match();
        instance.save_checkpoint(checkpoint()).unwrap();
        instance.initiate_failover("spot_interruption").unwrap();
        assert_eq!(instance.phase(), MatchPhase::FailingOver);

        let key = JoinTicketKey::new("secret");
        let allocator = InMemoryAllocator::new("local");
        let result = block(SpotFailover::new().execute(
            &mut instance,
            &allocator,
            &key,
            checkpoint(),
            2_000,
        ))
        .unwrap();
        assert_eq!(instance.phase(), MatchPhase::Active);
        assert_eq!(result.generation, 2);
        assert!(!result
            .events
            .iter()
            .any(|e| matches!(e, MatchEvent::MatchFailoverInitiated { .. })));
    }

    struct LoseResponseAllocator {
        inner: InMemoryAllocator,
        lose_next: std::sync::atomic::AtomicBool,
        allocations: std::sync::atomic::AtomicUsize,
    }

    impl MatchAllocator for LoseResponseAllocator {
        fn allocate<'a>(
            &'a self,
            request: AllocationRequest,
        ) -> crate::facts::BoxFuture<
            'a,
            Result<crate::match_handoff::AllocatedEndpoint, AllocatorError>,
        > {
            Box::pin(async move {
                let endpoint = self.inner.allocate(request).await?;
                self.allocations
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if self
                    .lose_next
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    return Err(AllocatorError("response lost after accept".into()));
                }
                Ok(endpoint)
            })
        }

        fn release<'a>(
            &'a self,
            allocation_id: &'a str,
        ) -> crate::facts::BoxFuture<'a, Result<(), AllocatorError>> {
            self.inner.release(allocation_id)
        }
    }

    #[test]
    fn lost_allocation_response_retries_the_same_attempt() {
        let mut instance = active_match();
        let key = JoinTicketKey::new("secret");
        let allocator = LoseResponseAllocator {
            inner: InMemoryAllocator::new("local"),
            lose_next: std::sync::atomic::AtomicBool::new(true),
            allocations: std::sync::atomic::AtomicUsize::new(0),
        };
        let first = block(SpotFailover::new().execute(
            &mut instance,
            &allocator,
            &key,
            checkpoint(),
            2_000,
        ));
        assert!(matches!(first, Err(SpotFailoverError::Allocate(_))));
        assert_eq!(instance.phase(), MatchPhase::FailingOver);
        assert_eq!(allocator.inner.live().len(), 1);
        let first_id = allocator.inner.live()[0].allocation_id.clone();

        let result = block(SpotFailover::new().execute(
            &mut instance,
            &allocator,
            &key,
            checkpoint(),
            2_100,
        ))
        .unwrap();
        assert_eq!(result.allocation_id, first_id);
        assert_eq!(allocator.inner.live().len(), 1);
        assert_eq!(instance.generation(), 2);
    }
}
