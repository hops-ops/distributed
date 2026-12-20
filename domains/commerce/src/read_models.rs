//! Commerce read models and tenant-scoped permissions.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::account::BillingAccountState;
use crate::entitlement::EntitlementState;
use crate::plan::PlanState;
use crate::receipt::BillingWebhookReceiptState;
use crate::subscription::SubscriptionState;

/// Plan catalog query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "commerce_plans", primary_key = ["plan_id"])]
pub struct CommercePlans {
    /// Plan id.
    #[readmodel(id)]
    pub plan_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Display name.
    pub name: String,
    /// Provider price id.
    pub price_id: String,
    /// Whether the plan is sellable.
    pub active: bool,
}

impl AuthorizedReadModel for CommercePlans {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("tenant_id").eq(claim("x-tenant-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<PlanState> for CommercePlans {
    fn from(state: PlanState) -> Self {
        Self {
            plan_id: state.plan_id,
            tenant_id: state.tenant_id,
            name: state.name,
            price_id: state.price_id,
            active: state.active,
        }
    }
}

/// Billing account query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "commerce_billing_accounts", primary_key = ["account_id"])]
pub struct CommerceBillingAccounts {
    /// Account id.
    #[readmodel(id)]
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Subject kind.
    pub subject_kind: String,
    /// Subject id.
    pub subject_id: String,
    /// Provider.
    pub provider: String,
    /// Customer id.
    pub customer_id: Option<String>,
    /// Billing email.
    pub email: String,
}

impl AuthorizedReadModel for CommerceBillingAccounts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("tenant_id").eq(claim("x-tenant-id"))),
            )
            .grant(
                "billing",
                read()
                    .all_columns()
                    .rows(col("tenant_id").eq(claim("x-tenant-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<BillingAccountState> for CommerceBillingAccounts {
    fn from(state: BillingAccountState) -> Self {
        Self {
            account_id: state.account_id,
            tenant_id: state.tenant_id,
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
#[readmodel(table = "commerce_subscriptions", primary_key = ["subscription_id"])]
pub struct CommerceSubscriptions {
    /// Subscription id.
    #[readmodel(id)]
    pub subscription_id: String,
    /// Billing account id.
    pub account_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Provider.
    pub provider: String,
    /// Provider subscription id.
    pub provider_subscription_id: String,
    /// Plan id.
    pub plan: String,
    /// Status.
    pub status: String,
    /// Period end.
    pub current_period_end_ms: Option<i64>,
    /// Cancel at period end.
    pub cancel_at_period_end: bool,
}

impl AuthorizedReadModel for CommerceSubscriptions {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("tenant_id").eq(claim("x-tenant-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<SubscriptionState> for CommerceSubscriptions {
    fn from(state: SubscriptionState) -> Self {
        Self {
            subscription_id: state.subscription_id,
            account_id: state.account_id,
            tenant_id: state.tenant_id,
            provider: state.provider,
            provider_subscription_id: state.provider_subscription_id,
            plan: state.plan,
            status: state.status,
            current_period_end_ms: state.current_period_end_ms,
            cancel_at_period_end: state.cancel_at_period_end,
        }
    }
}

/// Entitlement query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(table = "commerce_entitlements", primary_key = ["entitlement_id"])]
pub struct CommerceEntitlements {
    /// Entitlement id.
    #[readmodel(id)]
    pub entitlement_id: String,
    /// Owning tenant.
    pub tenant_id: String,
    /// Subject kind.
    pub subject_kind: String,
    /// Subject id.
    pub subject_id: String,
    /// Entitlement key.
    pub kind: String,
    /// External ref.
    pub external_ref: Option<String>,
    /// Expiry.
    pub expires_at_ms: Option<i64>,
    /// Revoked flag.
    pub revoked: bool,
}

impl AuthorizedReadModel for CommerceEntitlements {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("tenant_id").eq(claim("x-tenant-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<EntitlementState> for CommerceEntitlements {
    fn from(state: EntitlementState) -> Self {
        Self {
            entitlement_id: state.entitlement_id,
            tenant_id: state.tenant_id,
            subject_kind: state.subject_kind,
            subject_id: state.subject_id,
            kind: state.kind,
            external_ref: state.external_ref,
            expires_at_ms: state.expires_at_ms,
            revoked: state.revoked,
        }
    }
}

/// Processed billing webhook receipt query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[readmodel(
    table = "commerce_billing_webhook_receipts",
    primary_key = ["receipt_id"]
)]
pub struct CommerceBillingWebhookReceipts {
    /// Receipt id.
    #[readmodel(id)]
    pub receipt_id: String,
    /// Provider.
    pub provider: String,
    /// Event id.
    pub event_id: String,
    /// Event kind.
    pub event_kind: String,
    /// Processed at.
    pub processed_at_ms: i64,
}

impl AuthorizedReadModel for CommerceBillingWebhookReceipts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new().grant("admin", read().all_columns())
    }
}

impl From<BillingWebhookReceiptState> for CommerceBillingWebhookReceipts {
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
