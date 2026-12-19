//! Drip campaign definition.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Command a drip step stages as a notification intent.
pub const DRIP_NOTIFY_COMMAND: &str = "nurture.notify";
/// Command that suppresses a previously staged notification.
pub const DRIP_CANCEL_NOTIFY_COMMAND: &str = "nurture.notify.cancel";

/// One timed campaign step.
#[derive(
    Debug, Clone, PartialEq, Eq, Serialize, Deserialize, distributed::command::CommandInput,
)]
pub struct DripStep {
    pub delay_ms: i64,
    pub channel: String,
    pub template: String,
}

/// Notification intent emitted when a step fires. Hosts deliver it; the
/// domain only records the intent.
#[derive(
    Debug,
    Clone,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    distributed::command::CommandInput,
    distributed::command::CommandOutput,
)]
pub struct NotificationIntent {
    pub campaign_id: String,
    pub contact_id: String,
    pub step_index: u32,
    pub channel: String,
    pub template: String,
}

/// Public campaign definition.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct DripCampaignState {
    pub campaign_id: String,
    pub org_id: String,
    pub name: String,
    pub conversion_goal: String,
    pub steps: Vec<DripStep>,
}

/// Multi-step timed sequence definition.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "campaign_id")]
pub struct DripCampaign {
    #[serde(skip, default)]
    pub entity: Entity,
    pub campaign_id: String,
    pub org_id: String,
    pub name: String,
    pub conversion_goal: String,
    pub steps: Vec<DripStep>,
}

impl From<&DripCampaign> for DripCampaignState {
    fn from(campaign: &DripCampaign) -> Self {
        Self {
            campaign_id: campaign.campaign_id.clone(),
            org_id: campaign.org_id.clone(),
            name: campaign.name.clone(),
            conversion_goal: campaign.conversion_goal.clone(),
            steps: campaign.steps.clone(),
        }
    }
}

impl DripCampaign {
    pub fn is_created(&self) -> bool {
        !self.campaign_id.is_empty()
    }
}

pub(crate) fn validate_steps(steps: &[DripStep]) -> ToolkitResult<Vec<DripStep>> {
    if steps.is_empty() {
        return Err(ToolkitError::rejected("campaign needs at least one step"));
    }
    let mut cleaned = Vec::with_capacity(steps.len());
    for step in steps {
        if step.delay_ms < 0 {
            return Err(ToolkitError::rejected("step delay_ms must be >= 0"));
        }
        cleaned.push(DripStep {
            delay_ms: step.delay_ms,
            channel: require_nonempty(&step.channel, "channel")?,
            template: require_nonempty(&step.template, "template")?,
        });
    }
    Ok(cleaned)
}

#[sourced(
    entity,
    events = "DripCampaignEvent",
    aggregate_type = "toolkit.drip_campaign",
    domain_state = DripCampaignState,
)]
impl DripCampaign {
    pub fn define(
        &mut self,
        campaign_id: impl Into<String>,
        org_id: impl Into<String>,
        name: impl Into<String>,
        conversion_goal: impl Into<String>,
        steps: Vec<DripStep>,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("campaign already exists"));
        }
        let campaign_id = require_nonempty(&campaign_id.into(), "campaign_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        let conversion_goal = require_nonempty(&conversion_goal.into(), "conversion_goal")?;
        let steps = validate_steps(&steps)?;
        self.record_defined(campaign_id, org_id, name, conversion_goal, steps)?;
        Ok(())
    }

    #[event("toolkit.drip_campaign.defined", version = 1, domain)]
    fn record_defined(
        &mut self,
        campaign_id: String,
        org_id: String,
        name: String,
        conversion_goal: String,
        steps: Vec<DripStep>,
    ) {
        self.entity.set_id(&campaign_id);
        self.campaign_id = campaign_id;
        self.org_id = org_id;
        self.name = name;
        self.conversion_goal = conversion_goal;
        self.steps = steps;
    }
}
