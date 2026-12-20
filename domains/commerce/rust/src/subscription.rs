//! Subscription aggregate.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::account::BillingProviderKind;
use crate::error::{require_nonempty, CommerceError, CommerceResult};

/// Provider subscription status, normalized across Stripe and Paddle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    /// Checkout started but not paid.
    #[default]
    Incomplete,
    /// Trial access.
    Trialing,
    /// Paid and current.
    Active,
    /// Payment failed; access is retained during dunning.
    PastDue,
    /// Ended.
    Canceled,
    /// Unpaid after dunning.
    Unpaid,
}

impl SubscriptionStatus {
    /// Stable lowercase label.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Incomplete => "incomplete",
            Self::Trialing => "trialing",
            Self::Active => "active",
            Self::PastDue => "past_due",
            Self::Canceled => "canceled",
            Self::Unpaid => "unpaid",
        }
    }

    /// Parse a provider status label.
    pub fn parse(value: &str) -> CommerceResult<Self> {
        match value {
            "incomplete" | "incomplete_expired" => Ok(Self::Incomplete),
            "trialing" => Ok(Self::Trialing),
            "active" => Ok(Self::Active),
            "past_due" | "paused" => Ok(Self::PastDue),
            "canceled" | "cancelled" => Ok(Self::Canceled),
            "unpaid" => Ok(Self::Unpaid),
            other => Err(CommerceError::rejected(format!(
                "unknown subscription status '{other}'"
            ))),
        }
    }

    /// Whether this status currently grants plan access.
    pub fn grants_access(self) -> bool {
        matches!(self, Self::Trialing | Self::Active | Self::PastDue)
    }
}

/// Input for [`Subscription::start`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartSubscription {
    /// Local subscription id.
    pub subscription_id: String,
    /// Billing account id.
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Provider.
    pub provider: BillingProviderKind,
    /// Provider subscription id.
    pub provider_subscription_id: String,
    /// Plan id.
    pub plan: String,
    /// Initial status.
    pub status: SubscriptionStatus,
    /// Current period end, Unix milliseconds.
    pub current_period_end_ms: Option<i64>,
}

/// Public subscription state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct SubscriptionState {
    /// Local subscription id.
    pub subscription_id: String,
    /// Billing account id.
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Provider label.
    pub provider: String,
    /// Provider subscription id.
    pub provider_subscription_id: String,
    /// Plan id.
    pub plan: String,
    /// Status label.
    pub status: String,
    /// Current period end, Unix milliseconds.
    pub current_period_end_ms: Option<i64>,
    /// Whether cancellation is scheduled at period end.
    pub cancel_at_period_end: bool,
}

/// Paid plan attached to a billing account.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "subscription_id")]
pub struct Subscription {
    /// Event-sourced entity.
    #[serde(skip, default)]
    pub entity: Entity,
    /// Local subscription id.
    pub subscription_id: String,
    /// Billing account id.
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Provider.
    pub provider: Option<BillingProviderKind>,
    /// Provider subscription id.
    pub provider_subscription_id: String,
    /// Plan id.
    pub plan: String,
    /// Status.
    pub status: SubscriptionStatus,
    /// Current period end, Unix milliseconds.
    pub current_period_end_ms: Option<i64>,
    /// Whether cancellation is scheduled at period end.
    pub cancel_at_period_end: bool,
}

impl From<&Subscription> for SubscriptionState {
    fn from(subscription: &Subscription) -> Self {
        Self {
            subscription_id: subscription.subscription_id.clone(),
            account_id: subscription.account_id.clone(),
            tenant_id: subscription.tenant_id.clone(),
            provider: subscription
                .provider
                .map(BillingProviderKind::as_str)
                .unwrap_or_default()
                .to_string(),
            provider_subscription_id: subscription.provider_subscription_id.clone(),
            plan: subscription.plan.clone(),
            status: subscription.status.as_str().to_string(),
            current_period_end_ms: subscription.current_period_end_ms,
            cancel_at_period_end: subscription.cancel_at_period_end,
        }
    }
}

impl Subscription {
    /// Whether the subscription stream has been created.
    pub fn is_created(&self) -> bool {
        !self.subscription_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "SubscriptionEvent",
    aggregate_type = "commerce.subscription",
    domain_state = SubscriptionState,
)]
#[allow(clippy::too_many_arguments)]
impl Subscription {
    /// Start a subscription.
    pub fn start(&mut self, input: StartSubscription) -> CommerceResult<()> {
        if self.is_created() {
            return Err(CommerceError::rejected("subscription already exists"));
        }
        let subscription_id = require_nonempty(&input.subscription_id, "subscription_id")?;
        let account_id = require_nonempty(&input.account_id, "account_id")?;
        let tenant_id = require_nonempty(&input.tenant_id, "tenant_id")?;
        let provider_subscription_id =
            require_nonempty(&input.provider_subscription_id, "provider_subscription_id")?;
        let plan = require_nonempty(&input.plan, "plan")?;
        self.record_started(
            subscription_id,
            account_id,
            tenant_id,
            input.provider,
            provider_subscription_id,
            plan,
            input.status,
            input.current_period_end_ms,
        )?;
        Ok(())
    }

    #[event("commerce.subscription.started", version = 1, domain)]
    fn record_started(
        &mut self,
        subscription_id: String,
        account_id: String,
        tenant_id: String,
        provider: BillingProviderKind,
        provider_subscription_id: String,
        plan: String,
        status: SubscriptionStatus,
        current_period_end_ms: Option<i64>,
    ) {
        self.entity.set_id(&subscription_id);
        self.subscription_id = subscription_id;
        self.account_id = account_id;
        self.tenant_id = tenant_id;
        self.provider = Some(provider);
        self.provider_subscription_id = provider_subscription_id;
        self.plan = plan;
        self.status = status;
        self.current_period_end_ms = current_period_end_ms;
        self.cancel_at_period_end = false;
    }

    /// Apply a provider update. Identical state is a no-op.
    pub fn apply_update(
        &mut self,
        plan: impl Into<String>,
        status: SubscriptionStatus,
        current_period_end_ms: Option<i64>,
        cancel_at_period_end: bool,
    ) -> CommerceResult<()> {
        if !self.is_created() {
            return Err(CommerceError::rejected("subscription not found"));
        }
        let plan = require_nonempty(&plan.into(), "plan")?;
        if self.plan == plan
            && self.status == status
            && self.current_period_end_ms == current_period_end_ms
            && self.cancel_at_period_end == cancel_at_period_end
        {
            return Ok(());
        }
        if status == SubscriptionStatus::Canceled {
            self.record_canceled(plan, current_period_end_ms)?;
        } else if status == SubscriptionStatus::PastDue || status == SubscriptionStatus::Unpaid {
            self.record_past_due(plan, status, current_period_end_ms, cancel_at_period_end)?;
        } else {
            self.record_updated(plan, status, current_period_end_ms, cancel_at_period_end)?;
        }
        Ok(())
    }

    #[event("commerce.subscription.updated", version = 1, domain)]
    fn record_updated(
        &mut self,
        plan: String,
        status: SubscriptionStatus,
        current_period_end_ms: Option<i64>,
        cancel_at_period_end: bool,
    ) {
        self.plan = plan;
        self.status = status;
        self.current_period_end_ms = current_period_end_ms;
        self.cancel_at_period_end = cancel_at_period_end;
    }

    #[event("commerce.subscription.past_due", version = 1, domain)]
    fn record_past_due(
        &mut self,
        plan: String,
        status: SubscriptionStatus,
        current_period_end_ms: Option<i64>,
        cancel_at_period_end: bool,
    ) {
        self.plan = plan;
        self.status = status;
        self.current_period_end_ms = current_period_end_ms;
        self.cancel_at_period_end = cancel_at_period_end;
    }

    /// Cancel immediately. A second cancel is a no-op.
    pub fn cancel(&mut self) -> CommerceResult<()> {
        if !self.is_created() {
            return Err(CommerceError::rejected("subscription not found"));
        }
        if self.status == SubscriptionStatus::Canceled {
            return Ok(());
        }
        self.record_canceled(self.plan.clone(), self.current_period_end_ms)?;
        Ok(())
    }

    #[event("commerce.subscription.canceled", version = 1, domain)]
    fn record_canceled(&mut self, plan: String, current_period_end_ms: Option<i64>) {
        self.plan = plan;
        self.status = SubscriptionStatus::Canceled;
        self.current_period_end_ms = current_period_end_ms;
        self.cancel_at_period_end = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_update_and_cancel() {
        let mut subscription = Subscription::default();
        subscription
            .start(StartSubscription {
                subscription_id: "sub-1".into(),
                account_id: "acct-1".into(),
                tenant_id: "org-1".into(),
                provider: BillingProviderKind::Paddle,
                provider_subscription_id: "sub_paddle".into(),
                plan: "pro".into(),
                status: SubscriptionStatus::Active,
                current_period_end_ms: Some(100),
            })
            .unwrap();
        subscription
            .apply_update("pro", SubscriptionStatus::PastDue, Some(100), false)
            .unwrap();
        assert_eq!(subscription.status, SubscriptionStatus::PastDue);
        subscription.cancel().unwrap();
        assert_eq!(subscription.status, SubscriptionStatus::Canceled);
        subscription.cancel().unwrap();
    }
}
