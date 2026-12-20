//! Agenda command dispatch: now/schedule/every, pause/resume/cancel, RBAC.

use std::sync::Arc;
use std::time::Duration;

use distributed::command_dispatch::VerifiedPrincipal;
use distributed::microsvc::schedule::{ScheduleWorker, ScheduleWorkerConfig};
use distributed::microsvc::{Service, Session, ROLE_KEY, USER_ID_KEY};
use distributed::{AggregateBuilder, InMemoryRepository, Queueable};
use distributed_toolkit::agenda::{
    mount_agenda, parse_every, parse_when, Agenda, AgendaAllowlist, EverySpec, AGENDA_CANCEL,
    AGENDA_EVERY, AGENDA_NOW, AGENDA_PAUSE, AGENDA_RESUME, AGENDA_SCHEDULE,
};
use distributed_toolkit::time::{parse_rfc3339, Civil};
use serde_json::json;

fn user_session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "alice");
    session.set(ROLE_KEY, "user");
    session
}

fn guest_session() -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, "guest");
    session.set(ROLE_KEY, "guest");
    session
}

async fn service() -> (
    Arc<Service>,
    distributed::microsvc::schedule::ScheduleWorkerHandle,
) {
    let repo = InMemoryRepository::new();
    let (repo, worker) = ScheduleWorker::attach(
        repo,
        ScheduleWorkerConfig::default().with_poll_interval(Duration::from_millis(20)),
    );
    let allowlist = AgendaAllowlist::new().allow("mail.send", &["user"]);
    let routes = mount_agenda(
        distributed::microsvc::Routes::new().with_repo(repo.queued().aggregate::<Agenda>()),
        allowlist,
    );
    let service = Arc::new(Service::new().named("toolkit-agenda").routes(routes));
    let handle = worker.spawn(service.clone());
    (service, handle)
}

#[test]
fn human_readable_parser_covers_agenda_js_phrases() {
    let now = parse_rfc3339("2026-12-19T08:15:00Z").unwrap();
    assert_eq!(
        parse_when("in 5 minutes", now).unwrap(),
        now + Duration::from_secs(300)
    );
    assert_eq!(
        parse_when("in 20 minutes", now).unwrap(),
        now + Duration::from_secs(1200)
    );
    let noon = Civil::from_system_time(parse_when("tomorrow at noon", now).unwrap()).unwrap();
    assert_eq!((noon.day, noon.hour, noon.minute), (20, 12, 0));
    let evening = Civil::from_system_time(parse_when("tomorrow at 5pm", now).unwrap()).unwrap();
    assert_eq!((evening.day, evening.hour), (20, 17));
    match parse_every("15 minutes").unwrap() {
        EverySpec::Interval(d) => assert_eq!(d, Duration::from_secs(900)),
        EverySpec::Cron(_) => panic!("interval"),
    }
    match parse_every("0 * * * *").unwrap() {
        EverySpec::Cron(cron) => assert_eq!(cron.as_str(), "0 * * * *"),
        EverySpec::Interval(_) => panic!("cron"),
    }
}

#[tokio::test]
async fn agenda_now_schedule_every_pause_resume_cancel() {
    let (service, worker) = service().await;
    let principal = VerifiedPrincipal::internal("alice").unwrap();

    service
        .dispatch_causal(
            AGENDA_NOW,
            "0190a000-0000-7000-8000-000000000001",
            json!({
                "job_id": "now-1",
                "name": "now-1",
                "command": "mail.send",
                "payload": { "n": 1 },
                "metadata": {}
            }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();

    service
        .dispatch_causal(
            AGENDA_SCHEDULE,
            "0190a000-0000-7000-8000-000000000002",
            json!({
                "job_id": "later-1",
                "name": "later-1",
                "when": "in 20 minutes",
                "command": "mail.send",
                "payload": { "n": 2 },
                "max_runs": 1,
                "metadata": {}
            }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();

    service
        .dispatch_causal(
            AGENDA_EVERY,
            "0190a000-0000-7000-8000-000000000003",
            json!({
                "job_id": "digest",
                "name": "digest",
                "interval": "5 minutes",
                "command": "mail.send",
                "payload": { "n": 3 },
                "max_runs": null,
                "metadata": {}
            }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();

    // Idempotent singleton: the same job id updates the recurring definition.
    service
        .dispatch_causal(
            AGENDA_EVERY,
            "0190a000-0000-7000-8000-000000000004",
            json!({
                "job_id": "digest",
                "name": "digest",
                "interval": "1 hour",
                "command": "mail.send",
                "payload": { "n": 4 },
                "max_runs": null,
                "metadata": {}
            }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();

    service
        .dispatch_causal(
            AGENDA_PAUSE,
            "0190a000-0000-7000-8000-000000000005",
            json!({ "job_id": "digest" }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();
    service
        .dispatch_causal(
            AGENDA_RESUME,
            "0190a000-0000-7000-8000-000000000006",
            json!({ "job_id": "digest" }),
            user_session(),
            principal.clone(),
        )
        .await
        .unwrap();
    service
        .dispatch_causal(
            AGENDA_CANCEL,
            "0190a000-0000-7000-8000-000000000007",
            json!({ "job_id": "later-1" }),
            user_session(),
            principal,
        )
        .await
        .unwrap();

    worker.stop().await;
}

#[tokio::test]
async fn agenda_rbac_rejects_commands_off_the_allowlist() {
    let (service, worker) = service().await;
    let principal = VerifiedPrincipal::internal("alice").unwrap();
    let denied = service
        .dispatch_causal(
            AGENDA_SCHEDULE,
            "0190a000-0000-7000-8000-000000000011",
            json!({
                "job_id": "bad-1",
                "name": "bad-1",
                "when": "in 5 minutes",
                "command": "billing.charge",
                "payload": {},
                "max_runs": 1,
                "metadata": {}
            }),
            user_session(),
            principal.clone(),
        )
        .await;
    assert!(denied.is_err(), "unlisted command must be rejected");

    let guest = service
        .dispatch_causal(
            AGENDA_NOW,
            "0190a000-0000-7000-8000-000000000012",
            json!({
                "job_id": "bad-2",
                "name": "bad-2",
                "command": "mail.send",
                "payload": {},
                "metadata": {}
            }),
            guest_session(),
            principal,
        )
        .await;
    assert!(guest.is_err(), "guest role must be rejected");
    worker.stop().await;
}

async fn service_with(
    allowlist: AgendaAllowlist,
) -> (
    Arc<Service>,
    distributed::microsvc::schedule::ScheduleWorkerHandle,
) {
    let repo = InMemoryRepository::new();
    let (repo, worker) = ScheduleWorker::attach(
        repo,
        ScheduleWorkerConfig::default().with_poll_interval(Duration::from_millis(20)),
    );
    let routes = mount_agenda(
        distributed::microsvc::Routes::new().with_repo(repo.queued().aggregate::<Agenda>()),
        allowlist,
    );
    let service = Arc::new(Service::new().named("toolkit-agenda").routes(routes));
    let handle = worker.spawn(service.clone());
    (service, handle)
}

#[tokio::test]
async fn two_mounted_services_keep_independent_allowlists() {
    let (mail, mail_worker) =
        service_with(AgendaAllowlist::new().allow("mail.send", &["user"])).await;
    let (billing, billing_worker) =
        service_with(AgendaAllowlist::new().allow("billing.charge", &["user"])).await;
    let principal = VerifiedPrincipal::internal("alice").unwrap();

    mail.dispatch_causal(
        AGENDA_NOW,
        "0190a000-0000-7000-8000-000000000021",
        json!({
            "job_id": "mail-1",
            "name": "mail-1",
            "command": "mail.send",
            "payload": {},
            "metadata": {}
        }),
        user_session(),
        principal.clone(),
    )
    .await
    .unwrap();

    let mail_denied = mail
        .dispatch_causal(
            AGENDA_NOW,
            "0190a000-0000-7000-8000-000000000022",
            json!({
                "job_id": "mail-2",
                "name": "mail-2",
                "command": "billing.charge",
                "payload": {},
                "metadata": {}
            }),
            user_session(),
            principal.clone(),
        )
        .await;
    assert!(
        mail_denied.is_err(),
        "mail service must keep its own allowlist"
    );

    billing
        .dispatch_causal(
            AGENDA_NOW,
            "0190a000-0000-7000-8000-000000000023",
            json!({
                "job_id": "bill-1",
                "name": "bill-1",
                "command": "billing.charge",
                "payload": {},
                "metadata": {}
            }),
            user_session(),
            principal,
        )
        .await
        .unwrap();

    mail_worker.stop().await;
    billing_worker.stop().await;
}
