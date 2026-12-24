//! Toolkit aggregate lifecycle: flags, webhooks, moderation, notifications, billing.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_identity::entitlements::EntitlementSubjectKind;
use distributed_toolkit::billing::BillingProvider;
use distributed_toolkit::notifications::{Channel, QueueNotification};
use distributed_toolkit::{
    BillingAccount, FeatureFlag, ModerationReview, Notification, Subscription, WebhookEndpoint,
};
use std::collections::BTreeMap;

#[tokio::test]
async fn feature_flag_webhook_and_review_round_trip() {
    let flags = InMemoryRepository::new().aggregate::<FeatureFlag>();
    let mut flag = FeatureFlag::default();
    flag.create("beta").unwrap();
    flag.set_enabled(true).unwrap();
    flag.set_rollout(10_000, vec![]).unwrap();
    flags.publish_events().commit(&mut flag).await.unwrap();
    assert!(flags
        .get("beta")
        .await
        .unwrap()
        .unwrap()
        .is_enabled_for("anyone"));

    let hooks = InMemoryRepository::new().aggregate::<WebhookEndpoint>();
    let mut hook = WebhookEndpoint::default();
    hook.register(
        "wh-1",
        "user-1",
        "https://hooks.example/x",
        vec!["*".into()],
        "secret/wh-1",
    )
    .unwrap();
    hooks.publish_events().commit(&mut hook).await.unwrap();

    let reviews = InMemoryRepository::new().aggregate::<ModerationReview>();
    let mut review = ModerationReview::default();
    review.open("r1", "user", "user-1", "alice", 1).unwrap();
    review.approve("mod", &["moderator"], "ok", 2).unwrap();
    reviews.publish_events().commit(&mut review).await.unwrap();
    assert_eq!(reviews.get("r1").await.unwrap().unwrap().audit.len(), 2);

    let notifications = InMemoryRepository::new().aggregate::<Notification>();
    let mut notification = Notification::default();
    notification
        .queue(QueueNotification {
            notification_id: "n1".into(),
            principal_id: "user-1".into(),
            category: "billing".into(),
            channel: Channel::InApp,
            destination: "user-1".into(),
            template_key: "invoice.paid".into(),
            template_vars: BTreeMap::new(),
            queued_at_ms: 1,
        })
        .unwrap();
    notifications
        .publish_events()
        .commit(&mut notification)
        .await
        .unwrap();

    let accounts = InMemoryRepository::new().aggregate::<BillingAccount>();
    let mut account = BillingAccount::default();
    account
        .open(
            "acct-1",
            EntitlementSubjectKind::User,
            "user-1",
            BillingProvider::Stripe,
            "user@example.com",
        )
        .unwrap();
    accounts
        .publish_events()
        .commit(&mut account)
        .await
        .unwrap();

    let subscriptions = InMemoryRepository::new().aggregate::<Subscription>();
    let mut subscription = Subscription::default();
    subscription
        .start(distributed_toolkit::billing::StartSubscription {
            subscription_id: "sub-1".into(),
            account_id: "acct-1".into(),
            provider: BillingProvider::Stripe,
            provider_subscription_id: "sub_123".into(),
            plan: "pro".into(),
            status: distributed_toolkit::billing::SubscriptionStatus::Active,
            current_period_end_ms: None,
        })
        .unwrap();
    subscriptions
        .publish_events()
        .commit(&mut subscription)
        .await
        .unwrap();
}
