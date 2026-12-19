//! Idempotent emoji reactions on posts and comments.

use distributed::domain_event::DomainState;
use distributed::{sourced, Entity, Snapshot};
use distributed_identity::crypto::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::community::board::CommunityActor;
use crate::error::{require_nonempty, ToolkitError, ToolkitResult};

/// What the reaction is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReactionTargetKind {
    #[default]
    Post,
    Comment,
}

impl ReactionTargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Post => "post",
            Self::Comment => "comment",
        }
    }
}

/// Public reaction state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, DomainState)]
#[domain_state(version = 1)]
pub struct ReactionState {
    pub reaction_id: String,
    pub principal_id: String,
    pub target_kind: String,
    pub target_id: String,
    pub emoji: String,
    pub active: bool,
}

/// One `(principal_id, target_id, emoji)` reaction.
#[derive(Debug, Clone, Default, Serialize, Deserialize, Snapshot)]
#[snapshot(id = "reaction_id")]
pub struct Reaction {
    #[serde(skip, default)]
    pub entity: Entity,
    pub reaction_id: String,
    pub principal_id: String,
    pub target_kind: ReactionTargetKind,
    pub target_id: String,
    pub emoji: String,
    pub active: bool,
}

impl From<&Reaction> for ReactionState {
    fn from(reaction: &Reaction) -> Self {
        Self {
            reaction_id: reaction.reaction_id.clone(),
            principal_id: reaction.principal_id.clone(),
            target_kind: reaction.target_kind.as_str().into(),
            target_id: reaction.target_id.clone(),
            emoji: reaction.emoji.clone(),
            active: reaction.active,
        }
    }
}

impl Reaction {
    pub fn is_created(&self) -> bool {
        !self.reaction_id.is_empty()
    }
}

/// Deterministic stream id for `(principal_id, target_id, emoji)`.
pub fn reaction_id_for(principal_id: &str, target_id: &str, emoji: &str) -> String {
    let mut bytes = Vec::with_capacity(principal_id.len() + target_id.len() + emoji.len() + 2);
    bytes.extend_from_slice(principal_id.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(target_id.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(emoji.as_bytes());
    sha256_hex(&bytes)
}

#[sourced(
    entity,
    events = "ReactionEvent",
    aggregate_type = "toolkit.reaction",
    domain_state = ReactionState,
)]
impl Reaction {
    /// Add the reaction. Re-adding an active reaction is a no-op.
    pub fn add(
        &mut self,
        actor: &CommunityActor,
        target_kind: ReactionTargetKind,
        target_id: impl Into<String>,
        emoji: impl Into<String>,
    ) -> ToolkitResult<()> {
        let principal_id = require_nonempty(&actor.principal_id, "principal_id")?;
        let target_id = require_nonempty(&target_id.into(), "target_id")?;
        let emoji = require_nonempty(&emoji.into(), "emoji")?;
        let reaction_id = reaction_id_for(&principal_id, &target_id, &emoji);
        if !self.is_created() {
            self.record_added(reaction_id, principal_id, target_kind, target_id, emoji)?;
            return Ok(());
        }
        if self.reaction_id != reaction_id {
            return Err(ToolkitError::rejected(
                "reaction stream does not match principal/target/emoji",
            ));
        }
        if self.active {
            return Ok(());
        }
        self.record_added(reaction_id, principal_id, target_kind, target_id, emoji)?;
        Ok(())
    }

    #[event("toolkit.reaction.added", version = 1, domain)]
    fn record_added(
        &mut self,
        reaction_id: String,
        principal_id: String,
        target_kind: ReactionTargetKind,
        target_id: String,
        emoji: String,
    ) {
        self.entity.set_id(&reaction_id);
        self.reaction_id = reaction_id;
        self.principal_id = principal_id;
        self.target_kind = target_kind;
        self.target_id = target_id;
        self.emoji = emoji;
        self.active = true;
    }

    /// Remove the reaction. Removing an inactive reaction is a no-op.
    pub fn remove(&mut self, actor: &CommunityActor) -> ToolkitResult<()> {
        if !self.is_created() {
            return Err(ToolkitError::rejected("reaction not found"));
        }
        if actor.principal_id != self.principal_id && !(actor.is_moderator || actor.is_admin) {
            return Err(ToolkitError::rejected("not the reaction owner"));
        }
        if !self.active {
            return Ok(());
        }
        self.record_removed()?;
        Ok(())
    }

    #[event("toolkit.reaction.removed", version = 1, domain)]
    fn record_removed(&mut self) {
        self.active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_remove_are_idempotent_per_principal_target_emoji() {
        let actor = CommunityActor::member("alice");
        let mut reaction = Reaction::default();
        reaction
            .add(&actor, ReactionTargetKind::Post, "p1", "👍")
            .unwrap();
        let id = reaction.reaction_id.clone();
        assert_eq!(id, reaction_id_for("alice", "p1", "👍"));
        let version = reaction.entity.version();
        reaction
            .add(&actor, ReactionTargetKind::Post, "p1", "👍")
            .unwrap();
        assert_eq!(reaction.entity.version(), version);
        reaction.remove(&actor).unwrap();
        reaction.remove(&actor).unwrap();
        assert!(!reaction.active);
        reaction
            .add(&actor, ReactionTargetKind::Post, "p1", "👍")
            .unwrap();
        assert!(reaction.active);
        assert_ne!(
            reaction_id_for("alice", "p1", "👍"),
            reaction_id_for("alice", "p1", "🔥")
        );
        assert!(reaction.remove(&CommunityActor::member("bob")).is_err());
    }
}
