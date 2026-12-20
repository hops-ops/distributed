//! Billing provider trait and deterministic in-memory implementation.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::account::{BillingAccount, BillingProviderKind};
use crate::error::{CommerceError, CommerceResult};
use crate::session::{checkout_session_request, portal_session_request, BillingHttpRequest};
use crate::subscription::SubscriptionStatus;
use crate::webhook::{ingest_webhook, sign_stripe_payload, BillingWebhookEvent, WebhookKind};

/// Checkout request staged against a billing provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutRequest {
    /// Price or plan id.
    pub price_id: String,
    /// Success redirect.
    pub success_url: String,
    /// Cancel redirect.
    pub cancel_url: String,
}

/// Stripe-compatible billing provider.
///
/// Implementations build portable HTTP requests and verify webhooks. They do
/// not open sockets, so wasm32 hosts can stage the same payloads a native
/// process later sends.
pub trait BillingProviderClient: Send + Sync {
    /// Provider kind this client speaks.
    fn kind(&self) -> BillingProviderKind;

    /// Build a checkout session request.
    fn checkout_session(
        &self,
        account: &BillingAccount,
        request: &CheckoutRequest,
    ) -> CommerceResult<BillingHttpRequest>;

    /// Build a customer-portal session request.
    fn portal_session(
        &self,
        account: &BillingAccount,
        return_url: &str,
    ) -> CommerceResult<BillingHttpRequest>;

    /// Verify and parse a webhook.
    fn verify_webhook(
        &self,
        signature_header: &str,
        payload: &[u8],
        now_unix_secs: i64,
    ) -> CommerceResult<BillingWebhookEvent>;
}

/// Stripe (or Stripe-compatible) provider using HMAC webhook secrets.
#[derive(Debug, Clone)]
pub struct StripeCompatibleProvider {
    api_key: String,
    webhook_secret: Vec<u8>,
}

impl StripeCompatibleProvider {
    /// Create a Stripe-compatible provider.
    pub fn new(api_key: impl Into<String>, webhook_secret: impl Into<Vec<u8>>) -> Self {
        Self {
            api_key: api_key.into(),
            webhook_secret: webhook_secret.into(),
        }
    }
}

impl BillingProviderClient for StripeCompatibleProvider {
    fn kind(&self) -> BillingProviderKind {
        BillingProviderKind::Stripe
    }

    fn checkout_session(
        &self,
        account: &BillingAccount,
        request: &CheckoutRequest,
    ) -> CommerceResult<BillingHttpRequest> {
        checkout_session_request(
            account,
            &self.api_key,
            &request.price_id,
            &request.success_url,
            &request.cancel_url,
        )
    }

    fn portal_session(
        &self,
        account: &BillingAccount,
        return_url: &str,
    ) -> CommerceResult<BillingHttpRequest> {
        portal_session_request(account, &self.api_key, return_url)
    }

    fn verify_webhook(
        &self,
        signature_header: &str,
        payload: &[u8],
        now_unix_secs: i64,
    ) -> CommerceResult<BillingWebhookEvent> {
        ingest_webhook(
            BillingProviderKind::Stripe,
            &self.webhook_secret,
            signature_header,
            payload,
            now_unix_secs,
        )
    }
}

#[derive(Debug, Default)]
struct MemoryState {
    customers: BTreeMap<String, String>,
    subscriptions: BTreeMap<String, MemorySubscription>,
    next_customer: u64,
    next_subscription: u64,
    next_event: u64,
}

#[derive(Debug, Clone)]
struct MemorySubscription {
    customer_id: String,
    plan: String,
    status: SubscriptionStatus,
    current_period_end_ms: Option<i64>,
}

/// Deterministic in-memory billing provider for tests and local development.
#[derive(Clone)]
pub struct InMemoryBillingProvider {
    api_key: String,
    webhook_secret: Vec<u8>,
    state: Arc<Mutex<MemoryState>>,
}

impl InMemoryBillingProvider {
    /// Create a provider with the given webhook secret.
    pub fn new(webhook_secret: impl Into<Vec<u8>>) -> Self {
        Self {
            api_key: "memory_test".into(),
            webhook_secret: webhook_secret.into(),
            state: Arc::new(Mutex::new(MemoryState::default())),
        }
    }

    fn lock(&self) -> CommerceResult<std::sync::MutexGuard<'_, MemoryState>> {
        self.state
            .lock()
            .map_err(|_| CommerceError::rejected("memory provider lock poisoned"))
    }

    /// Ensure a customer exists for `account` and return its id.
    pub fn ensure_customer(&self, account: &BillingAccount) -> CommerceResult<String> {
        let mut state = self.lock()?;
        if let Some(existing) = account.customer_id.clone() {
            state
                .customers
                .entry(existing.clone())
                .or_insert_with(|| account.account_id.clone());
            return Ok(existing);
        }
        if let Some((customer_id, _)) = state
            .customers
            .iter()
            .find(|(_, account_id)| *account_id == &account.account_id)
        {
            return Ok(customer_id.clone());
        }
        state.next_customer += 1;
        let customer_id = format!("cus_mem_{}", state.next_customer);
        state
            .customers
            .insert(customer_id.clone(), account.account_id.clone());
        Ok(customer_id)
    }

    /// Complete checkout: create a subscription and return a signed webhook.
    pub fn complete_checkout(
        &self,
        account: &BillingAccount,
        plan: &str,
        now_unix_secs: i64,
        period_end_ms: i64,
    ) -> CommerceResult<(String, Vec<u8>, BillingWebhookEvent)> {
        let customer_id = self.ensure_customer(account)?;
        let mut state = self.lock()?;
        state.next_subscription += 1;
        state.next_event += 1;
        let subscription_id = format!("sub_mem_{}", state.next_subscription);
        let event_id = format!("evt_mem_{}", state.next_event);
        state.subscriptions.insert(
            subscription_id.clone(),
            MemorySubscription {
                customer_id: customer_id.clone(),
                plan: plan.to_string(),
                status: SubscriptionStatus::Active,
                current_period_end_ms: Some(period_end_ms),
            },
        );
        drop(state);
        self.signed_event(
            BillingWebhookEvent {
                provider: BillingProviderKind::Memory,
                event_id,
                kind: WebhookKind::CheckoutCompleted,
                customer_id: Some(customer_id),
                subscription_id: Some(subscription_id),
                plan: Some(plan.to_string()),
                status: Some(SubscriptionStatus::Active),
                current_period_end_ms: Some(period_end_ms),
                cancel_at_period_end: false,
            },
            now_unix_secs,
        )
    }

    /// Switch an existing memory subscription to `plan` and return a signed webhook.
    pub fn switch_plan(
        &self,
        subscription_id: &str,
        plan: &str,
        now_unix_secs: i64,
    ) -> CommerceResult<(String, Vec<u8>, BillingWebhookEvent)> {
        let mut state = self.lock()?;
        let subscription = state
            .subscriptions
            .get_mut(subscription_id)
            .ok_or_else(|| CommerceError::rejected("memory subscription not found"))?;
        subscription.plan = plan.to_string();
        let snapshot = subscription.clone();
        state.next_event += 1;
        let event_id = format!("evt_mem_{}", state.next_event);
        drop(state);
        self.signed_event(
            BillingWebhookEvent {
                provider: BillingProviderKind::Memory,
                event_id,
                kind: WebhookKind::SubscriptionUpdated,
                customer_id: Some(snapshot.customer_id),
                subscription_id: Some(subscription_id.to_string()),
                plan: Some(plan.to_string()),
                status: Some(snapshot.status),
                current_period_end_ms: snapshot.current_period_end_ms,
                cancel_at_period_end: false,
            },
            now_unix_secs,
        )
    }

    /// Cancel a memory subscription and return a signed webhook.
    pub fn cancel_subscription(
        &self,
        subscription_id: &str,
        now_unix_secs: i64,
    ) -> CommerceResult<(String, Vec<u8>, BillingWebhookEvent)> {
        let mut state = self.lock()?;
        let subscription = state
            .subscriptions
            .get_mut(subscription_id)
            .ok_or_else(|| CommerceError::rejected("memory subscription not found"))?;
        subscription.status = SubscriptionStatus::Canceled;
        let snapshot = subscription.clone();
        state.next_event += 1;
        let event_id = format!("evt_mem_{}", state.next_event);
        drop(state);
        self.signed_event(
            BillingWebhookEvent {
                provider: BillingProviderKind::Memory,
                event_id,
                kind: WebhookKind::SubscriptionDeleted,
                customer_id: Some(snapshot.customer_id),
                subscription_id: Some(subscription_id.to_string()),
                plan: Some(snapshot.plan),
                status: Some(SubscriptionStatus::Canceled),
                current_period_end_ms: snapshot.current_period_end_ms,
                cancel_at_period_end: false,
            },
            now_unix_secs,
        )
    }

    fn signed_event(
        &self,
        event: BillingWebhookEvent,
        now_unix_secs: i64,
    ) -> CommerceResult<(String, Vec<u8>, BillingWebhookEvent)> {
        let payload = serde_json::to_vec(&event)
            .map_err(|error| CommerceError::rejected(format!("encode webhook: {error}")))?;
        let header = sign_stripe_payload(&self.webhook_secret, now_unix_secs, &payload)?;
        Ok((header, payload, event))
    }
}

impl BillingProviderClient for InMemoryBillingProvider {
    fn kind(&self) -> BillingProviderKind {
        BillingProviderKind::Memory
    }

    fn checkout_session(
        &self,
        account: &BillingAccount,
        request: &CheckoutRequest,
    ) -> CommerceResult<BillingHttpRequest> {
        let mut staged = account.clone();
        if staged.customer_id.is_none() {
            staged.customer_id = Some(self.ensure_customer(account)?);
        }
        checkout_session_request(
            &staged,
            &self.api_key,
            &request.price_id,
            &request.success_url,
            &request.cancel_url,
        )
    }

    fn portal_session(
        &self,
        account: &BillingAccount,
        return_url: &str,
    ) -> CommerceResult<BillingHttpRequest> {
        let mut staged = account.clone();
        if staged.customer_id.is_none() {
            staged.customer_id = Some(self.ensure_customer(account)?);
        }
        portal_session_request(&staged, &self.api_key, return_url)
    }

    fn verify_webhook(
        &self,
        signature_header: &str,
        payload: &[u8],
        now_unix_secs: i64,
    ) -> CommerceResult<BillingWebhookEvent> {
        ingest_webhook(
            BillingProviderKind::Memory,
            &self.webhook_secret,
            signature_header,
            payload,
            now_unix_secs,
        )
    }
}

/// JSON helper used by tests that need a Stripe-shaped payload.
pub fn stripe_checkout_payload(
    event_id: &str,
    customer_id: &str,
    subscription_id: &str,
    plan: &str,
) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "id": event_id,
        "type": "checkout.session.completed",
        "data": {
            "object": {
                "customer": customer_id,
                "subscription": subscription_id,
                "metadata": { "plan": plan },
                "status": "complete"
            }
        }
    }))
    .expect("stripe checkout payload")
}
