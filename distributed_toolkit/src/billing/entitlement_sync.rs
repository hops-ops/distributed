//! Map subscription plan state onto identity entitlement grants.

use distributed_identity::entitlements::{Entitlement, EntitlementSubjectKind};

use super::account::BillingAccount;
use super::subscription::Subscription;
use crate::error::{ToolkitError, ToolkitResult};

/// Action a host should apply to [`Entitlement`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntitlementSync {
    Grant {
        entitlement_id: String,
        subject_kind: EntitlementSubjectKind,
        subject_id: String,
        kind: String,
        external_ref: Option<String>,
        expires_at_ms: Option<i64>,
    },
    Revoke {
        entitlement_id: String,
    },
    Noop,
}

/// Stable entitlement id for a billing subscription plan.
pub fn entitlement_id_for(subscription_id: &str, plan: &str) -> String {
    format!("billing.subscription.{subscription_id}.{plan}")
}

/// Decide whether the current subscription should grant or revoke access.
///
/// When `previous_plan` is set and differs from the live plan, the previous
/// grant is revoked before the new plan is granted.
pub fn entitlement_sync(
    account: &BillingAccount,
    subscription: &Subscription,
    previous_plan: Option<&str>,
) -> ToolkitResult<Vec<EntitlementSync>> {
    if !account.is_created() {
        return Err(ToolkitError::rejected("billing account not found"));
    }
    if !subscription.is_created() {
        return Err(ToolkitError::rejected("subscription not found"));
    }
    if subscription.account_id != account.account_id {
        return Err(ToolkitError::rejected(
            "subscription does not belong to this billing account",
        ));
    }
    let mut actions = Vec::new();
    if let Some(previous) = previous_plan
        .map(str::trim)
        .filter(|plan| !plan.is_empty() && *plan != subscription.plan)
    {
        actions.push(EntitlementSync::Revoke {
            entitlement_id: entitlement_id_for(&subscription.subscription_id, previous),
        });
    }
    if subscription.status.grants_access() {
        let subject_kind = account
            .subject_kind
            .ok_or_else(|| ToolkitError::rejected("billing subject kind is missing"))?;
        actions.push(EntitlementSync::Grant {
            entitlement_id: entitlement_id_for(&subscription.subscription_id, &subscription.plan),
            subject_kind,
            subject_id: account.subject_id.clone(),
            kind: subscription.plan.clone(),
            external_ref: Some(subscription.provider_subscription_id.clone()),
            expires_at_ms: subscription.current_period_end_ms,
        });
    } else {
        actions.push(EntitlementSync::Revoke {
            entitlement_id: entitlement_id_for(&subscription.subscription_id, &subscription.plan),
        });
    }
    Ok(actions)
}

/// Apply a sync action to an in-memory entitlement aggregate.
pub fn apply_entitlement_sync(
    entitlement: &mut Entitlement,
    action: &EntitlementSync,
) -> ToolkitResult<()> {
    match action {
        EntitlementSync::Grant {
            entitlement_id,
            subject_kind,
            subject_id,
            kind,
            external_ref,
            expires_at_ms,
        } => entitlement
            .grant(
                entitlement_id,
                *subject_kind,
                subject_id,
                kind,
                external_ref.clone(),
                *expires_at_ms,
            )
            .map_err(|error| ToolkitError::rejected(error.to_string())),
        EntitlementSync::Revoke { entitlement_id } => {
            if !entitlement.is_created() {
                return Ok(());
            }
            if entitlement.entitlement_id != *entitlement_id {
                return Err(ToolkitError::rejected("entitlement id mismatch"));
            }
            entitlement
                .revoke()
                .map_err(|error| ToolkitError::rejected(error.to_string()))
        }
        EntitlementSync::Noop => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::billing::account::BillingProvider;
    use crate::billing::subscription::SubscriptionStatus;

    #[test]
    fn active_plan_grants_and_cancel_revokes() {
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
        let mut subscription = Subscription::default();
        subscription
            .start(crate::billing::subscription::StartSubscription {
                subscription_id: "sub-1".into(),
                account_id: "acct-1".into(),
                provider: BillingProvider::Stripe,
                provider_subscription_id: "sub_stripe".into(),
                plan: "pro".into(),
                status: SubscriptionStatus::Active,
                current_period_end_ms: Some(50),
            })
            .unwrap();
        let grant = entitlement_sync(&account, &subscription, None).unwrap();
        let mut entitlement = Entitlement::default();
        apply_entitlement_sync(&mut entitlement, &grant[0]).unwrap();
        assert!(entitlement.is_active_at(10));
        assert_eq!(entitlement.kind, "pro");

        subscription.cancel().unwrap();
        let revoke = entitlement_sync(&account, &subscription, None).unwrap();
        apply_entitlement_sync(&mut entitlement, &revoke[0]).unwrap();
        assert!(!entitlement.is_active_at(10));
    }

    #[test]
    fn renewal_extends_expiry_and_reactivation_restores_access() {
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
        let mut subscription = Subscription::default();
        subscription
            .start(crate::billing::subscription::StartSubscription {
                subscription_id: "sub-1".into(),
                account_id: "acct-1".into(),
                provider: BillingProvider::Stripe,
                provider_subscription_id: "sub_stripe".into(),
                plan: "pro".into(),
                status: SubscriptionStatus::Active,
                current_period_end_ms: Some(50),
            })
            .unwrap();
        let mut entitlement = Entitlement::default();
        let grant = entitlement_sync(&account, &subscription, None).unwrap();
        apply_entitlement_sync(&mut entitlement, &grant[0]).unwrap();
        assert!(!entitlement.is_active_at(50));

        subscription
            .apply_update("pro", SubscriptionStatus::Active, Some(90), false)
            .unwrap();
        let renewed = entitlement_sync(&account, &subscription, None).unwrap();
        apply_entitlement_sync(&mut entitlement, &renewed[0]).unwrap();
        assert!(entitlement.is_active_at(50));
        assert!(!entitlement.is_active_at(90));

        subscription.cancel().unwrap();
        let revoke = entitlement_sync(&account, &subscription, None).unwrap();
        apply_entitlement_sync(&mut entitlement, &revoke[0]).unwrap();
        assert!(!entitlement.is_active_at(10));

        subscription
            .apply_update("pro", SubscriptionStatus::Active, Some(120), false)
            .unwrap();
        let restored = entitlement_sync(&account, &subscription, None).unwrap();
        apply_entitlement_sync(&mut entitlement, &restored[0]).unwrap();
        assert!(entitlement.is_active_at(100));
        assert!(!entitlement.revoked);
    }
}
