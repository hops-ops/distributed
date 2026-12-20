//! Behavioral coverage for commerce invariants: webhook idempotency,
//! plan-switch replay, entitlement revocation, authorization, and tenant isolation.

use distributed_domain_commerce::{
    apply_entitlement_sync, apply_verified_webhook, checkout_session_request, entitlement_sync,
    ingest_webhook, portal_session_request, sign_paddle_payload, sign_stripe_payload,
    stripe_checkout_payload, Actor, BillingAccount, BillingApplyOutcome, BillingProviderClient,
    BillingProviderKind, BillingWebhookEvent, BillingWebhookReceipt, CommerceService, Entitlement,
    InMemoryBillingProvider, Plan, ProcessedWebhookIds, StartSubscription,
    StripeCompatibleProvider, SubjectKind, Subscription, SubscriptionStatus, WebhookKind,
};

fn stripe_account() -> BillingAccount {
    let mut account = BillingAccount::default();
    account
        .open(
            "acct-1",
            "org-1",
            SubjectKind::Org,
            "org-1",
            BillingProviderKind::Stripe,
            "billing@example.com",
        )
        .unwrap();
    account.link_customer("cus_123").unwrap();
    account
}

fn checkout_event() -> BillingWebhookEvent {
    BillingWebhookEvent {
        provider: BillingProviderKind::Stripe,
        event_id: "evt_checkout".into(),
        kind: WebhookKind::CheckoutCompleted,
        customer_id: Some("cus_1".into()),
        subscription_id: Some("sub_1".into()),
        plan: Some("pro".into()),
        status: Some(SubscriptionStatus::Active),
        current_period_end_ms: Some(50),
        cancel_at_period_end: false,
    }
}

#[test]
fn stripe_checkout_webhook_is_verified_and_marked_after_apply() {
    let payload = stripe_checkout_payload("evt_checkout_1", "cus_123", "sub_123", "pro");
    let now = 1_700_000_000;
    let header = sign_stripe_payload(b"whsec_test", now, &payload).unwrap();
    let event = ingest_webhook(
        BillingProviderKind::Stripe,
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
    assert!(ingest_webhook(
        BillingProviderKind::Stripe,
        b"wrong",
        &header,
        &payload,
        now,
    )
    .is_err());
}

#[test]
fn webhook_replay_is_possible_until_application_is_marked_processed() {
    let payload = stripe_checkout_payload("evt_checkout_1", "cus_123", "sub_123", "pro");
    let now = 1_700_000_000;
    let header = sign_stripe_payload(b"whsec_test", now, &payload).unwrap();
    let first = ingest_webhook(
        BillingProviderKind::Stripe,
        b"whsec_test",
        &header,
        &payload,
        now,
    )
    .unwrap();
    let replay = ingest_webhook(
        BillingProviderKind::Stripe,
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
    let payload = serde_json::to_vec(&serde_json::json!({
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
        BillingProviderKind::Paddle,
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
        .start(StartSubscription {
            subscription_id: "local-sub".into(),
            account_id: "acct-1".into(),
            tenant_id: "org-1".into(),
            provider: BillingProviderKind::Stripe,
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
fn receipt_is_marked_only_after_subscription_and_entitlement_succeed() {
    let account = stripe_account();
    let event = checkout_event();
    let mut receipt = BillingWebhookReceipt::default();
    let mut subscription = Subscription::default();
    let mut entitlement = Entitlement::default();

    let mut broken = account.clone();
    broken.account_id.clear();
    assert!(apply_verified_webhook(
        &mut receipt,
        &broken,
        &mut subscription,
        None,
        &mut entitlement,
        &event,
        10,
    )
    .is_err());
    assert!(!receipt.is_processed());
    assert!(!subscription.is_created());

    assert_eq!(
        apply_verified_webhook(
            &mut receipt,
            &account,
            &mut subscription,
            None,
            &mut entitlement,
            &event,
            11,
        )
        .unwrap(),
        BillingApplyOutcome::Applied
    );
    assert!(receipt.is_processed());
    assert!(entitlement.is_active_at(10));
    assert_eq!(
        apply_verified_webhook(
            &mut receipt,
            &account,
            &mut subscription,
            None,
            &mut entitlement,
            &event,
            12,
        )
        .unwrap(),
        BillingApplyOutcome::AlreadyApplied
    );
}

#[test]
fn plan_switch_replay_revokes_the_previous_entitlement_then_grants_the_new_plan() {
    let mut account = BillingAccount::default();
    account
        .open(
            "acct-1",
            "org-1",
            SubjectKind::Org,
            "org-1",
            BillingProviderKind::Stripe,
            "billing@example.com",
        )
        .unwrap();
    let checkout = checkout_event();
    let mut receipt = BillingWebhookReceipt::default();
    let mut subscription = Subscription::default();
    let mut pro = Entitlement::default();
    apply_verified_webhook(
        &mut receipt,
        &account,
        &mut subscription,
        None,
        &mut pro,
        &checkout,
        10,
    )
    .unwrap();

    pro.revoke().unwrap();
    let mut update = checkout.clone();
    update.event_id = "evt_switch".into();
    update.kind = WebhookKind::SubscriptionUpdated;
    update.plan = Some("team".into());
    let mut switch_receipt = BillingWebhookReceipt::default();
    let mut team = Entitlement::default();
    apply_verified_webhook(
        &mut switch_receipt,
        &account,
        &mut subscription,
        Some(&mut pro),
        &mut team,
        &update,
        11,
    )
    .unwrap();
    apply_verified_webhook(
        &mut switch_receipt,
        &account,
        &mut subscription,
        Some(&mut pro),
        &mut team,
        &update,
        12,
    )
    .unwrap();
    assert!(!pro.is_active_at(11));
    assert_eq!(team.kind, "team");
    assert!(team.is_active_at(11));
}

#[test]
fn actor_authorization_is_tenant_scoped() {
    let billing = Actor::new("alice", "org-1", ["billing"]).unwrap();
    let reader = Actor::new("bob", "org-1", ["user"]).unwrap();
    let other = Actor::new("cara", "org-2", ["billing"]).unwrap();
    assert!(billing.can_manage_billing("org-1"));
    assert!(!reader.can_manage_billing("org-1"));
    assert!(reader.can_read_billing("org-1"));
    assert!(other.require_manage_billing("org-1").is_err());
    assert!(billing.require_tenant("org-2").is_err());
}

#[tokio::test]
async fn memory_provider_checkout_switch_and_cancel_are_replay_safe() {
    let provider = InMemoryBillingProvider::new(b"whsec_memory".to_vec());
    let service = CommerceService::new(provider.clone());
    let actor = Actor::new("alice", "org-1", ["billing", "user"]).unwrap();
    service
        .define_plan(&actor, "pro", "Pro", "price_pro", vec!["pro".into()])
        .await
        .unwrap();
    service
        .define_plan(&actor, "team", "Team", "price_team", vec!["team".into()])
        .await
        .unwrap();
    service
        .open_account(&actor, "acct-1", "billing@example.com")
        .await
        .unwrap();
    let checkout = service
        .checkout(
            &actor,
            "acct-1",
            "pro",
            "https://app.example/ok",
            "https://app.example/cancel",
        )
        .await
        .unwrap();
    assert_eq!(checkout.method, "POST");

    let mut account = BillingAccount::default();
    account
        .open(
            "acct-1",
            "org-1",
            SubjectKind::Org,
            "org-1",
            BillingProviderKind::Memory,
            "billing@example.com",
        )
        .unwrap();
    let (header, payload, event) = provider
        .complete_checkout(&account, "pro", 1_700_000_000, 50)
        .unwrap();
    let verified = provider
        .verify_webhook(&header, &payload, 1_700_000_000)
        .unwrap();
    assert_eq!(verified.event_id, event.event_id);
    service
        .ingest_webhook("acct-1", &header, &payload, 1_700_000_000)
        .await
        .unwrap();
    service
        .ingest_webhook("acct-1", &header, &payload, 1_700_000_000)
        .await
        .unwrap();
    assert!(service.has_entitlement(&actor, "pro", 10).await.unwrap());

    let subscription_id = event.subscription_id.clone().unwrap();
    let (header, payload, _) = provider
        .switch_plan(&subscription_id, "team", 1_700_000_010)
        .unwrap();
    service
        .ingest_webhook("acct-1", &header, &payload, 1_700_000_010)
        .await
        .unwrap();
    service
        .ingest_webhook("acct-1", &header, &payload, 1_700_000_010)
        .await
        .unwrap();
    assert!(!service.has_entitlement(&actor, "pro", 10).await.unwrap());
    assert!(service.has_entitlement(&actor, "team", 10).await.unwrap());

    let (header, payload, _) = provider
        .cancel_subscription(&subscription_id, 1_700_000_020)
        .unwrap();
    service
        .ingest_webhook("acct-1", &header, &payload, 1_700_000_020)
        .await
        .unwrap();
    assert!(!service.has_entitlement(&actor, "team", 10).await.unwrap());
}

#[tokio::test]
async fn two_tenants_cannot_read_or_mutate_each_others_billing() {
    let provider = InMemoryBillingProvider::new(b"whsec_memory".to_vec());
    let service = CommerceService::new(provider.clone());
    let org_a = Actor::new("alice", "org-a", ["billing", "user"]).unwrap();
    let org_b = Actor::new("bob", "org-b", ["billing", "user"]).unwrap();

    service
        .define_plan(&org_a, "pro", "Pro", "price_pro", vec!["pro".into()])
        .await
        .unwrap();
    service
        .open_account(&org_a, "acct-a", "a@example.com")
        .await
        .unwrap();
    service
        .define_plan(&org_b, "pro", "Pro", "price_pro", vec!["pro".into()])
        .await
        .unwrap();
    service
        .open_account(&org_b, "acct-b", "b@example.com")
        .await
        .unwrap();

    assert!(service
        .checkout(
            &org_b,
            "acct-a",
            "pro",
            "https://app.example/ok",
            "https://app.example/cancel",
        )
        .await
        .is_err());

    let mut account = BillingAccount::default();
    account
        .open(
            "acct-a",
            "org-a",
            SubjectKind::Org,
            "org-a",
            BillingProviderKind::Memory,
            "a@example.com",
        )
        .unwrap();
    let (header, payload, event) = provider
        .complete_checkout(&account, "pro", 1_700_000_000, 9_000)
        .unwrap();
    service
        .ingest_webhook("acct-a", &header, &payload, 1_700_000_000)
        .await
        .unwrap();
    // An authentic replay aimed at a different account must never link
    // the first tenant's customer to that second account.
    assert!(service
        .ingest_webhook("acct-b", &header, &payload, 1_700_000_000)
        .await
        .is_err());
    assert!(service
        .portal(&org_b, "acct-b", "https://app.example/")
        .await
        .is_err());
    let subscription_id = event.subscription_id.unwrap();
    assert!(service
        .subscription(&org_b, &subscription_id)
        .await
        .is_err());
    assert!(service.has_entitlement(&org_a, "pro", 10).await.unwrap());
    assert!(!service.has_entitlement(&org_b, "pro", 10).await.unwrap());
}

#[tokio::test]
async fn reader_cannot_define_plans_or_open_accounts() {
    let service = CommerceService::new(InMemoryBillingProvider::new(b"whsec_memory".to_vec()));
    let reader = Actor::new("bob", "org-1", ["user"]).unwrap();
    assert!(service
        .define_plan(&reader, "pro", "Pro", "price_pro", vec!["pro".into()])
        .await
        .is_err());
    assert!(service
        .open_account(&reader, "acct-1", "billing@example.com")
        .await
        .is_err());
}

#[test]
fn stripe_compatible_provider_builds_checkout() {
    let provider = StripeCompatibleProvider::new("sk_test", b"whsec_test".to_vec());
    let account = stripe_account();
    let request = provider
        .checkout_session(
            &account,
            &distributed_domain_commerce::CheckoutRequest {
                price_id: "price_pro".into(),
                success_url: "https://app.example/ok".into(),
                cancel_url: "https://app.example/cancel".into(),
            },
        )
        .unwrap();
    assert!(request.url.contains("stripe.com"));
}

#[test]
fn retired_plans_stay_defined() {
    let mut plan = Plan::default();
    plan.define("pro", "org-1", "Pro", "price_pro", vec!["pro".into()])
        .unwrap();
    plan.retire().unwrap();
    assert!(!plan.active);
}

#[test]
fn graphql_catalog_lists_commerce_tables() {
    let models = distributed_domain_commerce::read_models();
    let tables = models.table_names();
    assert!(tables.iter().any(|name| name == "commerce_plans"));
    assert!(tables.iter().any(|name| name == "commerce_subscriptions"));
    assert!(tables.iter().any(|name| name == "commerce_entitlements"));
}

#[tokio::test]
async fn status_only_events_preserve_the_existing_plan_and_expiry() {
    let service = CommerceService::new(InMemoryBillingProvider::new(b"memory".to_vec()));
    let actor = Actor::new("alice", "org-1", ["billing", "user"]).unwrap();
    service
        .open_account(&actor, "acct-1", "alice@example.com")
        .await
        .unwrap();
    let mut event = checkout_event();
    event.provider = BillingProviderKind::Memory;
    event.plan = None;
    assert!(service.apply_event("acct-1", &event, 1).await.is_err());
    assert!(service
        .portal(&actor, "acct-1", "https://app.example/")
        .await
        .is_err());
    event.plan = Some("pro".into());
    service.apply_event("acct-1", &event, 2).await.unwrap();

    event.event_id = "evt_failed".into();
    event.kind = WebhookKind::PaymentFailed;
    event.status = None;
    event.plan = None;
    event.current_period_end_ms = None;
    service.apply_event("acct-1", &event, 3).await.unwrap();
    let sub = service
        .subscription_for_actor(&actor)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sub.status, SubscriptionStatus::PastDue);
    assert_eq!(sub.plan, "pro");
    assert_eq!(sub.current_period_end_ms, Some(50));
    assert!(service.has_entitlement(&actor, "pro", 3).await.unwrap());
    assert!(!service.has_entitlement(&actor, "pro", 51).await.unwrap());
}
