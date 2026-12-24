//! Stripe and Paddle checkout / customer-portal request builders.
//!
//! These helpers produce HTTP JSON requests. They do not open sockets, so
//! wasm32 domains can stage the same payloads a native host later sends.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::account::{BillingAccount, BillingProviderKind};
use crate::error::{require_nonempty, CommerceError, CommerceResult};

/// Portable HTTP JSON request for a billing provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BillingHttpRequest {
    /// HTTP method.
    pub method: String,
    /// Absolute provider URL.
    pub url: String,
    /// Request headers.
    pub headers: Vec<(String, String)>,
    /// JSON body.
    pub body: Value,
}

fn bearer(api_key: &str) -> CommerceResult<Vec<(String, String)>> {
    let api_key = require_nonempty(api_key, "api_key")?;
    Ok(vec![
        ("authorization".into(), format!("Bearer {api_key}")),
        ("content-type".into(), "application/json".into()),
    ])
}

/// Build a checkout session request for the account's provider.
pub fn checkout_session_request(
    account: &BillingAccount,
    api_key: &str,
    price_id: &str,
    success_url: &str,
    cancel_url: &str,
) -> CommerceResult<BillingHttpRequest> {
    if !account.is_created() {
        return Err(CommerceError::rejected("billing account not found"));
    }
    let price_id = require_nonempty(price_id, "price_id")?;
    let success_url = require_nonempty(success_url, "success_url")?;
    let cancel_url = require_nonempty(cancel_url, "cancel_url")?;
    match account.provider {
        Some(BillingProviderKind::Stripe) | Some(BillingProviderKind::Memory) => {
            Ok(BillingHttpRequest {
                method: "POST".into(),
                url: if account.provider == Some(BillingProviderKind::Memory) {
                    "memory://checkout/sessions".into()
                } else {
                    "https://api.stripe.com/v1/checkout/sessions".into()
                },
                headers: bearer(api_key)?,
                body: json!({
                    "mode": "subscription",
                    "success_url": success_url,
                    "cancel_url": cancel_url,
                    "customer": account.customer_id,
                    "customer_email": account.customer_id.is_none().then_some(account.email.clone()),
                    "line_items": [{ "price": price_id, "quantity": 1 }],
                    "client_reference_id": account.account_id,
                    "metadata": {
                        "account_id": account.account_id,
                        "tenant_id": account.tenant_id,
                        "plan": price_id
                    },
                }),
            })
        }
        Some(BillingProviderKind::Paddle) => Ok(BillingHttpRequest {
            method: "POST".into(),
            url: "https://api.paddle.com/transactions".into(),
            headers: bearer(api_key)?,
            body: json!({
                "items": [{ "price_id": price_id, "quantity": 1 }],
                "customer_id": account.customer_id,
                "custom_data": {
                    "account_id": account.account_id,
                    "tenant_id": account.tenant_id,
                    "plan": price_id
                },
                "checkout": { "url": success_url },
            }),
        }),
        None => Err(CommerceError::rejected("billing provider is missing")),
    }
}

/// Build a customer-portal session request.
pub fn portal_session_request(
    account: &BillingAccount,
    api_key: &str,
    return_url: &str,
) -> CommerceResult<BillingHttpRequest> {
    if !account.is_created() {
        return Err(CommerceError::rejected("billing account not found"));
    }
    let return_url = require_nonempty(return_url, "return_url")?;
    let customer_id = account
        .customer_id
        .as_deref()
        .ok_or_else(|| CommerceError::rejected("customer is not linked"))?;
    match account.provider {
        Some(BillingProviderKind::Stripe) | Some(BillingProviderKind::Memory) => {
            Ok(BillingHttpRequest {
                method: "POST".into(),
                url: if account.provider == Some(BillingProviderKind::Memory) {
                    "memory://billing_portal/sessions".into()
                } else {
                    "https://api.stripe.com/v1/billing_portal/sessions".into()
                },
                headers: bearer(api_key)?,
                body: json!({
                    "customer": customer_id,
                    "return_url": return_url,
                }),
            })
        }
        Some(BillingProviderKind::Paddle) => Ok(BillingHttpRequest {
            method: "POST".into(),
            url: format!("https://api.paddle.com/customers/{customer_id}/portal-sessions"),
            headers: bearer(api_key)?,
            body: json!({
                "return_url": return_url,
            }),
        }),
        None => Err(CommerceError::rejected("billing provider is missing")),
    }
}
