//! Moderation read models and permissions.

use distributed::graphql::{read, AuthorizedReadModel, ModelPermissions};
use distributed::read_model::ReadModel;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::moderation::ModerationReviewState;

/// Moderation review query row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ReadModel)]
#[table("toolkit_moderation_reviews")]
pub struct ToolkitModerationReviews {
    #[id("review_id")]
    pub review_id: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: String,
    #[readmodel(jsonb)]
    pub audit: Value,
}

impl AuthorizedReadModel for ToolkitModerationReviews {
    fn permissions() -> ModelPermissions<Self> {
        ModelPermissions::new()
            .grant("moderator", read().all_columns())
            .grant("admin", read().all_columns())
    }
}

impl From<ModerationReviewState> for ToolkitModerationReviews {
    fn from(state: ModerationReviewState) -> Self {
        Self {
            review_id: state.review_id,
            subject_type: state.subject_type,
            subject_id: state.subject_id,
            status: state.status,
            audit: serde_json::to_value(state.audit).unwrap_or(Value::Array(vec![])),
        }
    }
}
