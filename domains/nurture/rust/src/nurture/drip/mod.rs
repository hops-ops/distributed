//! Drip campaigns: timed notification sequences that stop on conversion or opt-out.

mod campaign;
mod commands;
mod enrollment;
mod notify;

pub use campaign::{
    DripCampaign, DripCampaignDefinedDomainEvent, DripCampaignEvent, DripCampaignState, DripStep,
    NotificationIntent, DRIP_CANCEL_NOTIFY_COMMAND, DRIP_NOTIFY_COMMAND,
};
pub use commands::{
    mount_drip, mount_drip_notifications, CampaignAccess, ContactAccess, ContactConsent,
    ContactDestination, DripPayload, TickInput, DRIP_CANCEL, DRIP_ENROLL, DRIP_TICK,
    DRIP_TICK_SCHEDULE,
};
pub use enrollment::{
    DripCampaignSaga, DripCampaignSagaCancelledDomainEvent, DripCampaignSagaEvent,
    DripCampaignSagaStartedDomainEvent, DripCampaignSagaState,
    DripCampaignSagaStepAdvancedDomainEvent, DripEnrollmentStatus,
};
pub use notify::{DripNotifyData, DripNotifySaga};
