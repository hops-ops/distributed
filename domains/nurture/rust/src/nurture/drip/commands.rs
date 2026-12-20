//! Portable drip commands: schedule the next step and stage notification intents
//! in the same commit as the enrollment transition.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::schedule::schedule_guard;
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand,
    PreparedCommandHandler, Routes, TRANSPORT_ROLE,
};
use distributed::outbox::OutboxMessage;
use distributed::schedule::{Capability, Schedule};
use serde::{Deserialize, Serialize};

use super::campaign::DripStep;
use super::campaign::{NotificationIntent, DRIP_CANCEL_NOTIFY_COMMAND, DRIP_NOTIFY_COMMAND};
use super::enrollment::{DripCampaignSaga, DripEnrollmentStatus};
use crate::error::ToolkitError;
use crate::notifications::{
    dispatch, Channel, DispatchRuntime, Notification, NotificationTemplate, QueueNotification,
};
use crate::rbac::{authenticated, ROLE_ADMIN, ROLE_USER};
use crate::time::{from_unix_ms, unix_ms};

/// Host-resolved marketing consent for one contact. Callers must not supply
/// this flag themselves.
pub type ContactConsent = Arc<dyn Fn(&str) -> bool + Send + Sync>;
/// Host-resolved delivery address for one contact.
pub type ContactDestination = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
/// Whether `actor` may manage `contact_id`.
pub type ContactAccess = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;
/// Whether `actor` may manage `campaign_id`.
pub type CampaignAccess = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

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

/// Mount drip enroll, tick, and cancel.
///
/// Consent, contact access, and campaign access are resolved by the host.
/// Enrollment and cancellation reject an actor who cannot manage that
/// contact and campaign.
pub fn mount_drip<D>(
    routes: Routes<D>,
    consent: ContactConsent,
    contact_access: ContactAccess,
    campaign_access: CampaignAccess,
) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    let access = DripAccess {
        consent,
        contact_access,
        campaign_access,
    };
    let mut routes = routes;
    routes = DripEnroll(access.clone()).install(routes);
    routes = DripTick.install(routes);
    DripCancel(access).install(routes)
}

#[derive(Clone)]
struct DripAccess {
    consent: ContactConsent,
    contact_access: ContactAccess,
    campaign_access: CampaignAccess,
}

impl DripAccess {
    fn allows(&self, actor: &str, contact_id: &str, campaign_id: &str) -> bool {
        (self.contact_access)(actor, contact_id) && (self.campaign_access)(actor, campaign_id)
    }
}

/// Mount transport participants that turn drip intents into durable notifications.
pub fn mount_drip_notifications<D>(
    routes: Routes<D>,
    templates: Vec<NotificationTemplate>,
    transport: Arc<dyn crate::notifications::NotificationTransport>,
    consent: ContactConsent,
    destination: ContactDestination,
) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    let runtime = DripNotifyRuntime {
        dispatch: DispatchRuntime {
            templates,
            transport,
        },
        consent,
        destination,
    };
    let mut routes = routes;
    routes = DripNotify(runtime.clone()).install(routes);
    DripCancelNotify.install(routes)
}

#[derive(Clone)]
struct DripNotifyRuntime {
    dispatch: DispatchRuntime,
    consent: ContactConsent,
    destination: ContactDestination,
}

struct DripEnroll(DripAccess);
struct DripTick;
struct DripCancel(DripAccess);
struct DripNotify(DripNotifyRuntime);
struct DripCancelNotify;

impl<D> PortableCommand<D> for DripEnroll
where
    D: CausalRouteDependencies<Aggregate = DripCampaignSaga> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        let access = self.0;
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
                BoundEnroll(access),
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
                BoundCancel(self.0),
            )
    }
}

impl<D> PortableCommand<D> for DripNotify
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<NotificationIntent, Succeeded<NotificationIntent>>(
                    DRIP_NOTIFY_COMMAND,
                )
                .roles([TRANSPORT_ROLE]),
            )
            .requires(Capability::Clock)
            .shard_by(|input: &NotificationIntent| {
                format!("{}:{}", input.campaign_id, input.contact_id)
            })
            .guarded(
                |_ctx: &CausalCommandContext<'_, Notification>| true,
                BoundNotify(self.0),
            )
    }
}

impl<D> PortableCommand<D> for DripCancelNotify
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<NotificationIntent, Succeeded<NotificationIntent>>(
                    DRIP_CANCEL_NOTIFY_COMMAND,
                )
                .roles([TRANSPORT_ROLE]),
            )
            .requires(Capability::Clock)
            .shard_by(|input: &NotificationIntent| {
                format!("{}:{}", input.campaign_id, input.contact_id)
            })
            .guarded(
                |_ctx: &CausalCommandContext<'_, Notification>| true,
                BoundCancelNotify,
            )
    }
}

struct BoundEnroll(DripAccess);
struct BoundCancel(DripAccess);
struct BoundNotify(DripNotifyRuntime);
struct BoundCancelNotify;

impl<'a> PreparedCommandHandler<'a, DripCampaignSaga, EnrollInput, Succeeded<DripPayload>>
    for BoundEnroll
{
    type Future = Pin<
        Box<
            dyn Future<Output = Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError>>
                + Send
                + 'a,
        >,
    >;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, DripCampaignSaga>,
        input: EnrollInput,
    ) -> Self::Future {
        let access = self.0.clone();
        Box::pin(async move { handle_enroll(ctx, input, &access).await })
    }
}

impl<'a> PreparedCommandHandler<'a, DripCampaignSaga, CancelInput, Succeeded<DripPayload>>
    for BoundCancel
{
    type Future = Pin<
        Box<
            dyn Future<Output = Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError>>
                + Send
                + 'a,
        >,
    >;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, DripCampaignSaga>,
        input: CancelInput,
    ) -> Self::Future {
        let access = self.0.clone();
        Box::pin(async move { handle_cancel(ctx, input, &access).await })
    }
}

impl<'a> PreparedCommandHandler<'a, Notification, NotificationIntent, Succeeded<NotificationIntent>>
    for BoundNotify
{
    type Future = Pin<
        Box<
            dyn Future<
                    Output = Result<PreparedCommand<Succeeded<NotificationIntent>>, HandlerError>,
                > + Send
                + 'a,
        >,
    >;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, Notification>,
        input: NotificationIntent,
    ) -> Self::Future {
        let runtime = self.0.clone();
        Box::pin(async move { handle_notify(ctx, input, &runtime).await })
    }
}

impl<'a> PreparedCommandHandler<'a, Notification, NotificationIntent, Succeeded<NotificationIntent>>
    for BoundCancelNotify
{
    type Future = Pin<
        Box<
            dyn Future<
                    Output = Result<PreparedCommand<Succeeded<NotificationIntent>>, HandlerError>,
                > + Send
                + 'a,
        >,
    >;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, Notification>,
        input: NotificationIntent,
    ) -> Self::Future {
        Box::pin(async move { handle_cancel_notify(ctx, input).await })
    }
}

fn actor_id(ctx: &CausalCommandContext<'_, DripCampaignSaga>) -> Result<String, HandlerError> {
    ctx.user_id().map(str::to_string)
}

async fn handle_enroll(
    ctx: &CausalCommandContext<'_, DripCampaignSaga>,
    input: EnrollInput,
    access: &DripAccess,
) -> Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError> {
    let actor = actor_id(ctx)?;
    if !access.allows(&actor, &input.contact_id, &input.campaign_id) {
        return Err(HandlerError::Rejected(
            "actor cannot manage this contact and campaign".into(),
        ));
    }
    let now = ctx.now()?;
    let repo = ctx.repo();
    let mut saga = match repo.get(&input.saga_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    let marketing_allowed = (access.consent)(&input.contact_id);
    saga.start(
        input.saga_id.clone(),
        input.campaign_id,
        input.contact_id,
        input.conversion_goal,
        input.steps,
        unix_ms(now).map_err(reject)?,
        marketing_allowed,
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
    access: &DripAccess,
) -> Result<PreparedCommand<Succeeded<DripPayload>>, HandlerError> {
    let actor = actor_id(ctx)?;
    let repo = ctx.repo();
    let mut saga = repo
        .get(&input.saga_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.saga_id.clone()))?;
    if !access.allows(&actor, &saga.contact_id, &saga.campaign_id) {
        return Err(HandlerError::Rejected(
            "actor cannot manage this contact and campaign".into(),
        ));
    }
    let transitioned = match input.reason.as_str() {
        "opt_out" => saga.cancel_on_opt_out().map_err(reject)?,
        "conversion" => saga
            .cancel_on_conversion(input.goal_event.as_deref().unwrap_or(""))
            .map_err(reject)?,
        other => {
            return Err(HandlerError::Rejected(format!(
                "unknown drip cancel reason '{other}'"
            )))
        }
    };
    if !transitioned {
        let payload = payload_of(&saga, None);
        return repo.commit(saga)?.succeeded(payload);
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

fn drip_notification_id(intent: &NotificationIntent) -> String {
    format!(
        "drip:{}:{}:{}",
        intent.campaign_id, intent.contact_id, intent.step_index
    )
}

async fn handle_notify(
    ctx: &CausalCommandContext<'_, Notification>,
    input: NotificationIntent,
    runtime: &DripNotifyRuntime,
) -> Result<PreparedCommand<Succeeded<NotificationIntent>>, HandlerError> {
    if !(runtime.consent)(&input.contact_id) {
        return Err(HandlerError::Rejected(
            "contact is not allowed to receive marketing".into(),
        ));
    }
    let destination = (runtime.destination)(&input.contact_id).ok_or_else(|| {
        HandlerError::Rejected(format!("no destination for contact {}", input.contact_id))
    })?;
    let channel = Channel::parse(&input.channel)
        .map_err(|error| HandlerError::Rejected(error.to_string()))?;
    let notification_id = drip_notification_id(&input);
    let repo = ctx.repo();
    let mut notification = match repo.get(&notification_id).await? {
        Some(existing) => existing,
        None => repo.create(),
    };
    let now_ms = unix_ms(ctx.now()?).map_err(|error| HandlerError::Rejected(error.to_string()))?;
    if !notification.is_created() {
        notification
            .queue(QueueNotification {
                notification_id: notification_id.clone(),
                principal_id: input.contact_id.clone(),
                category: "nurture".into(),
                channel,
                destination,
                template_key: input.template.clone(),
                template_vars: Default::default(),
                queued_at_ms: now_ms,
            })
            .map_err(|error| HandlerError::Rejected(error.to_string()))?;
    }
    dispatch(
        &mut notification,
        None,
        &runtime.dispatch.templates,
        runtime.dispatch.transport.as_ref(),
        now_ms,
    )
    .map_err(|error| HandlerError::Rejected(error.to_string()))?;
    repo.publish_events().commit(notification)?.succeeded(input)
}

async fn handle_cancel_notify(
    ctx: &CausalCommandContext<'_, Notification>,
    input: NotificationIntent,
) -> Result<PreparedCommand<Succeeded<NotificationIntent>>, HandlerError> {
    let notification_id = drip_notification_id(&input);
    let repo = ctx.repo();
    let Some(mut notification) = repo.get(&notification_id).await? else {
        let empty = repo.create();
        return repo.commit(empty)?.succeeded(input);
    };
    if notification.status == crate::notifications::DeliveryStatus::Queued {
        let now_ms =
            unix_ms(ctx.now()?).map_err(|error| HandlerError::Rejected(error.to_string()))?;
        notification
            .mark_failed("drip cancelled", now_ms)
            .map_err(|error| HandlerError::Rejected(error.to_string()))?;
        return repo.publish_events().commit(notification)?.succeeded(input);
    }
    repo.commit(notification)?.succeeded(input)
}

#[allow(dead_code)]
fn _clock_anchor(now: SystemTime) -> SystemTime {
    now
}
