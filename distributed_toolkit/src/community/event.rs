//! Scheduled community events with RSVP, capacity, and waitlist promotion.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use serde::{Deserialize, Serialize};

use crate::community::board::CommunityActor;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// Event lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EventStatus {
    #[default]
    Scheduled,
    Cancelled,
}

impl EventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Cancelled => "cancelled",
        }
    }
}

/// RSVP choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RsvpStatus {
    Going,
    Maybe,
    Declined,
}

impl RsvpStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Going => "going",
            Self::Maybe => "maybe",
            Self::Declined => "declined",
        }
    }
}

/// One principal's RSVP. `waitlisted` is true when Going overflowed capacity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRsvp {
    pub principal_id: String,
    pub status: RsvpStatus,
    pub waitlisted: bool,
}

/// Public community-event state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct CommunityEventState {
    pub event_id: String,
    pub org_id: String,
    pub board_id: Option<String>,
    pub title: String,
    pub description: String,
    pub starts_at_ms: i64,
    pub ends_at_ms: i64,
    pub capacity: Option<u32>,
    pub status: String,
    pub rsvps: Vec<EventRsvp>,
}

/// Live session or meetup.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "event_id")]
pub struct CommunityEvent {
    #[serde(skip, default)]
    pub entity: Entity,
    pub event_id: String,
    pub org_id: String,
    pub board_id: Option<String>,
    pub title: String,
    pub description: String,
    pub starts_at_ms: i64,
    pub ends_at_ms: i64,
    pub capacity: Option<u32>,
    pub status: EventStatus,
    pub rsvps: Vec<EventRsvp>,
}

impl From<&CommunityEvent> for CommunityEventState {
    fn from(event: &CommunityEvent) -> Self {
        Self {
            event_id: event.event_id.clone(),
            org_id: event.org_id.clone(),
            board_id: event.board_id.clone(),
            title: event.title.clone(),
            description: event.description.clone(),
            starts_at_ms: event.starts_at_ms,
            ends_at_ms: event.ends_at_ms,
            capacity: event.capacity,
            status: event.status.as_str().into(),
            rsvps: event.rsvps.clone(),
        }
    }
}

impl CommunityEvent {
    pub fn is_created(&self) -> bool {
        !self.event_id.is_empty()
    }

    pub fn going_count(&self) -> u32 {
        self.rsvps
            .iter()
            .filter(|rsvp| rsvp.status == RsvpStatus::Going && !rsvp.waitlisted)
            .count() as u32
    }

    pub fn waitlist(&self) -> Vec<&str> {
        self.rsvps
            .iter()
            .filter(|rsvp| rsvp.status == RsvpStatus::Going && rsvp.waitlisted)
            .map(|rsvp| rsvp.principal_id.as_str())
            .collect()
    }

    fn rsvp_of(&self, principal_id: &str) -> Option<&EventRsvp> {
        self.rsvps
            .iter()
            .find(|rsvp| rsvp.principal_id == principal_id)
    }

    fn at_capacity(&self) -> bool {
        self.capacity
            .is_some_and(|capacity| self.going_count() >= capacity)
    }
}

fn require_host(actor: &CommunityActor) -> ToolkitResult<()> {
    if actor.is_admin || actor.is_moderator {
        Ok(())
    } else {
        Err(ToolkitError::rejected("moderator role required"))
    }
}

/// Create payload so `create` stays within clippy's argument limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateCommunityEvent {
    pub event_id: String,
    pub org_id: String,
    pub board_id: Option<String>,
    pub title: String,
    pub description: String,
    pub starts_at_ms: i64,
    pub ends_at_ms: i64,
    pub capacity: Option<u32>,
}

#[sourced(
    entity,
    events = "CommunityEventEvent",
    aggregate_type = "toolkit.community_event",
    domain_state = CommunityEventState,
)]
impl CommunityEvent {
    pub fn create(
        &mut self,
        spec: CreateCommunityEvent,
        actor: &CommunityActor,
    ) -> ToolkitResult<()> {
        if self.is_created() {
            return Err(ToolkitError::rejected("community event already exists"));
        }
        require_host(actor)?;
        let event_id = require_nonempty(&spec.event_id, "event_id")?;
        let org_id = require_nonempty(&spec.org_id, "org_id")?;
        let title = require_nonempty(&spec.title, "title")?;
        let description = spec.description.trim().to_string();
        if spec.ends_at_ms < spec.starts_at_ms {
            return Err(ToolkitError::rejected("ends_at_ms must be >= starts_at_ms"));
        }
        if spec.capacity == Some(0) {
            return Err(ToolkitError::rejected("capacity must be at least 1"));
        }
        let board_id = match spec.board_id {
            Some(board_id) => Some(require_nonempty(&board_id, "board_id")?),
            None => None,
        };
        self.record_created(CreateCommunityEvent {
            event_id,
            org_id,
            board_id,
            title,
            description,
            starts_at_ms: spec.starts_at_ms,
            ends_at_ms: spec.ends_at_ms,
            capacity: spec.capacity,
        })?;
        Ok(())
    }

    #[event("toolkit.community_event.created", version = 1, domain)]
    fn record_created(&mut self, spec: CreateCommunityEvent) {
        self.entity.set_id(&spec.event_id);
        self.event_id = spec.event_id;
        self.org_id = spec.org_id;
        self.board_id = spec.board_id;
        self.title = spec.title;
        self.description = spec.description;
        self.starts_at_ms = spec.starts_at_ms;
        self.ends_at_ms = spec.ends_at_ms;
        self.capacity = spec.capacity;
        self.status = EventStatus::Scheduled;
        self.rsvps = Vec::new();
    }

    pub fn rsvp(&mut self, actor: &CommunityActor, status: RsvpStatus) -> ToolkitResult<()> {
        self.require_open()?;
        let principal_id = require_nonempty(&actor.principal_id, "principal_id")?;
        let current = self.rsvp_of(&principal_id).cloned();
        let waitlisted = match status {
            RsvpStatus::Going => {
                let already_seated = current
                    .as_ref()
                    .is_some_and(|rsvp| rsvp.status == RsvpStatus::Going && !rsvp.waitlisted);
                if already_seated {
                    false
                } else if current
                    .as_ref()
                    .is_some_and(|rsvp| rsvp.status == RsvpStatus::Going && rsvp.waitlisted)
                {
                    true
                } else {
                    self.at_capacity()
                }
            }
            RsvpStatus::Maybe | RsvpStatus::Declined => false,
        };
        if current
            .as_ref()
            .is_some_and(|rsvp| rsvp.status == status && rsvp.waitlisted == waitlisted)
        {
            return Ok(());
        }
        let freed_seat = current
            .as_ref()
            .is_some_and(|rsvp| rsvp.status == RsvpStatus::Going && !rsvp.waitlisted)
            && (status != RsvpStatus::Going || waitlisted);
        self.record_rsvp_set(principal_id, status, waitlisted)?;
        if freed_seat {
            self.promote_next()?;
        }
        Ok(())
    }

    #[event("toolkit.community_event.rsvp_set", version = 1, domain)]
    fn record_rsvp_set(&mut self, principal_id: String, status: RsvpStatus, waitlisted: bool) {
        if let Some(existing) = self
            .rsvps
            .iter_mut()
            .find(|rsvp| rsvp.principal_id == principal_id)
        {
            existing.status = status;
            existing.waitlisted = waitlisted;
        } else {
            self.rsvps.push(EventRsvp {
                principal_id,
                status,
                waitlisted,
            });
        }
    }

    #[event("toolkit.community_event.waitlist_promoted", version = 1, domain)]
    fn record_waitlist_promoted(&mut self, principal_id: String) {
        if let Some(existing) = self
            .rsvps
            .iter_mut()
            .find(|rsvp| rsvp.principal_id == principal_id)
        {
            existing.status = RsvpStatus::Going;
            existing.waitlisted = false;
        }
    }

    pub fn cancel(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("community event not found"));
        }
        require_host(actor)?;
        if self.status == EventStatus::Cancelled {
            return Ok(());
        }
        self.record_cancelled()?;
        Ok(())
    }

    #[event("toolkit.community_event.cancelled", version = 1, domain)]
    fn record_cancelled(&mut self) {
        self.status = EventStatus::Cancelled;
    }

    fn promote_next(&mut self) -> ToolkitResult<()> {
        if self.at_capacity() {
            return Ok(());
        }
        let next = self
            .rsvps
            .iter()
            .find(|rsvp| rsvp.status == RsvpStatus::Going && rsvp.waitlisted)
            .map(|rsvp| rsvp.principal_id.clone());
        if let Some(principal_id) = next {
            self.record_waitlist_promoted(principal_id)?;
        }
        Ok(())
    }

    fn require_open(&self) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("community event not found"));
        }
        if self.status == EventStatus::Cancelled {
            return Err(ToolkitError::rejected("community event is cancelled"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> CommunityActor {
        CommunityActor {
            principal_id: "admin".into(),
            is_org_member: true,
            is_moderator: true,
            is_admin: true,
            entitlement_keys: Vec::new(),
        }
    }

    fn meetup(capacity: Option<u32>) -> CommunityEvent {
        let mut event = CommunityEvent::default();
        event
            .create(
                CreateCommunityEvent {
                    event_id: "e1".into(),
                    org_id: "org-1".into(),
                    board_id: Some("b1".into()),
                    title: "Office hours".into(),
                    description: "Live Q&A".into(),
                    starts_at_ms: 10,
                    ends_at_ms: 20,
                    capacity,
                },
                &host(),
            )
            .unwrap();
        event
    }

    #[test]
    fn rsvp_going_maybe_declined_are_idempotent() {
        let mut event = meetup(None);
        let alice = CommunityActor::member("alice");
        event.rsvp(&alice, RsvpStatus::Going).unwrap();
        let version = event.entity.version();
        event.rsvp(&alice, RsvpStatus::Going).unwrap();
        assert_eq!(event.entity.version(), version);
        event.rsvp(&alice, RsvpStatus::Maybe).unwrap();
        event.rsvp(&alice, RsvpStatus::Declined).unwrap();
        assert_eq!(event.going_count(), 0);
        assert_eq!(
            event.rsvp_of("alice").map(|rsvp| rsvp.status),
            Some(RsvpStatus::Declined)
        );
    }

    #[test]
    fn capacity_waitlists_and_promotes_on_decline() {
        let mut event = meetup(Some(1));
        event
            .rsvp(&CommunityActor::member("alice"), RsvpStatus::Going)
            .unwrap();
        event
            .rsvp(&CommunityActor::member("bob"), RsvpStatus::Going)
            .unwrap();
        event
            .rsvp(&CommunityActor::member("cara"), RsvpStatus::Going)
            .unwrap();
        assert_eq!(event.going_count(), 1);
        assert_eq!(event.waitlist(), vec!["bob", "cara"]);
        event
            .rsvp(&CommunityActor::member("alice"), RsvpStatus::Declined)
            .unwrap();
        assert_eq!(event.going_count(), 1);
        assert_eq!(
            event
                .rsvp_of("bob")
                .map(|rsvp| (rsvp.status, rsvp.waitlisted)),
            Some((RsvpStatus::Going, false))
        );
        assert_eq!(event.waitlist(), vec!["cara"]);
        event.cancel(&host()).unwrap();
        event.cancel(&host()).unwrap();
        assert!(event
            .rsvp(&CommunityActor::member("dan"), RsvpStatus::Going)
            .is_err());
    }
}
