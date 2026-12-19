//! Outbox staging and transport dispatch for queued notifications.

use std::sync::{Arc, RwLock};

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand, Routes,
};
use distributed::outbox::OutboxMessage;
use distributed::schedule::Capability;
use serde::{Deserialize, Serialize};

use super::notification::{DeliveryStatus, Notification};
use super::preference::NotificationPreference;
use super::template::NotificationTemplate;
use super::transport::NotificationTransport;
use crate::error::{ToolkitError, ToolkitResult};
use crate::time::unix_ms;

/// Command the outbox worker delivers after a notification is queued.
pub const DISPATCH_COMMAND: &str = "toolkit.notification.dispatch";

/// Payload staged on the outbox for [`DISPATCH_COMMAND`].
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::command::CommandInput,
    distributed::command::CommandOutput,
)]
pub struct DispatchRequest {
    pub notification_id: String,
}

struct DispatchRuntime {
    templates: Vec<NotificationTemplate>,
    transport: Arc<dyn NotificationTransport>,
}

static RUNTIME: RwLock<Option<DispatchRuntime>> = RwLock::new(None);

fn current_runtime() -> Result<DispatchRuntime, HandlerError> {
    RUNTIME
        .read()
        .ok()
        .and_then(|guard| {
            guard.as_ref().map(|runtime| DispatchRuntime {
                templates: runtime.templates.clone(),
                transport: runtime.transport.clone(),
            })
        })
        .ok_or_else(|| HandlerError::Rejected("notification dispatch is not mounted".into()))
}

/// Stage a dispatch command for a queued notification.
pub fn dispatch_outbox_message(notification: &Notification) -> ToolkitResult<OutboxMessage> {
    if !notification.is_created() {
        return Err(ToolkitError::rejected("notification not found"));
    }
    if notification.status != DeliveryStatus::Queued {
        return Err(ToolkitError::rejected(
            "only queued notifications can be staged on the outbox",
        ));
    }
    let payload = serde_json::to_vec(&DispatchRequest {
        notification_id: notification.notification_id.clone(),
    })
    .map_err(|error| ToolkitError::rejected(error.to_string()))?;
    OutboxMessage::create_to(
        format!("{}:dispatch", notification.notification_id),
        DISPATCH_COMMAND,
        DISPATCH_COMMAND,
        payload,
    )
    .map_err(|error| ToolkitError::rejected(error.to_string()))
}

/// Render, apply preferences, send, and record delivery on the aggregate.
///
/// A notification that is no longer queued is left unchanged so a retry after
/// a successful send does not deliver again. Transports should treat
/// `notification_id` as the provider idempotency key.
pub fn dispatch(
    notification: &mut Notification,
    preference: Option<&NotificationPreference>,
    templates: &[NotificationTemplate],
    transport: &dyn NotificationTransport,
    now_ms: i64,
) -> ToolkitResult<()> {
    if !notification.is_created() {
        return Err(ToolkitError::rejected("notification not found"));
    }
    if notification.status != DeliveryStatus::Queued {
        return Ok(());
    }
    let channel = notification
        .channel
        .ok_or_else(|| ToolkitError::rejected("notification channel is missing"))?;
    if preference.is_some_and(|pref| !pref.allows(channel)) {
        notification.mark_failed("channel disabled by preference", now_ms)?;
        return Ok(());
    }
    let template = templates
        .iter()
        .find(|template| template.key == notification.template_key && template.channel == channel)
        .ok_or_else(|| {
            ToolkitError::rejected(format!(
                "no template '{}' for channel {}",
                notification.template_key,
                channel.as_str()
            ))
        })?;
    let rendered = template.render(
        &notification.notification_id,
        &notification.principal_id,
        &notification.category,
        &notification.destination,
        &notification.template_vars,
    )?;
    match transport.send(&rendered) {
        Ok(receipt) => {
            notification.mark_sent(
                &rendered.subject,
                &rendered.body,
                &receipt.provider_id,
                now_ms,
            )?;
            if receipt.delivered {
                notification.mark_delivered(now_ms)?;
            }
            Ok(())
        }
        Err(error) => {
            notification.mark_failed(error.to_string(), now_ms)?;
            Ok(())
        }
    }
}

/// Mount the transport-only dispatch command for queued notifications.
pub fn mount_notification_dispatch<D>(
    routes: Routes<D>,
    templates: Vec<NotificationTemplate>,
    transport: Arc<dyn NotificationTransport>,
) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    if let Ok(mut slot) = RUNTIME.write() {
        *slot = Some(DispatchRuntime {
            templates,
            transport,
        });
    }
    NotificationDispatch.install(routes)
}

struct NotificationDispatch;

impl<D> PortableCommand<D> for NotificationDispatch
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<DispatchRequest, Succeeded<DispatchRequest>>(DISPATCH_COMMAND),
            )
            .requires(Capability::Clock)
            .shard_by(|input: &DispatchRequest| input.notification_id.clone())
            .guarded(
                |_ctx: &CausalCommandContext<'_, Notification>| true,
                handle_dispatch,
            )
    }
}

async fn handle_dispatch(
    ctx: &CausalCommandContext<'_, Notification>,
    input: DispatchRequest,
) -> Result<PreparedCommand<Succeeded<DispatchRequest>>, HandlerError> {
    let runtime = current_runtime()?;
    let repo = ctx.repo();
    let mut notification = repo
        .get(&input.notification_id)
        .await?
        .ok_or_else(|| HandlerError::NotFound(input.notification_id.clone()))?;
    let now_ms = unix_ms(ctx.now()?).map_err(|error| HandlerError::Rejected(error.to_string()))?;
    dispatch(
        &mut notification,
        None,
        &runtime.templates,
        runtime.transport.as_ref(),
        now_ms,
    )
    .map_err(|error| HandlerError::Rejected(error.to_string()))?;
    repo.publish_events().commit(notification)?.succeeded(input)
}
