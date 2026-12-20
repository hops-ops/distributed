//! Billing read models and permissions.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::billing::{BillingAccountState, BillingWebhookReceiptState, SubscriptionState};

/// Billing account query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_billing_accounts")]
pub struct ToolkitBillingAccounts {
    #[id("account_id")]
    pub account_id: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub provider: String,
    pub customer_id: Option<String>,
    pub email: String,
}

impl AuthorizedReadModel for ToolkitBillingAccounts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("subject_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<BillingAccountState> for ToolkitBillingAccounts {
    fn from(state: BillingAccountState) -> Self {
        Self {
            account_id: state.account_id,
            subject_kind: state.subject_kind,
            subject_id: state.subject_id,
            provider: state.provider,
            customer_id: state.customer_id,
            email: state.email,
        }
    }
}

/// Subscription query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_subscriptions")]
pub struct ToolkitSubscriptions {
    #[id("subscription_id")]
    pub subscription_id: String,
    pub account_id: String,
    pub provider: String,
    pub provider_subscription_id: String,
    pub plan: String,
    pub status: String,
    pub current_period_end_ms: Option<i64>,
    pub cancel_at_period_end: bool,
}

impl AuthorizedReadModel for ToolkitSubscriptions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<SubscriptionState> for ToolkitSubscriptions {
    fn from(state: SubscriptionState) -> Self {
        Self {
            subscription_id: state.subscription_id,
            account_id: state.account_id,
            provider: state.provider,
            provider_subscription_id: state.provider_subscription_id,
            plan: state.plan,
            status: state.status,
            current_period_end_ms: state.current_period_end_ms,
            cancel_at_period_end: state.cancel_at_period_end,
        }
    }
}

/// Processed billing webhook receipt query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_billing_webhook_receipts")]
pub struct ToolkitBillingWebhookReceipts {
    #[id("receipt_id")]
    pub receipt_id: String,
    pub provider: String,
    pub event_id: String,
    pub event_kind: String,
    pub processed_at_ms: i64,
}

impl AuthorizedReadModel for ToolkitBillingWebhookReceipts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant("admin", read().all_columns())
    }
}

impl From<BillingWebhookReceiptState> for ToolkitBillingWebhookReceipts {
    fn from(state: BillingWebhookReceiptState) -> Self {
        Self {
            receipt_id: state.receipt_id,
            provider: state.provider,
            event_id: state.event_id,
            event_kind: state.event_kind,
            processed_at_ms: state.processed_at_ms,
        }
    }
}
