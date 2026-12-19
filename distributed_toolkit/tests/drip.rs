//! Drip command adapter: enroll stages a schedule, cancel fences remaining work.

use std::sync::Arc;
use std::time::Duration;

use distributed::command_dispatch::VerifiedPrincipal;
use distributed::microsvc::schedule::{ScheduleWorker, ScheduleWorkerConfig};
use distributed::microsvc::{Service, Session, ROLE_KEY, USER_ID_KEY};
use distributed::{AggregateBuilder, InMemoryRepository, Queueable};
use distributed_toolkit::nurture::{
    mount_drip, DripCampaignSaga, DripStep, DRIP_CANCEL, DRIP_ENROLL,
};
use serde_json::json;

fn user_session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "alice");
    session.set(ROLE_KEY, "user");
    session
}

async fn service() -> (
    Arc<Service>,
    distributed::microsvc::schedule::ScheduleWorkerHandle,
    InMemoryRepository,
) {
    let repo = InMemoryRepository::new();
    let (repo, worker) = ScheduleWorker::attach(
        repo,
        ScheduleWorkerConfig::default().with_poll_interval(Duration::from_millis(20)),
    );
    let routes = mount_drip(
        distributed::microsvc::Routes::new()
            .with_repo(repo.clone().queued().aggregate::<DripCampaignSaga>()),
        std::sync::Arc::new(|contact_id: &str| contact_id == "c1"),
    );
    let service = Arc::new(Service::new().named("toolkit-drip").routes(routes));
    let handle = worker.spawn(service.clone());
    (service, handle, repo)
}

#[tokio::test]
async fn enroll_and_opt_out_cancel_commit_with_the_enrollment() {
    let (service, worker, repo) = service().await;
    let principal = VerifiedPrincipal::internal("alice").unwrap();
    service
        .dispatch_causal(
            DRIP_ENROLL,
            "0190a000-0000-7000-8000-000000000101",
            json!({
                "saga_id": "enr-1",
                "campaign_id": "camp-1",
                "contact_id": "c1",
                "conversion_goal": "toolkit.contact.converted",
                "steps": [
                    {"delay_ms": 0, "channel": "email", "template": "welcome"},
                    {"delay_ms": 86400000, "channel": "email", "template": "day-2"}
                ]
            }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();

    let loaded = repo
        .clone()
        .aggregate::<DripCampaignSaga>()
        .get("enr-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.next_step, 0);
    assert!(loaded.next_run_ms.is_some());

    // Reload after the enroll commit: the enrollment survived the boundary.
    let restarted = repo
        .clone()
        .aggregate::<DripCampaignSaga>()
        .get("enr-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(restarted.saga_id, "enr-1");

    service
        .dispatch_causal(
            DRIP_CANCEL,
            "0190a000-0000-7000-8000-000000000102",
            json!({
                "saga_id": "enr-1",
                "reason": "opt_out",
                "goal_event": null
            }),
            user_session(),
            principal,
        )
        .await
        .unwrap();
    let cancelled = repo
        .clone()
        .aggregate::<DripCampaignSaga>()
        .get("enr-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(cancelled.cancel_reason.as_deref(), Some("opt_out"));
    assert!(cancelled.next_run_ms.is_none());
    let _ = worker;
}

#[tokio::test]
async fn drip_notify_transport_writes_a_durable_notification() {
    use std::sync::Arc;

    use distributed::microsvc::Service;
    use distributed_toolkit::notifications::{
        Channel, DeliveryStatus, DevInbox, DevInboxTransport, Notification, NotificationTemplate,
    };
    use distributed_toolkit::nurture::DRIP_NOTIFY_COMMAND;
    use distributed_toolkit::nurture::{mount_drip_notifications, NotificationIntent};

    let store = InMemoryRepository::new();
    let inbox = DevInbox::new();
    let routes = mount_drip_notifications(
        distributed::microsvc::Routes::new().with_repo(store.clone().aggregate::<Notification>()),
        vec![NotificationTemplate {
            key: "welcome".into(),
            channel: Channel::Email,
            subject: "Welcome".into(),
            body: "Hello".into(),
        }],
        Arc::new(DevInboxTransport::new(inbox.clone())),
        Arc::new(|contact_id: &str| contact_id == "c1"),
        Arc::new(|contact_id: &str| Some(format!("{contact_id}@example.com"))),
    );
    let service = Service::new().named("toolkit-drip-notify").routes(routes);
    let intent = NotificationIntent {
        campaign_id: "camp-1".into(),
        contact_id: "c1".into(),
        step_index: 0,
        channel: "email".into(),
        template: "welcome".into(),
    };
    let mut message = distributed::bus::Message::new(
        DRIP_NOTIFY_COMMAND,
        distributed::bus::MessageKind::Command,
        serde_json::to_vec(&intent).unwrap(),
    );
    message.id = Some("enr-1:step:0:nurture.notify".into());
    service.dispatch_message(&message).await.unwrap();
    service.dispatch_message(&message).await.unwrap();

    assert_eq!(inbox.messages().unwrap().len(), 1);
    let stored = store
        .aggregate::<Notification>()
        .get("drip:camp-1:c1:0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.status, DeliveryStatus::Delivered);
}

#[allow(dead_code)]
fn _step_shape() -> DripStep {
    DripStep {
        delay_ms: 0,
        channel: "email".into(),
        template: "welcome".into(),
    }
}
