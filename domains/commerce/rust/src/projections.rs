//! Projection descriptors for the commerce domain.

use distributed::mutation::Mutation;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

use crate::account::{BillingAccountCustomerLinkedDomainEvent, BillingAccountOpenedDomainEvent};
use crate::entitlement::{
    EntitlementGrantedDomainEvent, EntitlementRenewedDomainEvent, EntitlementRevokedDomainEvent,
};
use crate::plan::{PlanDefinedDomainEvent, PlanRetiredDomainEvent};
use crate::read_models::{
    CommerceBillingAccounts, CommerceBillingWebhookReceipts, CommerceEntitlements, CommercePlans,
    CommerceSubscriptions,
};
use crate::receipt::BillingWebhookReceiptProcessedDomainEvent;
use crate::subscription::{
    SubscriptionCanceledDomainEvent, SubscriptionPastDueDomainEvent,
    SubscriptionStartedDomainEvent, SubscriptionUpdatedDomainEvent,
};

/// Upsert a plan row.
#[allow(non_snake_case)]
pub fn SavePlan() -> Mutation<()> {
    distributed::mutation! {
        mutation SavePlan {
            upsert_commerce_plans(object: $input.plan)
        }
    }
}

/// Upsert a billing account row.
#[allow(non_snake_case)]
pub fn SaveBillingAccount() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveBillingAccount {
            upsert_commerce_billing_accounts(object: $input.account)
        }
    }
}

/// Upsert a subscription row.
#[allow(non_snake_case)]
pub fn SaveSubscription() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveSubscription {
            upsert_commerce_subscriptions(object: $input.subscription)
        }
    }
}

/// Upsert an entitlement row.
#[allow(non_snake_case)]
pub fn SaveEntitlement() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveEntitlement {
            upsert_commerce_entitlements(object: $input.entitlement)
        }
    }
}

/// Upsert a webhook receipt row.
#[allow(non_snake_case)]
pub fn SaveBillingWebhookReceipt() -> Mutation<()> {
    distributed::mutation! {
        mutation SaveBillingWebhookReceipt {
            upsert_commerce_billing_webhook_receipts(object: $input.receipt)
        }
    }
}

distributed::projection! {
    pub const PLANS: ProjectionDescriptor<EventualOnly> = {
        name: "project_commerce_plans",
        version: 1,
        model: CommercePlans,
        source: aggregate_snapshot,
        on {
            events: [PlanDefinedDomainEvent, PlanRetiredDomainEvent],
            mutation: SavePlan,
            input: { plan: body },
        },
    };
}

distributed::projection! {
    pub const BILLING_ACCOUNTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_commerce_billing_accounts",
        version: 1,
        model: CommerceBillingAccounts,
        source: aggregate_snapshot,
        on {
            events: [
                BillingAccountOpenedDomainEvent,
                BillingAccountCustomerLinkedDomainEvent,
            ],
            mutation: SaveBillingAccount,
            input: { account: body },
        },
    };
}

distributed::projection! {
    pub const SUBSCRIPTIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_commerce_subscriptions",
        version: 1,
        model: CommerceSubscriptions,
        source: aggregate_snapshot,
        on {
            events: [
                SubscriptionStartedDomainEvent,
                SubscriptionUpdatedDomainEvent,
                SubscriptionPastDueDomainEvent,
                SubscriptionCanceledDomainEvent,
            ],
            mutation: SaveSubscription,
            input: { subscription: body },
        },
    };
}

distributed::projection! {
    pub const ENTITLEMENTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_commerce_entitlements",
        version: 1,
        model: CommerceEntitlements,
        source: aggregate_snapshot,
        on {
            events: [
                EntitlementGrantedDomainEvent,
                EntitlementRenewedDomainEvent,
                EntitlementRevokedDomainEvent,
            ],
            mutation: SaveEntitlement,
            input: { entitlement: body },
        },
    };
}

distributed::projection! {
    pub const BILLING_WEBHOOK_RECEIPTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_commerce_billing_webhook_receipts",
        version: 1,
        model: CommerceBillingWebhookReceipts,
        source: aggregate_snapshot,
        on {
            events: [BillingWebhookReceiptProcessedDomainEvent],
            mutation: SaveBillingWebhookReceipt,
            input: { receipt: body },
        },
    };
}
