//! The [`Saga`] aggregate: an event-sourced process manager.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::marker::PhantomData;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::message::{
    SagaMessage, SagaPhase, SagaSignal, META_ATTEMPT, META_MEMBER, META_PHASE, META_REPLY_TO,
    META_SAGA_ID, META_SAGA_TYPE, META_STEP,
};
use super::timeout::{SagaTimeout, SAGA_TIMEOUT_SCHEDULE};
use super::{SagaDefinition, SagaError};
use crate::aggregate::Aggregate;
use crate::entity::{Entity, EventRecord};
use crate::outbox::OutboxMessage;
use crate::schedule::{Schedule, ScheduleWrite};

/// Lifecycle of a saga.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SagaStatus {
    /// No `started` event yet.
    #[default]
    NotStarted,
    /// Executing forward steps.
    Running,
    /// A step failed or timed out; undoing completed steps in reverse.
    Compensating,
    /// Every step succeeded.
    Completed,
    /// A step failed and every applied step was compensated.
    Compensated,
    /// A compensation exhausted its attempts; needs operator attention.
    Stuck,
}

impl SagaStatus {
    /// Completed, compensated or stuck: no further messages are acted on.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            SagaStatus::Completed | SagaStatus::Compensated | SagaStatus::Stuck
        )
    }
}

/// Why the forward path stopped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SagaFailure {
    pub step: String,
    pub reason: String,
    pub timed_out: bool,
}

/// The command (or fan-out) currently awaited.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SagaCursor {
    pub step: u32,
    pub phase: SagaPhase,
    pub attempt: u32,
    pub deadline: SystemTime,
    /// Members dispatched by a fan-out action (`0` for a single command).
    pub fan_out: u32,
    /// Fan-out member a compensation undoes (`None` for single steps).
    pub member: Option<u32>,
}

/// Settlement of the fan-out step currently awaited.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SagaFanOut {
    pub members: u32,
    pub succeeded: BTreeSet<u32>,
    pub rejected: BTreeMap<u32, String>,
    pub timed_out: BTreeSet<u32>,
}

impl SagaFanOut {
    fn new(members: u32) -> Self {
        Self {
            members,
            ..Self::default()
        }
    }

    /// Whether `member` has replied or timed out.
    pub fn is_settled(&self, member: u32) -> bool {
        self.succeeded.contains(&member)
            || self.rejected.contains_key(&member)
            || self.timed_out.contains(&member)
    }

    /// Whether every member has replied or timed out.
    pub fn all_settled(&self) -> bool {
        (self.succeeded.len() + self.rejected.len() + self.timed_out.len()) as u32 >= self.members
    }

    /// Members that applied or may have (timed out): what compensation undoes.
    pub fn maybe_applied(&self) -> BTreeSet<u32> {
        self.succeeded.union(&self.timed_out).copied().collect()
    }
}

/// Persisted saga events. Event names are `saga.<variant>`; payloads are the
/// bitcode-encoded variant.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum SagaEvent<T> {
    Started {
        data: T,
    },
    Dispatched {
        cursor: SagaCursor,
    },
    StepSucceeded {
        step: u32,
        message_id: String,
        output: Vec<u8>,
    },
    StepFailed {
        step: u32,
        message_id: String,
        reason: String,
        timed_out: bool,
    },
    CompensationSucceeded {
        step: u32,
        member: Option<u32>,
        message_id: String,
    },
    CompensationFailed {
        step: u32,
        member: Option<u32>,
        message_id: String,
        reason: String,
    },
    Completed,
    Compensated,
    Stuck {
        reason: String,
    },
    MemberSucceeded {
        step: u32,
        member: u32,
        message_id: String,
        output: Vec<u8>,
    },
    MemberFailed {
        step: u32,
        member: u32,
        message_id: String,
        reason: String,
        timed_out: bool,
    },
    FanOutSettled {
        step: u32,
    },
    // Append to preserve the bitcode discriminants and payloads of older streams.
    CompensationResolved {
        step: u32,
        member: Option<u32>,
        message_id: String,
        output: Vec<u8>,
        resume: bool,
    },
}

impl<T> SagaEvent<T> {
    fn name(&self) -> &'static str {
        match self {
            SagaEvent::Started { .. } => "saga.started",
            SagaEvent::Dispatched { .. } => "saga.dispatched",
            SagaEvent::StepSucceeded { .. } => "saga.step_succeeded",
            SagaEvent::StepFailed { .. } => "saga.step_failed",
            SagaEvent::CompensationSucceeded { .. } => "saga.compensation_succeeded",
            SagaEvent::CompensationResolved { .. } => "saga.compensation_resolved",
            SagaEvent::CompensationFailed { .. } => "saga.compensation_failed",
            SagaEvent::Completed => "saga.completed",
            SagaEvent::Compensated => "saga.compensated",
            SagaEvent::Stuck { .. } => "saga.stuck",
            SagaEvent::MemberSucceeded { .. } => "saga.member_succeeded",
            SagaEvent::MemberFailed { .. } => "saga.member_failed",
            SagaEvent::FanOutSettled { .. } => "saga.fan_out_settled",
        }
    }
}

/// How a message was handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SagaOutcome {
    /// New events were recorded (and possibly commands emitted, the timer
    /// re-armed or cancelled).
    Applied,
    /// This message id was already processed: nothing to do, ack it.
    Duplicate,
    /// Stale or irrelevant (late reply, superseded timeout, terminal saga): ack it.
    Ignored,
}

/// Result of a saga transition: commit the aggregate together with
/// `messages` (commands to participants) and `timer` in one transaction.
#[derive(Debug)]
pub struct SagaTransition {
    pub outcome: SagaOutcome,
    pub messages: Vec<OutboxMessage>,
    /// The saga's timeout schedule ([`SAGA_TIMEOUT_SCHEDULE`]): armed at the
    /// deadline of a new dispatch, cancelled when the saga ends, `None` when
    /// it stays as it was.
    pub timer: Option<ScheduleWrite>,
}

impl SagaTransition {
    fn unchanged(outcome: SagaOutcome) -> Self {
        Self {
            outcome,
            messages: Vec::new(),
            timer: None,
        }
    }
}

/// An event-sourced saga / process manager for definition `D`.
///
/// `Saga<D>` is an ordinary [`Aggregate`]: load and commit it with any
/// repository (`repo.aggregate::<Saga<D>>()`). Its methods record events
/// and *return* the outbox messages and the timeout schedule write to commit
/// alongside them, in one batch ([`SagaRunner`](super::SagaRunner) does
/// exactly that).
///
/// Idempotency: every reply id that changed state is stored in the saga, so
/// a redelivery is reported as [`SagaOutcome::Duplicate`] and emits nothing;
/// a timeout for a dispatch the saga no longer awaits is ignored. Optimistic
/// stream versions fence concurrent handlers.
pub struct Saga<D: SagaDefinition> {
    entity: Entity,
    data: D::Data,
    status: SagaStatus,
    cursor: Option<SagaCursor>,
    /// Steps that took (or may have taken) effect, oldest first — the
    /// compensation stack.
    applied: Vec<u32>,
    /// For fan-out steps on the stack: the members still to compensate.
    applied_members: BTreeMap<u32, BTreeSet<u32>>,
    /// Settlement of the fan-out action currently awaited.
    fan_out: Option<SagaFanOut>,
    /// Last attempt consumed by a recovered timeout. A later unwind gets
    /// fresh wire IDs and a full retry budget without changing the cursor format.
    recovered_attempts: BTreeMap<u32, u32>,
    failure: Option<SagaFailure>,
    processed: BTreeSet<String>,
    _definition: PhantomData<fn() -> D>,
}

impl<D: SagaDefinition> Default for Saga<D> {
    fn default() -> Self {
        Self {
            entity: Entity::default(),
            data: D::Data::default(),
            status: SagaStatus::NotStarted,
            cursor: None,
            applied: Vec::new(),
            applied_members: BTreeMap::new(),
            fan_out: None,
            recovered_attempts: BTreeMap::new(),
            failure: None,
            processed: BTreeSet::new(),
            _definition: PhantomData,
        }
    }
}

impl<D: SagaDefinition> fmt::Debug for Saga<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Saga")
            .field("type", &D::SAGA_TYPE)
            .field("id", &self.entity.id())
            .field("status", &self.status)
            .field("cursor", &self.cursor)
            .field("applied", &self.applied)
            .field("applied_members", &self.applied_members)
            .field("fan_out", &self.fan_out)
            .field("failure", &self.failure)
            .finish()
    }
}

impl<D: SagaDefinition> Aggregate for Saga<D> {
    type ReplayError = SagaError;

    fn aggregate_type() -> &'static str {
        D::SAGA_TYPE
    }

    fn entity(&self) -> &Entity {
        &self.entity
    }

    fn entity_mut(&mut self) -> &mut Entity {
        &mut self.entity
    }

    fn replay_event(&mut self, event: &EventRecord) -> Result<(), SagaError> {
        let event: SagaEvent<D::Data> = event.decode()?;
        self.apply(event);
        Ok(())
    }
}

impl<D: SagaDefinition> Saga<D> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn id(&self) -> &str {
        self.entity.id()
    }

    pub fn status(&self) -> SagaStatus {
        self.status
    }

    pub fn data(&self) -> &D::Data {
        &self.data
    }

    /// The command currently awaited, if any.
    pub fn cursor(&self) -> Option<&SagaCursor> {
        self.cursor.as_ref()
    }

    /// Why the forward path stopped, once it has.
    pub fn failure(&self) -> Option<&SagaFailure> {
        self.failure.as_ref()
    }

    /// Names of the steps currently on the compensation stack.
    pub fn applied_steps(&self) -> Vec<&'static str> {
        self.applied
            .iter()
            .filter_map(|index| D::steps().get(*index as usize).map(|step| step.name))
            .collect()
    }

    /// Settlement of the fan-out action currently awaited, if any.
    pub fn fan_out(&self) -> Option<&SagaFanOut> {
        self.fan_out.as_ref()
    }

    /// Members of fan-out step `step` still on the compensation stack.
    pub fn applied_members(&self, step: &str) -> Option<&BTreeSet<u32>> {
        step_index::<D>(step).and_then(|index| self.applied_members.get(&index))
    }

    /// Whether `message_id` has already been processed.
    pub fn has_processed(&self, message_id: &str) -> bool {
        self.processed.contains(message_id)
    }

    // ---------------------------------------------------------------------
    // Commands
    // ---------------------------------------------------------------------

    /// Start the saga and dispatch its first step. Starting an already
    /// started saga is a no-op [`SagaOutcome::Duplicate`].
    pub fn start(
        &mut self,
        saga_id: impl Into<String>,
        data: D::Data,
        now: SystemTime,
    ) -> Result<SagaTransition, SagaError> {
        if self.status != SagaStatus::NotStarted {
            return Ok(SagaTransition::unchanged(SagaOutcome::Duplicate));
        }
        let saga_id = saga_id.into();
        if saga_id.is_empty() {
            return Err(SagaError::Definition("saga id must not be empty".into()));
        }
        self.entity.set_id(&saga_id);
        self.entity.set_correlation_id(saga_id);
        let mut messages = Vec::new();
        self.record(SagaEvent::Started { data })?;
        self.advance_from(0, now, &mut messages)?;
        self.applied(None, messages)
    }

    /// React to a participant reply. See [`SagaOutcome`] for the no-op cases.
    pub fn handle(
        &mut self,
        message: &SagaMessage,
        now: SystemTime,
    ) -> Result<SagaTransition, SagaError> {
        if self.status == SagaStatus::NotStarted {
            return Err(SagaError::NotStarted);
        }
        if message.saga_type != D::SAGA_TYPE || message.saga_id != self.id() {
            return Err(SagaError::Malformed(format!(
                "message for {}/{} delivered to {}/{}",
                message.saga_type,
                message.saga_id,
                D::SAGA_TYPE,
                self.id()
            )));
        }
        if self.processed.contains(&message.message_id) {
            return Ok(SagaTransition::unchanged(SagaOutcome::Duplicate));
        }
        if self.status.is_terminal() {
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        }
        let Some(cursor) = self.cursor.clone() else {
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        };
        let Some(step) = step_index::<D>(&message.step) else {
            return Err(SagaError::Malformed(format!(
                "unknown saga step `{}`",
                message.step
            )));
        };
        if step != cursor.step || message.phase != cursor.phase {
            // A late reply/timer for a step we already moved past.
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        }
        if message.attempt > cursor.attempt
            || (cursor.phase == SagaPhase::Compensation
                && message.attempt <= self.recovered_attempts.get(&step).copied().unwrap_or(0))
        {
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        }
        let current_attempt = message.attempt == cursor.attempt;
        let mut messages = Vec::new();
        let id = message.message_id.clone();
        if cursor.phase == SagaPhase::Action && cursor.fan_out > 0 {
            return self.handle_member(step, cursor, message, now);
        }
        if message.member != cursor.member {
            // A reply for another member's compensation, or a fan-out reply
            // delivered to a single-command step.
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        }
        match (cursor.phase, &message.signal) {
            (SagaPhase::Action, SagaSignal::Succeeded { output }) => {
                self.record(SagaEvent::StepSucceeded {
                    step,
                    message_id: id,
                    output: output.clone(),
                })?;
                self.advance_from(step as usize + 1, now, &mut messages)?;
            }
            (SagaPhase::Action, SagaSignal::Failed { reason }) if current_attempt => {
                self.record(SagaEvent::StepFailed {
                    step,
                    message_id: id,
                    reason: reason.clone(),
                    timed_out: false,
                })?;
                self.compensate_next(now, &mut messages)?;
            }
            (SagaPhase::Compensation, SagaSignal::Succeeded { output }) => {
                let name = D::steps()[step as usize].name;
                // Decide without mutating the live aggregate. The event fold
                // owns all state changes, including the definition's data.
                let resume = D::on_compensation_succeeded(
                    name,
                    cursor.member.unwrap_or(0) as usize,
                    &mut self.data.clone(),
                    output,
                ) == super::CompensationFollowUp::ResumeForward;
                if resume
                    && (cursor.member.is_some()
                        || !self
                            .failure
                            .as_ref()
                            .is_some_and(|f| f.timed_out && f.step == name))
                {
                    return Err(SagaError::Definition(format!(
                        "only the timed-out single action can resume forward, got `{name}`"
                    )));
                }
                self.record(SagaEvent::CompensationResolved {
                    step,
                    member: cursor.member,
                    message_id: id,
                    output: output.clone(),
                    resume,
                })?;
                if resume {
                    self.advance_from(step as usize + 1, now, &mut messages)?;
                } else {
                    self.compensate_next(now, &mut messages)?;
                }
            }
            (SagaPhase::Compensation, SagaSignal::Failed { reason }) if current_attempt => {
                self.compensation_failed(step, id, reason.clone(), &cursor, now, &mut messages)?;
            }
            // Failure of a superseded attempt.
            _ => return Ok(SagaTransition::unchanged(SagaOutcome::Ignored)),
        }
        self.applied(Some(cursor), messages)
    }

    /// React to the saga's timeout schedule firing (see [`SagaTimeouts`]).
    /// The awaited step (or compensation) failed with an unknown outcome; a
    /// fan-out action times out every member that has not replied. A timeout
    /// for a dispatch the saga no longer awaits is [`SagaOutcome::Ignored`].
    ///
    /// [`SagaTimeouts`]: super::SagaTimeouts
    pub fn time_out(
        &mut self,
        timeout: &SagaTimeout,
        now: SystemTime,
    ) -> Result<SagaTransition, SagaError> {
        if self.status == SagaStatus::NotStarted {
            return Err(SagaError::NotStarted);
        }
        if timeout.saga_id != self.id() {
            return Err(SagaError::Malformed(format!(
                "timeout for saga {} delivered to {}/{}",
                timeout.saga_id,
                D::SAGA_TYPE,
                self.id()
            )));
        }
        let Some(step) = step_index::<D>(&timeout.step) else {
            return Err(SagaError::Malformed(format!(
                "unknown saga step `{}`",
                timeout.step
            )));
        };
        let phase = SagaPhase::parse(&timeout.phase)?;
        let Some(cursor) = self.cursor.clone().filter(|cursor| {
            !self.status.is_terminal()
                && (cursor.step, cursor.phase, cursor.attempt) == (step, phase, timeout.attempt)
        }) else {
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        };
        let command_id = self.command_id(step, phase, cursor.attempt);
        let mut messages = Vec::new();
        match phase {
            SagaPhase::Action if cursor.fan_out > 0 => {
                for member in 0..cursor.fan_out {
                    if self
                        .fan_out
                        .as_ref()
                        .is_some_and(|fan_out| fan_out.is_settled(member))
                    {
                        continue;
                    }
                    self.record(SagaEvent::MemberFailed {
                        step,
                        member,
                        message_id: format!("{command_id}:{member}:timeout"),
                        reason: format!("member {member} of step `{}` timed out", timeout.step),
                        timed_out: true,
                    })?;
                }
                self.settle_fan_out(step, now, &mut messages)?;
            }
            SagaPhase::Action => {
                self.record(SagaEvent::StepFailed {
                    step,
                    message_id: format!("{command_id}:timeout"),
                    reason: format!("step `{}` timed out", timeout.step),
                    timed_out: true,
                })?;
                self.compensate_next(now, &mut messages)?;
            }
            SagaPhase::Compensation => {
                let message_id = match cursor.member {
                    Some(member) => format!("{command_id}:{member}:timeout"),
                    None => format!("{command_id}:timeout"),
                };
                let reason = format!("compensation of `{}` timed out", timeout.step);
                self.compensation_failed(step, message_id, reason, &cursor, now, &mut messages)?;
            }
        }
        self.applied(Some(cursor), messages)
    }

    /// A reply for one member of the fan-out action in flight.
    fn handle_member(
        &mut self,
        step: u32,
        cursor: SagaCursor,
        message: &SagaMessage,
        now: SystemTime,
    ) -> Result<SagaTransition, SagaError> {
        let Some(member) = message.member else {
            return Err(SagaError::Malformed(format!(
                "reply to fan-out step `{}` has no member",
                message.step
            )));
        };
        if member >= cursor.fan_out {
            return Err(SagaError::Malformed(format!(
                "fan-out step `{}` has no member {member}",
                message.step
            )));
        }
        if message.attempt != cursor.attempt
            || self
                .fan_out
                .as_ref()
                .is_none_or(|fan_out| fan_out.is_settled(member))
        {
            // A late reply after this member timed out, or for a superseded
            // attempt.
            return Ok(SagaTransition::unchanged(SagaOutcome::Ignored));
        }
        let message_id = message.message_id.clone();
        match &message.signal {
            SagaSignal::Succeeded { output } => self.record(SagaEvent::MemberSucceeded {
                step,
                member,
                message_id,
                output: output.clone(),
            })?,
            SagaSignal::Failed { reason } => self.record(SagaEvent::MemberFailed {
                step,
                member,
                message_id,
                reason: reason.clone(),
                timed_out: false,
            })?,
        }
        let mut messages = Vec::new();
        self.settle_fan_out(step, now, &mut messages)?;
        self.applied(Some(cursor), messages)
    }

    /// Once every member of the fan-out action replied or timed out: advance
    /// when all succeeded, otherwise compensate.
    fn settle_fan_out(
        &mut self,
        step: u32,
        now: SystemTime,
        messages: &mut Vec<OutboxMessage>,
    ) -> Result<(), SagaError> {
        let Some(fan_out) = self
            .fan_out
            .as_ref()
            .filter(|fan_out| fan_out.all_settled())
            .cloned()
        else {
            return Ok(());
        };
        self.record(SagaEvent::FanOutSettled { step })?;
        if fan_out.succeeded.len() as u32 == fan_out.members {
            self.advance_from(step as usize + 1, now, messages)
        } else {
            self.compensate_next(now, messages)
        }
    }

    /// An applied transition, with the timer write its new state implies:
    /// cancelled once the saga is terminal, re-armed when it awaits a new
    /// dispatch (`before` is the dispatch it awaited when the message came).
    fn applied(
        &self,
        before: Option<SagaCursor>,
        messages: Vec<OutboxMessage>,
    ) -> Result<SagaTransition, SagaError> {
        let timer = if self.status.is_terminal() {
            Some(ScheduleWrite::Cancel(SAGA_TIMEOUT_SCHEDULE.to_string()))
        } else {
            match &self.cursor {
                Some(cursor) if Some(cursor) != before.as_ref() => {
                    Some(ScheduleWrite::Arm(self.timeout_schedule(cursor)?))
                }
                _ => None,
            }
        };
        Ok(SagaTransition {
            outcome: SagaOutcome::Applied,
            messages,
            timer,
        })
    }

    /// The timeout schedule of the dispatch `cursor` awaits.
    fn timeout_schedule(&self, cursor: &SagaCursor) -> Result<Schedule, SagaError> {
        let input = SagaTimeout {
            saga_id: self.id().to_string(),
            step: D::steps()[cursor.step as usize].name.to_string(),
            phase: cursor.phase.as_str().to_string(),
            attempt: cursor.attempt,
        };
        Schedule::at(
            SAGA_TIMEOUT_SCHEDULE,
            cursor.deadline,
            D::TIMEOUT_COMMAND,
            &input,
        )
        .map_err(|error| SagaError::Definition(format!("saga timeout schedule: {error}")))
    }

    /// Command id of a dispatch, before any fan-out member suffix:
    /// `type:id:step:phase:attempt`.
    fn command_id(&self, step: u32, phase: SagaPhase, attempt: u32) -> String {
        format!(
            "{}:{}:{}:{}:{}",
            D::SAGA_TYPE,
            self.id(),
            D::steps()[step as usize].name,
            phase.as_str(),
            attempt
        )
    }

    // ---------------------------------------------------------------------
    // Transitions
    // ---------------------------------------------------------------------

    /// Dispatch step `next`, or complete when there is none.
    fn advance_from(
        &mut self,
        next: usize,
        now: SystemTime,
        messages: &mut Vec<OutboxMessage>,
    ) -> Result<(), SagaError> {
        let Some(step) = D::steps().get(next) else {
            return self.record(SagaEvent::Completed);
        };
        let (commands, fan_out) = D::action(step.name, self.id(), &self.data)?.into_commands()?;
        let commands = if fan_out {
            commands
                .into_iter()
                .enumerate()
                .map(|(member, command)| (Some(member as u32), command))
                .collect()
        } else {
            commands
                .into_iter()
                .map(|command| (None, command))
                .collect()
        };
        self.dispatch(next as u32, SagaPhase::Action, 1, commands, now, messages)
    }

    /// Dispatch the next compensation from the stack, or finish compensating.
    /// Fan-out steps compensate their applied members one at a time, highest
    /// index first.
    fn compensate_next(
        &mut self,
        now: SystemTime,
        messages: &mut Vec<OutboxMessage>,
    ) -> Result<(), SagaError> {
        for &index in self.applied.clone().iter().rev() {
            let step = &D::steps()[index as usize];
            if let Some(members) = self.applied_members.get(&index).cloned() {
                for &member in members.iter().rev() {
                    if let Some(command) =
                        D::compensation(step.name, member as usize, self.id(), &self.data)?
                    {
                        return self.dispatch(
                            index,
                            SagaPhase::Compensation,
                            1,
                            vec![(Some(member), command)],
                            now,
                            messages,
                        );
                    }
                }
                continue;
            }
            if let Some(command) = D::compensation(step.name, 0, self.id(), &self.data)? {
                return self.dispatch(
                    index,
                    SagaPhase::Compensation,
                    self.recovered_attempts
                        .get(&index)
                        .copied()
                        .unwrap_or(0)
                        .checked_add(1)
                        .ok_or_else(|| {
                            SagaError::Definition("compensation attempt overflow".into())
                        })?,
                    vec![(None, command)],
                    now,
                    messages,
                );
            }
        }
        self.record(SagaEvent::Compensated)
    }

    fn compensation_failed(
        &mut self,
        step: u32,
        message_id: String,
        reason: String,
        cursor: &SagaCursor,
        now: SystemTime,
        messages: &mut Vec<OutboxMessage>,
    ) -> Result<(), SagaError> {
        self.record(SagaEvent::CompensationFailed {
            step,
            member: cursor.member,
            message_id,
            reason: reason.clone(),
        })?;
        let offset = self.recovered_attempts.get(&step).copied().unwrap_or(0);
        if cursor.attempt.saturating_sub(offset) >= D::MAX_COMPENSATION_ATTEMPTS
            || cursor.attempt == u32::MAX
        {
            return self.record(SagaEvent::Stuck { reason });
        }
        let name = D::steps()[step as usize].name;
        let member = cursor.member.unwrap_or(0) as usize;
        let command = D::compensation(name, member, self.id(), &self.data)?.ok_or_else(|| {
            SagaError::Definition(format!("compensation for `{name}` disappeared"))
        })?;
        self.dispatch(
            step,
            SagaPhase::Compensation,
            cursor.attempt + 1,
            vec![(cursor.member, command)],
            now,
            messages,
        )
    }

    /// Record a dispatch and emit each command; its deadline arms the timeout
    /// schedule ([`applied`](Self::applied)). Fan-out members (and member
    /// compensations) carry their index in the command id
    /// (`…:{attempt}:{member}`) and in `saga-member` metadata.
    fn dispatch(
        &mut self,
        step: u32,
        phase: SagaPhase,
        attempt: u32,
        commands: Vec<(Option<u32>, super::SagaCommand)>,
        now: SystemTime,
        messages: &mut Vec<OutboxMessage>,
    ) -> Result<(), SagaError> {
        let definition = &D::steps()[step as usize];
        let timeout = match phase {
            SagaPhase::Action => definition.timeout,
            SagaPhase::Compensation => definition.compensation_timeout,
        };
        let deadline = now
            .checked_add(timeout)
            .ok_or_else(|| SagaError::Definition("saga step timeout overflows".into()))?;
        let base_id = self.command_id(step, phase, attempt);
        let saga_id = self.id().to_string();
        let metadata = [
            (META_SAGA_TYPE, D::SAGA_TYPE.to_string()),
            (META_SAGA_ID, saga_id.clone()),
            (META_STEP, definition.name.to_string()),
            (META_PHASE, phase.as_str().to_string()),
            (META_ATTEMPT, attempt.to_string()),
            (META_REPLY_TO, D::REPLY_TO.to_string()),
        ];
        let fan_out = match phase {
            SagaPhase::Action if commands.iter().any(|(member, _)| member.is_some()) => {
                commands.len() as u32
            }
            _ => 0,
        };
        let member = match phase {
            SagaPhase::Compensation => commands.first().and_then(|(member, _)| *member),
            SagaPhase::Action => None,
        };

        let mut outgoing = Vec::with_capacity(commands.len());
        for (member, command) in commands {
            let command_id = match member {
                Some(member) => format!("{base_id}:{member}"),
                None => base_id.clone(),
            };
            let mut outbound = OutboxMessage::create_to(
                command_id,
                command.command_type,
                command.destination,
                command.payload,
            )?;
            for (key, value) in &metadata {
                outbound.set_meta(*key, value.clone());
            }
            if let Some(member) = member {
                outbound.set_meta(META_MEMBER, member.to_string());
            }
            outbound.set_correlation_id(saga_id.clone());
            outgoing.push(outbound);
        }

        self.record(SagaEvent::Dispatched {
            cursor: SagaCursor {
                step,
                phase,
                attempt,
                deadline,
                fan_out,
                member,
            },
        })?;
        messages.extend(outgoing);
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Event recording / folding
    // ---------------------------------------------------------------------

    fn record(&mut self, event: SagaEvent<D::Data>) -> Result<(), SagaError> {
        self.entity.digest(event.name(), &event)?;
        self.apply(event);
        Ok(())
    }

    fn finish_compensation(&mut self, step: u32, member: Option<u32>, message_id: String) {
        let step_done = match (member, self.applied_members.get_mut(&step)) {
            (Some(member), Some(members)) => {
                members.remove(&member);
                members.is_empty()
            }
            _ => true,
        };
        if step_done {
            self.applied_members.remove(&step);
            if let Some(position) = self.applied.iter().rposition(|s| *s == step) {
                self.applied.truncate(position);
            }
        }
        self.processed.insert(message_id);
        self.cursor = None;
    }

    /// Pure state fold, shared by live recording and replay.
    fn apply(&mut self, event: SagaEvent<D::Data>) {
        match event {
            SagaEvent::Started { data } => {
                self.data = data;
                self.status = SagaStatus::Running;
            }
            SagaEvent::Dispatched { cursor } => {
                if cursor.phase == SagaPhase::Compensation {
                    self.status = SagaStatus::Compensating;
                    // Steps above this one had no compensation; drop them.
                    if let Some(position) = self.applied.iter().rposition(|s| *s == cursor.step) {
                        for dropped in self.applied.drain(position + 1..) {
                            self.applied_members.remove(&dropped);
                        }
                    }
                    // Likewise members above this one.
                    if let (Some(member), Some(members)) =
                        (cursor.member, self.applied_members.get_mut(&cursor.step))
                    {
                        members.retain(|candidate| *candidate <= member);
                    }
                } else if cursor.fan_out > 0 {
                    self.fan_out = Some(SagaFanOut::new(cursor.fan_out));
                }
                self.cursor = Some(cursor);
            }
            SagaEvent::StepSucceeded {
                step,
                message_id,
                output,
            } => {
                if let Some(definition) = D::steps().get(step as usize) {
                    D::on_step_succeeded(definition.name, 0, &mut self.data, &output);
                }
                if !self.applied.contains(&step) {
                    self.applied.push(step);
                }
                self.processed.insert(message_id);
                self.status = SagaStatus::Running;
                self.cursor = None;
            }
            SagaEvent::StepFailed {
                step,
                message_id,
                reason,
                timed_out,
            } => {
                // A timed-out step may still have applied: compensate it too.
                if timed_out {
                    self.applied.push(step);
                }
                self.failure = Some(SagaFailure {
                    step: D::steps()
                        .get(step as usize)
                        .map(|s| s.name.to_string())
                        .unwrap_or_default(),
                    reason,
                    timed_out,
                });
                self.processed.insert(message_id);
                self.status = SagaStatus::Compensating;
                self.cursor = None;
            }
            SagaEvent::CompensationResolved {
                step,
                member,
                message_id,
                output,
                resume,
            } => {
                let name = D::steps()[step as usize].name;
                D::on_compensation_succeeded(
                    name,
                    member.unwrap_or(0) as usize,
                    &mut self.data,
                    &output,
                );
                if resume {
                    // The timeout already put this step on the applied stack.
                    // Keep it there in case a later step needs to unwind.
                    if let Some(cursor) = &self.cursor {
                        self.recovered_attempts.insert(step, cursor.attempt);
                    }
                    D::on_step_succeeded(name, 0, &mut self.data, &output);
                    self.failure = None;
                    self.status = SagaStatus::Running;
                    self.processed.insert(message_id);
                    self.cursor = None;
                } else {
                    self.finish_compensation(step, member, message_id);
                }
            }
            SagaEvent::CompensationSucceeded {
                step,
                member,
                message_id,
            } => {
                self.finish_compensation(step, member, message_id);
            }
            SagaEvent::CompensationFailed { message_id, .. } => {
                self.processed.insert(message_id);
            }
            SagaEvent::Completed => {
                self.status = SagaStatus::Completed;
                self.cursor = None;
            }
            SagaEvent::Compensated => {
                self.status = SagaStatus::Compensated;
                self.applied.clear();
                self.applied_members.clear();
                self.cursor = None;
            }
            SagaEvent::Stuck { reason } => {
                self.status = SagaStatus::Stuck;
                if let Some(failure) = &mut self.failure {
                    failure.reason = format!("{}; {reason}", failure.reason);
                }
                self.cursor = None;
            }
            SagaEvent::MemberSucceeded {
                step,
                member,
                message_id,
                output,
            } => {
                if let Some(definition) = D::steps().get(step as usize) {
                    D::on_step_succeeded(definition.name, member as usize, &mut self.data, &output);
                }
                if let Some(fan_out) = &mut self.fan_out {
                    fan_out.succeeded.insert(member);
                }
                self.processed.insert(message_id);
            }
            SagaEvent::MemberFailed {
                member,
                message_id,
                reason,
                timed_out,
                ..
            } => {
                if let Some(fan_out) = &mut self.fan_out {
                    if timed_out {
                        fan_out.timed_out.insert(member);
                    } else {
                        fan_out.rejected.insert(member, reason);
                    }
                }
                self.processed.insert(message_id);
            }
            SagaEvent::FanOutSettled { step } => {
                let fan_out = self.fan_out.take().unwrap_or_default();
                let maybe_applied = fan_out.maybe_applied();
                if !maybe_applied.is_empty() {
                    self.applied.push(step);
                    self.applied_members.insert(step, maybe_applied);
                }
                if fan_out.succeeded.len() as u32 != fan_out.members {
                    let (reason, timed_out) = match fan_out.rejected.iter().next() {
                        Some((member, reason)) => (format!("member {member}: {reason}"), false),
                        None => (
                            format!("{} member(s) timed out", fan_out.timed_out.len()),
                            true,
                        ),
                    };
                    self.failure = Some(SagaFailure {
                        step: D::steps()
                            .get(step as usize)
                            .map(|s| s.name.to_string())
                            .unwrap_or_default(),
                        reason,
                        timed_out,
                    });
                    self.status = SagaStatus::Compensating;
                }
                self.cursor = None;
            }
        }
    }
}

fn step_index<D: SagaDefinition>(name: &str) -> Option<u32> {
    D::steps()
        .iter()
        .position(|step| step.name == name)
        .map(|index| index as u32)
}
