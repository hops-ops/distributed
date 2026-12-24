//! Billing webhook verification, idempotency, and entitlement sync.

use distributed_identity::entitlements::{Entitlement, EntitlementSubjectKind};
use distributed_toolkit::billing::{
    apply_entitlement_sync, apply_verified_webhook, checkout_session_request, entitlement_sync,
    ingest_webhook, portal_session_request, sign_paddle_payload, sign_stripe_payload,
    BillingAccount, BillingApplyOutcome, BillingProvider, BillingWebhookReceipt,
    ProcessedWebhookIds, Subscription, SubscriptionStatus, WebhookKind,
};
use serde_json::json;

fn stripe_account() -> BillingAccount {
    let mut account = BillingAccount::default();
    account
        .open(
            "acct-1",
            EntitlementSubjectKind::Org,
            "org-1",
            BillingProvider::Stripe,
            "billing@example.com",
        )
        .unwrap();
    account.link_customer("cus_123").unwrap();
    account
}

fn stripe_checkout_payload() -> Vec<u8> {
    serde_json::to_vec(&json!({
        "id": "evt_checkout_1",
        "type": "checkout.session.completed",
        "data": {
            "object": {
                "customer": "cus_123",
                "subscription": "sub_123",
                "metadata": { "plan": "pro" },
                "status": "complete"
            }
        }
    }))
    .unwrap()
}

#[test]
fn stripe_checkout_webhook_is_verified_and_marked_after_apply() {
    let payload = stripe_checkout_payload();
    let now = 1_700_000_000;
    let header = sign_stripe_payload(b"whsec_test", now, &payload).unwrap();
    let event = ingest_webhook(
        BillingProvider::Stripe,
        b"whsec_test",
        &header,
        &payload,
        now,
    )
    .unwrap();
    assert_eq!(event.kind, WebhookKind::CheckoutCompleted);
    assert_eq!(event.subscription_id.as_deref(), Some("sub_123"));
    assert_eq!(event.plan.as_deref(), Some("pro"));

    let mut processed = ProcessedWebhookIds::new();
    assert!(!processed.contains(event.provider, &event.event_id));
    processed.accept(event.provider, &event.event_id);
    assert!(processed.contains(event.provider, &event.event_id));

    assert!(ingest_webhook(BillingProvider::Stripe, b"wrong", &header, &payload, now,).is_err());
}

#[test]
fn webhook_replay_is_possible_until_application_is_marked_processed() {
    let payload = stripe_checkout_payload();
    let now = 1_700_000_000;
    let header = sign_stripe_payload(b"whsec_test", now, &payload).unwrap();
    let first = ingest_webhook(
        BillingProvider::Stripe,
        b"whsec_test",
        &header,
        &payload,
        now,
    )
    .unwrap();

    // Downstream write failed: do not mark the event processed.
    let replay = ingest_webhook(
        BillingProvider::Stripe,
        b"whsec_test",
        &header,
        &payload,
        now,
    )
    .unwrap();
    assert_eq!(replay.event_id, first.event_id);

    let mut receipt = BillingWebhookReceipt::default();
    receipt
        .mark_processed(
            replay.provider,
            &replay.event_id,
            "checkout_completed",
            now * 1000,
        )
        .unwrap();
    assert!(receipt.is_processed());
    receipt
        .mark_processed(
            replay.provider,
            &replay.event_id,
            "checkout_completed",
            now * 1000 + 1,
        )
        .unwrap();
}

#[test]
fn paddle_subscription_events_map_to_normalized_kinds() {
    let payload = serde_json::to_vec(&json!({
        "event_id": "evt_pdl_1",
        "event_type": "subscription.canceled",
        "data": {
            "id": "sub_pdl",
            "customer_id": "ctm_1",
            "status": "canceled",
            "custom_data": { "plan": "pro" }
        }
    }))
    .unwrap();
    let now = 1_700_000_000;
    let header = sign_paddle_payload(b"pdl_secret", now, &payload).unwrap();
    let event = ingest_webhook(
        BillingProvider::Paddle,
        b"pdl_secret",
        &header,
        &payload,
        now,
    )
    .unwrap();
    assert_eq!(event.kind, WebhookKind::SubscriptionDeleted);
    assert_eq!(event.subscription_id.as_deref(), Some("sub_pdl"));
}

#[test]
fn active_subscription_grants_entitlement_and_cancel_revokes_it() {
    let account = stripe_account();
    let mut subscription = Subscription::default();
    subscription
        .start(distributed_toolkit::billing::StartSubscription {
            subscription_id: "local-sub".into(),
            account_id: "acct-1".into(),
            provider: BillingProvider::Stripe,
            provider_subscription_id: "sub_123".into(),
            plan: "pro".into(),
            status: SubscriptionStatus::Active,
            current_period_end_ms: Some(9_000),
        })
        .unwrap();
    let actions = entitlement_sync(&account, &subscription, None).unwrap();
    let mut entitlement = Entitlement::default();
    apply_entitlement_sync(&mut entitlement, &actions[0]).unwrap();
    assert!(entitlement.is_active_at(1));
    assert_eq!(entitlement.kind, "pro");
    assert_eq!(entitlement.external_ref.as_deref(), Some("sub_123"));

    subscription.cancel().unwrap();
    let revoke = entitlement_sync(&account, &subscription, None).unwrap();
    apply_entitlement_sync(&mut entitlement, &revoke[0]).unwrap();
    assert!(!entitlement.is_active_at(1));
}

#[test]
fn checkout_and_portal_requests_are_provider_specific() {
    let account = stripe_account();
    let checkout = checkout_session_request(
        &account,
        "sk_test",
        "price_pro",
        "https://app.example/ok",
        "https://app.example/cancel",
    )
    .unwrap();
    assert_eq!(checkout.method, "POST");
    let portal =
        portal_session_request(&account, "sk_test", "https://app.example/billing").unwrap();
    assert!(portal.url.contains("billing_portal"));
}

#[test]
fn stripe_payment_failed_and_subscription_updated_are_accepted() {
    for (event_type, kind) in [
        (
            "customer.subscription.updated",
            WebhookKind::SubscriptionUpdated,
        ),
        (
            "customer.subscription.deleted",
            WebhookKind::SubscriptionDeleted,
        ),
        ("invoice.payment_failed", WebhookKind::PaymentFailed),
    ] {
        let payload = serde_json::to_vec(&json!({
            "id": format!("evt_{event_type}"),
            "type": event_type,
            "data": { "object": { "id": "sub_123", "customer": "cus_123", "status": "past_due" } }
        }))
        .unwrap();
        let now = 1_700_000_000;
        let header = sign_stripe_payload(b"whsec_test", now, &payload).unwrap();
        let event = ingest_webhook(
            BillingProvider::Stripe,
            b"whsec_test",
            &header,
            &payload,
            now,
        )
        .unwrap();
        assert_eq!(event.kind, kind);
    }
}

#[test]
fn verified_webhook_workflow_marks_receipt_after_entitlement_sync() {
    let payload = stripe_checkout_payload();
    let now = 1_700_000_000;
    let header = sign_stripe_payload(b"whsec_test", now, &payload).unwrap();
    let event = ingest_webhook(
        BillingProvider::Stripe,
        b"whsec_test",
        &header,
        &payload,
        now,
    )
    .unwrap();
    let account = stripe_account();
    let mut receipt = BillingWebhookReceipt::default();
    let mut subscription = Subscription::default();
    let mut entitlement = Entitlement::default();
    assert_eq!(
        apply_verified_webhook(
            &mut receipt,
            &account,
            &mut subscription,
            None,
            &mut entitlement,
            &event,
            now * 1000,
        )
        .unwrap(),
        BillingApplyOutcome::Applied
    );
    assert!(receipt.is_processed());
    assert!(subscription.is_created());
    assert_eq!(entitlement.kind, "pro");
}
