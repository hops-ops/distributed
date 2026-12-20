//! Subscription aggregate.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use super::account::BillingProvider;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Provider subscription status, normalized across Stripe and Paddle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    #[default]
    Incomplete,
    Trialing,
    Active,
    PastDue,
    Canceled,
    Unpaid,
}

impl SubscriptionStatus {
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

    pub fn parse(value: &str) -> ToolkitResult<Self> {
        match value {
            "incomplete" | "incomplete_expired" => Ok(Self::Incomplete),
            "trialing" => Ok(Self::Trialing),
            "active" => Ok(Self::Active),
            "past_due" | "paused" => Ok(Self::PastDue),
            "canceled" | "cancelled" => Ok(Self::Canceled),
            "unpaid" => Ok(Self::Unpaid),
            other => Err(ToolkitError::rejected(format!(
                "unknown subscription status '{other}'"
            ))),
        }
    }

    pub fn grants_access(self) -> bool {
        matches!(self, Self::Trialing | Self::Active | Self::PastDue)
    }
}

/// Input for [`Subscription::start`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartSubscription {
    pub subscription_id: String,
    pub account_id: String,
    pub provider: BillingProvider,
    pub provider_subscription_id: String,
    pub plan: String,
    pub status: SubscriptionStatus,
    pub current_period_end_ms: Option<i64>,
}

/// Public subscription state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct SubscriptionState {
    pub subscription_id: String,
    pub account_id: String,
    pub provider: String,
    pub provider_subscription_id: String,
    pub plan: String,
    pub status: String,
    pub current_period_end_ms: Option<i64>,
    pub cancel_at_period_end: bool,
}

/// Paid plan attached to a billing account.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "subscription_id")]
pub struct Subscription {
    #[serde(skip, default)]
    pub entity: Entity,
    pub subscription_id: String,
    pub account_id: String,
    pub provider: Option<BillingProvider>,
    pub provider_subscription_id: String,
    pub plan: String,
    pub status: SubscriptionStatus,
    pub current_period_end_ms: Option<i64>,
    pub cancel_at_period_end: bool,
}

impl From<&Subscription> for SubscriptionState {
    fn from(subscription: &Subscription) -> Self {
        Self {
            subscription_id: subscription.subscription_id.clone(),
            account_id: subscription.account_id.clone(),
            provider: subscription
                .provider
                .map(BillingProvider::as_str)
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
    pub fn is_created(&self) -> bool {
        !self.subscription_id.is_empty()
    }
}

#[sourced(
    entity,
    events = "SubscriptionEvent",
    aggregate_type = "toolkit.subscription",
    domain_state = SubscriptionState,
)]
#[allow(clippy::too_many_arguments)]
impl Subscription {
    pub fn start(&mut self, input: StartSubscription) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("subscription already exists"));
        }
        let subscription_id = require_nonempty(&input.subscription_id, "subscription_id")?;
        let account_id = require_nonempty(&input.account_id, "account_id")?;
        let provider_subscription_id =
            require_nonempty(&input.provider_subscription_id, "provider_subscription_id")?;
        let plan = require_nonempty(&input.plan, "plan")?;
        self.record_started(
            subscription_id,
            account_id,
            input.provider,
            provider_subscription_id,
            plan,
            input.status,
            input.current_period_end_ms,
        )?;
        Ok(())
    }

    #[event("toolkit.subscription.started", version = 1, domain)]
    fn record_started(
        &mut self,
        subscription_id: String,
        account_id: String,
        provider: BillingProvider,
        provider_subscription_id: String,
        plan: String,
        status: SubscriptionStatus,
        current_period_end_ms: Option<i64>,
    ) {
        self.entity.set_id(&subscription_id);
        self.subscription_id = subscription_id;
        self.account_id = account_id;
        self.provider = Some(provider);
        self.provider_subscription_id = provider_subscription_id;
        self.plan = plan;
        self.status = status;
        self.current_period_end_ms = current_period_end_ms;
        self.cancel_at_period_end = false;
    }

    pub fn apply_update(
        &mut self,
        plan: impl Into<String>,
        status: SubscriptionStatus,
        current_period_end_ms: Option<i64>,
        cancel_at_period_end: bool,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("subscription not found"));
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

    #[event("toolkit.subscription.updated", version = 1, domain)]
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

    #[event("toolkit.subscription.past_due", version = 1, domain)]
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

    pub fn cancel(&mut self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("subscription not found"));
        }
        if self.status == SubscriptionStatus::Canceled {
            return Ok(());
        }
        self.record_canceled(self.plan.clone(), self.current_period_end_ms)?;
        Ok(())
    }

    #[event("toolkit.subscription.canceled", version = 1, domain)]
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
                provider: BillingProvider::Paddle,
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
