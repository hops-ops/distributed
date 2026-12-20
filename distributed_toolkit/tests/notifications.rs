//! Notification queue, outbox dispatch, preferences, and the development inbox.

use std::collections::BTreeMap;

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_toolkit::notifications::{
    dispatch, dispatch_outbox_message, Channel, DeliveryStatus, DevInbox, DevInboxTransport,
    Notification, NotificationPreference, NotificationTemplate, QueueNotification,
    DISPATCH_COMMAND,
};

fn welcome_vars() -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("name".into(), "Ada".into());
    vars
}

fn templates() -> Vec<NotificationTemplate> {
    vec![
        NotificationTemplate {
            key: "welcome".into(),
            channel: Channel::Email,
            subject: "Welcome {{name}}".into(),
            body: "Hello {{name}}".into(),
        },
        NotificationTemplate {
            key: "welcome".into(),
            channel: Channel::InApp,
            subject: "Welcome {{name}}".into(),
            body: "Hello {{name}}".into(),
        },
        NotificationTemplate {
            key: "welcome".into(),
            channel: Channel::Push,
            subject: "Welcome {{name}}".into(),
            body: "Hello {{name}}".into(),
        },
        NotificationTemplate {
            key: "welcome".into(),
            channel: Channel::Sms,
            subject: "".into(),
            body: "Hi {{name}}".into(),
        },
    ]
}

#[tokio::test]
async fn queued_notification_stages_outbox_and_lands_in_dev_inbox() {
    let repo = InMemoryRepository::new().aggregate::<Notification>();
    let mut notification = Notification::default();
    notification
        .queue(QueueNotification {
            notification_id: "n1".into(),
            principal_id: "alice".into(),
            category: "onboarding".into(),
            channel: Channel::Email,
            destination: "ada@example.com".into(),
            template_key: "welcome".into(),
            template_vars: welcome_vars(),
            queued_at_ms: 1,
        })
        .unwrap();
    let outbox = dispatch_outbox_message(&notification).unwrap();
    assert_eq!(outbox.event_type, DISPATCH_COMMAND);
    repo.publish_events()
        .commit(&mut notification)
        .await
        .unwrap();

    let inbox = DevInbox::new();
    let transport = DevInboxTransport::new(inbox.clone());
    let mut loaded = repo.get("n1").await.unwrap().unwrap();
    dispatch(&mut loaded, None, &templates(), &transport, 2).unwrap();
    repo.publish_events().commit(&mut loaded).await.unwrap();

    let stored = inbox.messages_for("alice").unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].message.subject, "Welcome Ada");
    assert_eq!(stored[0].message.body, "Hello Ada");
    let delivered = repo.get("n1").await.unwrap().unwrap();
    assert_eq!(delivered.provider_id.as_deref(), Some("dev-email-n1"));
    assert_eq!(delivered.status, DeliveryStatus::Delivered);
}

#[test]
fn preference_can_suppress_sms_and_in_app_can_be_read() {
    let mut preference = NotificationPreference::default();
    preference
        .set("alice", "onboarding", true, true, false, true)
        .unwrap();

    let inbox = DevInbox::new();
    let transport = DevInboxTransport::new(inbox.clone());

    let mut sms = Notification::default();
    sms.queue(QueueNotification {
        notification_id: "sms-1".into(),
        principal_id: "alice".into(),
        category: "onboarding".into(),
        channel: Channel::Sms,
        destination: "+15555550100".into(),
        template_key: "welcome".into(),
        template_vars: welcome_vars(),
        queued_at_ms: 1,
    })
    .unwrap();
    dispatch(&mut sms, Some(&preference), &templates(), &transport, 2).unwrap();
    assert_eq!(sms.status, DeliveryStatus::Failed);
    assert!(inbox.messages().unwrap().is_empty());

    let mut in_app = Notification::default();
    in_app
        .queue(QueueNotification {
            notification_id: "in-1".into(),
            principal_id: "alice".into(),
            category: "onboarding".into(),
            channel: Channel::InApp,
            destination: "alice".into(),
            template_key: "welcome".into(),
            template_vars: welcome_vars(),
            queued_at_ms: 1,
        })
        .unwrap();
    dispatch(&mut in_app, Some(&preference), &templates(), &transport, 3).unwrap();
    in_app.mark_read(4).unwrap();
    assert_eq!(in_app.status, DeliveryStatus::Read);
    assert_eq!(inbox.messages().unwrap().len(), 1);
}

#[tokio::test]
async fn dispatch_retry_after_send_does_not_deliver_twice() {
    let repo = InMemoryRepository::new().aggregate::<Notification>();
    let mut notification = Notification::default();
    notification
        .queue(QueueNotification {
            notification_id: "n-retry".into(),
            principal_id: "alice".into(),
            category: "onboarding".into(),
            channel: Channel::Email,
            destination: "ada@example.com".into(),
            template_key: "welcome".into(),
            template_vars: welcome_vars(),
            queued_at_ms: 1,
        })
        .unwrap();
    repo.publish_events()
        .commit(&mut notification)
        .await
        .unwrap();

    let inbox = DevInbox::new();
    let transport = DevInboxTransport::new(inbox.clone());
    let mut loaded = repo.get("n-retry").await.unwrap().unwrap();
    dispatch(&mut loaded, None, &templates(), &transport, 2).unwrap();
    // Simulate a crash after provider acceptance and before the event commit.
    let mut retry = repo.get("n-retry").await.unwrap().unwrap();
    dispatch(&mut retry, None, &templates(), &transport, 3).unwrap();
    repo.publish_events().commit(&mut retry).await.unwrap();

    assert_eq!(inbox.messages().unwrap().len(), 1);
    let stored = repo.get("n-retry").await.unwrap().unwrap();
    assert_eq!(stored.status, DeliveryStatus::Delivered);
    assert_eq!(stored.provider_id.as_deref(), Some("dev-email-n-retry"));
}

#[tokio::test]
async fn mounted_dispatch_command_commits_the_provider_receipt() {
    use std::sync::Arc;

    use distributed::microsvc::Service;
    use distributed_toolkit::notifications::mount_notification_dispatch;

    let store = InMemoryRepository::new();
    let repo = store.clone().aggregate::<Notification>();
    let mut notification = Notification::default();
    notification
        .queue(QueueNotification {
            notification_id: "n-cmd".into(),
            principal_id: "alice".into(),
            category: "onboarding".into(),
            channel: Channel::Email,
            destination: "ada@example.com".into(),
            template_key: "welcome".into(),
            template_vars: welcome_vars(),
            queued_at_ms: 1,
        })
        .unwrap();
    repo.publish_events()
        .commit(&mut notification)
        .await
        .unwrap();

    let inbox = DevInbox::new();
    let transport = Arc::new(DevInboxTransport::new(inbox.clone()));
    let routes = mount_notification_dispatch(
        distributed::microsvc::Routes::new().with_repo(store.aggregate::<Notification>()),
        templates(),
        transport,
    );
    let service = Service::new().named("toolkit-notifications").routes(routes);
    for id in ["n-cmd:dispatch", "n-cmd:dispatch-retry"] {
        let mut transport_message = distributed::bus::Message::new(
            DISPATCH_COMMAND,
            distributed::bus::MessageKind::Command,
            serde_json::to_vec(&serde_json::json!({ "notification_id": "n-cmd" })).unwrap(),
        );
        transport_message.id = Some(id.into());
        service.dispatch_message(&transport_message).await.unwrap();
    }

    assert_eq!(inbox.messages().unwrap().len(), 1);
    let stored = repo.get("n-cmd").await.unwrap().unwrap();
    assert_eq!(stored.provider_id.as_deref(), Some("dev-email-n-cmd"));
}

#[tokio::test]
async fn two_notification_mounts_keep_their_own_transport() {
    use std::sync::Arc;

    use distributed::microsvc::Service;
    use distributed_toolkit::notifications::mount_notification_dispatch;

    async fn queue(
        repo: &distributed::AggregateRepository<InMemoryRepository, Notification>,
        id: &str,
    ) {
        let mut notification = Notification::default();
        notification
            .queue(QueueNotification {
                notification_id: id.into(),
                principal_id: "alice".into(),
                category: "onboarding".into(),
                channel: Channel::Email,
                destination: "ada@example.com".into(),
                template_key: "welcome".into(),
                template_vars: welcome_vars(),
                queued_at_ms: 1,
            })
            .unwrap();
        repo.publish_events()
            .commit(&mut notification)
            .await
            .unwrap();
    }

    let first_store = InMemoryRepository::new();
    let second_store = InMemoryRepository::new();
    queue(&first_store.clone().aggregate::<Notification>(), "n-a").await;
    queue(&second_store.clone().aggregate::<Notification>(), "n-b").await;

    let first_inbox = DevInbox::new();
    let second_inbox = DevInbox::new();
    let first = Service::new()
        .named("notify-a")
        .routes(mount_notification_dispatch(
            distributed::microsvc::Routes::new().with_repo(first_store.aggregate::<Notification>()),
            templates(),
            Arc::new(DevInboxTransport::new(first_inbox.clone())),
        ));
    let second = Service::new()
        .named("notify-b")
        .routes(mount_notification_dispatch(
            distributed::microsvc::Routes::new()
                .with_repo(second_store.aggregate::<Notification>()),
            templates(),
            Arc::new(DevInboxTransport::new(second_inbox.clone())),
        ));

    for (service, id) in [(&first, "n-a"), (&second, "n-b")] {
        let mut message = distributed::bus::Message::new(
            DISPATCH_COMMAND,
            distributed::bus::MessageKind::Command,
            serde_json::to_vec(&serde_json::json!({ "notification_id": id })).unwrap(),
        );
        message.id = Some(format!("{id}:dispatch"));
        service.dispatch_message(&message).await.unwrap();
    }

    assert_eq!(first_inbox.messages().unwrap().len(), 1);
    assert_eq!(second_inbox.messages().unwrap().len(), 1);
}
