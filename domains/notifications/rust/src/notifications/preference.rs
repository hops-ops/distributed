//! Per-principal notification preferences.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use super::notification::Channel;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Public preference state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct NotificationPreferenceState {
    pub preference_id: String,
    pub principal_id: String,
    pub category: String,
    pub email: bool,
    pub push: bool,
    pub sms: bool,
    pub in_app: bool,
}

/// Channel opt-in for one principal and category.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "preference_id")]
pub struct NotificationPreference {
    #[serde(skip, default)]
    pub entity: Entity,
    pub preference_id: String,
    pub principal_id: String,
    pub category: String,
    pub email: bool,
    pub push: bool,
    pub sms: bool,
    pub in_app: bool,
}

impl From<&NotificationPreference> for NotificationPreferenceState {
    fn from(preference: &NotificationPreference) -> Self {
        Self {
            preference_id: preference.preference_id.clone(),
            principal_id: preference.principal_id.clone(),
            category: preference.category.clone(),
            email: preference.email,
            push: preference.push,
            sms: preference.sms,
            in_app: preference.in_app,
        }
    }
}

/// Stable preference id for a principal + category pair.
pub fn preference_id(principal_id: &str, category: &str) -> String {
    format!("{principal_id}::{category}")
}

impl NotificationPreference {
    pub fn is_created(&self) -> bool {
        !self.preference_id.is_empty()
    }

    /// Missing preferences default to enabled.
    pub fn allows(&self, channel: Channel) -> bool {
        if !self.is_created() {
            return true;
        }
        match channel {
            Channel::Email => self.email,
            Channel::Push => self.push,
            Channel::Sms => self.sms,
            Channel::InApp => self.in_app,
        }
    }
}

#[sourced(
    entity,
    events = "NotificationPreferenceEvent",
    aggregate_type = "toolkit.notification_preference",
    domain_state = NotificationPreferenceState,
)]
#[allow(clippy::too_many_arguments)]
impl NotificationPreference {
    pub fn set(
        &mut self,
        principal_id: impl Into<String>,
        category: impl Into<String>,
        email: bool,
        push: bool,
        sms: bool,
        in_app: bool,
    ) -> ToolkitResult<()> {
        let principal_id = require_nonempty(&principal_id.into(), "principal_id")?;
        let category = require_nonempty(&category.into(), "category")?;
        let preference_id = preference_id(&principal_id, &category);
        if self.is_created() {
            if self.preference_id != preference_id {
                return Err(ToolkitError::rejected(
                    "preference id does not match principal and category",
                ));
            }
            if self.email == email && self.push == push && self.sms == sms && self.in_app == in_app
            {
                return Ok(());
            }
        }
        self.record_set(
            preference_id,
            principal_id,
            category,
            email,
            push,
            sms,
            in_app,
        )?;
        Ok(())
    }

    #[event("toolkit.notification_preference.set", version = 1, domain)]
    fn record_set(
        &mut self,
        preference_id: String,
        principal_id: String,
        category: String,
        email: bool,
        push: bool,
        sms: bool,
        in_app: bool,
    ) {
        self.entity.set_id(&preference_id);
        self.preference_id = preference_id;
        self.principal_id = principal_id;
        self.category = category;
        self.email = email;
        self.push = push;
        self.sms = sms;
        self.in_app = in_app;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preference_defaults_to_allow_and_can_disable_sms() {
        let mut preference = NotificationPreference::default();
        assert!(preference.allows(Channel::Sms));
        preference
            .set("alice", "billing", true, true, false, true)
            .unwrap();
        assert!(!preference.allows(Channel::Sms));
        assert!(preference.allows(Channel::Email));
        preference
            .set("alice", "billing", true, true, false, true)
            .unwrap();
    }
}
