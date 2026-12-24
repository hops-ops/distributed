//! Feature-flag read models and permissions.

use distributed::graphql::{read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};

use crate::entitlements::FeatureFlagState;

/// Feature flag query row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_feature_flags")]
pub struct ToolkitFeatureFlags {
    #[id("flag_key")]
    pub flag_key: String,
    pub enabled: bool,
    pub rollout_bps: u16,
    #[readmodel(jsonb)]
    pub allow_users: Vec<String>,
}

impl AuthorizedReadModel for ToolkitFeatureFlags {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("user", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<FeatureFlagState> for ToolkitFeatureFlags {
    fn from(state: FeatureFlagState) -> Self {
        Self {
            flag_key: state.flag_key,
            enabled: state.enabled,
            rollout_bps: state.rollout_bps,
            allow_users: state.allow_users,
        }
    }
}
