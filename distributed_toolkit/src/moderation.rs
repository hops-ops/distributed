//! Generic moderation reviews.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::error::{require_nonempty, ToolkitError, ToolkitResult};
use crate::rbac::{ROLE_ADMIN, ROLE_MODERATOR};

/// Review decision status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    #[default]
    Open,
    Approved,
    Rejected,
    Escalated,
}

/// One audit-trail entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub actor: String,
    pub action: String,
    pub note: String,
    pub at_ms: i64,
}

/// Public moderation review state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct ModerationReviewState {
    pub review_id: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: String,
    pub audit: Vec<AuditEntry>,
}

/// Approve / reject / escalate with an audit trail.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "review_id")]
pub struct ModerationReview {
    #[serde(skip, default)]
    pub entity: Entity,
    pub review_id: String,
    pub subject_type: String,
    pub subject_id: String,
    pub status: ReviewStatus,
    pub audit: Vec<AuditEntry>,
}

impl From<&ModerationReview> for ModerationReviewState {
    fn from(review: &ModerationReview) -> Self {
        Self {
            review_id: review.review_id.clone(),
            subject_type: review.subject_type.clone(),
            subject_id: review.subject_id.clone(),
            status: match review.status {
                ReviewStatus::Open => "open".into(),
                ReviewStatus::Approved => "approved".into(),
                ReviewStatus::Rejected => "rejected".into(),
                ReviewStatus::Escalated => "escalated".into(),
            },
            audit: review.audit.clone(),
        }
    }
}

impl ModerationReview {
    pub fn is_created(&self) -> bool {
        !self.review_id.is_empty()
    }
}

/// RBAC: moderator or admin may decide a review.
pub fn can_moderate(roles: &[&str]) -> bool {
    roles.contains(&ROLE_ADMIN) || roles.contains(&ROLE_MODERATOR)
}

#[sourced(
    entity,
    events = "ModerationReviewEvent",
    aggregate_type = "toolkit.moderation_review",
    domain_state = ModerationReviewState,
)]
impl ModerationReview {
    pub fn open(
        &mut self,
        review_id: impl Into<String>,
        subject_type: impl Into<String>,
        subject_id: impl Into<String>,
        actor: &str,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("review already exists"));
        }
        let review_id = require_nonempty(&review_id.into(), "review_id")?;
        let subject_type = require_nonempty(&subject_type.into(), "subject_type")?;
        let subject_id = require_nonempty(&subject_id.into(), "subject_id")?;
        let actor = require_nonempty(actor, "actor")?;
        self.record_opened(review_id, subject_type, subject_id, actor, at_ms)?;
        Ok(())
    }

    #[event("toolkit.moderation_review.opened", version = 1, domain)]
    fn record_opened(
        &mut self,
        review_id: String,
        subject_type: String,
        subject_id: String,
        actor: String,
        at_ms: i64,
    ) {
        self.entity.set_id(&review_id);
        self.review_id = review_id;
        self.subject_type = subject_type;
        self.subject_id = subject_id;
        self.status = ReviewStatus::Open;
        self.audit = vec![AuditEntry {
            actor,
            action: "open".into(),
            note: String::new(),
            at_ms,
        }];
    }

    pub fn approve(
        &mut self,
        actor: &str,
        roles: &[&str],
        note: &str,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.decide(actor, roles, note, at_ms, ReviewStatus::Approved, "approve")
    }

    pub fn reject(
        &mut self,
        actor: &str,
        roles: &[&str],
        note: &str,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.decide(actor, roles, note, at_ms, ReviewStatus::Rejected, "reject")
    }

    pub fn escalate(
        &mut self,
        actor: &str,
        roles: &[&str],
        note: &str,
        at_ms: i64,
    ) -> ToolkitResult<()> {
        self.decide(
            actor,
            roles,
            note,
            at_ms,
            ReviewStatus::Escalated,
            "escalate",
        )
    }

    fn decide(
        &mut self,
        actor: &str,
        roles: &[&str],
        note: &str,
        at_ms: i64,
        status: ReviewStatus,
        action: &str,
    ) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("review not found"));
        }
        if !can_moderate(roles) {
            return Err(ToolkitError::rejected("moderator role required"));
        }
        if matches!(self.status, ReviewStatus::Approved | ReviewStatus::Rejected) {
            return Err(ToolkitError::rejected("review is already decided"));
        }
        let actor = require_nonempty(actor, "actor")?;
        match status {
            ReviewStatus::Approved => self.record_approved(actor, note.to_string(), at_ms)?,
            ReviewStatus::Rejected => self.record_rejected(actor, note.to_string(), at_ms)?,
            ReviewStatus::Escalated => self.record_escalated(actor, note.to_string(), at_ms)?,
            ReviewStatus::Open => {}
        }
        let _ = action;
        Ok(())
    }

    #[event("toolkit.moderation_review.approved", version = 1, domain)]
    fn record_approved(&mut self, actor: String, note: String, at_ms: i64) {
        self.status = ReviewStatus::Approved;
        self.audit.push(AuditEntry {
            actor,
            action: "approve".into(),
            note,
            at_ms,
        });
    }

    #[event("toolkit.moderation_review.rejected", version = 1, domain)]
    fn record_rejected(&mut self, actor: String, note: String, at_ms: i64) {
        self.status = ReviewStatus::Rejected;
        self.audit.push(AuditEntry {
            actor,
            action: "reject".into(),
            note,
            at_ms,
        });
    }

    #[event("toolkit.moderation_review.escalated", version = 1, domain)]
    fn record_escalated(&mut self, actor: String, note: String, at_ms: i64) {
        self.status = ReviewStatus::Escalated;
        self.audit.push(AuditEntry {
            actor,
            action: "escalate".into(),
            note,
            at_ms,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_requires_moderator_and_records_audit() {
        let mut review = ModerationReview::default();
        review.open("r1", "webhook", "wh-1", "alice", 1).unwrap();
        assert!(review.approve("bob", &["user"], "ok", 2).is_err());
        review
            .escalate("mod", &["moderator"], "needs admin", 3)
            .unwrap();
        review.approve("admin", &["admin"], "ship it", 4).unwrap();
        assert_eq!(review.status, ReviewStatus::Approved);
        assert_eq!(review.audit.len(), 3);
        assert!(review.reject("admin", &["admin"], "no", 5).is_err());
    }
}
