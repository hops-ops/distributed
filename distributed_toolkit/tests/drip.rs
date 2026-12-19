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
                "marketing_allowed": true,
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

#[allow(dead_code)]
fn _step_shape() -> DripStep {
    DripStep {
        delay_ms: 0,
        channel: "email".into(),
        template: "welcome".into(),
    }
}
