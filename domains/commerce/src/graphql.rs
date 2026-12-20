//! GraphQL read-model registration for the commerce domain.

use distributed::graphql::ReadModels;

use crate::read_models::{
    CommerceBillingAccounts, CommerceBillingWebhookReceipts, CommerceEntitlements, CommercePlans,
    CommerceSubscriptions,
};

/// Application name used by commerce GraphQL catalogs.
pub const APPLICATION: &str = "commerce";

/// Read models served by the commerce domain.
pub fn read_models() -> ReadModels {
    ReadModels::new(APPLICATION)
        .model::<CommercePlans>()
        .model::<CommerceBillingAccounts>()
        .model::<CommerceSubscriptions>()
        .model::<CommerceEntitlements>()
        .model::<CommerceBillingWebhookReceipts>()
}
