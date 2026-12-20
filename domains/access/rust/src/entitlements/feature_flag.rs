//! Feature flags.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};
use distributed_identity::crypto::sha256_hex;

/// Public feature-flag state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct FeatureFlagState {
    pub flag_key: String,
    pub enabled: bool,
    pub rollout_bps: u16,
    pub allow_users: Vec<String>,
}

/// Rollout toggle keyed by flag name.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "flag_key")]
pub struct FeatureFlag {
    #[serde(skip, default)]
    pub entity: Entity,
    pub flag_key: String,
    pub enabled: bool,
    /// Basis points, 0–10_000.
    pub rollout_bps: u16,
    pub allow_users: Vec<String>,
}

impl From<&FeatureFlag> for FeatureFlagState {
    fn from(flag: &FeatureFlag) -> Self {
        Self {
            flag_key: flag.flag_key.clone(),
            enabled: flag.enabled,
            rollout_bps: flag.rollout_bps,
            allow_users: flag.allow_users.clone(),
        }
    }
}

impl FeatureFlag {
    pub fn is_created(&self) -> bool {
        !self.flag_key.is_empty()
    }

    /// Whether `user_id` is in the allowlist or rollout bucket.
    pub fn is_enabled_for(&self, user_id: &str) -> bool {
        if !self.is_created() || !self.enabled {
            return false;
        }
        if self.allow_users.iter().any(|id| id == user_id) {
            return true;
        }
        if self.rollout_bps >= 10_000 {
            return true;
        }
        if self.rollout_bps == 0 {
            return false;
        }
        bucket(&self.flag_key, user_id) < self.rollout_bps
    }
}

fn bucket(flag_key: &str, user_id: &str) -> u16 {
    let digest = sha256_hex(format!("{flag_key}:{user_id}").as_bytes());
    let prefix = u16::from_str_radix(&digest[..4], 16).unwrap_or(0);
    prefix % 10_000
}

#[sourced(
    entity,
    events = "FeatureFlagEvent",
    aggregate_type = "toolkit.feature_flag",
    domain_state = FeatureFlagState,
)]
impl FeatureFlag {
    pub fn create(&mut self, flag_key: impl Into<String>) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("feature flag already exists"));
        }
        let flag_key = require_nonempty(&flag_key.into(), "flag_key")?;
        self.record_created(flag_key)?;
        Ok(())
    }

    #[event("toolkit.feature_flag.created", version = 1, domain)]
    fn record_created(&mut self, flag_key: String) {
        self.entity.set_id(&flag_key);
        self.flag_key = flag_key;
        self.enabled = false;
        self.rollout_bps = 0;
        self.allow_users = Vec::new();
    }

    pub fn set_enabled(&mut self, enabled: bool) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("feature flag not found"));
        }
        if self.enabled == enabled {
            return Ok(());
        }
        self.record_enabled(enabled)?;
        Ok(())
    }

    #[event("toolkit.feature_flag.enabled_set", version = 1, domain)]
    fn record_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn set_rollout(&mut self, rollout_bps: u16, allow_users: Vec<String>) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("feature flag not found"));
        }
        if rollout_bps > 10_000 {
            return Err(ToolkitError::rejected("rollout_bps must be <= 10000"));
        }
        if self.rollout_bps == rollout_bps && self.allow_users == allow_users {
            return Ok(());
        }
        self.record_rollout(rollout_bps, allow_users)?;
        Ok(())
    }

    #[event("toolkit.feature_flag.rollout_set", version = 1, domain)]
    fn record_rollout(&mut self, rollout_bps: u16, allow_users: Vec<String>) {
        self.rollout_bps = rollout_bps;
        self.allow_users = allow_users;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_flag_allowlist_and_full_rollout() {
        let mut flag = FeatureFlag::default();
        flag.create("beta").unwrap();
        assert!(!flag.is_enabled_for("alice"));
        flag.set_enabled(true).unwrap();
        flag.set_rollout(0, vec!["alice".into()]).unwrap();
        assert!(flag.is_enabled_for("alice"));
        assert!(!flag.is_enabled_for("bob"));
        flag.set_rollout(10_000, vec![]).unwrap();
        assert!(flag.is_enabled_for("bob"));
    }
}
