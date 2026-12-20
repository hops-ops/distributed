//! Contacts and leads: lifecycle, tags, consent, and conversion.

use std::collections::{BTreeMap, BTreeSet};

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Lifecycle stage for a contact / lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleStage {
    #[default]
    Anonymous,
    Waitlisted,
    Lead,
    Trial,
    Customer,
    Churned,
}

impl LifecycleStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anonymous => "anonymous",
            Self::Waitlisted => "waitlisted",
            Self::Lead => "lead",
            Self::Trial => "trial",
            Self::Customer => "customer",
            Self::Churned => "churned",
        }
    }

    fn rank(self) -> u8 {
        match self {
            Self::Anonymous => 0,
            Self::Waitlisted => 1,
            Self::Lead => 2,
            Self::Trial => 3,
            Self::Customer => 4,
            Self::Churned => 5,
        }
    }
}

/// Public contact state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct ContactState {
    pub contact_id: String,
    pub org_id: String,
    pub email: String,
    pub user_id: Option<String>,
    pub stage: String,
    pub tags: Vec<String>,
    pub attributes: BTreeMap<String, String>,
    pub email_opt_in: bool,
    pub sms_opt_in: bool,
    pub unsubscribed: bool,
    pub last_activity_ms: Option<i64>,
    pub converted_at_ms: Option<i64>,
}

/// Nurture contact / lead.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "contact_id")]
pub struct Contact {
    #[serde(skip, default)]
    pub entity: Entity,
    pub contact_id: String,
    pub org_id: String,
    pub email: String,
    pub user_id: Option<String>,
    pub stage: LifecycleStage,
    pub tags: BTreeSet<String>,
    pub attributes: BTreeMap<String, String>,
    pub email_opt_in: bool,
    pub sms_opt_in: bool,
    pub unsubscribed: bool,
    pub last_activity_ms: Option<i64>,
    pub converted_at_ms: Option<i64>,
}

impl From<&Contact> for ContactState {
    fn from(contact: &Contact) -> Self {
        Self {
            contact_id: contact.contact_id.clone(),
            org_id: contact.org_id.clone(),
            email: contact.email.clone(),
            user_id: contact.user_id.clone(),
            stage: contact.stage.as_str().into(),
            tags: contact.tags.iter().cloned().collect(),
            attributes: contact.attributes.clone(),
            email_opt_in: contact.email_opt_in,
            sms_opt_in: contact.sms_opt_in,
            unsubscribed: contact.unsubscribed,
            last_activity_ms: contact.last_activity_ms,
            converted_at_ms: contact.converted_at_ms,
        }
    }
}

impl Contact {
    pub fn is_created(&self) -> bool {
        !self.contact_id.is_empty()
    }

    /// Marketing messages are allowed only with consent and no unsubscribe.
    pub fn can_receive_marketing(&self) -> bool {
        self.is_created() && !self.unsubscribed && (self.email_opt_in || self.sms_opt_in)
    }

    fn require_created(&self) -> ToolkitResult<()> {
        if self.is_created() {
            Ok(())
        } else {
            Err(ToolkitError::rejected("contact not found"))
        }
    }
}

#[sourced(
    entity,
    events = "ContactEvent",
    aggregate_type = "toolkit.contact",
    domain_state = ContactState,
)]
impl Contact {
    pub fn open(
        &mut self,
        contact_id: impl Into<String>,
        org_id: impl Into<String>,
        email: impl Into<String>,
        user_id: Option<String>,
        stage: LifecycleStage,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("contact already exists"));
        }
        let contact_id = require_nonempty(&contact_id.into(), "contact_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let email = email.into().trim().to_string();
        self.record_opened(contact_id, org_id, email, user_id, stage)?;
        Ok(())
    }

    #[event("toolkit.contact.opened", version = 1, domain)]
    fn record_opened(
        &mut self,
        contact_id: String,
        org_id: String,
        email: String,
        user_id: Option<String>,
        stage: LifecycleStage,
    ) {
        self.entity.set_id(&contact_id);
        self.contact_id = contact_id;
        self.org_id = org_id;
        self.email = email;
        self.user_id = user_id;
        self.stage = stage;
        self.tags = BTreeSet::new();
        self.attributes = BTreeMap::new();
        self.email_opt_in = false;
        self.sms_opt_in = false;
        self.unsubscribed = false;
        self.last_activity_ms = None;
        self.converted_at_ms = None;
    }

    pub fn set_stage(&mut self, stage: LifecycleStage) -> ToolkitResult<()> {
        self.require_created()?;
        if self.stage == stage {
            return Ok(());
        }
        self.record_stage_changed(stage)?;
        Ok(())
    }

    #[event("toolkit.contact.stage_changed", version = 1, domain)]
    fn record_stage_changed(&mut self, stage: LifecycleStage) {
        self.stage = stage;
    }

    pub fn add_tag(&mut self, tag: impl Into<String>) -> ToolkitResult<()> {
        self.require_created()?;
        let tag = require_nonempty(&tag.into(), "tag")?;
        if self.tags.contains(&tag) {
            return Ok(());
        }
        self.record_tag_added(tag)?;
        Ok(())
    }

    #[event("toolkit.contact.tag_added", version = 1, domain)]
    fn record_tag_added(&mut self, tag: String) {
        self.tags.insert(tag);
    }

    pub fn remove_tag(&mut self, tag: &str) -> ToolkitResult<()> {
        self.require_created()?;
        if !self.tags.contains(tag) {
            return Ok(());
        }
        self.record_tag_removed(tag.to_string())?;
        Ok(())
    }

    #[event("toolkit.contact.tag_removed", version = 1, domain)]
    fn record_tag_removed(&mut self, tag: String) {
        self.tags.remove(&tag);
    }

    pub fn set_attribute(
        &mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> ToolkitResult<()> {
        self.require_created()?;
        let key = require_nonempty(&key.into(), "attribute key")?;
        let value = value.into();
        if self.attributes.get(&key) == Some(&value) {
            return Ok(());
        }
        self.record_attribute_set(key, value)?;
        Ok(())
    }

    #[event("toolkit.contact.attribute_set", version = 1, domain)]
    fn record_attribute_set(&mut self, key: String, value: String) {
        self.attributes.insert(key, value);
    }

    pub fn set_consent(&mut self, email_opt_in: bool, sms_opt_in: bool) -> ToolkitResult<()> {
        self.require_created()?;
        if self.unsubscribed && (email_opt_in || sms_opt_in) {
            return Err(ToolkitError::rejected(
                "unsubscribed contacts cannot opt back in without resubscribe",
            ));
        }
        if self.email_opt_in == email_opt_in && self.sms_opt_in == sms_opt_in {
            return Ok(());
        }
        self.record_consent_set(email_opt_in, sms_opt_in)?;
        Ok(())
    }

    #[event("toolkit.contact.consent_set", version = 1, domain)]
    fn record_consent_set(&mut self, email_opt_in: bool, sms_opt_in: bool) {
        self.email_opt_in = email_opt_in;
        self.sms_opt_in = sms_opt_in;
    }

    /// Immediate opt-out: marketing stops on this command.
    pub fn unsubscribe(&mut self) -> ToolkitResult<()> {
        self.require_created()?;
        if self.unsubscribed {
            return Ok(());
        }
        self.record_unsubscribed()?;
        Ok(())
    }

    #[event("toolkit.contact.unsubscribed", version = 1, domain)]
    fn record_unsubscribed(&mut self) {
        self.unsubscribed = true;
        self.email_opt_in = false;
        self.sms_opt_in = false;
    }

    pub fn record_activity(&mut self, at_ms: i64) -> ToolkitResult<()> {
        self.require_created()?;
        if self.last_activity_ms == Some(at_ms) {
            return Ok(());
        }
        self.record_activity_recorded(at_ms)?;
        Ok(())
    }

    #[event("toolkit.contact.activity_recorded", version = 1, domain)]
    fn record_activity_recorded(&mut self, at_ms: i64) {
        self.last_activity_ms = Some(at_ms);
    }

    /// Advance lifecycle. Forward moves and churn/win-back are allowed.
    pub fn convert(&mut self, stage: LifecycleStage, at_ms: i64) -> ToolkitResult<()> {
        self.require_created()?;
        if self.stage == stage {
            return Ok(());
        }
        let allowed = match (self.stage, stage) {
            (LifecycleStage::Customer, LifecycleStage::Churned) => true,
            (LifecycleStage::Churned, LifecycleStage::Trial | LifecycleStage::Customer) => true,
            (from, to) if to.rank() > from.rank() && to != LifecycleStage::Churned => true,
            _ => false,
        };
        if !allowed {
            return Err(ToolkitError::rejected(format!(
                "cannot convert from {} to {}",
                self.stage.as_str(),
                stage.as_str()
            )));
        }
        self.record_converted(stage, at_ms)?;
        Ok(())
    }

    #[event("toolkit.contact.converted", version = 1, domain)]
    fn record_converted(&mut self, stage: LifecycleStage, at_ms: i64) {
        self.stage = stage;
        self.converted_at_ms = Some(at_ms);
        self.last_activity_ms = Some(at_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsubscribe_is_immediate_and_blocks_marketing() {
        let mut contact = Contact::default();
        contact
            .open("c1", "org-1", "a@example.com", None, LifecycleStage::Lead)
            .unwrap();
        contact.set_consent(true, false).unwrap();
        assert!(contact.can_receive_marketing());
        contact.unsubscribe().unwrap();
        assert!(contact.unsubscribed);
        assert!(!contact.email_opt_in);
        assert!(!contact.can_receive_marketing());
        contact.unsubscribe().unwrap();
        assert!(contact.set_consent(true, false).is_err());
    }

    #[test]
    fn conversion_tracks_forward_stages_and_churn() {
        let mut contact = Contact::default();
        contact
            .open(
                "c1",
                "org-1",
                "a@example.com",
                Some("user-1".into()),
                LifecycleStage::Anonymous,
            )
            .unwrap();
        contact.convert(LifecycleStage::Lead, 10).unwrap();
        contact.convert(LifecycleStage::Trial, 20).unwrap();
        contact.convert(LifecycleStage::Customer, 30).unwrap();
        assert_eq!(contact.converted_at_ms, Some(30));
        contact.convert(LifecycleStage::Churned, 40).unwrap();
        contact.convert(LifecycleStage::Customer, 50).unwrap();
        assert!(contact.convert(LifecycleStage::Anonymous, 60).is_err());
    }
}
