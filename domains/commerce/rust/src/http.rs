//! HTTP webhook ingress helpers.
//!
//! Signature verification and payload parsing stay portable. The `http`
//! feature only documents that a native host may mount these helpers behind
//! an HTTP route; this module never opens sockets.

use crate::account::BillingProviderKind;
use crate::error::CommerceResult;
use crate::webhook::{ingest_webhook, BillingWebhookEvent};

/// Header names a host should read for each provider.
pub fn signature_header_name(provider: BillingProviderKind) -> &'static str {
    match provider {
        BillingProviderKind::Stripe | BillingProviderKind::Memory => "stripe-signature",
        BillingProviderKind::Paddle => "paddle-signature",
    }
}

/// Verify a raw HTTP webhook body.
pub fn ingest_http_webhook(
    provider: BillingProviderKind,
    secret: &[u8],
    signature_header: &str,
    payload: &[u8],
    now_unix_secs: i64,
) -> CommerceResult<BillingWebhookEvent> {
    ingest_webhook(provider, secret, signature_header, payload, now_unix_secs)
}
