//! Stripe and Paddle checkout / customer-portal request builders.
//!
//! These helpers produce HTTP JSON requests. They do not open sockets, so
//! wasm32 domains can stage the same payloads a native host later sends.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::account::{BillingAccount, BillingProvider};
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Portable HTTP JSON request for a billing provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BillingHttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

fn bearer(api_key: &str) -> ToolkitResult<Vec<(String, String)>> {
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
) -> ToolkitResult<BillingHttpRequest> {
    if !account.is_created() {
        return Err(ToolkitError::rejected("billing account not found"));
    }
    let price_id = require_nonempty(price_id, "price_id")?;
    let success_url = require_nonempty(success_url, "success_url")?;
    let cancel_url = require_nonempty(cancel_url, "cancel_url")?;
    match account.provider {
        Some(BillingProvider::Stripe) => Ok(BillingHttpRequest {
            method: "POST".into(),
            url: "https://api.stripe.com/v1/checkout/sessions".into(),
            headers: bearer(api_key)?,
            body: json!({
                "mode": "subscription",
                "success_url": success_url,
                "cancel_url": cancel_url,
                "customer": account.customer_id,
                "customer_email": account.customer_id.is_none().then_some(account.email.clone()),
                "line_items": [{ "price": price_id, "quantity": 1 }],
                "client_reference_id": account.account_id,
                "metadata": { "account_id": account.account_id, "plan": price_id },
            }),
        }),
        Some(BillingProvider::Paddle) => Ok(BillingHttpRequest {
            method: "POST".into(),
            url: "https://api.paddle.com/transactions".into(),
            headers: bearer(api_key)?,
            body: json!({
                "items": [{ "price_id": price_id, "quantity": 1 }],
                "customer_id": account.customer_id,
                "custom_data": { "account_id": account.account_id, "plan": price_id },
                "checkout": { "url": success_url },
            }),
        }),
        None => Err(ToolkitError::rejected("billing provider is missing")),
    }
}

/// Build a customer-portal session request.
pub fn portal_session_request(
    account: &BillingAccount,
    api_key: &str,
    return_url: &str,
) -> ToolkitResult<BillingHttpRequest> {
    if !account.is_created() {
        return Err(ToolkitError::rejected("billing account not found"));
    }
    let return_url = require_nonempty(return_url, "return_url")?;
    let customer_id = account
        .customer_id
        .as_deref()
        .ok_or_else(|| ToolkitError::rejected("customer is not linked"))?;
    match account.provider {
        Some(BillingProvider::Stripe) => Ok(BillingHttpRequest {
            method: "POST".into(),
            url: "https://api.stripe.com/v1/billing_portal/sessions".into(),
            headers: bearer(api_key)?,
            body: json!({
                "customer": customer_id,
                "return_url": return_url,
            }),
        }),
        Some(BillingProvider::Paddle) => Ok(BillingHttpRequest {
            method: "POST".into(),
            url: format!("https://api.paddle.com/customers/{customer_id}/portal-sessions"),
            headers: bearer(api_key)?,
            body: json!({
                "return_url": return_url,
            }),
        }),
        None => Err(ToolkitError::rejected("billing provider is missing")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use distributed_identity::entitlements::EntitlementSubjectKind;

    fn account(provider: BillingProvider) -> BillingAccount {
        let mut account = BillingAccount::default();
        account
            .open(
                "acct-1",
                EntitlementSubjectKind::User,
                "user-1",
                provider,
                "ada@example.com",
            )
            .unwrap();
        account.link_customer("cus_1").unwrap();
        account
    }

    #[test]
    fn stripe_and_paddle_checkout_requests_include_price() {
        let stripe = checkout_session_request(
            &account(BillingProvider::Stripe),
            "sk_test",
            "price_pro",
            "https://app.example/success",
            "https://app.example/cancel",
        )
        .unwrap();
        assert_eq!(stripe.url, "https://api.stripe.com/v1/checkout/sessions");
        assert_eq!(stripe.body["line_items"][0]["price"], "price_pro");

        let paddle = checkout_session_request(
            &account(BillingProvider::Paddle),
            "pdl_test",
            "pri_pro",
            "https://app.example/success",
            "https://app.example/cancel",
        )
        .unwrap();
        assert_eq!(paddle.url, "https://api.paddle.com/transactions");
        assert_eq!(paddle.body["items"][0]["price_id"], "pri_pro");
    }
}
