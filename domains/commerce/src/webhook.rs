//! Stripe and Paddle webhook signature verification and idempotent ingest.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::account::BillingProviderKind;
use crate::crypto::{hmac_sha256_hex, verify_hmac_sha256_hex};
use crate::error::{require_nonempty, CommerceError, CommerceResult};
use crate::subscription::SubscriptionStatus;
use crate::time::parse_rfc3339_ms;

/// Default replay window for signed webhook timestamps.
pub const SIGNATURE_TOLERANCE_SECS: i64 = 300;

/// Normalized webhook kind after provider-specific event names are mapped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookKind {
    /// Checkout or first subscription payment completed.
    CheckoutCompleted,
    /// Subscription plan, status, or period changed.
    SubscriptionUpdated,
    /// Subscription canceled or deleted.
    SubscriptionDeleted,
    /// Invoice or transaction payment failed.
    PaymentFailed,
}

/// Provider-agnostic webhook after verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BillingWebhookEvent {
    /// Provider that signed the event.
    pub provider: BillingProviderKind,
    /// Provider event id.
    pub event_id: String,
    /// Normalized kind.
    pub kind: WebhookKind,
    /// Provider customer id.
    pub customer_id: Option<String>,
    /// Provider subscription id.
    pub subscription_id: Option<String>,
    /// Plan id or price lookup key.
    pub plan: Option<String>,
    /// Normalized status when the payload includes one.
    pub status: Option<SubscriptionStatus>,
    /// Current period end, Unix milliseconds.
    pub current_period_end_ms: Option<i64>,
    /// Whether cancellation is scheduled at period end.
    pub cancel_at_period_end: bool,
}

/// In-memory idempotency set keyed by `provider:event_id`.
#[derive(Debug, Clone, Default)]
pub struct ProcessedWebhookIds {
    seen: BTreeSet<String>,
}

impl ProcessedWebhookIds {
    /// Empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Stable key for a provider event.
    pub fn key(provider: BillingProviderKind, event_id: &str) -> String {
        format!("{}:{event_id}", provider.as_str())
    }

    /// Record a successfully applied event. Returns `true` when this event id is new.
    pub fn accept(&mut self, provider: BillingProviderKind, event_id: &str) -> bool {
        self.seen.insert(Self::key(provider, event_id))
    }

    /// Whether this provider event was already accepted.
    pub fn contains(&self, provider: BillingProviderKind, event_id: &str) -> bool {
        self.seen.contains(&Self::key(provider, event_id))
    }
}

/// Durable receipt id for a provider event.
pub fn webhook_receipt_id(provider: BillingProviderKind, event_id: &str) -> String {
    ProcessedWebhookIds::key(provider, event_id)
}

/// Parsed Stripe `Stripe-Signature` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripeSignature {
    /// Signed timestamp, Unix seconds.
    pub timestamp: i64,
    /// `v1` signatures.
    pub signatures: Vec<String>,
}

/// Parsed Paddle `Paddle-Signature` header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddleSignature {
    /// Signed timestamp, Unix seconds.
    pub timestamp: i64,
    /// `h1` signatures.
    pub signatures: Vec<String>,
}

/// Parse a Stripe signature header.
pub fn parse_stripe_signature(header: &str) -> CommerceResult<StripeSignature> {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        match key.trim() {
            "t" => {
                timestamp =
                    Some(value.trim().parse::<i64>().map_err(|_| {
                        CommerceError::rejected("invalid Stripe signature timestamp")
                    })?);
            }
            "v1" => signatures.push(value.trim().to_string()),
            _ => {}
        }
    }
    let timestamp =
        timestamp.ok_or_else(|| CommerceError::rejected("Stripe signature missing timestamp"))?;
    if signatures.is_empty() {
        return Err(CommerceError::rejected("Stripe signature missing v1"));
    }
    Ok(StripeSignature {
        timestamp,
        signatures,
    })
}

/// Parse a Paddle signature header.
pub fn parse_paddle_signature(header: &str) -> CommerceResult<PaddleSignature> {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        match key.trim() {
            "ts" => {
                timestamp =
                    Some(value.trim().parse::<i64>().map_err(|_| {
                        CommerceError::rejected("invalid Paddle signature timestamp")
                    })?);
            }
            "h1" => signatures.push(value.trim().to_string()),
            _ => {}
        }
    }
    let timestamp =
        timestamp.ok_or_else(|| CommerceError::rejected("Paddle signature missing timestamp"))?;
    if signatures.is_empty() {
        return Err(CommerceError::rejected("Paddle signature missing h1"));
    }
    Ok(PaddleSignature {
        timestamp,
        signatures,
    })
}

fn check_timestamp(timestamp: i64, now_unix_secs: i64, tolerance_secs: i64) -> CommerceResult<()> {
    if (now_unix_secs - timestamp).abs() > tolerance_secs {
        return Err(CommerceError::rejected(
            "webhook signature timestamp is outside tolerance",
        ));
    }
    Ok(())
}

/// Verify a Stripe webhook. Signed payload is `{t}.{raw_body}`.
pub fn verify_stripe_signature(
    secret: &[u8],
    header: &str,
    payload: &[u8],
    now_unix_secs: i64,
    tolerance_secs: i64,
) -> CommerceResult<StripeSignature> {
    let parsed = parse_stripe_signature(header)?;
    check_timestamp(parsed.timestamp, now_unix_secs, tolerance_secs)?;
    let mut signed = parsed.timestamp.to_string().into_bytes();
    signed.push(b'.');
    signed.extend_from_slice(payload);
    let matched = parsed
        .signatures
        .iter()
        .any(|signature| verify_hmac_sha256_hex(secret, &signed, signature).is_ok());
    if matched {
        Ok(parsed)
    } else {
        Err(CommerceError::rejected("invalid Stripe webhook signature"))
    }
}

/// Verify a Paddle Billing webhook. Signed payload is `{ts}:{raw_body}`.
pub fn verify_paddle_signature(
    secret: &[u8],
    header: &str,
    payload: &[u8],
    now_unix_secs: i64,
    tolerance_secs: i64,
) -> CommerceResult<PaddleSignature> {
    let parsed = parse_paddle_signature(header)?;
    check_timestamp(parsed.timestamp, now_unix_secs, tolerance_secs)?;
    let mut signed = parsed.timestamp.to_string().into_bytes();
    signed.push(b':');
    signed.extend_from_slice(payload);
    let matched = parsed
        .signatures
        .iter()
        .any(|signature| verify_hmac_sha256_hex(secret, &signed, signature).is_ok());
    if matched {
        Ok(parsed)
    } else {
        Err(CommerceError::rejected("invalid Paddle webhook signature"))
    }
}

/// Sign a Stripe payload for tests and local fixtures.
pub fn sign_stripe_payload(
    secret: &[u8],
    timestamp: i64,
    payload: &[u8],
) -> CommerceResult<String> {
    let mut signed = timestamp.to_string().into_bytes();
    signed.push(b'.');
    signed.extend_from_slice(payload);
    let mac = hmac_sha256_hex(secret, &signed)?;
    Ok(format!("t={timestamp},v1={mac}"))
}

/// Sign a Paddle payload for tests and local fixtures.
pub fn sign_paddle_payload(
    secret: &[u8],
    timestamp: i64,
    payload: &[u8],
) -> CommerceResult<String> {
    let mut signed = timestamp.to_string().into_bytes();
    signed.push(b':');
    signed.extend_from_slice(payload);
    let mac = hmac_sha256_hex(secret, &signed)?;
    Ok(format!("ts={timestamp};h1={mac}"))
}

fn json_str<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_str()
}

fn json_i64(value: &Value, path: &[&str]) -> Option<i64> {
    let mut current = value;
    for key in path {
        current = current.get(*key)?;
    }
    current.as_i64()
}

fn json_bool(value: &Value, path: &[&str]) -> bool {
    let mut current = value;
    for key in path {
        match current.get(*key) {
            Some(next) => current = next,
            None => return false,
        }
    }
    current.as_bool().unwrap_or(false)
}

fn stripe_kind(event_type: &str) -> CommerceResult<WebhookKind> {
    match event_type {
        "checkout.session.completed" => Ok(WebhookKind::CheckoutCompleted),
        "customer.subscription.updated" => Ok(WebhookKind::SubscriptionUpdated),
        "customer.subscription.deleted" => Ok(WebhookKind::SubscriptionDeleted),
        "invoice.payment_failed" => Ok(WebhookKind::PaymentFailed),
        other => Err(CommerceError::rejected(format!(
            "unsupported Stripe event '{other}'"
        ))),
    }
}

fn paddle_kind(event_type: &str) -> CommerceResult<WebhookKind> {
    match event_type {
        "transaction.completed" | "subscription.created" => Ok(WebhookKind::CheckoutCompleted),
        "subscription.updated" | "subscription.activated" | "subscription.resumed" => {
            Ok(WebhookKind::SubscriptionUpdated)
        }
        "subscription.canceled" | "subscription.cancelled" => Ok(WebhookKind::SubscriptionDeleted),
        "subscription.past_due" | "transaction.payment_failed" => Ok(WebhookKind::PaymentFailed),
        other => Err(CommerceError::rejected(format!(
            "unsupported Paddle event '{other}'"
        ))),
    }
}

fn parse_stripe_event(payload: &Value) -> CommerceResult<BillingWebhookEvent> {
    let event_id = require_nonempty(json_str(payload, &["id"]).unwrap_or(""), "event id")?;
    let event_type = json_str(payload, &["type"]).unwrap_or("");
    let kind = stripe_kind(event_type)?;
    let object = payload
        .pointer("/data/object")
        .ok_or_else(|| CommerceError::rejected("Stripe event missing data.object"))?;
    let customer_id = json_str(object, &["customer"]).map(ToOwned::to_owned);
    let subscription_id = json_str(object, &["subscription"])
        .or_else(|| {
            json_str(object, &["id"]).filter(|_| event_type.starts_with("customer.subscription"))
        })
        .map(ToOwned::to_owned);
    let plan = json_str(object, &["metadata", "plan"])
        .or_else(|| {
            object
                .pointer("/items/data/0/price/lookup_key")
                .and_then(Value::as_str)
        })
        .or_else(|| {
            object
                .pointer("/items/data/0/price/nickname")
                .and_then(Value::as_str)
        })
        .map(ToOwned::to_owned);
    let status = if event_type.starts_with("customer.subscription") {
        json_str(object, &["status"])
            .map(SubscriptionStatus::parse)
            .transpose()?
    } else {
        None
    };
    let current_period_end_ms = json_i64(object, &["current_period_end"]).map(|secs| secs * 1000);
    Ok(BillingWebhookEvent {
        provider: BillingProviderKind::Stripe,
        event_id,
        kind,
        customer_id,
        subscription_id,
        plan,
        status,
        current_period_end_ms,
        cancel_at_period_end: json_bool(object, &["cancel_at_period_end"]),
    })
}

fn parse_paddle_event(payload: &Value) -> CommerceResult<BillingWebhookEvent> {
    let event_id = require_nonempty(
        json_str(payload, &["event_id"])
            .or_else(|| json_str(payload, &["notification_id"]))
            .unwrap_or(""),
        "event id",
    )?;
    let event_type = json_str(payload, &["event_type"]).unwrap_or("");
    let kind = paddle_kind(event_type)?;
    let data = payload
        .get("data")
        .ok_or_else(|| CommerceError::rejected("Paddle event missing data"))?;
    let customer_id = json_str(data, &["customer_id"]).map(ToOwned::to_owned);
    let subscription_id = json_str(data, &["subscription_id"])
        .or_else(|| json_str(data, &["id"]).filter(|_| event_type.starts_with("subscription.")))
        .map(ToOwned::to_owned);
    let plan = json_str(data, &["custom_data", "plan"])
        .or_else(|| data.pointer("/items/0/price/name").and_then(Value::as_str))
        .map(ToOwned::to_owned);
    let status = if event_type.starts_with("subscription.") {
        json_str(data, &["status"])
            .map(SubscriptionStatus::parse)
            .transpose()?
    } else {
        None
    };
    let current_period_end_ms = json_str(data, &["current_billing_period", "ends_at"])
        .map(parse_rfc3339_ms)
        .transpose()?;
    Ok(BillingWebhookEvent {
        provider: BillingProviderKind::Paddle,
        event_id,
        kind,
        customer_id,
        subscription_id,
        plan,
        status,
        current_period_end_ms,
        cancel_at_period_end: json_str(data, &["scheduled_change", "action"]) == Some("cancel"),
    })
}

fn parse_memory_event(payload: &Value) -> CommerceResult<BillingWebhookEvent> {
    let event: BillingWebhookEvent = serde_json::from_value(payload.clone()).map_err(|error| {
        CommerceError::rejected(format!("invalid memory webhook JSON: {error}"))
    })?;
    if event.provider != BillingProviderKind::Memory {
        return Err(CommerceError::rejected(
            "memory webhook provider must be memory",
        ));
    }
    require_nonempty(&event.event_id, "event id")?;
    Ok(event)
}

/// Verify and parse a provider webhook.
///
/// This does not record the event as processed. Hosts skip events already
/// present in [`ProcessedWebhookIds`] or [`crate::BillingWebhookReceipt`],
/// apply subscription state, and only then mark the event processed.
pub fn ingest_webhook(
    provider: BillingProviderKind,
    secret: &[u8],
    signature_header: &str,
    payload: &[u8],
    now_unix_secs: i64,
) -> CommerceResult<BillingWebhookEvent> {
    match provider {
        BillingProviderKind::Stripe => {
            verify_stripe_signature(
                secret,
                signature_header,
                payload,
                now_unix_secs,
                SIGNATURE_TOLERANCE_SECS,
            )?;
        }
        BillingProviderKind::Paddle => {
            verify_paddle_signature(
                secret,
                signature_header,
                payload,
                now_unix_secs,
                SIGNATURE_TOLERANCE_SECS,
            )?;
        }
        BillingProviderKind::Memory => {
            verify_stripe_signature(
                secret,
                signature_header,
                payload,
                now_unix_secs,
                SIGNATURE_TOLERANCE_SECS,
            )?;
        }
    }
    let value: Value = serde_json::from_slice(payload)
        .map_err(|error| CommerceError::rejected(format!("invalid webhook JSON: {error}")))?;
    match provider {
        BillingProviderKind::Stripe => parse_stripe_event(&value),
        BillingProviderKind::Paddle => parse_paddle_event(&value),
        BillingProviderKind::Memory => parse_memory_event(&value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripe_signature_round_trip_and_replay_window() {
        let payload = br#"{"id":"evt_1"}"#;
        let header = sign_stripe_payload(b"whsec", 1_700_000_000, payload).unwrap();
        verify_stripe_signature(b"whsec", &header, payload, 1_700_000_010, 300).unwrap();
        assert!(verify_stripe_signature(b"whsec", &header, payload, 1_700_000_400, 300).is_err());
        assert!(verify_stripe_signature(b"other", &header, payload, 1_700_000_010, 300).is_err());
    }
}
