//! Optional durable billing ingress workflow.
//!
//! The provider event id is the stable command identity. Subscription and
//! entitlement transitions are applied first; the receipt is marked only after
//! those idempotent writes succeed.

use distributed_identity::entitlements::Entitlement;

use super::account::{BillingAccount, BillingProvider};
use super::entitlement_sync::{apply_entitlement_sync, entitlement_sync};
use super::receipt::BillingWebhookReceipt;
use super::subscription::{StartSubscription, Subscription, SubscriptionStatus};
use super::webhook::{webhook_receipt_id, BillingWebhookEvent, WebhookKind};
use crate::error::{ToolkitError, ToolkitResult};

/// Outcome of applying one verified provider event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillingApplyOutcome {
    AlreadyApplied,
    Applied,
}

/// Stable ingress command id for a provider event.
pub fn billing_ingress_command_id(provider: BillingProvider, event_id: &str) -> String {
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

fn apply_subscription_event(
    account: &BillingAccount,
    subscription: &mut Subscription,
    event: &BillingWebhookEvent,
) -> ToolkitResult<()> {
    let subscription_id = event
        .subscription_id
        .as_deref()
        .ok_or_else(|| ToolkitError::rejected("webhook missing subscription id"))?;
    let plan = event.plan.clone().unwrap_or_else(|| "unknown".into());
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
            provider: event.provider,
            provider_subscription_id: subscription_id.to_string(),
            plan,
            status,
            current_period_end_ms: event.current_period_end_ms,
        })?;
        return Ok(());
    }
    if event.kind == WebhookKind::SubscriptionDeleted || status == SubscriptionStatus::Canceled {
        subscription.cancel()
    } else {
        subscription.apply_update(
            plan,
            status,
            event.current_period_end_ms,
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
) -> ToolkitResult<BillingApplyOutcome> {
    if receipt.is_processed() {
        return Ok(BillingApplyOutcome::AlreadyApplied);
    }
    let previous_plan = subscription.is_created().then(|| subscription.plan.clone());
    apply_subscription_event(account, subscription, event)?;
    for action in entitlement_sync(account, subscription, previous_plan.as_deref())? {
        match &action {
            crate::billing::EntitlementSync::Revoke { entitlement_id }
                if previous_entitlement.as_ref().is_some_and(|previous| {
                    previous.is_created() && previous.entitlement_id == *entitlement_id
                }) =>
            {
                apply_entitlement_sync(previous_entitlement.as_deref_mut().unwrap(), &action)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::billing::account::BillingProvider;
    use distributed_identity::entitlements::EntitlementSubjectKind;

    fn account() -> BillingAccount {
        let mut account = BillingAccount::default();
        account
            .open(
                "acct-1",
                EntitlementSubjectKind::Org,
                "org-1",
                BillingProvider::Stripe,
                "billing@example.com",
            )
            .unwrap();
        account
    }

    fn checkout_event() -> BillingWebhookEvent {
        BillingWebhookEvent {
            provider: BillingProvider::Stripe,
            event_id: "evt_1".into(),
            kind: WebhookKind::CheckoutCompleted,
            customer_id: Some("cus_1".into()),
            subscription_id: Some("sub_1".into()),
            plan: Some("pro".into()),
            status: Some(SubscriptionStatus::Active),
            current_period_end_ms: Some(50),
            cancel_at_period_end: false,
        }
    }

    #[test]
    fn receipt_is_marked_only_after_subscription_and_entitlement_succeed() {
        let account = account();
        let event = checkout_event();
        let mut receipt = BillingWebhookReceipt::default();
        let mut subscription = Subscription::default();
        let mut entitlement = Entitlement::default();

        let mut broken = account.clone();
        broken.account_id.clear();
        assert!(apply_verified_webhook(
            &mut receipt,
            &broken,
            &mut subscription,
            None,
            &mut entitlement,
            &event,
            10,
        )
        .is_err());
        assert!(!receipt.is_processed());
        assert!(!subscription.is_created());

        assert_eq!(
            apply_verified_webhook(
                &mut receipt,
                &account,
                &mut subscription,
                None,
                &mut entitlement,
                &event,
                11,
            )
            .unwrap(),
            BillingApplyOutcome::Applied
        );
        assert!(receipt.is_processed());
        assert!(entitlement.is_active_at(10));
        assert_eq!(
            apply_verified_webhook(
                &mut receipt,
                &account,
                &mut subscription,
                None,
                &mut entitlement,
                &event,
                12,
            )
            .unwrap(),
            BillingApplyOutcome::AlreadyApplied
        );
    }

    #[test]
    fn plan_change_revokes_the_previous_entitlement_then_grants_the_new_plan() {
        let account = account();
        let mut subscription = Subscription::default();
        let mut pro = Entitlement::default();
        let mut team = Entitlement::default();
        let mut receipt = BillingWebhookReceipt::default();
        apply_verified_webhook(
            &mut receipt,
            &account,
            &mut subscription,
            None,
            &mut pro,
            &checkout_event(),
            10,
        )
        .unwrap();

        let mut update = checkout_event();
        update.event_id = "evt_2".into();
        update.kind = WebhookKind::SubscriptionUpdated;
        update.plan = Some("team".into());
        let mut receipt = BillingWebhookReceipt::default();
        // Crash window: previous plan revoked, new plan not yet granted.
        pro.revoke().unwrap();
        assert!(!pro.is_active_at(10));
        apply_verified_webhook(
            &mut receipt,
            &account,
            &mut subscription,
            Some(&mut pro),
            &mut team,
            &update,
            11,
        )
        .unwrap();
        assert!(!pro.is_active_at(11));
        assert_eq!(team.kind, "team");
        assert!(team.is_active_at(11));
        assert!(receipt.is_processed());
    }
}
