//! Per-player sequenced input buffers.
//!
//! Clients number inputs with a strictly increasing sequence starting at 1.
//! The buffer keeps inputs ordered by sequence, drops duplicates and inputs at
//! or below the last processed sequence, and is bounded (overflow drops the
//! oldest queued input so latency stays bounded). The zone consumes inputs
//! during a tick with a [`ConsumePolicy`]; the highest consumed sequence
//! becomes the **ack** sent back in every Delta so a predicting client can
//! discard confirmed inputs and replay the rest (reconciliation).
//!
//! Sanitizing (clamping/validating game input) happens before buffering via
//! [`Zone::sanitize_input`](crate::Zone::sanitize_input).

use std::collections::VecDeque;
use std::time::Duration;

/// How a tick consumes queued inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsumePolicy {
    /// Oldest queued input only (one input per tick; lockstep-style).
    Next,
    /// Newest queued input; older queued inputs are discarded but acked.
    Latest,
    /// Every queued input in sequence order.
    Drain,
}

/// Outcome of offering an input to a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// Queued.
    Accepted,
    /// Same sequence already queued.
    Duplicate,
    /// Sequence at or below the last processed sequence.
    Stale,
    /// Queued after dropping the oldest queued input (buffer full).
    AcceptedDroppedOldest,
    /// Rejected by the zone's sanitize hook.
    Rejected,
    /// Sender is not an admitted player.
    UnknownClient,
}

/// One buffered input.
#[derive(Debug, Clone, PartialEq)]
pub struct SequencedInput<I> {
    /// Client sequence (>= 1).
    pub seq: u32,
    /// Client's predicted tick when the input was sampled (informational).
    pub client_tick: u32,
    /// Sanitized game input.
    pub input: I,
}

/// Bounded, deduplicating, ordered input queue for one player.
#[derive(Debug, Clone)]
pub struct InputBuffer<I> {
    queue: VecDeque<SequencedInput<I>>,
    capacity: usize,
    last_processed: u32,
    /// Highest sequence that will never run (see [`discard`](Self::discard)).
    discarded: u32,
    dropped: u64,
}

impl<I> InputBuffer<I> {
    /// Buffer holding at most `capacity` (>= 1) inputs.
    pub fn new(capacity: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            capacity: capacity.max(1),
            last_processed: 0,
            discarded: 0,
            dropped: 0,
        }
    }

    /// Highest consumed or discarded sequence (0 = none). Sent to the client
    /// as `ack_seq`.
    pub fn last_processed(&self) -> u32 {
        self.last_processed
    }

    /// Queued input count.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// True when nothing is queued.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Inputs dropped by overflow so far.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Check whether `seq` would be accepted, without inserting.
    pub fn precheck(&self, seq: u32) -> Option<PushOutcome> {
        if seq <= self.last_processed {
            return Some(PushOutcome::Stale);
        }
        if self.queue.iter().any(|queued| queued.seq == seq) {
            return Some(PushOutcome::Duplicate);
        }
        None
    }

    /// Insert in sequence order.
    pub fn push(&mut self, seq: u32, client_tick: u32, input: I) -> PushOutcome {
        if let Some(outcome) = self.precheck(seq) {
            return outcome;
        }
        let position = self
            .queue
            .iter()
            .position(|queued| queued.seq > seq)
            .unwrap_or(self.queue.len());
        self.queue.insert(
            position,
            SequencedInput {
                seq,
                client_tick,
                input,
            },
        );
        if self.queue.len() > self.capacity {
            self.queue.pop_front();
            self.dropped += 1;
            return PushOutcome::AcceptedDroppedOldest;
        }
        PushOutcome::Accepted
    }

    /// Acknowledge an input that will never run, once those queued before it
    /// have run: a client that waits for its answers would wait forever.
    pub(crate) fn discard(&mut self, seq: u32) {
        self.discarded = self.discarded.max(seq);
        self.ack_discarded();
    }

    fn ack_discarded(&mut self) {
        let next = self.queue.front().map(|queued| queued.seq);
        if next.is_none_or(|seq| seq > self.discarded) {
            self.last_processed = self.last_processed.max(self.discarded);
        }
    }

    /// The one-command path used by paced loops, without allocating a Vec.
    pub(crate) fn take_next(&mut self) -> Option<SequencedInput<I>> {
        let input = self.queue.pop_front()?;
        self.last_processed = input.seq;
        self.ack_discarded();
        Some(input)
    }

    /// Consume per `policy`, advancing the ack to the highest consumed or
    /// discarded sequence.
    pub fn take(&mut self, policy: ConsumePolicy) -> Vec<SequencedInput<I>> {
        let taken: Vec<_> = match policy {
            ConsumePolicy::Next => return self.take_next().into_iter().collect(),
            ConsumePolicy::Drain => self.queue.drain(..).collect(),
            ConsumePolicy::Latest => {
                let latest = self.queue.pop_back();
                self.queue.clear();
                latest.into_iter().collect()
            }
        };
        if let Some(last) = taken.last() {
            self.last_processed = self.last_processed.max(last.seq);
        }
        self.ack_discarded();
        taken
    }

    /// Reset the queue (keeps the ack so stale resends are still rejected).
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// Start a new sequence space (a new client session numbers its inputs
    /// from 1 again): clears the queue and the last processed sequence.
    pub fn reset_sequence(&mut self) {
        self.queue.clear();
        self.last_processed = 0;
        self.discarded = 0;
    }
}

/// Portable pacing state. Include [`InputCredits::snapshot`] in the game's
/// signed handoff payload and restore it with [`InputCredits::resume`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, crate::GameRecord)]
pub struct InputCreditState {
    credits: u32,
    catch_up: u32,
    milli_ticks: u16,
}

impl InputCreditState {
    fn fresh(credits: u32) -> Self {
        Self {
            credits,
            catch_up: 0,
            milli_ticks: 0,
        }
    }

    fn accrue(&mut self, milli_ticks: u128, capacity: u32) {
        // Integer thousandths of a command frame survive even short hops.
        // Clamp before narrowing, including unspent credit from earlier
        // hops and any steps the live host dropped.
        let total = u128::from(self.catch_up) * 1000 + u128::from(self.milli_ticks) + milli_ticks;
        let bounded = total.min(u128::from(capacity) * 1000);
        self.catch_up = (bounded / 1000) as u32;
        self.milli_ticks = (bounded % 1000) as u16;
    }
}

#[derive(Debug, Clone)]
struct ReplayCredits {
    client: crate::ClientId,
    started: Option<Duration>,
    overflow: u32,
    /// Committed to this client's queued replay until spent or handed off.
    funded: u32,
}

#[derive(Debug, Clone)]
struct Bank {
    state: InputCreditState,
    tick: u64,
    advance: Option<Duration>,
    remaining: u32,
    accounted_through: Duration,
    /// Earned time after this fixed step, available only if departing
    /// during the current advance (milli_ticks, input capacity).
    handoff_tail: Option<(u128, u32)>,
    /// Regular credits that overflowed between handoff admission and
    /// consuming the first replayed input. Only fund queued commands.
    replay: Option<ReplayCredits>,
}

impl Bank {
    fn new(state: InputCreditState, tick: u64) -> Self {
        Self {
            state,
            tick,
            advance: None,
            remaining: 0,
            accounted_through: Duration::ZERO,
            handoff_tail: None,
            replay: None,
        }
    }
}

/// Server-side input pacing: a player earns one input credit per tick (up
/// to `max`, the burst it may bank) and spends one per consumed input, so a
/// client can never simulate faster than real time by sending more inputs,
/// while jitter bursts (several inputs in one tick after a gap) are still
/// absorbed. Pair with a client sending one input per tick (the JS SDK's
/// `InputPacer`). New players start with a full bank.
///
/// ```ignore
/// fn on_tick(&mut self, ctx: &mut Ctx<'_, Self>) {
///     for player in self.players.keys().copied().collect::<Vec<_>>() {
///         for input in self.credits.take(ctx, player) { /* step one command frame */ }
///     }
/// }
/// fn on_leave(&mut self, _: &mut Ctx<'_, Self>, player: PlayerId, _: LeaveReason) {
///     self.credits.remove(player);
/// }
/// ```
#[derive(Debug, Clone)]
pub struct InputCredits {
    max: u32,
    max_per_advance: Option<u32>,
    bank: std::collections::BTreeMap<crate::PlayerId, Bank>,
}

impl InputCredits {
    /// Bank at most `max` (>= 1) credits per player.
    pub fn new(max: u32) -> Self {
        Self {
            max: max.max(1),
            max_per_advance: None,
            bank: std::collections::BTreeMap::new(),
        }
    }

    /// Bank time in transit, dropped host ticks and time waiting for the
    /// first input after a handoff, up to one input queue.
    /// Limit total commands per player across **all** ticks of one host
    /// advance (minimum one). Only queued commands are simulated. No motion
    /// is inferred from time spent in transit.
    pub fn with_handoff(mut self, max_per_advance: u32) -> Self {
        self.max_per_advance = Some(max_per_advance.max(1));
        self
    }

    /// Credit ceiling.
    pub fn max(&self) -> u32 {
        self.max
    }

    /// Regular credits banked, excluding catch-up (a new player has `max`).
    pub fn credits(&self, player: crate::PlayerId) -> u32 {
        self.snapshot(player).credits
    }

    /// Capture the balance after consuming the command that crossed a seam,
    /// including local time through the signed departure's clock sample.
    pub fn snapshot(&self, player: crate::PlayerId) -> InputCreditState {
        self.bank
            .get(&player)
            .map(|b| {
                let mut state = b.state;
                // Only a signed handoff carries the unconsumed queue forward.
                // Rebinding a client locally resets the queue and its funding.
                if let Some(replay) = &b.replay {
                    state.catch_up += replay.funded;
                }
                if let Some((tail, capacity)) = b.handoff_tail {
                    state.accrue(tail, capacity);
                }
                state
            })
            .unwrap_or_else(|| InputCreditState::fresh(self.max))
    }

    /// Restore the balance and credit time in transit at the receiving
    /// host's tick rate, up to one input queue. Returns false without
    /// [`Self::with_handoff`] or outside this player's
    /// [`on_handoff_join`](crate::Zone::on_handoff_join) callback.
    pub fn resume<Z: crate::Zone>(
        &mut self,
        ctx: &crate::Ctx<'_, Z>,
        player: crate::PlayerId,
        mut state: InputCreditState,
    ) -> bool {
        let (Some(_), Some((elapsed, rate))) = (self.max_per_advance, ctx.handoff_timing(player))
        else {
            return false;
        };
        state.credits = state.credits.min(self.max);
        state.accrue(elapsed.as_millis() * u128::from(rate), ctx.input_capacity());
        let mut bank = Bank::new(state, ctx.tick());
        bank.replay = ctx.input_client(player).map(|client| ReplayCredits {
            client,
            started: None,
            overflow: 0,
            funded: 0,
        });
        self.bank.insert(player, bank);
        true
    }

    /// Consume and acknowledge at most one queued command. Call in a loop
    /// when a command can cause a handoff. A successful [`crate::Ctx::handoff`]
    /// stops further consumption, so later commands remain available for
    /// client replay in the next zone.
    pub fn take_next<Z: crate::Zone>(
        &mut self,
        ctx: &mut crate::Ctx<'_, Z>,
        player: crate::PlayerId,
    ) -> Option<SequencedInput<Z::Input>> {
        if ctx.handoff_pending(player) {
            return None;
        }
        let bank = self
            .bank
            .entry(player)
            .or_insert_with(|| Bank::new(InputCreditState::fresh(self.max), 0));
        if bank
            .replay
            .as_ref()
            .is_some_and(|r| ctx.input_client(player) != Some(r.client))
        {
            bank.replay = None;
        }
        if bank.tick != ctx.tick() {
            bank.tick = ctx.tick();
            if self.max_per_advance.is_some() {
                let capacity = ctx.input_capacity();
                let (live, tail) = ctx.live_input_milli_ticks(player, &mut bank.accounted_through);
                bank.handoff_tail = Some((tail, capacity));
                let mut earned = live + u128::from(bank.state.milli_ticks);
                bank.state.milli_ticks = 0;
                // One regular credit per step, with additional elapsed
                // time from dropped steps banked as catch-up.
                if earned >= 1000 {
                    if bank.state.credits < self.max {
                        bank.state.credits += 1;
                    } else if let Some(replay) =
                        bank.replay.as_mut().filter(|r| r.started.is_none())
                    {
                        replay.overflow = replay.overflow.saturating_add(1);
                    }
                    earned -= 1000;
                }
                bank.state.accrue(earned, capacity);
                if let Some(replay) = &mut bank.replay {
                    let spare = capacity
                        .saturating_sub(bank.state.catch_up)
                        .saturating_sub(u32::from(bank.state.milli_ticks != 0));
                    replay.funded = replay.funded.min(spare);
                    replay.overflow = replay.overflow.min(spare - replay.funded);
                }
            } else {
                bank.state.credits = bank.state.credits.saturating_add(1).min(self.max);
            }
        }
        // The host samples its clock once for the entire advance.
        if bank.advance != Some(ctx.now()) {
            bank.advance = Some(ctx.now());
            bank.remaining = self.max_per_advance.unwrap_or(u32::MAX);
        }
        if let Some(replay) = &mut bank.replay {
            // WebSocket messages in one replay can straddle a host wake.
            // Allow the normal jitter window for the rest to arrive. Once
            // it closes, honor only demand already backed by queued inputs.
            let queued = ctx.queued_inputs(player);
            let expired = replay.started.is_some_and(|start| {
                ctx.now().saturating_sub(start) > ctx.dt().saturating_mul(self.max)
            });
            if expired {
                replay.overflow = 0;
            } else if queued > 0 {
                replay.started.get_or_insert(ctx.now());
                let banked = bank
                    .state
                    .credits
                    .saturating_add(bank.state.catch_up)
                    .saturating_add(replay.funded);
                let extra = replay.overflow.min(queued.saturating_sub(banked));
                replay.funded += extra;
                replay.overflow -= extra;
            }
            if replay.started.is_some() && replay.overflow == 0 && replay.funded == 0 {
                bank.replay = None;
            }
        }
        if bank.remaining == 0 {
            return None;
        }
        let credit = if bank.state.credits > 0 {
            &mut bank.state.credits
        } else if bank.state.catch_up > 0 {
            &mut bank.state.catch_up
        } else {
            &mut bank.replay.as_mut().filter(|r| r.funded > 0)?.funded
        };
        let input = ctx.take_next_input(player)?;
        bank.remaining -= 1;
        *credit -= 1;
        Some(input)
    }

    /// Earn this tick's credit, then consume queued inputs oldest first
    /// while credits last. Call once per player per tick.
    pub fn take<Z: crate::Zone>(
        &mut self,
        ctx: &mut crate::Ctx<'_, Z>,
        player: crate::PlayerId,
    ) -> Vec<SequencedInput<Z::Input>> {
        std::iter::from_fn(|| self.take_next(ctx, player)).collect()
    }

    /// Forget a player (on leave).
    pub fn remove(&mut self, player: crate::PlayerId) {
        self.bank.remove(&player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupes_orders_and_acks() {
        let mut buf = InputBuffer::new(8);
        assert_eq!(buf.push(2, 0, 'b'), PushOutcome::Accepted);
        assert_eq!(buf.push(1, 0, 'a'), PushOutcome::Accepted);
        assert_eq!(buf.push(2, 0, 'x'), PushOutcome::Duplicate);
        let next = buf.take(ConsumePolicy::Next);
        assert_eq!(next[0].input, 'a');
        assert_eq!(buf.last_processed(), 1);
        assert_eq!(buf.push(1, 0, 'z'), PushOutcome::Stale);
        assert_eq!(buf.take(ConsumePolicy::Drain).len(), 1);
        assert_eq!(buf.last_processed(), 2);
    }

    #[test]
    fn latest_discards_but_acks_older() {
        let mut buf = InputBuffer::new(8);
        for seq in 1..=5 {
            buf.push(seq, 0, seq);
        }
        let taken = buf.take(ConsumePolicy::Latest);
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].input, 5);
        assert_eq!(buf.last_processed(), 5);
        assert!(buf.is_empty());
    }

    #[test]
    fn a_discarded_input_is_acked_once_the_queue_before_it_has_run() {
        for policy in [
            ConsumePolicy::Next,
            ConsumePolicy::Drain,
            ConsumePolicy::Latest,
        ] {
            let mut buf = InputBuffer::new(8);
            buf.push(1, 0, ());
            buf.discard(2);
            assert_eq!(buf.last_processed(), 0, "input 1 still has to run");
            buf.take(policy);
            assert_eq!(buf.last_processed(), 2, "{policy:?}");
            assert_eq!(buf.push(2, 0, ()), PushOutcome::Stale);
            buf.discard(3);
            assert_eq!(buf.last_processed(), 3, "nothing is queued");
        }
    }

    #[test]
    fn a_new_session_forgets_what_was_discarded() {
        let mut buf = InputBuffer::new(8);
        buf.push(1, 0, ());
        buf.discard(9);
        buf.reset_sequence();
        buf.push(1, 0, ());
        buf.take_next();
        assert_eq!(buf.last_processed(), 1);
    }

    #[test]
    fn bounded_drops_oldest() {
        let mut buf = InputBuffer::new(2);
        buf.push(1, 0, ());
        buf.push(2, 0, ());
        assert_eq!(buf.push(3, 0, ()), PushOutcome::AcceptedDroppedOldest);
        assert_eq!(buf.len(), 2);
        assert_eq!(buf.dropped(), 1);
        let seqs: Vec<_> = buf
            .take(ConsumePolicy::Drain)
            .iter()
            .map(|i| i.seq)
            .collect();
        assert_eq!(seqs, vec![2, 3]);
    }
}
