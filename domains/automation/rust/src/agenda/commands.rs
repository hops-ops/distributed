//! Agenda command handlers: schedule on `distributed::schedule`, dispatch on the bus.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::time::SystemTime;

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::schedule::schedule_guard;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand,
    PreparedCommandHandler, Routes,
};
use distributed::outbox::OutboxMessage;
use distributed::schedule::{Capability, Schedule};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::parse::{parse_every, parse_when, EverySpec};
use super::{Agenda, AgendaStatus, ScheduleSpec, TICK_SCHEDULE};
use crate::error::ToolkitError;
use crate::rbac::{authenticated, ROLE_ADMIN, ROLE_USER};
use crate::time::{from_unix_ms, unix_ms};

pub const AGENDA_NOW: &str = "agenda.now";
pub const AGENDA_SCHEDULE: &str = "agenda.schedule";
pub const AGENDA_EVERY: &str = "agenda.every";
pub const AGENDA_PAUSE: &str = "agenda.pause";
pub const AGENDA_RESUME: &str = "agenda.resume";
pub const AGENDA_CANCEL: &str = "agenda.cancel";
pub const AGENDA_RUN_NOW: &str = "agenda.run_now";
pub const AGENDA_TICK: &str = "agenda.tick";

/// Commands a caller may ask Agenda to dispatch, and the roles that may
/// schedule each one. Admin may schedule any listed command.
#[derive(Clone, Debug, Default)]
pub struct AgendaAllowlist {
    commands: BTreeMap<String, BTreeSet<String>>,
}

impl AgendaAllowlist {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow(mut self, command: impl Into<String>, roles: &[&str]) -> Self {
        self.commands.insert(
            command.into(),
            roles.iter().map(|role| (*role).to_string()).collect(),
        );
        self
    }

    pub fn permits(&self, command: &str, session_roles: &[&str]) -> bool {
        if session_roles.contains(&ROLE_ADMIN) && self.commands.contains_key(command) {
            return true;
        }
        self.commands.get(command).is_some_and(|needed| {
            needed.is_empty() || session_roles.iter().any(|role| needed.contains(*role))
        })
    }
}

/// Guard: authenticated caller. Target-command RBAC is enforced in the handler.
pub fn allowlist_guard(
    _allowlist: AgendaAllowlist,
    _command_of: fn(&Value) -> Option<String>,
) -> impl Fn(&CausalCommandContext<'_, Agenda>) -> bool + Send + Sync + 'static {
    move |ctx| {
        if !authenticated(ctx) {
            return false;
        }
        ctx.session().has_role(ROLE_USER) || ctx.session().has_role(ROLE_ADMIN)
    }
}

fn ensure_allowed(
    ctx: &CausalCommandContext<'_, Agenda>,
    allowlist: &AgendaAllowlist,
    command: &str,
) -> Result<(), HandlerError> {
    let roles = ctx.session().roles();
    if allowlist.permits(command, &roles) {
        Ok(())
    } else {
        Err(HandlerError::Rejected(format!(
            "command '{command}' is not on the agenda allowlist for this caller"
        )))
    }
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct NowInput {
    pub job_id: String,
    pub name: String,
    pub command: String,
    pub payload: Value,
    pub metadata: Value,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct ScheduleInput {
    pub job_id: String,
    pub name: String,
    pub when: String,
    pub command: String,
    pub payload: Value,
    pub max_runs: Option<u32>,
    pub metadata: Value,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct EveryInput {
    pub job_id: String,
    pub name: String,
    pub interval: String,
    pub command: String,
    pub payload: Value,
    pub max_runs: Option<u32>,
    pub metadata: Value,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct JobIdInput {
    pub job_id: String,
}

#[derive(Debug, Deserialize, Serialize, distributed::command::CommandInput)]
pub struct TickInput {
    pub job_id: String,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct AgendaPayload {
    pub job_id: String,
    pub status: String,
    pub next_run_ms: Option<i64>,
    pub run_count: u32,
}

fn payload_of(job: &Agenda) -> AgendaPayload {
    AgendaPayload {
        job_id: job.job_id.clone(),
        status: super::AgendaState::from(job).status,
        next_run_ms: job.next_run_ms,
        run_count: job.run_count,
    }
}

fn reject(error: ToolkitError) -> HandlerError {
    HandlerError::Rejected(error.to_string())
}

fn arm_tick(
    ctx: &CausalCommandContext<'_, Agenda>,
    job_id: &str,
    due: SystemTime,
) -> Result<(), HandlerError> {
    ctx.schedule(
        Schedule::at(
            TICK_SCHEDULE,
            due,
            AGENDA_TICK,
            &TickInput {
                job_id: job_id.to_string(),
            },
        )
        .map_err(|error| HandlerError::Rejected(error.to_string()))?,
    )
}

/// Mount every agenda command on `routes`.
pub fn mount_agenda<D>(routes: Routes<D>, allowlist: AgendaAllowlist) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    let mut routes = routes;
    routes = AgendaNow(allowlist.clone()).install(routes);
    routes = AgendaSchedule(allowlist.clone()).install(routes);
    routes = AgendaEvery(allowlist.clone()).install(routes);
    routes = AgendaPause.install(routes);
    routes = AgendaResume.install(routes);
    routes = AgendaCancel.install(routes);
    routes = AgendaRunNow(allowlist).install(routes);
    AgendaTick.install(routes)
}

struct AgendaNow(AgendaAllowlist);
struct AgendaSchedule(AgendaAllowlist);
struct AgendaEvery(AgendaAllowlist);
struct AgendaPause;
struct AgendaResume;
struct AgendaCancel;
struct AgendaRunNow(AgendaAllowlist);
struct AgendaTick;

struct BoundNow(AgendaAllowlist);
struct BoundSchedule(AgendaAllowlist);
struct BoundEvery(AgendaAllowlist);
struct BoundRunNow(AgendaAllowlist);

type Prepared<'a> = Pin<
    Box<
        dyn Future<Output = Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError>>
            + Send
            + 'a,
    >,
>;

impl<'a> PreparedCommandHandler<'a, Agenda, NowInput, Succeeded<AgendaPayload>> for BoundNow {
    type Future = Prepared<'a>;

    fn call(&self, ctx: &'a CausalCommandContext<'a, Agenda>, input: NowInput) -> Self::Future {
        let allowlist = self.0.clone();
        Box::pin(async move { handle_now(ctx, input, &allowlist).await })
    }
}

impl<'a> PreparedCommandHandler<'a, Agenda, ScheduleInput, Succeeded<AgendaPayload>>
    for BoundSchedule
{
    type Future = Prepared<'a>;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, Agenda>,
        input: ScheduleInput,
    ) -> Self::Future {
        let allowlist = self.0.clone();
        Box::pin(async move { handle_schedule(ctx, input, &allowlist).await })
    }
}

impl<'a> PreparedCommandHandler<'a, Agenda, EveryInput, Succeeded<AgendaPayload>> for BoundEvery {
    type Future = Prepared<'a>;

    fn call(&self, ctx: &'a CausalCommandContext<'a, Agenda>, input: EveryInput) -> Self::Future {
        let allowlist = self.0.clone();
        Box::pin(async move { handle_every(ctx, input, &allowlist).await })
    }
}

impl<'a> PreparedCommandHandler<'a, Agenda, JobIdInput, Succeeded<AgendaPayload>> for BoundRunNow {
    type Future = Prepared<'a>;

    fn call(&self, ctx: &'a CausalCommandContext<'a, Agenda>, input: JobIdInput) -> Self::Future {
        let allowlist = self.0.clone();
        Box::pin(async move { handle_run_now(ctx, input, &allowlist).await })
    }
}

impl<D> PortableCommand<D> for AgendaNow
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let allowlist = self.0;
        routes
            .typed_command(
                typed_command::<NowInput, Succeeded<AgendaPayload>>(AGENDA_NOW)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &NowInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                BoundNow(allowlist),
            )
    }
}

impl<D> PortableCommand<D> for AgendaSchedule
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let allowlist = self.0;
        routes
            .typed_command(
                typed_command::<ScheduleInput, Succeeded<AgendaPayload>>(AGENDA_SCHEDULE)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &ScheduleInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                BoundSchedule(allowlist),
            )
    }
}

impl<D> PortableCommand<D> for AgendaEvery
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let allowlist = self.0;
        routes
            .typed_command(
                typed_command::<EveryInput, Succeeded<AgendaPayload>>(AGENDA_EVERY)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &EveryInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                BoundEvery(allowlist),
            )
    }
}

impl<D> PortableCommand<D> for AgendaPause
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<JobIdInput, Succeeded<AgendaPayload>>(AGENDA_PAUSE)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .shard_by(|input: &JobIdInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                handle_pause,
            )
    }
}

impl<D> PortableCommand<D> for AgendaResume
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<JobIdInput, Succeeded<AgendaPayload>>(AGENDA_RESUME)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &JobIdInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                handle_resume,
            )
    }
}

impl<D> PortableCommand<D> for AgendaCancel
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<JobIdInput, Succeeded<AgendaPayload>>(AGENDA_CANCEL)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .shard_by(|input: &JobIdInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                handle_cancel,
            )
    }
}

impl<D> PortableCommand<D> for AgendaRunNow
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let allowlist = self.0;
        routes
            .typed_command(
                typed_command::<JobIdInput, Succeeded<AgendaPayload>>(AGENDA_RUN_NOW)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &JobIdInput| input.job_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, Agenda>| authenticated(ctx),
                BoundRunNow(allowlist),
            )
    }
}

impl<D> PortableCommand<D> for AgendaTick
where
    D: CausalRouteDependencies<Aggregate = Agenda> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<TickInput, Succeeded<AgendaPayload>>(
                AGENDA_TICK,
            ))
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &TickInput| input.job_id.clone())
            .guarded(schedule_guard::<Agenda>, handle_tick)
    }
}

async fn handle_now(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: NowInput,
    allowlist: &AgendaAllowlist,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    ensure_allowed(ctx, allowlist, &input.command)?;
    let now = ctx.now()?;
    define_and_arm(
        ctx,
        input.job_id,
        input.name,
        input.command,
        object_payload(input.payload)?,
        ScheduleSpec::once(unix_ms(now).map_err(reject)?),
        now,
        Some(1),
        metadata_or_empty(input.metadata),
        false,
    )
    .await
}

async fn handle_schedule(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: ScheduleInput,
    allowlist: &AgendaAllowlist,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    ensure_allowed(ctx, allowlist, &input.command)?;
    let now = ctx.now()?;
    let due = parse_when(&input.when, now).map_err(reject)?;
    define_and_arm(
        ctx,
        input.job_id,
        input.name,
        input.command,
        object_payload(input.payload)?,
        ScheduleSpec::once(unix_ms(due).map_err(reject)?),
        due,
        input.max_runs.or(Some(1)),
        metadata_or_empty(input.metadata),
        false,
    )
    .await
}

async fn handle_every(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: EveryInput,
    allowlist: &AgendaAllowlist,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    ensure_allowed(ctx, allowlist, &input.command)?;
    let now = ctx.now()?;
    let spec = match parse_every(&input.interval).map_err(reject)? {
        EverySpec::Interval(duration) => ScheduleSpec::every(
            i64::try_from(duration.as_millis())
                .map_err(|_| HandlerError::Rejected("interval overflow".into()))?,
        ),
        EverySpec::Cron(cron) => ScheduleSpec::cron(cron.as_str()),
    };
    let due = spec.next_after(now).map_err(reject)?;
    define_and_arm(
        ctx,
        input.job_id,
        input.name,
        input.command,
        object_payload(input.payload)?,
        spec,
        due,
        input.max_runs,
        metadata_or_empty(input.metadata),
        true,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn define_and_arm(
    ctx: &CausalCommandContext<'_, Agenda>,
    job_id: String,
    name: String,
    command: String,
    payload: String,
    spec: ScheduleSpec,
    due: SystemTime,
    max_runs: Option<u32>,
    metadata: String,
    singleton: bool,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    let repo = ctx.repo();
    let mut job = match repo.get(&job_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    job.define(
        job_id.clone(),
        name,
        command,
        payload,
        spec,
        due,
        max_runs,
        metadata,
        singleton,
    )
    .map_err(reject)?;
    arm_tick(ctx, &job_id, due)?;
    let payload = payload_of(&job);
    repo.publish_events().commit(job)?.succeeded(payload)
}

async fn handle_pause(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: JobIdInput,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    let repo = ctx.repo();
    let mut job = repo
        .get(&input.job_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.job_id.clone()))?;
    job.pause().map_err(reject)?;
    ctx.cancel_schedule(TICK_SCHEDULE)?;
    let payload = payload_of(&job);
    repo.publish_events().commit(job)?.succeeded(payload)
}

async fn handle_resume(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: JobIdInput,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    let now = ctx.now()?;
    let repo = ctx.repo();
    let mut job = repo
        .get(&input.job_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.job_id.clone()))?;
    let due = match &job.spec {
        Some(spec) if spec.is_recurring() => spec.next_after(now).map_err(reject)?,
        Some(spec) if spec.once_at_ms().is_some() => {
            from_unix_ms(spec.once_at_ms().unwrap()).map_err(reject)?
        }
        _ => now,
    };
    job.resume(due).map_err(reject)?;
    arm_tick(ctx, &input.job_id, due)?;
    let payload = payload_of(&job);
    repo.publish_events().commit(job)?.succeeded(payload)
}

async fn handle_cancel(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: JobIdInput,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    let repo = ctx.repo();
    let mut job = repo
        .get(&input.job_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.job_id.clone()))?;
    job.cancel().map_err(reject)?;
    ctx.cancel_schedule(TICK_SCHEDULE)?;
    let payload = payload_of(&job);
    repo.publish_events().commit(job)?.succeeded(payload)
}

async fn handle_run_now(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: JobIdInput,
    allowlist: &AgendaAllowlist,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    dispatch_job(ctx, &input.job_id, allowlist, true).await
}

async fn handle_tick(
    ctx: &CausalCommandContext<'_, Agenda>,
    input: TickInput,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    // Ticks are trusted schedule sessions; allowlist was enforced at define.
    dispatch_job(
        ctx,
        &input.job_id,
        &AgendaAllowlist::new().allow("*", &[]),
        false,
    )
    .await
}

async fn dispatch_job(
    ctx: &CausalCommandContext<'_, Agenda>,
    job_id: &str,
    allowlist: &AgendaAllowlist,
    check_allowlist: bool,
) -> Result<PreparedCommand<Succeeded<AgendaPayload>>, HandlerError> {
    let now = ctx.now()?;
    let repo = ctx.repo();
    let mut job = repo
        .get(job_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(job_id.to_string()))?;
    if job.status != AgendaStatus::Scheduled && check_allowlist {
        return Err(HandlerError::Rejected("job is not scheduled".into()));
    }
    if job.status != AgendaStatus::Scheduled {
        let payload = payload_of(&job);
        return repo.commit(job)?.succeeded(payload);
    }
    if check_allowlist {
        ensure_allowed(ctx, allowlist, &job.target_command)?;
    }
    let message = OutboxMessage::create_to(
        format!("{job_id}:run:{}", job.run_count + 1),
        job.target_command.clone(),
        job.target_command.clone(),
        job.payload.as_bytes().to_vec(),
    )
    .map_err(|error| HandlerError::Rejected(error.to_string()))?;
    match job.record_run(now) {
        Ok(next) => {
            if let Some(due) = next {
                arm_tick(ctx, job_id, due)?;
            } else {
                ctx.cancel_schedule(TICK_SCHEDULE)?;
            }
            let payload = payload_of(&job);
            repo.outbox(message)
                .publish_events()
                .commit(job)?
                .succeeded(payload)
        }
        Err(error) => {
            job.record_failure(error.to_string(), now).map_err(reject)?;
            ctx.cancel_schedule(TICK_SCHEDULE)?;
            let payload = payload_of(&job);
            repo.publish_events().commit(job)?.succeeded(payload)
        }
    }
}

fn object_payload(payload: Value) -> Result<String, HandlerError> {
    let payload = if payload.is_null() {
        json!({})
    } else {
        payload
    };
    if !payload.is_object() {
        return Err(HandlerError::Rejected(
            "payload must be a JSON object".into(),
        ));
    }
    serde_json::to_string(&payload).map_err(|error| HandlerError::Rejected(error.to_string()))
}

fn metadata_or_empty(metadata: Value) -> String {
    let metadata = if metadata.is_null() {
        json!({})
    } else {
        metadata
    };
    serde_json::to_string(&metadata).unwrap_or_else(|_| "{}".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_rejects_unknown_commands_and_roles() {
        let list = AgendaAllowlist::new().allow("mail.send", &["user"]);
        assert!(list.permits("mail.send", &["user"]));
        assert!(!list.permits("mail.send", &["guest"]));
        assert!(!list.permits("billing.charge", &["admin"]));
        assert!(list.permits("mail.send", &["admin"]));
    }
}
