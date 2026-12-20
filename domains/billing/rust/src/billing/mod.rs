//! Billing accounts, subscriptions, checkout sessions, and verified webhooks.
//!
//! Stripe and Paddle share [`BillingAccount`] / [`Subscription`] aggregates.
//! Checkout and customer-portal calls are request builders so wasm32 domains
//! never open sockets. [`ingest_webhook`] verifies HMAC-SHA256 signatures
//! and parses the payload. Hosts apply subscription state, then record a
//! [`BillingWebhookReceipt`] so a failed write can be retried. [`entitlement_sync`]
//! maps the resulting plan onto [`distributed_identity::Entitlement`] grants.

mod account;
mod entitlement_sync;
mod receipt;
mod session;
mod subscription;
mod webhook;
mod workflow;

pub use account::{
    BillingAccount, BillingAccountCustomerLinkedDomainEvent, BillingAccountOpenedDomainEvent,
    BillingAccountState, BillingProvider,
};
pub use entitlement_sync::{
    apply_entitlement_sync, entitlement_id_for, entitlement_sync, EntitlementSync,
};
pub use receipt::{
    BillingWebhookReceipt, BillingWebhookReceiptProcessedDomainEvent, BillingWebhookReceiptState,
};
pub use session::{checkout_session_request, portal_session_request, BillingHttpRequest};
pub use subscription::{
    StartSubscription, Subscription, SubscriptionCanceledDomainEvent,
    SubscriptionPastDueDomainEvent, SubscriptionStartedDomainEvent, SubscriptionState,
    SubscriptionStatus, SubscriptionUpdatedDomainEvent,
};
pub use webhook::{
    ingest_webhook, parse_paddle_signature, parse_stripe_signature, sign_paddle_payload,
    sign_stripe_payload, verify_paddle_signature, verify_stripe_signature, webhook_receipt_id,
    BillingWebhookEvent, ProcessedWebhookIds, WebhookKind, SIGNATURE_TOLERANCE_SECS,
};
pub use workflow::{apply_verified_webhook, billing_ingress_command_id, BillingApplyOutcome};
