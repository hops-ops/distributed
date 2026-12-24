//! Commerce domain crate for the `distributed_domain_<name>` convention.
//!
//! Plans, billing accounts, subscriptions, entitlements, Stripe-compatible
//! webhook verification, and a deterministic in-memory provider. Hosts mount
//! the aggregates; this crate does not depend on a monolithic toolkit.
//!
//! The portable core compiles for `wasm32-unknown-unknown`. GraphQL catalog
//! helpers and HTTP header names stay free of sockets.

mod account;
mod crypto;
mod entitlement;
mod entitlement_sync;
mod error;
mod graphql;
mod http;
mod plan;
mod projections;
mod provider;
mod read_models;
mod receipt;
mod service;
mod session;
mod subscription;
mod tenant;
mod time;
mod webhook;
mod workflow;

pub use account::{
    BillingAccount, BillingAccountCustomerLinkedDomainEvent, BillingAccountOpenedDomainEvent,
    BillingAccountState, BillingProviderKind,
};
pub use entitlement::{
    Entitlement, EntitlementGrantedDomainEvent, EntitlementRenewedDomainEvent,
    EntitlementRevokedDomainEvent, EntitlementState,
};
pub use entitlement_sync::{
    apply_entitlement_sync, entitlement_id_for, entitlement_sync, EntitlementSync,
};
pub use error::{require_nonempty, CommerceError, CommerceResult};
#[cfg(feature = "graphql")]
pub use graphql::distributed_client_surface;
pub use graphql::{read_models, APPLICATION};
pub use http::{ingest_http_webhook, signature_header_name};
pub use plan::{Plan, PlanDefinedDomainEvent, PlanRetiredDomainEvent, PlanState};
pub use projections::{
    SaveBillingAccount, SaveBillingWebhookReceipt, SaveEntitlement, SavePlan, SaveSubscription,
    BILLING_ACCOUNTS, BILLING_WEBHOOK_RECEIPTS, ENTITLEMENTS, PLANS, SUBSCRIPTIONS,
};
pub use provider::{
    stripe_checkout_payload, BillingProviderClient, CheckoutRequest, InMemoryBillingProvider,
    StripeCompatibleProvider,
};
pub use read_models::{
    CommerceBillingAccounts, CommerceBillingWebhookReceipts, CommerceEntitlements, CommercePlans,
    CommerceSubscriptions,
};
pub use receipt::{
    BillingWebhookReceipt, BillingWebhookReceiptProcessedDomainEvent, BillingWebhookReceiptState,
};
pub use service::CommerceService;
pub use session::{checkout_session_request, portal_session_request, BillingHttpRequest};
pub use subscription::{
    StartSubscription, Subscription, SubscriptionCanceledDomainEvent,
    SubscriptionPastDueDomainEvent, SubscriptionStartedDomainEvent, SubscriptionState,
    SubscriptionStatus, SubscriptionUpdatedDomainEvent,
};
pub use tenant::{Actor, SubjectKind};
pub use time::parse_rfc3339_ms;
pub use webhook::{
    ingest_webhook, parse_paddle_signature, parse_stripe_signature, sign_paddle_payload,
    sign_stripe_payload, verify_paddle_signature, verify_stripe_signature, webhook_receipt_id,
    BillingWebhookEvent, ProcessedWebhookIds, WebhookKind, SIGNATURE_TOLERANCE_SECS,
};
pub use workflow::{apply_verified_webhook, billing_ingress_command_id, BillingApplyOutcome};
