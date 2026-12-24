//! Review scenarios for identity and toolkit features exercised from the
//! e2e-ui suite. These use the same crates the playground mounts. SSR pages
//! and live GraphQL subscriptions are not driven here.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use distributed::command_dispatch::VerifiedPrincipal;
use distributed::microsvc::schedule::{ScheduleWorker, ScheduleWorkerConfig};
use distributed::microsvc::{Service, Session, ROLE_KEY, USER_ID_KEY};
use distributed::{AggregateBuilder, InMemoryRepository, Queueable};
use distributed_identity::entitlements::{Entitlement, EntitlementSubjectKind};
use distributed_identity::{
    account_id_for_game_ticket, ApiKey, ApiKeyIssue, ApiKeyPrincipalKind, Organization,
};
use distributed_toolkit::billing::{
    apply_verified_webhook, BillingAccount, BillingProvider, BillingWebhookEvent,
    BillingWebhookReceipt, Subscription, SubscriptionStatus, WebhookKind,
};
use distributed_toolkit::community::{
    Board, BoardVisibility, CommunityActor, CreateBoard, CreatePost, Post, PostingPermission,
};
use distributed_toolkit::courses::{
    lesson_content_ref, Certificate, Course, CourseModule, CreateCourse, Enrollment, Lesson,
    LessonKind, LessonProgress, UnlockContext,
};
use distributed_toolkit::notifications::{
    dispatch, Channel, DeliveryStatus, DevInbox, DevInboxTransport, Notification,
    NotificationTemplate, QueueNotification,
};
use distributed_toolkit::nurture::{
    mount_drip, mount_drip_notifications, Contact, DripCampaignSaga, LifecycleStage,
    NotificationIntent, DRIP_CANCEL, DRIP_ENROLL, DRIP_NOTIFY_COMMAND,
};
use distributed_toolkit::search::{
    InMemorySearchIndex, IndexOp, SearchDocument, SearchIndex, SearchProjector, SearchQuery,
};
use distributed_toolkit::ModerationReview;
use serde_json::json;

fn session(user: &str) -> Session {
    let mut session = Session::new();
    session.set(USER_ID_KEY, user);
    session.set(ROLE_KEY, "user");
    session
}

#[tokio::test]
async fn campaign_rejects_other_users_and_fences_later_sends() {
    let repo = InMemoryRepository::new();
    let (repo, worker) = ScheduleWorker::attach(
        repo,
        ScheduleWorkerConfig::default().with_poll_interval(Duration::from_millis(20)),
    );
    let routes = mount_drip(
        distributed::microsvc::Routes::new()
            .with_repo(repo.clone().queued().aggregate::<DripCampaignSaga>()),
        Arc::new(|contact_id: &str| contact_id == "c1"),
        Arc::new(|actor: &str, contact_id: &str| actor == "alice" && contact_id == "c1"),
        Arc::new(|actor: &str, campaign_id: &str| actor == "alice" && campaign_id == "camp-1"),
    );
    let service = Arc::new(Service::new().named("e2e-drip").routes(routes));
    let handle = worker.spawn(service.clone());

    let bob = VerifiedPrincipal::internal("bob").unwrap();
    let denied = service
        .dispatch_causal(
            DRIP_ENROLL,
            "0190a000-0000-7000-8000-000000000401",
            json!({
                "saga_id": "enr-bob",
                "campaign_id": "camp-1",
                "contact_id": "c1",
                "conversion_goal": "toolkit.contact.converted",
                "steps": [{"delay_ms": 0, "channel": "email", "template": "welcome"}]
            }),
            session("bob"),
            bob.clone(),
        )
        .await;
    assert!(denied.is_err(), "bob must not enroll alice's contact");

    let alice = VerifiedPrincipal::internal("alice").unwrap();
    service
        .dispatch_causal(
            DRIP_ENROLL,
            "0190a000-0000-7000-8000-000000000402",
            json!({
                "saga_id": "enr-1",
                "campaign_id": "camp-1",
                "contact_id": "c1",
                "conversion_goal": "toolkit.contact.converted",
                "steps": [
                    {"delay_ms": 0, "channel": "email", "template": "welcome"},
                    {"delay_ms": 150, "channel": "email", "template": "day-2"}
                ]
            }),
            session("alice"),
            alice.clone(),
        )
        .await
        .unwrap();

    let cancel_denied = service
        .dispatch_causal(
            DRIP_CANCEL,
            "0190a000-0000-7000-8000-000000000403",
            json!({"saga_id": "enr-1", "reason": "opt_out", "goal_event": null}),
            session("bob"),
            bob,
        )
        .await;
    assert!(
        cancel_denied.is_err(),
        "bob must not cancel alice's campaign"
    );

    service
        .dispatch_causal(
            DRIP_CANCEL,
            "0190a000-0000-7000-8000-000000000404",
            json!({
                "saga_id": "enr-1",
                "reason": "conversion",
                "goal_event": "unrelated.event"
            }),
            session("alice"),
            alice.clone(),
        )
        .await
        .unwrap();

    let mut second_ran = false;
    for _ in 0..60 {
        let loaded = repo
            .clone()
            .aggregate::<DripCampaignSaga>()
            .get("enr-1")
            .await
            .unwrap()
            .unwrap();
        if loaded.next_step >= 2 {
            second_ran = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        second_ran,
        "nonmatching goal must leave the next step armed"
    );
    let after_second = repo
        .clone()
        .aggregate::<DripCampaignSaga>()
        .get("enr-1")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_second.next_step, 2);

    service
        .dispatch_causal(
            DRIP_CANCEL,
            "0190a000-0000-7000-8000-000000000405",
            json!({"saga_id": "enr-1", "reason": "opt_out", "goal_event": null}),
            session("alice"),
            alice,
        )
        .await
        .unwrap();

    let inbox = DevInbox::new();
    let notify = Service::new()
        .named("e2e-drip-notify")
        .routes(mount_drip_notifications(
            distributed::microsvc::Routes::new()
                .with_repo(InMemoryRepository::new().aggregate::<Notification>()),
            vec![NotificationTemplate {
                key: "day-2".into(),
                channel: Channel::Email,
                subject: "Day 2".into(),
                body: "Hello".into(),
            }],
            Arc::new(DevInboxTransport::new(inbox.clone())),
            Arc::new(|_: &str| false),
            Arc::new(|contact_id: &str| Some(format!("{contact_id}@example.com"))),
        ));
    let intent = NotificationIntent {
        campaign_id: "camp-1".into(),
        contact_id: "c1".into(),
        step_index: 1,
        channel: "email".into(),
        template: "day-2".into(),
    };
    let mut message = distributed::bus::Message::new(
        DRIP_NOTIFY_COMMAND,
        distributed::bus::MessageKind::Command,
        serde_json::to_vec(&intent).unwrap(),
    );
    message.id = Some("enr-1:step:1:nurture.notify".into());
    let _ = notify.dispatch_message(&message).await;
    assert!(
        inbox.messages().unwrap().is_empty(),
        "opt-out must fence a redelivered dispatch"
    );
    let _ = handle;
}

#[test]
fn two_orgs_revoke_grant_and_keep_api_key_and_schedule_independent() {
    let mut org_a = Organization::default();
    org_a.create("org-a", "Alpha", "alice").unwrap();
    let mut org_b = Organization::default();
    org_b.create("org-b", "Beta", "bob").unwrap();
    assert!(org_a.role_of("bob").is_none());
    assert!(org_b.role_of("alice").is_none());

    let mut grant = Entitlement::default();
    grant
        .grant(
            "grant-a",
            EntitlementSubjectKind::Org,
            "org-a",
            "pro",
            None,
            None,
        )
        .unwrap();
    assert!(grant.is_active_at(10));
    grant.revoke().unwrap();
    assert!(!grant.is_active_at(10));

    let mut key = ApiKey::default();
    key.issue(ApiKeyIssue {
        key_id: "key-a".into(),
        principal_kind: ApiKeyPrincipalKind::User,
        principal_id: "alice".into(),
        prefix: "dk".into(),
        secret: "secret-a".into(),
        scopes: vec!["read".into()],
        expires_at_ms: None,
    })
    .unwrap();
    assert!(key.verify("secret-a", 10));
    key.revoke("alice").unwrap();
    assert!(!key.verify("secret-a", 10));

    let mut job = distributed_toolkit::agenda::Agenda::default();
    let now = distributed_toolkit::time::parse_rfc3339("2026-12-19T12:00:00Z").unwrap();
    job.define(
        "digest",
        "digest",
        "mail.send",
        "{}",
        distributed_toolkit::agenda::ScheduleSpec::every(300_000),
        now,
        None,
        "{}",
        true,
    )
    .unwrap();
    job.cancel().unwrap();
    assert_eq!(
        job.status,
        distributed_toolkit::agenda::AgendaStatus::Cancelled
    );
}

#[test]
fn provider_restart_replays_plan_switch_notification_and_search() {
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
    let checkout = BillingWebhookEvent {
        provider: BillingProvider::Stripe,
        event_id: "evt_checkout".into(),
        kind: WebhookKind::CheckoutCompleted,
        customer_id: Some("cus_1".into()),
        subscription_id: Some("sub_1".into()),
        plan: Some("pro".into()),
        status: Some(SubscriptionStatus::Active),
        current_period_end_ms: Some(50),
        cancel_at_period_end: false,
    };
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

    // Stop after revoking the old grant and before granting the new plan.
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

    let inbox = DevInbox::new();
    let transport = DevInboxTransport::new(inbox.clone());
    let mut notification = Notification::default();
    notification
        .queue(QueueNotification {
            notification_id: "n-1".into(),
            principal_id: "alice".into(),
            category: "billing".into(),
            channel: Channel::Email,
            destination: "alice@example.com".into(),
            template_key: "receipt".into(),
            template_vars: BTreeMap::new(),
            queued_at_ms: 1,
        })
        .unwrap();
    let templates = [NotificationTemplate {
        key: "receipt".into(),
        channel: Channel::Email,
        subject: "Receipt".into(),
        body: "Thanks".into(),
    }];
    dispatch(&mut notification, None, &templates, &transport, 2).unwrap();
    dispatch(&mut notification, None, &templates, &transport, 3).unwrap();
    assert_eq!(inbox.messages().unwrap().len(), 1);
    assert_eq!(notification.status, DeliveryStatus::Delivered);

    let mut projector = SearchProjector::new(InMemorySearchIndex::new());
    projector
        .apply(
            "occ-1",
            IndexOp::Upsert(SearchDocument {
                index: "docs".into(),
                id: "1".into(),
                text: "current".into(),
                fields: BTreeMap::new(),
                version: 1,
            }),
        )
        .unwrap();
    projector
        .apply(
            "occ-2",
            IndexOp::Delete {
                index: "docs".into(),
                id: "1".into(),
                version: 2,
            },
        )
        .unwrap();
    assert!(!projector
        .apply(
            "occ-late",
            IndexOp::Upsert(SearchDocument {
                index: "docs".into(),
                id: "1".into(),
                text: "stale".into(),
                fields: BTreeMap::new(),
                version: 1,
            }),
        )
        .unwrap());
    assert_eq!(
        projector
            .index()
            .query(&SearchQuery::new("docs", "stale"))
            .unwrap()
            .total,
        0
    );
}

#[test]
fn community_and_learning_across_two_orgs() {
    let alice = CommunityActor::member("alice");
    let mut board = Board::default();
    board
        .create(
            CreateBoard {
                board_id: "board-a".into(),
                org_id: "org-a".into(),
                name: "Alpha".into(),
                visibility: BoardVisibility::Public,
                posting: PostingPermission::Members,
                entitlement_key: None,
            },
            &CommunityActor {
                principal_id: "alice".into(),
                is_org_member: true,
                is_moderator: true,
                is_admin: true,
                entitlement_keys: vec![],
            },
        )
        .unwrap();
    let mut post = Post::default();
    post.create(
        CreatePost {
            post_id: "post-a".into(),
            title: "Hello".into(),
            body: "First".into(),
            at_ms: 1,
        },
        &board,
        &alice,
    )
    .unwrap();
    post.edit(&alice, "Hello", "Edited", 2).unwrap();
    let mut review = ModerationReview::default();
    review
        .open("rev-1", "community.post", "post-a", "alice", 1)
        .unwrap();
    review.approve("mod", &["moderator"], "ok", 2).unwrap();
    assert_eq!(
        review.status,
        distributed_toolkit::moderation::ReviewStatus::Approved
    );

    let mut other = Board::default();
    other
        .create(
            CreateBoard {
                board_id: "board-b".into(),
                org_id: "org-b".into(),
                name: "Beta".into(),
                visibility: BoardVisibility::MembersOnly,
                posting: PostingPermission::Members,
                entitlement_key: None,
            },
            &CommunityActor {
                principal_id: "bob".into(),
                is_org_member: true,
                is_moderator: true,
                is_admin: true,
                entitlement_keys: vec![],
            },
        )
        .unwrap();
    let mut cross = Post::default();
    assert!(cross
        .create(
            CreatePost {
                post_id: "post-b".into(),
                title: "Nope".into(),
                body: "Cross tenant".into(),
                at_ms: 3,
            },
            &other,
            &CommunityActor {
                principal_id: "alice".into(),
                is_org_member: false,
                is_moderator: false,
                is_admin: false,
                entitlement_keys: vec![],
            },
        )
        .is_err());

    let mut course = Course::default();
    course
        .create(CreateCourse {
            course_id: "course-a".into(),
            org_id: "org-a".into(),
            title: "Onboarding".into(),
            description: String::new(),
            required_entitlement: Some("pro".into()),
            min_member_level: None,
            sequential: false,
        })
        .unwrap();
    course
        .set_modules(vec![CourseModule {
            module_id: "m1".into(),
            title: "Week 1".into(),
            drip_delay_days: None,
            lessons: vec![
                Lesson {
                    lesson_id: "q1".into(),
                    title: "Quiz 1".into(),
                    kind: LessonKind::Quiz,
                    content_ref: "secret:q1".into(),
                    drip_delay_days: None,
                    required: true,
                    quiz_pass_percent: Some(70),
                },
                Lesson {
                    lesson_id: "q2".into(),
                    title: "Quiz 2".into(),
                    kind: LessonKind::Quiz,
                    content_ref: "secret:q2".into(),
                    drip_delay_days: None,
                    required: true,
                    quiz_pass_percent: Some(70),
                },
            ],
        }])
        .unwrap();
    course.publish().unwrap();

    let mut enrollment = Enrollment::default();
    enrollment.enroll(&course, "alice", 1, true, 1).unwrap();
    let mut first = LessonProgress::default();
    first
        .start(
            "q1",
            distributed_toolkit::courses::LessonAccess {
                course: &course,
                enrollment: &enrollment,
                now_ms: 2,
                completed_lesson_ids: &[],
                has_entitlement: true,
                member_level: 1,
            },
        )
        .unwrap();
    first
        .record_quiz(
            90,
            distributed_toolkit::courses::LessonAccess {
                course: &course,
                enrollment: &enrollment,
                now_ms: 3,
                completed_lesson_ids: &[],
                has_entitlement: true,
                member_level: 1,
            },
        )
        .unwrap();
    first
        .complete(distributed_toolkit::courses::LessonAccess {
            course: &course,
            enrollment: &enrollment,
            now_ms: 3,
            completed_lesson_ids: &[],
            has_entitlement: true,
            member_level: 1,
        })
        .unwrap();
    enrollment.sync_progress(&course, &[first.clone()]).unwrap();
    assert_eq!(enrollment.status.as_str(), "active");

    let mut second = LessonProgress::default();
    second
        .start(
            "q2",
            distributed_toolkit::courses::LessonAccess {
                course: &course,
                enrollment: &enrollment,
                now_ms: 4,
                completed_lesson_ids: &[],
                has_entitlement: true,
                member_level: 1,
            },
        )
        .unwrap();
    second
        .record_quiz(
            95,
            distributed_toolkit::courses::LessonAccess {
                course: &course,
                enrollment: &enrollment,
                now_ms: 5,
                completed_lesson_ids: &[],
                has_entitlement: true,
                member_level: 1,
            },
        )
        .unwrap();
    second
        .complete(distributed_toolkit::courses::LessonAccess {
            course: &course,
            enrollment: &enrollment,
            now_ms: 5,
            completed_lesson_ids: &[],
            has_entitlement: true,
            member_level: 1,
        })
        .unwrap();
    enrollment
        .sync_progress(&course, &[first.clone(), second.clone()])
        .unwrap();
    enrollment
        .sync_progress(&course, &[first.clone(), second.clone()])
        .unwrap();
    assert_eq!(enrollment.status.as_str(), "completed");

    let mut certificate = Certificate::default();
    certificate
        .issue(&course, &enrollment, &[first.clone(), second.clone()], 6)
        .unwrap();
    let code = certificate.verification_code.clone();
    certificate
        .issue(&course, &enrollment, &[first, second], 7)
        .unwrap();
    assert_eq!(certificate.verification_code, code);

    let unlocked = UnlockContext {
        enrolled_at_ms: 1,
        now_ms: 8,
        completed_lesson_ids: &enrollment.completed_lesson_ids,
        has_entitlement: true,
        member_level: 1,
    };
    assert_eq!(
        lesson_content_ref(&course, "q1", &unlocked).unwrap(),
        "secret:q1"
    );
    let revoked = UnlockContext {
        has_entitlement: false,
        ..unlocked
    };
    assert!(lesson_content_ref(&course, "q1", &revoked).is_err());
}

#[test]
fn game_ticket_maps_to_one_account_for_mob_pit_and_a_second_game() {
    let mob_pit = account_id_for_game_ticket("https://games.example", "player-1");
    let other_game = account_id_for_game_ticket("https://games.example", "player-1");
    assert_eq!(mob_pit, other_game);
    let mut contact = Contact::default();
    contact
        .open(
            "c1",
            "org-a",
            "a@example.com",
            Some(mob_pit.clone()),
            LifecycleStage::Lead,
        )
        .unwrap();
    assert_eq!(contact.user_id.as_deref(), Some(mob_pit.as_str()));
}
