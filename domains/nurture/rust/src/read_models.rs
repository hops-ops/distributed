//! Campaign read models and permissions.

use distributed::graphql::{claim, col, read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::nurture::{
    ContactState, DripCampaignSagaState, DripCampaignState, ReferralState, SegmentState,
    WaitlistState,
};

pub(crate) fn json_or_array<T: Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Array(vec![]))
}

pub(crate) fn json_or_object<T: Serialize>(value: T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Object(Default::default()))
}

/// Contact / lead query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_contacts")]
pub struct ToolkitContacts {
    #[id("contact_id")]
    pub contact_id: String,
    pub org_id: String,
    pub email: String,
    pub user_id: Option<String>,
    pub stage: String,
    #[readmodel(jsonb)]
    pub tags: Value,
    #[readmodel(jsonb)]
    pub attributes: Value,
    pub email_opt_in: bool,
    pub sms_opt_in: bool,
    pub unsubscribed: bool,
    pub last_activity_ms: Option<i64>,
    pub converted_at_ms: Option<i64>,
}

impl AuthorizedReadModel for ToolkitContacts {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("machine", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ContactState> for ToolkitContacts {
    fn from(state: ContactState) -> Self {
        Self {
            contact_id: state.contact_id,
            org_id: state.org_id,
            email: state.email,
            user_id: state.user_id,
            stage: state.stage,
            tags: json_or_array(state.tags),
            attributes: json_or_object(state.attributes),
            email_opt_in: state.email_opt_in,
            sms_opt_in: state.sms_opt_in,
            unsubscribed: state.unsubscribed,
            last_activity_ms: state.last_activity_ms,
            converted_at_ms: state.converted_at_ms,
        }
    }
}

/// Segment query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_segments")]
pub struct ToolkitSegments {
    #[id("segment_id")]
    pub segment_id: String,
    pub org_id: String,
    pub name: String,
    #[readmodel(jsonb)]
    pub predicate: Value,
}

impl AuthorizedReadModel for ToolkitSegments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<SegmentState> for ToolkitSegments {
    fn from(state: SegmentState) -> Self {
        Self {
            segment_id: state.segment_id,
            org_id: state.org_id,
            name: state.name,
            predicate: json_or_object(state.predicate),
        }
    }
}

/// Drip campaign definition query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_drip_campaigns")]
pub struct ToolkitDripCampaigns {
    #[id("campaign_id")]
    pub campaign_id: String,
    pub org_id: String,
    pub name: String,
    pub conversion_goal: String,
    #[readmodel(jsonb)]
    pub steps: Value,
}

impl AuthorizedReadModel for ToolkitDripCampaigns {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<DripCampaignState> for ToolkitDripCampaigns {
    fn from(state: DripCampaignState) -> Self {
        Self {
            campaign_id: state.campaign_id,
            org_id: state.org_id,
            name: state.name,
            conversion_goal: state.conversion_goal,
            steps: json_or_array(state.steps),
        }
    }
}

/// Drip enrollment saga query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_drip_enrollments")]
pub struct ToolkitDripEnrollments {
    #[id("saga_id")]
    pub saga_id: String,
    pub campaign_id: String,
    pub contact_id: String,
    pub conversion_goal: String,
    pub status: String,
    pub next_step: u32,
    pub next_run_ms: Option<i64>,
    pub cancel_reason: Option<String>,
    #[readmodel(jsonb)]
    pub last_intent: Value,
}

impl AuthorizedReadModel for ToolkitDripEnrollments {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<DripCampaignSagaState> for ToolkitDripEnrollments {
    fn from(state: DripCampaignSagaState) -> Self {
        Self {
            saga_id: state.saga_id,
            campaign_id: state.campaign_id,
            contact_id: state.contact_id,
            conversion_goal: state.conversion_goal,
            status: state.status,
            next_step: state.next_step,
            next_run_ms: state.next_run_ms,
            cancel_reason: state.cancel_reason,
            last_intent: json_or_object(state.last_intent),
        }
    }
}

/// Referral query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_referrals")]
pub struct ToolkitReferrals {
    #[id("referral_id")]
    pub referral_id: String,
    pub org_id: String,
    pub referrer_id: String,
    pub code: String,
    #[readmodel(jsonb)]
    pub attributions: Value,
    pub reward_eligible: bool,
}

impl AuthorizedReadModel for ToolkitReferrals {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant(
                "user",
                read()
                    .all_columns()
                    .rows(col("referrer_id").eq(claim("x-user-id"))),
            )
            .grant("admin", read().all_columns())
    }
}

impl From<ReferralState> for ToolkitReferrals {
    fn from(state: ReferralState) -> Self {
        Self {
            referral_id: state.referral_id,
            org_id: state.org_id,
            referrer_id: state.referrer_id,
            code: state.code,
            attributions: json_or_array(state.attributions),
            reward_eligible: state.reward_eligible,
        }
    }
}

/// Waitlist query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_waitlists")]
pub struct ToolkitWaitlists {
    #[id("waitlist_id")]
    pub waitlist_id: String,
    pub org_id: String,
    #[readmodel(jsonb)]
    pub entries: Value,
}

impl AuthorizedReadModel for ToolkitWaitlists {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("admin", read().all_columns())
            .grant("machine", read().all_columns())
    }
}

impl From<WaitlistState> for ToolkitWaitlists {
    fn from(state: WaitlistState) -> Self {
        Self {
            waitlist_id: state.waitlist_id,
            org_id: state.org_id,
            entries: json_or_array(state.entries),
        }
    }
}
