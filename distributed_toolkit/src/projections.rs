//! Domain-event projections into toolkit read models.

use distributed::mutation::Mutation;
use distributed::mutation_file;
use distributed::projection::lower::{EventualOnly, ProjectionDescriptor};

use crate::agenda::{
    AgendaCancelledDomainEvent, AgendaDefinedDomainEvent, AgendaFailedDomainEvent,
    AgendaPausedDomainEvent, AgendaRanDomainEvent, AgendaRedefinedDomainEvent,
    AgendaResumedDomainEvent, AgendaState,
};
use crate::billing::{
    BillingAccountCustomerLinkedDomainEvent, BillingAccountOpenedDomainEvent, BillingAccountState,
    BillingWebhookReceiptProcessedDomainEvent, BillingWebhookReceiptState,
    SubscriptionCanceledDomainEvent, SubscriptionPastDueDomainEvent,
    SubscriptionStartedDomainEvent, SubscriptionState, SubscriptionUpdatedDomainEvent,
};
use crate::entitlements::{
    FeatureFlagCreatedDomainEvent, FeatureFlagEnabledSetDomainEvent,
    FeatureFlagRolloutSetDomainEvent, FeatureFlagState,
};
use crate::moderation::{
    ModerationReviewApprovedDomainEvent, ModerationReviewEscalatedDomainEvent,
    ModerationReviewOpenedDomainEvent, ModerationReviewRejectedDomainEvent, ModerationReviewState,
};
use crate::notifications::{
    NotificationDeliveredDomainEvent, NotificationFailedDomainEvent,
    NotificationPreferenceSetDomainEvent, NotificationPreferenceState,
    NotificationQueuedDomainEvent, NotificationReadDomainEvent, NotificationSentDomainEvent,
    NotificationState,
};
use crate::read_models::{
    ToolkitAgendaJobs, ToolkitBillingAccounts, ToolkitBillingWebhookReceipts, ToolkitFeatureFlags,
    ToolkitModerationReviews, ToolkitNotificationPreferences, ToolkitNotifications,
    ToolkitSubscriptions, ToolkitWebhookEndpoints,
};
use crate::webhooks::{
    WebhookEndpointEnabledSetDomainEvent, WebhookEndpointRegisteredDomainEvent,
    WebhookEndpointState,
};

macro_rules! save_mutation {
    ($fn_name:ident, $file:literal) => {
        #[allow(non_snake_case)]
        pub fn $fn_name() -> Mutation<()> {
            mutation_file!($file)
        }
    };
}

save_mutation!(
    SaveFeatureFlag,
    "src/mutations/save_feature_flag.mutation.graphql"
);
save_mutation!(
    SaveWebhookEndpoint,
    "src/mutations/save_webhook_endpoint.mutation.graphql"
);
save_mutation!(
    SaveModerationReview,
    "src/mutations/save_moderation_review.mutation.graphql"
);
save_mutation!(
    SaveAgendaJob,
    "src/mutations/save_agenda_job.mutation.graphql"
);
save_mutation!(
    SaveNotification,
    "src/mutations/save_notification.mutation.graphql"
);
save_mutation!(
    SaveNotificationPreference,
    "src/mutations/save_notification_preference.mutation.graphql"
);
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
    pub const FEATURE_FLAGS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_feature_flags",
        version: 1,
        model: ToolkitFeatureFlags,
        source: aggregate_snapshot,
        on {
            events: [
                FeatureFlagCreatedDomainEvent,
                FeatureFlagEnabledSetDomainEvent,
                FeatureFlagRolloutSetDomainEvent,
            ],
            mutation: SaveFeatureFlag,
            input: { flag: body },
        },
    };
}

distributed::projection! {
    pub const WEBHOOK_ENDPOINTS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_webhook_endpoints",
        version: 1,
        model: ToolkitWebhookEndpoints,
        source: aggregate_snapshot,
        on {
            events: [
                WebhookEndpointRegisteredDomainEvent,
                WebhookEndpointEnabledSetDomainEvent,
            ],
            mutation: SaveWebhookEndpoint,
            input: { endpoint: body },
        },
    };
}

distributed::projection! {
    pub const MODERATION_REVIEWS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_moderation_reviews",
        version: 1,
        model: ToolkitModerationReviews,
        source: aggregate_snapshot,
        on {
            events: [
                ModerationReviewOpenedDomainEvent,
                ModerationReviewApprovedDomainEvent,
                ModerationReviewRejectedDomainEvent,
                ModerationReviewEscalatedDomainEvent,
            ],
            mutation: SaveModerationReview,
            input: { review: body },
        },
    };
}

distributed::projection! {
    pub const AGENDA_JOBS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_agenda_jobs",
        version: 1,
        model: ToolkitAgendaJobs,
        source: aggregate_snapshot,
        on {
            events: [
                AgendaDefinedDomainEvent,
                AgendaRedefinedDomainEvent,
                AgendaPausedDomainEvent,
                AgendaResumedDomainEvent,
                AgendaCancelledDomainEvent,
                AgendaRanDomainEvent,
                AgendaFailedDomainEvent,
            ],
            mutation: SaveAgendaJob,
            input: { job: body },
        },
    };
}

distributed::projection! {
    pub const NOTIFICATIONS: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_notifications",
        version: 1,
        model: ToolkitNotifications,
        source: aggregate_snapshot,
        on {
            events: [
                NotificationQueuedDomainEvent,
                NotificationSentDomainEvent,
                NotificationDeliveredDomainEvent,
                NotificationFailedDomainEvent,
                NotificationReadDomainEvent,
            ],
            mutation: SaveNotification,
            input: { notification: body },
        },
    };
}

distributed::projection! {
    pub const NOTIFICATION_PREFERENCES: ProjectionDescriptor<EventualOnly> = {
        name: "project_toolkit_notification_preferences",
        version: 1,
        model: ToolkitNotificationPreferences,
        source: aggregate_snapshot,
        on {
            events: [NotificationPreferenceSetDomainEvent],
            mutation: SaveNotificationPreference,
            input: { preference: body },
        },
    };
}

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

#[allow(dead_code)]
fn _state_types() {
    let _ = (
        std::any::type_name::<FeatureFlagState>(),
        std::any::type_name::<WebhookEndpointState>(),
        std::any::type_name::<ModerationReviewState>(),
        std::any::type_name::<AgendaState>(),
        std::any::type_name::<NotificationState>(),
        std::any::type_name::<NotificationPreferenceState>(),
        std::any::type_name::<BillingAccountState>(),
        std::any::type_name::<SubscriptionState>(),
        std::any::type_name::<BillingWebhookReceiptState>(),
    );
}
