//! Position-tracked waitlists with referral priority bumps.

use std::collections::BTreeSet;

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// One waitlist membership.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitlistEntry {
    pub contact_id: String,
    pub joined_at_ms: i64,
    pub priority: u32,
    pub referral_code: Option<String>,
}

/// Public waitlist state, including computed positions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct WaitlistState {
    pub waitlist_id: String,
    pub org_id: String,
    pub entries: Vec<WaitlistEntry>,
}

/// Org waitlist.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "waitlist_id")]
pub struct Waitlist {
    #[serde(skip, default)]
    pub entity: Entity,
    pub waitlist_id: String,
    pub org_id: String,
    pub entries: Vec<WaitlistEntry>,
    pub applied_bumps: BTreeSet<String>,
}

impl From<&Waitlist> for WaitlistState {
    fn from(waitlist: &Waitlist) -> Self {
        Self {
            waitlist_id: waitlist.waitlist_id.clone(),
            org_id: waitlist.org_id.clone(),
            entries: waitlist.ordered(),
        }
    }
}

impl Waitlist {
    pub fn is_created(&self) -> bool {
        !self.waitlist_id.is_empty()
    }

    /// Highest priority first, then earliest join, then contact id.
    pub fn ordered(&self) -> Vec<WaitlistEntry> {
        let mut entries = self.entries.clone();
        entries.sort_by(|left, right| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| left.joined_at_ms.cmp(&right.joined_at_ms))
                .then_with(|| left.contact_id.cmp(&right.contact_id))
        });
        entries
    }

    /// 1-based position, or `None` when the contact is not waiting.
    pub fn position_of(&self, contact_id: &str) -> Option<u32> {
        self.ordered()
            .iter()
            .position(|entry| entry.contact_id == contact_id)
            .map(|index| (index as u32) + 1)
    }
}

#[sourced(
    entity,
    events = "WaitlistEvent",
    aggregate_type = "toolkit.waitlist",
    domain_state = WaitlistState,
)]
impl Waitlist {
    pub fn open(
        &mut self,
        waitlist_id: impl Into<String>,
        org_id: impl Into<String>,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("waitlist already exists"));
        }
        let waitlist_id = require_nonempty(&waitlist_id.into(), "waitlist_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        self.record_opened(waitlist_id, org_id)?;
        Ok(())
    }

    #[event("toolkit.waitlist.opened", version = 1, domain)]
    fn record_opened(&mut self, waitlist_id: String, org_id: String) {
        self.entity.set_id(&waitlist_id);
        self.waitlist_id = waitlist_id;
        self.org_id = org_id;
        self.entries = Vec::new();
        self.applied_bumps = BTreeSet::new();
    }

    pub fn join(
        &mut self,
        contact_id: impl Into<String>,
        joined_at_ms: i64,
        referral_code: Option<String>,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("waitlist not found"));
        }
        let contact_id = require_nonempty(&contact_id.into(), "contact_id")?;
        if self
            .entries
            .iter()
            .any(|entry| entry.contact_id == contact_id)
        {
            return Ok(());
        }
        let priority = u32::from(referral_code.as_ref().is_some_and(|code| !code.is_empty()));
        self.record_joined(contact_id, joined_at_ms, priority, referral_code)?;
        Ok(())
    }

    #[event("toolkit.waitlist.joined", version = 1, domain)]
    fn record_joined(
        &mut self,
        contact_id: String,
        joined_at_ms: i64,
        priority: u32,
        referral_code: Option<String>,
    ) {
        self.entries.push(WaitlistEntry {
            contact_id,
            joined_at_ms,
            priority,
            referral_code,
        });
    }

    /// Raise a waiting contact after a successful referral.
    ///
    /// `attribution_id` is the stable referral success key (for example
    /// `referral_id:referee_id:conversion`). Replaying the same id is a no-op.
    pub fn bump_for_referral(
        &mut self,
        contact_id: &str,
        attribution_id: impl Into<String>,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("waitlist not found"));
        }
        let attribution_id = require_nonempty(&attribution_id.into(), "attribution_id")?;
        if self.applied_bumps.contains(&attribution_id) {
            return Ok(());
        }
        let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.contact_id == contact_id)
        else {
            return Err(ToolkitError::rejected("contact is not on the waitlist"));
        };
        let priority = entry.priority.saturating_add(1);
        self.record_priority_bumped(contact_id.to_string(), attribution_id, priority)?;
        Ok(())
    }

    #[event("toolkit.waitlist.priority_bumped", version = 1, domain)]
    fn record_priority_bumped(
        &mut self,
        contact_id: String,
        attribution_id: String,
        priority: u32,
    ) {
        self.applied_bumps.insert(attribution_id);
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.contact_id == contact_id)
        {
            entry.priority = priority;
        }
    }

    pub fn leave(&mut self, contact_id: &str) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("waitlist not found"));
        }
        if !self
            .entries
            .iter()
            .any(|entry| entry.contact_id == contact_id)
        {
            return Ok(());
        }
        self.record_left(contact_id.to_string())?;
        Ok(())
    }

    #[event("toolkit.waitlist.left", version = 1, domain)]
    fn record_left(&mut self, contact_id: String) {
        self.entries.retain(|entry| entry.contact_id != contact_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn referrals_bump_ahead_of_earlier_organic_joins() {
        let mut waitlist = Waitlist::default();
        waitlist.open("wl-1", "org-1").unwrap();
        waitlist.join("alice", 10, None).unwrap();
        waitlist.join("bob", 20, None).unwrap();
        waitlist.join("cara", 30, Some("ABC123".into())).unwrap();
        assert_eq!(waitlist.position_of("cara"), Some(1));
        assert_eq!(waitlist.position_of("alice"), Some(2));
        waitlist
            .bump_for_referral("bob", "ref-1:dave:conversion")
            .unwrap();
        let after_first = waitlist.position_of("bob");
        waitlist
            .bump_for_referral("bob", "ref-1:dave:conversion")
            .unwrap();
        assert_eq!(waitlist.position_of("bob"), after_first);
        assert_eq!(
            waitlist
                .entries
                .iter()
                .find(|entry| entry.contact_id == "bob")
                .map(|entry| entry.priority),
            Some(1)
        );
        waitlist
            .bump_for_referral("bob", "ref-1:erin:conversion")
            .unwrap();
        assert_eq!(waitlist.position_of("bob"), Some(1));
        assert_eq!(waitlist.position_of("cara"), Some(2));
        assert_eq!(
            waitlist
                .entries
                .iter()
                .find(|entry| entry.contact_id == "bob")
                .map(|entry| entry.priority),
            Some(2)
        );
        waitlist.leave("bob").unwrap();
        assert_eq!(waitlist.position_of("cara"), Some(1));
        waitlist.join("alice", 99, None).unwrap();
        assert_eq!(waitlist.entries.len(), 2);
    }
}
