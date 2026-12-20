//! Agenda.js-style declarative command scheduler.
//!
//! Each job is a `#[sourced]` [`Agenda`] stream. `agenda.now`,
//! `agenda.schedule` and `agenda.every` arm a [`distributed::schedule`] tick
//! on that stream. When the tick fires, the handler stages the target command
//! on the outbox (the bus delivers it) and re-arms recurring work.

mod commands;
mod cron;
mod parse;

use std::time::SystemTime;

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};
use crate::time::unix_ms;
use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

pub use commands::{
    allowlist_guard, mount_agenda, AgendaAllowlist, AGENDA_CANCEL, AGENDA_EVERY, AGENDA_NOW,
    AGENDA_PAUSE, AGENDA_RESUME, AGENDA_RUN_NOW, AGENDA_SCHEDULE, AGENDA_TICK,
};
pub use cron::CronExpr;
pub use parse::{parse_every, parse_when, EverySpec};

/// Job lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgendaStatus {
    #[default]
    Scheduled,
    Paused,
    Cancelled,
    Completed,
    Failed,
}

/// How the job repeats.
/// Bitcode-friendly schedule description (`once`, `every`, or `cron`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ScheduleSpec {
    pub kind: String,
    pub at_ms: Option<i64>,
    pub interval_ms: Option<i64>,
    pub cron: Option<String>,
}

impl ScheduleSpec {
    pub fn once(at_ms: i64) -> Self {
        Self {
            kind: "once".into(),
            at_ms: Some(at_ms),
            interval_ms: None,
            cron: None,
        }
    }

    pub fn every(interval_ms: i64) -> Self {
        Self {
            kind: "every".into(),
            at_ms: None,
            interval_ms: Some(interval_ms),
            cron: None,
        }
    }

    pub fn cron(expr: impl Into<String>) -> Self {
        Self {
            kind: "cron".into(),
            at_ms: None,
            interval_ms: None,
            cron: Some(expr.into()),
        }
    }

    pub fn as_label(&self) -> String {
        match self.kind.as_str() {
            "once" => format!("at:{}", self.at_ms.unwrap_or_default()),
            "every" => format!("every:{}", self.interval_ms.unwrap_or_default()),
            "cron" => format!("cron:{}", self.cron.clone().unwrap_or_default()),
            other => other.to_string(),
        }
    }

    pub fn next_after(&self, after: SystemTime) -> ToolkitResult<SystemTime> {
        match self.kind.as_str() {
            "once" => crate::time::from_unix_ms(self.at_ms.unwrap_or_default()),
            "every" => after
                .checked_add(std::time::Duration::from_millis(
                    self.interval_ms.unwrap_or_default() as u64,
                ))
                .ok_or_else(|| ToolkitError::rejected("interval overflow")),
            "cron" => CronExpr::parse(self.cron.as_deref().unwrap_or(""))?.next_after(after),
            other => Err(ToolkitError::rejected(format!(
                "unknown schedule kind '{other}'"
            ))),
        }
    }

    pub fn is_recurring(&self) -> bool {
        self.kind == "every" || self.kind == "cron"
    }

    pub fn once_at_ms(&self) -> Option<i64> {
        (self.kind == "once").then_some(self.at_ms).flatten()
    }
}

/// Public agenda job state for projections.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct AgendaState {
    pub job_id: String,
    pub name: String,
    pub target_command: String,
    pub payload: String,
    pub spec: String,
    pub status: String,
    pub next_run_ms: Option<i64>,
    pub last_run_ms: Option<i64>,
    pub run_count: u32,
    pub max_runs: Option<u32>,
    pub last_error: Option<String>,
    pub metadata: String,
}

/// One scheduled command.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "job_id")]
pub struct Agenda {
    #[serde(skip, default)]
    pub entity: Entity,
    pub job_id: String,
    pub name: String,
    pub target_command: String,
    pub payload: String,
    pub spec: Option<ScheduleSpec>,
    pub status: AgendaStatus,
    pub next_run_ms: Option<i64>,
    pub last_run_ms: Option<i64>,
    pub run_count: u32,
    pub max_runs: Option<u32>,
    pub last_error: Option<String>,
    pub metadata: String,
}

impl From<&Agenda> for AgendaState {
    fn from(job: &Agenda) -> Self {
        Self {
            job_id: job.job_id.clone(),
            name: job.name.clone(),
            target_command: job.target_command.clone(),
            payload: job.payload.clone(),
            spec: job
                .spec
                .as_ref()
                .map(ScheduleSpec::as_label)
                .unwrap_or_default(),
            status: match job.status {
                AgendaStatus::Scheduled => "scheduled".into(),
                AgendaStatus::Paused => "paused".into(),
                AgendaStatus::Cancelled => "cancelled".into(),
                AgendaStatus::Completed => "completed".into(),
                AgendaStatus::Failed => "failed".into(),
            },
            next_run_ms: job.next_run_ms,
            last_run_ms: job.last_run_ms,
            run_count: job.run_count,
            max_runs: job.max_runs,
            last_error: job.last_error.clone(),
            metadata: job.metadata.clone(),
        }
    }
}

impl Agenda {
    pub fn is_created(&self) -> bool {
        !self.job_id.is_empty()
    }

    pub fn is_active(&self) -> bool {
        matches!(self.status, AgendaStatus::Scheduled)
    }
}

/// Schedule name owned by each agenda stream.
pub const TICK_SCHEDULE: &str = "tick";

#[sourced(
    entity,
    events = "AgendaEvent",
    aggregate_type = "toolkit.agenda",
    domain_state = AgendaState,
)]
#[allow(clippy::too_many_arguments)]
impl Agenda {
    /// Create or replace a one-shot / recurring job.
    pub fn define(
        &mut self,
        job_id: impl Into<String>,
        name: impl Into<String>,
        target_command: impl Into<String>,
        payload: impl Into<String>,
        spec: ScheduleSpec,
        next_run: SystemTime,
        max_runs: Option<u32>,
        metadata: impl Into<String>,
        singleton: bool,
    ) -> ToolkitResult<()> {
        let job_id = require_nonempty(&job_id.into(), "job_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        let target_command = require_nonempty(&target_command.into(), "target_command")?;
        let mut payload = payload.into();
        if payload.trim().is_empty() {
            payload = "{}".into();
        }
        let mut metadata = metadata.into();
        if metadata.trim().is_empty() {
            metadata = "{}".into();
        }
        let next_run_ms = unix_ms(next_run)?;
        if !self.is_created() {
            self.record_defined(
                job_id,
                name,
                target_command,
                payload,
                spec,
                next_run_ms,
                max_runs,
                metadata,
            )?;
            return Ok(());
        }
        if !singleton {
            return Err(ToolkitError::rejected("agenda job already exists"));
        }
        if matches!(self.status, AgendaStatus::Cancelled) {
            return Err(ToolkitError::rejected("cancelled job cannot be redefined"));
        }
        self.record_redefined(
            name,
            target_command,
            payload,
            spec,
            next_run_ms,
            max_runs,
            metadata,
        )?;
        Ok(())
    }

    #[event("toolkit.agenda.defined", version = 1, domain)]
    fn record_defined(
        &mut self,
        job_id: String,
        name: String,
        target_command: String,
        payload: String,
        spec: ScheduleSpec,
        next_run_ms: i64,
        max_runs: Option<u32>,
        metadata: String,
    ) {
        self.entity.set_id(&job_id);
        self.job_id = job_id;
        self.name = name;
        self.target_command = target_command;
        self.payload = payload;
        self.spec = Some(spec);
        self.status = AgendaStatus::Scheduled;
        self.next_run_ms = Some(next_run_ms);
        self.last_run_ms = None;
        self.run_count = 0;
        self.max_runs = max_runs;
        self.last_error = None;
        self.metadata = metadata;
    }

    #[event("toolkit.agenda.redefined", version = 1, domain)]
    fn record_redefined(
        &mut self,
        name: String,
        target_command: String,
        payload: String,
        spec: ScheduleSpec,
        next_run_ms: i64,
        max_runs: Option<u32>,
        metadata: String,
    ) {
        self.name = name;
        self.target_command = target_command;
        self.payload = payload;
        self.spec = Some(spec);
        self.status = AgendaStatus::Scheduled;
        self.next_run_ms = Some(next_run_ms);
        self.max_runs = max_runs;
        self.metadata = metadata;
        self.last_error = None;
    }

    pub fn pause(&mut self) -> ToolkitResult<()> {
        self.require_created()?;
        if self.status == AgendaStatus::Paused {
            return Ok(());
        }
        if self.status != AgendaStatus::Scheduled {
            return Err(ToolkitError::rejected("only a scheduled job can be paused"));
        }
        self.record_paused()?;
        Ok(())
    }

    #[event("toolkit.agenda.paused", version = 1, domain)]
    fn record_paused(&mut self) {
        self.status = AgendaStatus::Paused;
    }

    pub fn resume(&mut self, next_run: SystemTime) -> ToolkitResult<()> {
        self.require_created()?;
        if self.status == AgendaStatus::Scheduled {
            return Ok(());
        }
        if self.status != AgendaStatus::Paused {
            return Err(ToolkitError::rejected("only a paused job can be resumed"));
        }
        self.record_resumed(unix_ms(next_run)?)?;
        Ok(())
    }

    #[event("toolkit.agenda.resumed", version = 1, domain)]
    fn record_resumed(&mut self, next_run_ms: i64) {
        self.status = AgendaStatus::Scheduled;
        self.next_run_ms = Some(next_run_ms);
    }

    pub fn cancel(&mut self) -> ToolkitResult<()> {
        self.require_created()?;
        if self.status == AgendaStatus::Cancelled {
            return Ok(());
        }
        self.record_cancelled()?;
        Ok(())
    }

    #[event("toolkit.agenda.cancelled", version = 1, domain)]
    fn record_cancelled(&mut self) {
        self.status = AgendaStatus::Cancelled;
        self.next_run_ms = None;
    }

    /// Record a successful dispatch. Returns the next run when the job repeats.
    pub fn record_run(&mut self, ran_at: SystemTime) -> ToolkitResult<Option<SystemTime>> {
        self.require_created()?;
        if self.status != AgendaStatus::Scheduled {
            return Err(ToolkitError::rejected("job is not scheduled"));
        }
        let ran_at_ms = unix_ms(ran_at)?;
        let run_count = self.run_count.saturating_add(1);
        let reached_max = self.max_runs.is_some_and(|max| run_count >= max);
        let next = if reached_max || !self.spec.as_ref().is_some_and(ScheduleSpec::is_recurring) {
            None
        } else {
            Some(self.spec.as_ref().unwrap().next_after(ran_at)?)
        };
        let next_ms = next.map(unix_ms).transpose()?;
        self.record_ran(ran_at_ms, run_count, next_ms)?;
        Ok(next)
    }

    #[event("toolkit.agenda.ran", version = 1, domain)]
    fn record_ran(&mut self, ran_at_ms: i64, run_count: u32, next_run_ms: Option<i64>) {
        self.last_run_ms = Some(ran_at_ms);
        self.run_count = run_count;
        self.last_error = None;
        self.next_run_ms = next_run_ms;
        if next_run_ms.is_none() {
            self.status = AgendaStatus::Completed;
        }
    }

    pub fn record_failure(
        &mut self,
        error: impl Into<String>,
        at: SystemTime,
    ) -> ToolkitResult<()> {
        self.require_created()?;
        self.record_failed(error.into(), unix_ms(at)?)?;
        Ok(())
    }

    #[event("toolkit.agenda.failed", version = 1, domain)]
    fn record_failed(&mut self, error: String, at_ms: i64) {
        self.last_error = Some(error);
        self.last_run_ms = Some(at_ms);
        self.status = AgendaStatus::Failed;
        self.next_run_ms = None;
    }

    fn require_created(&self) -> ToolkitResult<()> {
        if self.is_created() {
            Ok(())
        } else {
            Err(ToolkitError::rejected("agenda job not found"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_rfc3339;

    fn now() -> SystemTime {
        parse_rfc3339("2026-12-19T12:00:00Z").unwrap()
    }

    #[test]
    fn one_shot_completes_after_a_run() {
        let mut job = Agenda::default();
        job.define(
            "job-1",
            "once",
            "mail.send",
            "{\"to\":\"a\"}",
            ScheduleSpec::once(unix_ms(now()).unwrap()),
            now(),
            None,
            "{}",
            false,
        )
        .unwrap();
        let next = job.record_run(now()).unwrap();
        assert!(next.is_none());
        assert_eq!(job.status, AgendaStatus::Completed);
        assert_eq!(job.run_count, 1);
    }

    #[test]
    fn recurring_pause_resume_and_cancel() {
        let mut job = Agenda::default();
        let start = now();
        job.define(
            "digest",
            "digest",
            "mail.send",
            "{}",
            ScheduleSpec::every(300_000),
            start,
            None,
            "{}",
            true,
        )
        .unwrap();
        let next = job.record_run(start).unwrap().unwrap();
        assert_eq!(unix_ms(next).unwrap(), unix_ms(start).unwrap() + 300_000);
        job.pause().unwrap();
        assert_eq!(job.status, AgendaStatus::Paused);
        job.resume(next).unwrap();
        assert_eq!(job.status, AgendaStatus::Scheduled);
        job.cancel().unwrap();
        assert_eq!(job.status, AgendaStatus::Cancelled);
        job.define(
            "digest",
            "digest",
            "mail.send",
            "{}",
            ScheduleSpec::every(300_000),
            start,
            None,
            "{}",
            true,
        )
        .unwrap_err();
    }

    #[test]
    fn every_is_an_idempotent_singleton() {
        let mut job = Agenda::default();
        let start = now();
        job.define(
            "digest",
            "digest",
            "mail.send",
            "{\"n\":1}",
            ScheduleSpec::every(60_000),
            start,
            Some(3),
            "{}",
            true,
        )
        .unwrap();
        job.define(
            "digest",
            "digest",
            "mail.send",
            "{\"n\":2}",
            ScheduleSpec::every(120_000),
            start,
            Some(3),
            "{}",
            true,
        )
        .unwrap();
        assert_eq!(job.payload, "{\"n\":2}");
        assert_eq!(job.spec, Some(ScheduleSpec::every(120_000)));
    }
}
