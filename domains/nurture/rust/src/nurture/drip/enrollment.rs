//! Per-contact drip enrollment process manager.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use super::campaign::{validate_steps, DripStep, NotificationIntent};
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Enrollment status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DripEnrollmentStatus {
    #[default]
    Active,
    Completed,
    Cancelled,
}

/// Public enrollment / saga state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct DripCampaignSagaState {
    pub saga_id: String,
    pub campaign_id: String,
    pub contact_id: String,
    pub conversion_goal: String,
    pub status: String,
    pub next_step: u32,
    pub next_run_ms: Option<i64>,
    pub cancel_reason: Option<String>,
    pub last_intent: Option<NotificationIntent>,
}

/// Process-manager saga for one contact on one campaign.
///
/// Compatible with Agenda: schedule [`Self::agenda_job_id`] at
/// [`Self::next_run_ms`]. Conversion and opt-out cancel remaining steps
/// immediately so a later tick is a no-op.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "saga_id")]
pub struct DripCampaignSaga {
    #[serde(skip, default)]
    pub entity: Entity,
    pub saga_id: String,
    pub campaign_id: String,
    pub contact_id: String,
    pub conversion_goal: String,
    pub steps: Vec<DripStep>,
    pub status: DripEnrollmentStatus,
    pub next_step: u32,
    pub enrolled_at_ms: i64,
    pub next_run_ms: Option<i64>,
    pub cancel_reason: Option<String>,
    pub last_intent: Option<NotificationIntent>,
}

impl From<&DripCampaignSaga> for DripCampaignSagaState {
    fn from(saga: &DripCampaignSaga) -> Self {
        Self {
            saga_id: saga.saga_id.clone(),
            campaign_id: saga.campaign_id.clone(),
            contact_id: saga.contact_id.clone(),
            conversion_goal: saga.conversion_goal.clone(),
            status: match saga.status {
                DripEnrollmentStatus::Active => "active".into(),
                DripEnrollmentStatus::Completed => "completed".into(),
                DripEnrollmentStatus::Cancelled => "cancelled".into(),
            },
            next_step: saga.next_step,
            next_run_ms: saga.next_run_ms,
            cancel_reason: saga.cancel_reason.clone(),
            last_intent: saga.last_intent.clone(),
        }
    }
}

impl DripCampaignSaga {
    pub fn is_created(&self) -> bool {
        !self.saga_id.is_empty()
    }

    pub fn agenda_job_id(&self) -> String {
        format!("drip:{}:{}", self.campaign_id, self.contact_id)
    }

    pub fn is_active(&self) -> bool {
        self.status == DripEnrollmentStatus::Active
    }
}

fn due_at(enrolled_at_ms: i64, steps: &[DripStep], step_index: u32) -> Option<i64> {
    let mut due = enrolled_at_ms;
    for (index, step) in steps.iter().enumerate() {
        due = due.saturating_add(step.delay_ms);
        if index as u32 == step_index {
            return Some(due);
        }
    }
    None
}

#[sourced(
    entity,
    events = "DripCampaignSagaEvent",
    aggregate_type = "toolkit.drip_campaign_saga",
    domain_state = DripCampaignSagaState,
)]
#[allow(clippy::too_many_arguments)]
impl DripCampaignSaga {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        saga_id: impl Into<String>,
        campaign_id: impl Into<String>,
        contact_id: impl Into<String>,
        conversion_goal: impl Into<String>,
        steps: Vec<DripStep>,
        enrolled_at_ms: i64,
        marketing_allowed: bool,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("drip enrollment already exists"));
        }
        if !marketing_allowed {
            return Err(ToolkitError::rejected("contact has opted out of marketing"));
        }
        let saga_id = require_nonempty(&saga_id.into(), "saga_id")?;
        let campaign_id = require_nonempty(&campaign_id.into(), "campaign_id")?;
        let contact_id = require_nonempty(&contact_id.into(), "contact_id")?;
        let conversion_goal = require_nonempty(&conversion_goal.into(), "conversion_goal")?;
        let steps = validate_steps(&steps)?;
        let next_run_ms = due_at(enrolled_at_ms, &steps, 0);
        self.record_started(
            saga_id,
            campaign_id,
            contact_id,
            conversion_goal,
            steps,
            enrolled_at_ms,
            next_run_ms,
        )?;
        Ok(())
    }

    #[event("toolkit.drip_campaign_saga.started", version = 1, domain)]
    fn record_started(
        &mut self,
        saga_id: String,
        campaign_id: String,
        contact_id: String,
        conversion_goal: String,
        steps: Vec<DripStep>,
        enrolled_at_ms: i64,
        next_run_ms: Option<i64>,
    ) {
        self.entity.set_id(&saga_id);
        self.saga_id = saga_id;
        self.campaign_id = campaign_id;
        self.contact_id = contact_id;
        self.conversion_goal = conversion_goal;
        self.steps = steps;
        self.status = DripEnrollmentStatus::Active;
        self.next_step = 0;
        self.enrolled_at_ms = enrolled_at_ms;
        self.next_run_ms = next_run_ms;
        self.cancel_reason = None;
        self.last_intent = None;
    }

    /// Fire the scheduled step and return the notification intent.
    ///
    /// `expected_step` fences retries: a duplicate delivery of the same step
    /// returns the stored intent and does not advance a later due step.
    pub fn advance(
        &mut self,
        expected_step: u32,
        now_ms: i64,
    ) -> ToolkitResult<Option<NotificationIntent>> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("drip enrollment not found"));
        }
        if let Some(intent) = &self.last_intent {
            if intent.step_index == expected_step {
                return Ok(Some(intent.clone()));
            }
        }
        if self.status != DripEnrollmentStatus::Active {
            return Ok(None);
        }
        if expected_step != self.next_step {
            return Err(ToolkitError::rejected(format!(
                "expected drip step {expected_step}, current step is {}",
                self.next_step
            )));
        }
        let Some(due) = self.next_run_ms else {
            return Ok(None);
        };
        if now_ms < due {
            return Err(ToolkitError::rejected("drip step is not due"));
        }
        let step = self
            .steps
            .get(self.next_step as usize)
            .ok_or_else(|| ToolkitError::rejected("no remaining drip step"))?
            .clone();
        let intent = NotificationIntent {
            campaign_id: self.campaign_id.clone(),
            contact_id: self.contact_id.clone(),
            step_index: self.next_step,
            channel: step.channel,
            template: step.template,
        };
        let next_step = self.next_step.saturating_add(1);
        let next_run_ms = due_at(self.enrolled_at_ms, &self.steps, next_step);
        let completed = next_run_ms.is_none();
        self.record_step_advanced(intent.clone(), next_step, next_run_ms, completed)?;
        Ok(Some(intent))
    }

    #[event("toolkit.drip_campaign_saga.step_advanced", version = 1, domain)]
    fn record_step_advanced(
        &mut self,
        intent: NotificationIntent,
        next_step: u32,
        next_run_ms: Option<i64>,
        completed: bool,
    ) {
        self.last_intent = Some(intent);
        self.next_step = next_step;
        self.next_run_ms = next_run_ms;
        if completed {
            self.status = DripEnrollmentStatus::Completed;
        }
    }

    /// Cancel remaining steps when the conversion goal event fires.
    ///
    /// Returns whether this call cancelled an active enrollment. A
    /// nonmatching goal leaves the enrollment and its timer unchanged.
    pub fn cancel_on_conversion(&mut self, goal_event: &str) -> ToolkitResult<bool> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("drip enrollment not found"));
        }
        if goal_event != self.conversion_goal {
            return Ok(false);
        }
        self.cancel_remaining("conversion")
    }

    /// Cancel remaining steps the moment the contact opts out.
    ///
    /// Returns whether this call cancelled an active enrollment.
    pub fn cancel_on_opt_out(&mut self) -> ToolkitResult<bool> {
        self.cancel_remaining("opt_out")
    }

    fn cancel_remaining(&mut self, reason: &str) -> ToolkitResult<bool> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("drip enrollment not found"));
        }
        if self.status != DripEnrollmentStatus::Active {
            return Ok(false);
        }
        self.record_cancelled(reason.to_string())?;
        Ok(true)
    }

    #[event("toolkit.drip_campaign_saga.cancelled", version = 1, domain)]
    fn record_cancelled(&mut self, reason: String) {
        self.status = DripEnrollmentStatus::Cancelled;
        self.next_run_ms = None;
        self.cancel_reason = Some(reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps() -> Vec<DripStep> {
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
        ]
    }

    fn enrolled() -> DripCampaignSaga {
        let mut saga = DripCampaignSaga::default();
        saga.start(
            "enr-1",
            "camp-1",
            "c1",
            "toolkit.contact.converted",
            steps(),
            1_000,
            true,
        )
        .unwrap();
        saga
    }

    #[test]
    fn steps_advance_on_schedule_and_emit_intents() {
        let mut saga = enrolled();
        assert_eq!(saga.next_run_ms, Some(1_000));
        assert_eq!(saga.agenda_job_id(), "drip:camp-1:c1");
        let first = saga.advance(0, 1_000).unwrap().unwrap();
        assert_eq!(first.template, "welcome");
        assert_eq!(saga.next_run_ms, Some(1_000 + 86_400_000));
        let replay = saga.advance(0, 1_000 + 86_400_000).unwrap().unwrap();
        assert_eq!(replay.template, "welcome");
        assert_eq!(saga.next_step, 1);
        let second = saga.advance(1, 1_000 + 86_400_000).unwrap().unwrap();
        assert_eq!(second.template, "day-2");
        assert_eq!(saga.status, DripEnrollmentStatus::Completed);
    }

    #[test]
    fn delayed_retry_of_an_earlier_step_does_not_fire_the_next() {
        let mut saga = DripCampaignSaga::default();
        saga.start(
            "enr-zero",
            "camp-1",
            "c1",
            "toolkit.contact.converted",
            vec![
                DripStep {
                    delay_ms: 0,
                    channel: "email".into(),
                    template: "welcome".into(),
                },
                DripStep {
                    delay_ms: 0,
                    channel: "email".into(),
                    template: "follow-up".into(),
                },
            ],
            1_000,
            true,
        )
        .unwrap();
        saga.advance(0, 1_000).unwrap();
        let replay = saga.advance(0, 5_000).unwrap().unwrap();
        assert_eq!(replay.template, "welcome");
        assert_eq!(saga.next_step, 1);
        assert!(saga.advance(2, 5_000).is_err());
    }

    #[test]
    fn conversion_goal_cancels_remaining_steps() {
        let mut saga = enrolled();
        saga.advance(0, 1_000).unwrap();
        assert!(!saga.cancel_on_conversion("unrelated.event").unwrap());
        assert!(saga.is_active());
        assert!(saga
            .cancel_on_conversion("toolkit.contact.converted")
            .unwrap());
        assert_eq!(saga.status, DripEnrollmentStatus::Cancelled);
        assert_eq!(saga.cancel_reason.as_deref(), Some("conversion"));
        assert!(saga.next_run_ms.is_none());
        assert!(saga.advance(1, 1_000 + 86_400_000).unwrap().is_none());
    }

    #[test]
    fn opt_out_cancels_immediately_and_blocks_enrollment() {
        let mut blocked = DripCampaignSaga::default();
        let err = blocked
            .start(
                "enr-2",
                "camp-1",
                "c2",
                "toolkit.contact.converted",
                steps(),
                1,
                false,
            )
            .unwrap_err();
        assert!(err.to_string().contains("opted out"));

        let mut saga = enrolled();
        assert!(saga.cancel_on_opt_out().unwrap());
        assert_eq!(saga.cancel_reason.as_deref(), Some("opt_out"));
        assert!(saga.advance(0, 1_000).unwrap().is_none());
    }
}
