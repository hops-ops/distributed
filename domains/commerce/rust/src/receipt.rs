//! Durable webhook receipts keyed by provider event id.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::account::BillingProviderKind;
use crate::error::{require_nonempty, CommerceError, CommerceResult};
use crate::webhook::webhook_receipt_id;

/// Public webhook receipt state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct BillingWebhookReceiptState {
    /// Receipt id (`provider:event_id`).
    pub receipt_id: String,
    /// Provider label.
    pub provider: String,
    /// Provider event id.
    pub event_id: String,
    /// Normalized event kind.
    pub event_kind: String,
    /// When the event was marked processed.
    pub processed_at_ms: i64,
}

/// Records that a verified provider event was applied.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "receipt_id")]
pub struct BillingWebhookReceipt {
    /// Event-sourced entity.
    #[serde(skip, default)]
    pub entity: Entity,
    /// Receipt id.
    pub receipt_id: String,
    /// Provider.
    pub provider: Option<BillingProviderKind>,
    /// Provider event id.
    pub event_id: String,
    /// Normalized event kind.
    pub event_kind: String,
    /// When the event was marked processed.
    pub processed_at_ms: i64,
}

impl From<&BillingWebhookReceipt> for BillingWebhookReceiptState {
    fn from(receipt: &BillingWebhookReceipt) -> Self {
        Self {
            receipt_id: receipt.receipt_id.clone(),
            provider: receipt
                .provider
                .map(BillingProviderKind::as_str)
                .unwrap_or_default()
                .to_string(),
            event_id: receipt.event_id.clone(),
            event_kind: receipt.event_kind.clone(),
            processed_at_ms: receipt.processed_at_ms,
        }
    }
}

impl BillingWebhookReceipt {
    /// Whether the receipt stream has been created.
    pub fn is_created(&self) -> bool {
        !self.receipt_id.is_empty()
    }

    /// Whether this provider event has been marked processed.
    pub fn is_processed(&self) -> bool {
        self.is_created()
    }
}

#[sourced(
    entity,
    events = "BillingWebhookReceiptEvent",
    aggregate_type = "commerce.billing_webhook_receipt",
    domain_state = BillingWebhookReceiptState,
)]
impl BillingWebhookReceipt {
    /// Record a successful application. Replaying the same event is a no-op.
    pub fn mark_processed(
        &mut self,
        provider: BillingProviderKind,
        event_id: impl Into<String>,
        event_kind: impl Into<String>,
        processed_at_ms: i64,
    ) -> CommerceResult<()> {
        let event_id = require_nonempty(&event_id.into(), "event_id")?;
        let event_kind = require_nonempty(&event_kind.into(), "event_kind")?;
        let receipt_id = webhook_receipt_id(provider, &event_id);
        if self.is_created() {
            if self.receipt_id == receipt_id {
                return Ok(());
            }
            return Err(CommerceError::rejected("webhook receipt already exists"));
        }
        self.record_processed(receipt_id, provider, event_id, event_kind, processed_at_ms)?;
        Ok(())
    }

    #[event("commerce.billing_webhook_receipt.processed", version = 1, domain)]
    fn record_processed(
        &mut self,
        receipt_id: String,
        provider: BillingProviderKind,
        event_id: String,
        event_kind: String,
        processed_at_ms: i64,
    ) {
        self.entity.set_id(&receipt_id);
        self.receipt_id = receipt_id;
        self.provider = Some(provider);
        self.event_id = event_id;
        self.event_kind = event_kind;
        self.processed_at_ms = processed_at_ms;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_is_idempotent_for_the_same_provider_event() {
        let mut receipt = BillingWebhookReceipt::default();
        receipt
            .mark_processed(
                BillingProviderKind::Stripe,
                "evt_1",
                "checkout_completed",
                10,
            )
            .unwrap();
        receipt
            .mark_processed(
                BillingProviderKind::Stripe,
                "evt_1",
                "checkout_completed",
                11,
            )
            .unwrap();
        assert_eq!(receipt.receipt_id, "stripe:evt_1");
        assert_eq!(receipt.processed_at_ms, 10);
    }
}
