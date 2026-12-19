//! Projection lowering from toolkit domain events.

use distributed::projection::MutationKind;
use distributed::table::RowValue;
use distributed_toolkit::agenda::Agenda;
use distributed_toolkit::projections::AGENDA_JOBS;
#[test]
fn agenda_define_projects_status_spec_and_next_run() {
    let mut job = Agenda::default();
    let now = distributed_toolkit::time::parse_rfc3339("2026-12-19T12:00:00Z").unwrap();
    job.define(
        "digest",
        "digest",
        "mail.send",
        "{}",
        distributed_toolkit::agenda::ScheduleSpec::every(300_000),
        now,
        None,
        "{\"team\":\"ops\"}",
        true,
    )
    .unwrap();
    let occurrence = job.entity.pending_domain_events().last().unwrap();
    let lowered = AGENDA_JOBS
        .server_executor()
        .unwrap()
        .plan(occurrence)
        .unwrap();
    let [(resolved, record)] = lowered.records().collect::<Vec<_>>()[..] else {
        panic!("expected one record");
    };
    assert_eq!(resolved.kind(), MutationKind::Upsert);
    assert_eq!(
        record.values().get("status"),
        Some(&RowValue::String("scheduled".into()))
    );
    assert_eq!(
        record.values().get("target_command"),
        Some(&RowValue::String("mail.send".into()))
    );
}

#[test]
fn notification_queue_projects_status_and_channel() {
    use distributed_toolkit::notifications::{Channel, Notification, QueueNotification};
    use distributed_toolkit::projections::NOTIFICATIONS;
    use std::collections::BTreeMap;

    let mut notification = Notification::default();
    notification
        .queue(QueueNotification {
            notification_id: "n1".into(),
            principal_id: "alice".into(),
            category: "billing".into(),
            channel: Channel::Email,
            destination: "ada@example.com".into(),
            template_key: "invoice.paid".into(),
            template_vars: BTreeMap::new(),
            queued_at_ms: 1,
        })
        .unwrap();
    let occurrence = notification.entity.pending_domain_events().last().unwrap();
    let lowered = NOTIFICATIONS
        .server_executor()
        .unwrap()
        .plan(occurrence)
        .unwrap();
    let [(resolved, record)] = lowered.records().collect::<Vec<_>>()[..] else {
        panic!("expected one record");
    };
    assert_eq!(resolved.kind(), MutationKind::Upsert);
    assert_eq!(
        record.values().get("status"),
        Some(&RowValue::String("queued".into()))
    );
    assert_eq!(
        record.values().get("channel"),
        Some(&RowValue::String("email".into()))
    );
}
