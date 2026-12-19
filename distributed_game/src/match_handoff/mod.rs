//! Instanced match handoff: move a roster from an open-world zone onto an
//! allocated game server, keep a signed join ticket in the client's hands,
//! and fail a Spot server over inside the 120-second interruption window.
//!
//! [`MatchInstance`] is the aggregate. Commands emit [`MatchEvent`]s; the
//! instance applies them. Lifecycle:
//!
//! `Requested → Allocating → Active → FailingOver → Settled | Aborted`
//!
//! [`JoinTicket`]s are HMAC-SHA256 tokens. Verification rejects a bad
//! signature, an expired ticket, a mismatched [`MatchId`], or a stale
//! `generation` — so as soon as failover bumps generation, tickets for the
//! evicted server stop working.
//!
//! [`MatchAllocator`] is the allocation seam. [`InMemoryAllocator`] is
//! deterministic for tests; [`LocalProcessAllocator`] hands out loopback
//! endpoints; [`AgonesAllocator`] and [`FlyMachinesAllocator`] build and
//! parse the provider APIs. Native HTTP clients live behind the
//! `match-alloc` feature and `cfg(not(target_arch = "wasm32"))`.
//!
//! [`SpotFailover`] runs the interruption handoff: save a checkpoint,
//! allocate a replacement, bump generation, issue fresh tickets. A failed
//! allocation leaves the match retryable.

mod allocator;
#[cfg(feature = "cell")]
#[allow(missing_docs)]
pub mod cell;
mod failover;
mod instance;
mod ticket;

#[cfg(not(target_arch = "wasm32"))]
pub use allocator::LocalProcessAllocator;
#[cfg(all(feature = "match-alloc", not(target_arch = "wasm32")))]
pub use allocator::ReqwestJsonClient;
pub use allocator::{
    AgonesAllocator, AgonesConfig, AllocatedEndpoint, AllocationRequest, AllocationWinnerStore,
    AllocatorError, FlyMachinesAllocator, FlyMachinesConfig, InMemoryAllocator,
    InMemoryWinnerStore, JsonHttpClient, MatchAllocator, MemoryHttpClient, RecordedWinner,
};
pub use failover::{
    SpotFailover, SpotFailoverError, SpotFailoverResult, SPOT_INTERRUPTION_BUDGET_MS,
};
pub use instance::{
    allocation_attempt_id, FleetTier, MatchCheckpoint, MatchError, MatchEvent, MatchId,
    MatchInstance, MatchPhase, MatchSettlementReceipt, PlayerReward, RequestMatch, RosterEntry,
    SettlementOutcome,
};
pub use ticket::{JoinTicket, JoinTicketClaims, JoinTicketError, JoinTicketKey};
