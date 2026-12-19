//! Business lifecycle nurturing: contacts, segments, drip campaigns,
//! referrals, and waitlists.
//!
//! Opt-out is immediate: unsubscribed contacts cannot be enrolled or advanced
//! on a drip. Conversion goal events cancel remaining drip steps.

mod contact;
mod drip;
mod referral;
mod segment;
mod waitlist;

pub use contact::{
    Contact, ContactActivityRecordedDomainEvent, ContactAttributeSetDomainEvent,
    ContactConsentSetDomainEvent, ContactConvertedDomainEvent, ContactEvent,
    ContactOpenedDomainEvent, ContactStageChangedDomainEvent, ContactState,
    ContactTagAddedDomainEvent, ContactTagRemovedDomainEvent, ContactUnsubscribedDomainEvent,
    LifecycleStage,
};
pub use drip::{
    mount_drip, mount_drip_notifications, CampaignAccess, ContactAccess, ContactConsent,
    ContactDestination, DripCampaign, DripCampaignDefinedDomainEvent, DripCampaignEvent,
    DripCampaignSaga, DripCampaignSagaCancelledDomainEvent, DripCampaignSagaEvent,
    DripCampaignSagaStartedDomainEvent, DripCampaignSagaState,
    DripCampaignSagaStepAdvancedDomainEvent, DripCampaignState, DripEnrollmentStatus,
    DripNotifyData, DripNotifySaga, DripPayload, DripStep, NotificationIntent, TickInput,
    DRIP_CANCEL, DRIP_CANCEL_NOTIFY_COMMAND, DRIP_ENROLL, DRIP_NOTIFY_COMMAND, DRIP_TICK,
    DRIP_TICK_SCHEDULE,
};
pub use referral::{
    Attribution, Referral, ReferralAttributedDomainEvent, ReferralEvent, ReferralIssuedDomainEvent,
    ReferralRewardEligibleDomainEvent, ReferralState,
};
pub use segment::{
    Segment, SegmentDefinedDomainEvent, SegmentEvent, SegmentPredicate, SegmentState,
    SegmentUpdatedDomainEvent,
};
pub use waitlist::{
    Waitlist, WaitlistEntry, WaitlistEvent, WaitlistJoinedDomainEvent, WaitlistLeftDomainEvent,
    WaitlistOpenedDomainEvent, WaitlistPriorityBumpedDomainEvent, WaitlistState,
};
