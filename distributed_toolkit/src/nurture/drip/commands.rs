//! Portable drip commands: schedule the next step and stage notification intents
//! in the same commit as the enrollment transition.

use std::time::SystemTime;

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::schedule::schedule_guard;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::outbox::OutboxMessage;
use distributed::schedule::{Capability, Schedule};
use serde::{Deserialize, Serialize};

use super::campaign::DripStep;
use super::campaign::{NotificationIntent, DRIP_CANCEL_NOTIFY_COMMAND, DRIP_NOTIFY_COMMAND};
use super::enrollment::{DripCampaignSaga, DripEnrollmentStatus};
use crate::error::ToolkitError;
use crate::rbac::{authenticated, ROLE_ADMIN, ROLE_USER};
use crate::time::{from_unix_ms, unix_ms};

pub const DRIP_ENROLL: &str = "nurture.drip.enroll";
pub const DRIP_TICK: &str = "nurture.drip.tick";
pub const DRIP_CANCEL: &str = "nurture.drip.cancel";
pub const DRIP_TICK_SCHEDULE: &str = "drip-tick";

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct EnrollInput {
    pub saga_id: String,
    pub campaign_id: String,
    pub contact_id: String,
    pub conversion_goal: String,
    pub steps: Vec<DripStep>,
    pub marketing_allowed: bool,
}

#[derive(Debug, Deserialize, Serialize, distributed::command::CommandInput)]
pub struct TickInput {
    pub saga_id: String,
    pub expected_step: u32,
}

#[derive(Debug, Deserialize, distributed::command::CommandInput)]
pub struct CancelInput {
    pub saga_id: String,
    pub reason: String,
    pub goal_event: Option<String>,
}

#[derive(Debug, Clone, Serialize, distributed::command::CommandOutput)]
pub struct DripPayload {
    pub saga_id: String,
    pub status: String,
    pub next_step: u32,
    pub next_run_ms: Option<i64>,
    pub intent: Option<NotificationIntent>,
}

fn reject(error: ToolkitError) -> HandlerError {
    HandlerError::Rejected(error.to_string())
}

fn payload_of(saga: &DripCampaignSaga, intent: Option<NotificationIntent>) -> DripPayload {
    DripPayload {
        saga_id: saga.saga_id.clone(),
        status: super::DripCampaignSagaState::from(saga).status,
        next_step: saga.next_step,
        next_run_ms: saga.next_run_ms,
        intent,
    }
}

fn arm_tick(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    saga_id: &str,
    expected_step: u32,
    due_ms: i64,
) -> Result<(), HandlerError> {
    let due = from_unix_ms(due_ms).map_err(reject)?;
    ctx.schedule(
        Schedule::at(
            DRIP_TICK_SCHEDULE,
            due,
            DRIP_TICK,
            &TickInput {
                saga_id: saga_id.to_string(),
                expected_step,
            },
        )
        .map_err(|error| HandlerError::Rejected(error.to_string()))?,
    )
}

fn notify_message(
    saga_id: &str,
    intent: &NotificationIntent,
    cancel: bool,
) -> Result<OutboxMessage, HandlerError> {
    let command = if cancel {
        DRIP_CANCEL_NOTIFY_COMMAND
    } else {
        DRIP_NOTIFY_COMMAND
    };
    let payload =
        serde_json::to_vec(intent).map_err(|error| HandlerError::Rejected(error.to_string()))?;
    OutboxMessage::create_to(
        format!("{saga_id}:step:{}:{command}", intent.step_index),
        command,
        command,
        payload,
    )
    .map_err(|error| HandlerError::Rejected(error.to_string()))
}

/// Mount drip enroll, tick, cancel, and notification participant commands.
pub fn mount_drip<D>(routes: Routes<D>) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    let mut routes = routes;
    routes = DripEnroll.install(routes);
    routes = DripTick.install(routes);
    routes = DripCancel.install(routes);
    routes = DripNotify.install(routes);
    DripCancelNotify.install(routes)
}

struct DripEnroll;
struct DripTick;
struct DripCancel;
struct DripNotify;
struct DripCancelNotify;

impl<D> PortableCommand<D> for DripEnroll
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<EnrollInput, Succeeded<DripPayload>>(DRIP_ENROLL)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &EnrollInput| input.saga_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, DripCampaignSaga>| authenticated(ctx),
                handle_enroll,
            )
    }
}

impl<D> PortableCommand<D> for DripTick
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<TickInput, Succeeded<DripPayload>>(
                DRIP_TICK,
            ))
            .requires(Capability::Scheduling)
            .requires(Capability::Clock)
            .shard_by(|input: &TickInput| input.saga_id.clone())
            .guarded(schedule_guard::<DripCampaignSaga>, handle_tick)
    }
}

impl<D> PortableCommand<D> for DripCancel
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<CancelInput, Succeeded<DripPayload>>(DRIP_CANCEL)
                    .roles([ROLE_USER, ROLE_ADMIN]),
            )
            .requires(Capability::Scheduling)
            .shard_by(|input: &CancelInput| input.saga_id.clone())
            .guarded(
                |ctx: &CausalCommandContext<'_, DripCampaignSaga>| authenticated(ctx),
                handle_cancel,
            )
    }
}

impl<D> PortableCommand<D> for DripNotify
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<
                NotificationIntent,
                Succeeded<NotificationIntent>,
            >(DRIP_NOTIFY_COMMAND))
            .shard_by(|input: &NotificationIntent| {
                format!("{}:{}", input.campaign_id, input.contact_id)
            })
            .guarded(
                |_ctx: &CausalCommandContext<'_, DripCampaignSaga>| true,
                handle_notify,
            )
    }
}

impl<D> PortableCommand<D> for DripCancelNotify
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(typed_command::<
                NotificationIntent,
                Succeeded<NotificationIntent>,
            >(DRIP_CANCEL_NOTIFY_COMMAND))
            .shard_by(|input: &NotificationIntent| {
                format!("{}:{}", input.campaign_id, input.contact_id)
            })
            .guarded(
                |_ctx: &CausalCommandContext<'_, DripCampaignSaga>| true,
                handle_cancel_notify,
            )
    }
}

async fn handle_enroll(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    input: EnrollInput,
) -> Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError> {
    let now = ctx.now()?;
    let repo = ctx.repo();
    let mut saga = match repo.get(&input.saga_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    saga.start(
        input.saga_id.clone(),
        input.campaign_id,
        input.contact_id,
        input.conversion_goal,
        input.steps,
        unix_ms(now).map_err(reject)?,
        input.marketing_allowed,
    )
    .map_err(reject)?;
    if let Some(due) = saga.next_run_ms {
        arm_tick(ctx, &input.saga_id, saga.next_step, due)?;
    }
    let payload = payload_of(&saga, None);
    repo.publish_events().commit(saga)?.succeeded(payload)
}

async fn handle_tick(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    input: TickInput,
) -> Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError> {
    let now = ctx.now()?;
    let repo = ctx.repo();
    let mut saga = repo
        .get(&input.saga_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.saga_id.clone()))?;
    let already = saga
        .last_intent
        .as_ref()
        .is_some_and(|intent| intent.step_index == input.expected_step);
    let intent = saga
        .advance(input.expected_step, unix_ms(now).map_err(reject)?)
        .map_err(reject)?;
    if saga.status != DripEnrollmentStatus::Active {
        ctx.cancel_schedule(DRIP_TICK_SCHEDULE)?;
    } else if let Some(due) = saga.next_run_ms {
        arm_tick(ctx, &input.saga_id, saga.next_step, due)?;
    }
    let payload = payload_of(&saga, intent.clone());
    if let Some(intent) = intent {
        if already {
            return repo.commit(saga)?.succeeded(payload);
        }
        let message = notify_message(&input.saga_id, &intent, false)?;
        return repo
            .outbox(message)
            .publish_events()
            .commit(saga)?
            .succeeded(payload);
    }
    repo.publish_events().commit(saga)?.succeeded(payload)
}

async fn handle_cancel(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    input: CancelInput,
) -> Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError> {
    let repo = ctx.repo();
    let mut saga = repo
        .get(&input.saga_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.saga_id.clone()))?;
    match input.reason.as_str() {
        "opt_out" => saga.cancel_on_opt_out().map_err(reject)?,
        "conversion" => saga
            .cancel_on_conversion(input.goal_event.as_deref().unwrap_or(""))
            .map_err(reject)?,
        other => {
            return Err(HandlerError::Rejected(format!(
                "unknown drip cancel reason '{other}'"
            )))
        }
    }
    ctx.cancel_schedule(DRIP_TICK_SCHEDULE)?;
    let payload = payload_of(&saga, saga.last_intent.clone());
    if let Some(intent) = saga.last_intent.clone() {
        let message = notify_message(&input.saga_id, &intent, true)?;
        return repo
            .outbox(message)
            .publish_events()
            .commit(saga)?
            .succeeded(payload);
    }
    repo.publish_events().commit(saga)?.succeeded(payload)
}

async fn handle_notify(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    input: NotificationIntent,
) -> Result<PreparedCommand<Succeeded<NotificationIntent>>, HandlerError> {
    let repo = ctx.repo();
    let saga = repo.create();
    repo.commit(saga)?.succeeded(input)
}

async fn handle_cancel_notify(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    input: NotificationIntent,
) -> Result<PreparedCommand<Succeeded<NotificationIntent>>, HandlerError> {
    let repo = ctx.repo();
    let saga = repo.create();
    repo.commit(saga)?.succeeded(input)
}

#[allow(dead_code)]
fn _clock_anchor(now: SystemTime) -> SystemTime {
    now
}
