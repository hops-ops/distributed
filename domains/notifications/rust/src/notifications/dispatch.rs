//! Outbox staging and transport dispatch for queued notifications.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use distributed::command::{typed_command, PreparedCommand, Succeeded};
use distributed::microsvc::{
    CausalCommandContext, CausalRouteDependencies, HandlerError, PortableCommand,
    PreparedCommandHandler, Routes, TRANSPORT_ROLE,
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

/// Templates and transport captured by one notification mount.
#[derive(Clone)]
pub struct DispatchRuntime {
    pub templates: Vec<NotificationTemplate>,
    pub transport: Arc<dyn NotificationTransport>,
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
///
/// Templates and the transport stay on this mount. A second service can use a
/// different provider without replacing the first.
pub fn mount_notification_dispatch<D>(
    routes: Routes<D>,
    templates: Vec<NotificationTemplate>,
    transport: Arc<dyn NotificationTransport>,
) -> Routes<D>
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    NotificationDispatch(DispatchRuntime {
        templates,
        transport,
    })
    .install(routes)
}

struct NotificationDispatch(DispatchRuntime);

impl<D> PortableCommand<D> for NotificationDispatch
where
    D: CausalRouteDependencies<Aggregate = Notification> + Send + Sync + 'static,
{
    fn install(self, routes: Routes<D>) -> Routes<D> {
        routes
            .typed_command(
                typed_command::<DispatchRequest, Succeeded<DispatchRequest>>(DISPATCH_COMMAND)
                    .roles([TRANSPORT_ROLE]),
            )
            .requires(Capability::Clock)
            .shard_by(|input: &DispatchRequest| input.notification_id.clone())
            .guarded(
                |_ctx: &CausalCommandContext<'_, Notification>| true,
                BoundDispatch(self.0),
            )
    }
}

struct BoundDispatch(DispatchRuntime);

impl<'a> PreparedCommandHandler<'a, Notification, DispatchRequest, Succeeded<DispatchRequest>>
    for BoundDispatch
{
    type Future = Pin<
        Box<
            dyn Future<Output = Result<PreparedCommand<Succeeded<DispatchRequest>>, HandlerError>>
                + Send
                + 'a,
        >,
    >;

    fn call(
        &self,
        ctx: &'a CausalCommandContext<'a, Notification>,
        input: DispatchRequest,
    ) -> Self::Future {
        let runtime = self.0.clone();
        Box::pin(async move { handle_dispatch(ctx, input, &runtime).await })
    }
}

async fn handle_dispatch(
    ctx: &CausalCommandContext<'_, Notification>,
    input: DispatchRequest,
    runtime: &DispatchRuntime,
) -> Result<PreparedCommand<Succeeded<DispatchRequest>>, HandlerError> {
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
