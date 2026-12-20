//! Projection descriptors and mutations for the commerce feature.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

use crate::billing::{
    BillingAccountCustomerLinkedDomainEvent, BillingAccountOpenedDomainEvent,
    BillingWebhookReceiptProcessedDomainEvent, SubscriptionCanceledDomainEvent,
    SubscriptionPastDueDomainEvent, SubscriptionStartedDomainEvent, SubscriptionUpdatedDomainEvent,
};
use crate::commerce::read_models::{
    ToolkitBillingAccounts, ToolkitBillingWebhookReceipts, ToolkitSubscriptions,
};

save_mutation!(
    SaveBillingAccount,
    "src/mutations/save_billing_account.mutation.graphql"
);
save_mutation!(
    SaveSubscription,
    "src/mutations/save_subscription.mutation.graphql"
);
save_mutation!(
    SaveBillingWebhookReceipt,
    "src/mutations/save_billing_webhook_receipt.mutation.graphql"
);

distributed::projection! {
    pub const BILLING_ACCOUNTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_billing_accounts",
        version: 1,
        model: ToolkitBillingAccounts,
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
        name: "project_toolkit_subscriptions",
        version: 1,
        model: ToolkitSubscriptions,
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
    pub const BILLING_WEBHOOK_RECEIPTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_billing_webhook_receipts",
        version: 1,
        model: ToolkitBillingWebhookReceipts,
        source: aggregate_snapshot,
        on {
            events: [BillingWebhookReceiptProcessedDomainEvent],
            mutation: SaveBillingWebhookReceipt,
            input: { receipt: body },
        },
    };
}
