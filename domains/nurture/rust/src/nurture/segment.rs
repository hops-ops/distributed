//! Declarative audience segments over contact fields.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use super::contact::{Contact, LifecycleStage};
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Predicate over lifecycle stage, tags, and activity timestamps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentPredicate {
    StageIs(LifecycleStage),
    HasTag(String),
    LacksTag(String),
    LastActivityAfter(i64),
    LastActivityBefore(i64),
    Unsubscribed(bool),
    And(Vec<SegmentPredicate>),
    Or(Vec<SegmentPredicate>),
    Not(Box<SegmentPredicate>),
}

impl SegmentPredicate {
    pub fn matches(&self, contact: &Contact) -> bool {
        match self {
            Self::StageIs(stage) => contact.stage == *stage,
            Self::HasTag(tag) => contact.tags.contains(tag),
            Self::LacksTag(tag) => !contact.tags.contains(tag),
            Self::LastActivityAfter(ts) => contact.last_activity_ms.is_some_and(|at| at > *ts),
            Self::LastActivityBefore(ts) => contact.last_activity_ms.is_some_and(|at| at < *ts),
            Self::Unsubscribed(flag) => contact.unsubscribed == *flag,
            Self::And(parts) => parts.iter().all(|part| part.matches(contact)),
            Self::Or(parts) => parts.iter().any(|part| part.matches(contact)),
            Self::Not(inner) => !inner.matches(contact),
        }
    }
}

/// Public segment state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct SegmentState {
    pub segment_id: String,
    pub org_id: String,
    pub name: String,
    pub predicate: SegmentPredicate,
}

/// Named audience rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "segment_id")]
pub struct Segment {
    #[serde(skip, default)]
    pub entity: Entity,
    pub segment_id: String,
    pub org_id: String,
    pub name: String,
    pub predicate: Option<SegmentPredicate>,
}

impl From<&Segment> for SegmentState {
    fn from(segment: &Segment) -> Self {
        Self {
            segment_id: segment.segment_id.clone(),
            org_id: segment.org_id.clone(),
            name: segment.name.clone(),
            predicate: segment
                .predicate
                .clone()
                .unwrap_or(SegmentPredicate::And(vec![])),
        }
    }
}

impl Segment {
    pub fn is_created(&self) -> bool {
        !self.segment_id.is_empty()
    }

    pub fn matches(&self, contact: &Contact) -> bool {
        self.predicate
            .as_ref()
            .is_some_and(|predicate| predicate.matches(contact))
    }
}

#[sourced(
    entity,
    events = "SegmentEvent",
    aggregate_type = "toolkit.segment",
    domain_state = SegmentState,
)]
impl Segment {
    pub fn define(
        &mut self,
        segment_id: impl Into<String>,
        org_id: impl Into<String>,
        name: impl Into<String>,
        predicate: SegmentPredicate,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("segment already exists"));
        }
        let segment_id = require_nonempty(&segment_id.into(), "segment_id")?;
        let org_id = require_nonempty(&org_id.into(), "org_id")?;
        let name = require_nonempty(&name.into(), "name")?;
        self.record_defined(segment_id, org_id, name, predicate)?;
        Ok(())
    }

    #[event("toolkit.segment.defined", version = 1, domain)]
    fn record_defined(
        &mut self,
        segment_id: String,
        org_id: String,
        name: String,
        predicate: SegmentPredicate,
    ) {
        self.entity.set_id(&segment_id);
        self.segment_id = segment_id;
        self.org_id = org_id;
        self.name = name;
        self.predicate = Some(predicate);
    }

    pub fn update(&mut self, predicate: SegmentPredicate) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("segment not found"));
        }
        if self.predicate.as_ref() == Some(&predicate) {
            return Ok(());
        }
        self.record_updated(predicate)?;
        Ok(())
    }

    #[event("toolkit.segment.updated", version = 1, domain)]
    fn record_updated(&mut self, predicate: SegmentPredicate) {
        self.predicate = Some(predicate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nurture::contact::Contact;

    #[test]
    fn segment_matches_stage_tags_and_activity() {
        let mut contact = Contact::default();
        contact
            .open("c1", "org-1", "a@example.com", None, LifecycleStage::Trial)
            .unwrap();
        contact.add_tag("webinar").unwrap();
        contact.record_activity(100).unwrap();

        let predicate = SegmentPredicate::And(vec![
            SegmentPredicate::StageIs(LifecycleStage::Trial),
            SegmentPredicate::HasTag("webinar".into()),
            SegmentPredicate::LastActivityAfter(50),
            SegmentPredicate::Unsubscribed(false),
        ]);
        assert!(predicate.matches(&contact));
        contact.unsubscribe().unwrap();
        assert!(!predicate.matches(&contact));
    }
}
