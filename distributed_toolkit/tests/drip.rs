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

fn user_session(user_id: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, user_id);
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
        std::sync::Arc::new(|actor: &str, contact_id: &str| actor == "alice" && contact_id == "c1"),
        std::sync::Arc::new(|actor: &str, campaign_id: &str| {
            actor == "alice" && campaign_id == "camp-1"
        }),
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
            user_session("alice"),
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
            user_session("alice"),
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
async fn another_user_cannot_enroll_or_cancel_a_consented_contact() {
    let (service, worker, repo) = service().await;
    let bob = VerifiedPrincipal::internal("bob").unwrap();
    let enroll = service
        .dispatch_causal(
            DRIP_ENROLL,
            "0190a000-0000-7000-8000-000000000201",
            json!({
                "saga_id": "enr-bob",
                "campaign_id": "camp-1",
                "contact_id": "c1",
                "conversion_goal": "toolkit.contact.converted",
                "steps": [
                    {"delay_ms": 0, "channel": "email", "template": "welcome"}
                ]
            }),
            user_session("bob"),
            bob.clone(),
        )
        .await;
    assert!(enroll.is_err());
    assert!(repo
        .clone()
        .aggregate::<DripCampaignSaga>()
        .get("enr-bob")
        .await
        .unwrap()
        .is_none());

    let alice = VerifiedPrincipal::internal("alice").unwrap();
    service
        .dispatch_causal(
            DRIP_ENROLL,
            "0190a000-0000-7000-8000-000000000202",
            json!({
                "saga_id": "enr-alice",
                "campaign_id": "camp-1",
                "contact_id": "c1",
                "conversion_goal": "toolkit.contact.converted",
                "steps": [
                    {"delay_ms": 60000, "channel": "email", "template": "welcome"}
                ]
            }),
            user_session("alice"),
            alice,
        )
        .await
        .unwrap();

    let cancel = service
        .dispatch_causal(
            DRIP_CANCEL,
            "0190a000-0000-7000-8000-000000000203",
            json!({
                "saga_id": "enr-alice",
                "reason": "opt_out",
                "goal_event": null
            }),
            user_session("bob"),
            bob,
        )
        .await;
    assert!(cancel.is_err());
    let loaded = repo
        .aggregate::<DripCampaignSaga>()
        .get("enr-alice")
        .await
        .unwrap()
        .unwrap();
    assert!(loaded.is_active());
    let _ = worker;
}

#[tokio::test]
async fn nonmatching_conversion_leaves_the_next_scheduled_send() {
    let (service, worker, repo) = service().await;
    let principal = VerifiedPrincipal::internal("alice").unwrap();
    service
        .dispatch_causal(
            DRIP_ENROLL,
            "0190a000-0000-7000-8000-000000000301",
            json!({
                "saga_id": "enr-goal",
                "campaign_id": "camp-1",
                "contact_id": "c1",
                "conversion_goal": "toolkit.contact.converted",
                "steps": [
                    {"delay_ms": 0, "channel": "email", "template": "welcome"},
                    {"delay_ms": 120, "channel": "email", "template": "day-2"}
                ]
            }),
            user_session("alice"),
            principal.clone(),
        )
        .await
        .unwrap();

    let mut advanced = false;
    for _ in 0..50 {
        let loaded = repo
            .clone()
            .aggregate::<DripCampaignSaga>()
            .get("enr-goal")
            .await
            .unwrap()
            .unwrap();
        if loaded.next_step == 1 {
            advanced = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(advanced, "first scheduled step should fire");

    service
        .dispatch_causal(
            DRIP_CANCEL,
            "0190a000-0000-7000-8000-000000000302",
            json!({
                "saga_id": "enr-goal",
                "reason": "conversion",
                "goal_event": "unrelated.event"
            }),
            user_session("alice"),
            principal,
        )
        .await
        .unwrap();

    let after = repo
        .clone()
        .aggregate::<DripCampaignSaga>()
        .get("enr-goal")
        .await
        .unwrap()
        .unwrap();
    assert!(after.is_active());
    assert!(after.next_run_ms.is_some());

    let mut sent = false;
    for _ in 0..50 {
        let loaded = repo
            .clone()
            .aggregate::<DripCampaignSaga>()
            .get("enr-goal")
            .await
            .unwrap()
            .unwrap();
        if loaded.next_step >= 2 {
            sent = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(sent, "nonmatching conversion must not cancel the next send");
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
