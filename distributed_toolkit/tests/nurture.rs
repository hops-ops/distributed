//! Nurture aggregate lifecycle: contacts, drips, referrals, waitlists.

use distributed::{AggregateBuilder, InMemoryRepository};
use distributed_toolkit::nurture::{
    Contact, DripCampaign, DripCampaignSaga, DripStep, LifecycleStage, Referral, Segment,
    SegmentPredicate, Waitlist,
};

#[tokio::test]
async fn contact_opt_out_stops_drip_and_waitlist_orders_referrals() {
    let contacts = InMemoryRepository::new().aggregate::<Contact>();
    let mut contact = Contact::default();
    contact
        .open("c1", "org-1", "a@example.com", None, LifecycleStage::Lead)
        .unwrap();
    contact.set_consent(true, false).unwrap();
    contacts
        .publish_events()
        .commit(&mut contact)
        .await
        .unwrap();

    let campaigns = InMemoryRepository::new().aggregate::<DripCampaign>();
    let mut campaign = DripCampaign::default();
    campaign
        .define(
            "camp-1",
            "org-1",
            "Welcome",
            "toolkit.contact.converted",
            vec![
                DripStep {
                    delay_ms: 0,
                    channel: "email".into(),
                    template: "welcome".into(),
                },
                DripStep {
                    delay_ms: 86_400_000,
                    channel: "email".into(),
                    template: "day-2".into(),
                },
            ],
        )
        .unwrap();
    campaigns
        .publish_events()
        .commit(&mut campaign)
        .await
        .unwrap();

    let enrollments = InMemoryRepository::new().aggregate::<DripCampaignSaga>();
    let mut saga = DripCampaignSaga::default();
    saga.start(
        "enr-1",
        "camp-1",
        "c1",
        "toolkit.contact.converted",
        campaign.steps.clone(),
        10,
        contact.can_receive_marketing(),
    )
    .unwrap();
    saga.advance(0, 10).unwrap();
    contact.unsubscribe().unwrap();
    assert!(saga.cancel_on_opt_out().unwrap());
    enrollments
        .publish_events()
        .commit(&mut saga)
        .await
        .unwrap();
    contacts
        .publish_events()
        .commit(&mut contact)
        .await
        .unwrap();
    assert!(!contacts
        .get("c1")
        .await
        .unwrap()
        .unwrap()
        .can_receive_marketing());
    assert_eq!(
        enrollments
            .get("enr-1")
            .await
            .unwrap()
            .unwrap()
            .cancel_reason
            .as_deref(),
        Some("opt_out")
    );

    let mut converted = Contact::default();
    converted
        .open("c2", "org-1", "b@example.com", None, LifecycleStage::Trial)
        .unwrap();
    converted.set_consent(true, false).unwrap();
    let mut drip = DripCampaignSaga::default();
    drip.start(
        "enr-2",
        "camp-1",
        "c2",
        "toolkit.contact.converted",
        campaign.steps.clone(),
        10,
        true,
    )
    .unwrap();
    converted.convert(LifecycleStage::Customer, 20).unwrap();
    assert!(drip
        .cancel_on_conversion("toolkit.contact.converted")
        .unwrap());
    assert_eq!(drip.cancel_reason.as_deref(), Some("conversion"));

    let referrals = InMemoryRepository::new().aggregate::<Referral>();
    let mut referral = Referral::default();
    referral.issue("ref-1", "org-1", "alice").unwrap();
    referral.attribute_signup("bob", 1).unwrap();
    referral.attribute_conversion("bob", 2).unwrap();
    referrals
        .publish_events()
        .commit(&mut referral)
        .await
        .unwrap();
    assert!(
        referrals
            .get("ref-1")
            .await
            .unwrap()
            .unwrap()
            .reward_eligible
    );

    let waitlists = InMemoryRepository::new().aggregate::<Waitlist>();
    let mut waitlist = Waitlist::default();
    waitlist.open("wl-1", "org-1").unwrap();
    waitlist.join("alice", 1, None).unwrap();
    waitlist
        .join("bob", 2, Some(referral.code.clone()))
        .unwrap();
    waitlists
        .publish_events()
        .commit(&mut waitlist)
        .await
        .unwrap();
    assert_eq!(
        waitlists
            .get("wl-1")
            .await
            .unwrap()
            .unwrap()
            .position_of("bob"),
        Some(1)
    );

    let mut segment = Segment::default();
    segment
        .define(
            "seg-1",
            "org-1",
            "customers",
            SegmentPredicate::StageIs(LifecycleStage::Customer),
        )
        .unwrap();
    assert!(segment.matches(&converted));
}
