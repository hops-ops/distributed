//! Durable billing ingress workflow.
//!
//! The provider event id is the stable command identity. Subscription and
//! entitlement transitions are applied first; the receipt is marked only after
//! those idempotent writes succeed.

use crate::account::{BillingAccount, BillingProviderKind};
use crate::entitlement::Entitlement;
use crate::entitlement_sync::{apply_entitlement_sync, entitlement_sync, EntitlementSync};
use crate::error::{CommerceError, CommerceResult};
use crate::receipt::BillingWebhookReceipt;
use crate::subscription::{StartSubscription, Subscription, SubscriptionStatus};
use crate::webhook::{webhook_receipt_id, BillingWebhookEvent, WebhookKind};

/// Outcome of applying one verified provider event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillingApplyOutcome {
    /// The receipt was already processed.
    AlreadyApplied,
    /// Subscription and entitlements were updated and the receipt marked.
    Applied,
}

/// Stable ingress command id for a provider event.
pub fn billing_ingress_command_id(provider: BillingProviderKind, event_id: &str) -> String {
    webhook_receipt_id(provider, event_id)
}

fn event_kind_label(kind: WebhookKind) -> &'static str {
    match kind {
        WebhookKind::CheckoutCompleted => "checkout_completed",
        WebhookKind::SubscriptionUpdated => "subscription_updated",
        WebhookKind::SubscriptionDeleted => "subscription_deleted",
        WebhookKind::PaymentFailed => "payment_failed",
    }
}

// Status-only provider events keep the existing plan. A new subscription
// needs a real plan before it can create any grants.
pub(crate) fn effective_plan<'a>(
    subscription: &'a Subscription,
    event: &'a BillingWebhookEvent,
) -> CommerceResult<&'a str> {
    event
        .plan
        .as_deref()
        .or_else(|| {
            subscription
                .is_created()
                .then_some(subscription.plan.as_str())
        })
        .ok_or_else(|| CommerceError::rejected("webhook missing initial plan"))
}

fn apply_subscription_event(
    account: &BillingAccount,
    subscription: &mut Subscription,
    event: &BillingWebhookEvent,
) -> CommerceResult<()> {
    let subscription_id = event
        .subscription_id
        .as_deref()
        .ok_or_else(|| CommerceError::rejected("webhook missing subscription id"))?;
    let plan = effective_plan(subscription, event)?.to_owned();
    let status = event.status.unwrap_or(match event.kind {
        WebhookKind::CheckoutCompleted | WebhookKind::SubscriptionUpdated => {
            SubscriptionStatus::Active
        }
        WebhookKind::SubscriptionDeleted => SubscriptionStatus::Canceled,
        WebhookKind::PaymentFailed => SubscriptionStatus::PastDue,
    });
    if !subscription.is_created() {
        subscription.start(StartSubscription {
            subscription_id: subscription_id.to_string(),
            account_id: account.account_id.clone(),
            tenant_id: account.tenant_id.clone(),
            provider: event.provider,
            provider_subscription_id: subscription_id.to_string(),
            plan,
            status,
            current_period_end_ms: event.current_period_end_ms,
        })?;
        return Ok(());
    }
    if subscription.tenant_id != account.tenant_id {
        return Err(CommerceError::rejected(
            "subscription tenant does not match billing account",
        ));
    }
    if event.kind == WebhookKind::SubscriptionDeleted || status == SubscriptionStatus::Canceled {
        subscription.cancel()
    } else {
        subscription.apply_update(
            plan,
            status,
            event
                .current_period_end_ms
                .or(subscription.current_period_end_ms),
            event.cancel_at_period_end,
        )
    }
}

/// Apply a verified webhook to subscription and entitlement, then mark the receipt.
///
/// If the receipt is already processed, later steps are skipped. A failure
/// before the receipt write leaves the event unmarked so the provider retry
/// can finish the workflow.
pub fn apply_verified_webhook(
    receipt: &mut BillingWebhookReceipt,
    account: &BillingAccount,
    subscription: &mut Subscription,
    mut previous_entitlement: Option<&mut Entitlement>,
    entitlement: &mut Entitlement,
    event: &BillingWebhookEvent,
    now_ms: i64,
) -> CommerceResult<BillingApplyOutcome> {
    if receipt.is_processed() {
        return Ok(BillingApplyOutcome::AlreadyApplied);
    }
    if !account.is_created() {
        return Err(CommerceError::rejected("billing account not found"));
    }
    let previous_plan = subscription.is_created().then(|| subscription.plan.clone());
    apply_subscription_event(account, subscription, event)?;
    for action in entitlement_sync(account, subscription, previous_plan.as_deref())? {
        match &action {
            EntitlementSync::Revoke { entitlement_id }
                if previous_entitlement.as_ref().is_some_and(|previous| {
                    previous.is_created() && previous.entitlement_id == *entitlement_id
                }) =>
            {
                apply_entitlement_sync(
                    previous_entitlement
                        .as_deref_mut()
                        .expect("previous entitlement is present"),
                    &action,
                )?;
            }
            _ => apply_entitlement_sync(entitlement, &action)?,
        }
    }
    receipt.mark_processed(
        event.provider,
        &event.event_id,
        event_kind_label(event.kind),
        now_ms,
    )?;
    Ok(BillingApplyOutcome::Applied)
}
