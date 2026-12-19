//! Toolkit aggregate lifecycle: flags, webhooks, moderation.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_toolkit::{FeatureFlag, ModerationReview, WebhookEndpoint};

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
}
