//! Referral codes, attribution, and reward eligibility.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use distributed_identity::crypto::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// One attributed referee.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attribution {
    pub referee_id: String,
    pub kind: String,
    pub at_ms: i64,
}

/// Public referral state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct ReferralState {
    pub referral_id: String,
    pub org_id: String,
    pub referrer_id: String,
    pub code: String,
    pub attributions: Vec<Attribution>,
    pub reward_eligible: bool,
}

/// Referral program membership for one referrer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "referral_id")]
pub struct Referral {
    #[serde(skip, default)]
    pub entity: Entity,
    pub referral_id: String,
    pub org_id: String,
    pub referrer_id: String,
    pub code: String,
    pub attributions: Vec<Attribution>,
    pub reward_eligible: bool,
}

impl From<&Referral> for ReferralState {
    fn from(referral: &Referral) -> Self {
        Self {
            referral_id: referral.referral_id.clone(),
            org_id: referral.org_id.clone(),
            referrer_id: referral.referrer_id.clone(),
            code: referral.code.clone(),
            attributions: referral.attributions.clone(),
            reward_eligible: referral.reward_eligible,
        }
    }
}

impl Referral {
    pub fn is_created(&self) -> bool {
        !self.referral_id.is_empty()
    }

    /// Deterministic, wasm32-clean referral code.
    pub fn code_for(org_id: &str, referrer_id: &str) -> String {
        sha256_hex(format!("{org_id}:{referrer_id}").as_bytes())[..10].to_ascii_uppercase()
    }
}

#[sourced(
    entity,
    events = "ReferralEvent",
    aggregate_type = "toolkit.referral",
    domain_state = ReferralState,
)]
impl Referral {
    pub fn issue(
        &mut self,
        referral_id: impl Into<String>,
        org_id: impl Into<String>,
        referrer_id: impl Into<String>,
    ) -> ToolkitResult<()> {
        let referral_id = require_nonempty(&referral_id.into(), "referral_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let referrer_id = require_nonempty(&referrer_id.into(), "referrer_id")?;
        if self.is_created() {
            if self.referral_id == referral_id
                && self.org_id == org_id
                && self.referrer_id == referrer_id
            {
                return Ok(());
            }
            return Err(ToolkitError::rejected("referral already exists"));
        }
        let code = Self::code_for(&org_id, &referrer_id);
        self.record_issued(referral_id, org_id, referrer_id, code)?;
        Ok(())
    }

    #[event("toolkit.referral.issued", version = 1, domain)]
    fn record_issued(
        &mut self,
        referral_id: String,
        org_id: String,
        referrer_id: String,
        code: String,
    ) {
        self.entity.set_id(&referral_id);
        self.referral_id = referral_id;
        self.org_id = org_id;
        self.referrer_id = referrer_id;
        self.code = code;
        self.attributions = Vec::new();
        self.reward_eligible = false;
    }

    pub fn attribute_signup(
        &mut self,
        referee_id: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.attribute(referee_id, "signup", at_ms, false)
    }

    pub fn attribute_conversion(
        &mut self,
        referee_id: impl Into<String>,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.attribute(referee_id, "conversion", at_ms, true)
    }

    fn attribute(
        &mut self,
        referee_id: impl Into<String>,
        kind: &str,
        at_ms: i64,
        reward: bool,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("referral not found"));
        }
        let referee_id = require_nonempty(&referee_id.into(), "referee_id")?;
        if referee_id == self.referrer_id {
            return Err(ToolkitError::rejected("cannot attribute a self-referral"));
        }
        if self
            .attributions
            .iter()
            .any(|row| row.referee_id == referee_id && row.kind == kind)
        {
            return Ok(());
        }
        self.record_attributed(referee_id, kind.to_string(), at_ms)?;
        if reward && !self.reward_eligible {
            self.record_reward_eligible()?;
        }
        Ok(())
    }

    #[event("toolkit.referral.attributed", version = 1, domain)]
    fn record_attributed(&mut self, referee_id: String, kind: String, at_ms: i64) {
        self.attributions.push(Attribution {
            referee_id,
            kind,
            at_ms,
        });
    }

    #[event("toolkit.referral.reward_eligible", version = 1, domain)]
    fn record_reward_eligible(&mut self) {
        self.reward_eligible = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signup_and_conversion_attribution_are_idempotent() {
        let mut referral = Referral::default();
        referral.issue("ref-1", "org-1", "alice").unwrap();
        let code = referral.code.clone();
        referral.issue("ref-1", "org-1", "alice").unwrap();
        assert_eq!(referral.code, code);
        assert_eq!(code.len(), 10);
        referral.attribute_signup("bob", 10).unwrap();
        referral.attribute_signup("bob", 11).unwrap();
        assert_eq!(referral.attributions.len(), 1);
        assert!(!referral.reward_eligible);
        referral.attribute_conversion("bob", 20).unwrap();
        referral.attribute_conversion("bob", 21).unwrap();
        assert!(referral.reward_eligible);
        assert_eq!(referral.attributions.len(), 2);
        assert!(referral.attribute_signup("alice", 30).is_err());
    }
}
