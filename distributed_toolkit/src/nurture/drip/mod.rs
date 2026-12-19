//! Drip campaigns: timed notification sequences that stop on conversion or opt-out.

mod campaign;
mod enrollment;
mod notify;

pub use campaign::{
    DripCampaign, DripCampaignDefinedDomainEvent, DripCampaignEvent, DripCampaignState, DripStep,
    NotificationIntent, DRIP_CANCEL_NOTIFY_COMMAND, DRIP_NOTIFY_COMMAND,
};
pub use enrollment::{
    DripCampaignSaga, DripCampaignSagaCancelledDomainEvent, DripCampaignSagaEvent,
    DripCampaignSagaStartedDomainEvent, DripCampaignSagaState,
    DripCampaignSagaStepAdvancedDomainEvent, DripEnrollmentStatus,
};
pub use notify::{DripNotifyData, DripNotifySaga};
