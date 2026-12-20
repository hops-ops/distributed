//! Map subscription plan state onto entitlement grants.

use crate::account::BillingAccount;
use crate::entitlement::Entitlement;
use crate::error::{CommerceError, CommerceResult};
use crate::subscription::Subscription;
use crate::tenant::SubjectKind;

/// Action a host should apply to [`Entitlement`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntitlementSync {
    /// Grant or renew a plan entitlement.
    Grant {
        /// Stable entitlement id.
        entitlement_id: String,
        /// Owning tenant.
        tenant_id: String,
        /// Subject kind.
        subject_kind: SubjectKind,
        /// Subject id.
        subject_id: String,
        /// Entitlement key.
        kind: String,
        /// Provider subscription id.
        external_ref: Option<String>,
        /// Expiry, Unix milliseconds.
        expires_at_ms: Option<i64>,
    },
    /// Revoke a plan entitlement.
    Revoke {
        /// Stable entitlement id.
        entitlement_id: String,
    },
    /// No change.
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
) -> CommerceResult<Vec<EntitlementSync>> {
    if !account.is_created() {
        return Err(CommerceError::rejected("billing account not found"));
    }
    if !subscription.is_created() {
        return Err(CommerceError::rejected("subscription not found"));
    }
    if subscription.account_id != account.account_id {
        return Err(CommerceError::rejected(
            "subscription does not belong to this billing account",
        ));
    }
    if subscription.tenant_id != account.tenant_id {
        return Err(CommerceError::rejected(
            "subscription tenant does not match billing account",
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
            .ok_or_else(|| CommerceError::rejected("billing subject kind is missing"))?;
        actions.push(EntitlementSync::Grant {
            entitlement_id: entitlement_id_for(&subscription.subscription_id, &subscription.plan),
            tenant_id: account.tenant_id.clone(),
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
) -> CommerceResult<()> {
    match action {
        EntitlementSync::Grant {
            entitlement_id,
            tenant_id,
            subject_kind,
            subject_id,
            kind,
            external_ref,
            expires_at_ms,
        } => entitlement.grant(
            entitlement_id,
            tenant_id,
            *subject_kind,
            subject_id,
            kind,
            external_ref.clone(),
            *expires_at_ms,
        ),
        EntitlementSync::Revoke { entitlement_id } => {
            if !entitlement.is_created() {
                return Ok(());
            }
            if entitlement.entitlement_id != *entitlement_id {
                return Err(CommerceError::rejected("entitlement id mismatch"));
            }
            entitlement.revoke()
        }
        EntitlementSync::Noop => Ok(()),
    }
}
