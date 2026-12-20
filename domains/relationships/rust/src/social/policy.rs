//! Portable social graph and directional block/mute rules.
//!
//! Web apps and games share these checks. The persisted owner of friendship,
//! blocks, and mutes is [`crate::social::Relationship`]. Channel settings stay
//! on [`crate::communication::CommunicationPreferences`]. Game rewards stay
//! outside this module.

use crate::error::{require_id, LIST_MAX};

/// Snapshot of one principal's directional safety lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SocialSafety {
    /// Principal these lists belong to.
    pub player_id: String,
    /// Players this principal blocked.
    pub blocked: Vec<String>,
    /// Players this principal muted.
    pub muted: Vec<String>,
    /// Confirmed friends.
    pub friends: Vec<String>,
}

impl SocialSafety {
    /// Build a policy snapshot from the relationship lists.
    pub fn new(
        player_id: impl Into<String>,
        blocked: Vec<String>,
        muted: Vec<String>,
        friends: Vec<String>,
    ) -> Self {
        Self {
            player_id: player_id.into(),
            blocked,
            muted,
            friends,
        }
    }

    /// True when this principal blocked `target_id`.
    pub fn blocks(&self, target_id: &str) -> bool {
        self.blocked.iter().any(|id| id == target_id)
    }

    /// True when this principal muted `target_id`.
    pub fn mutes(&self, target_id: &str) -> bool {
        self.muted.iter().any(|id| id == target_id)
    }

    /// True when `target_id` is a confirmed friend.
    pub fn is_friend(&self, target_id: &str) -> bool {
        self.friends.iter().any(|id| id == target_id)
    }
}

/// Reject a self-target and return the normalized id.
pub fn require_other(principal: &str, target_id: &str) -> Result<String, String> {
    let target = require_id("target_id", target_id)?;
    if target == principal {
        return Err("cannot target yourself".into());
    }
    Ok(target)
}

/// True when another id may be added to a block or mute list.
pub fn can_add(list: &[String], target_id: &str) -> Result<(), String> {
    if list.iter().any(|id| id == target_id) {
        return Ok(());
    }
    if list.len() >= LIST_MAX {
        return Err(format!("at most {LIST_MAX} entries"));
    }
    Ok(())
}

/// An invitation is refused when either side blocked the other.
pub fn invitation_allowed(inviter: &SocialSafety, invitee: &SocialSafety) -> bool {
    !inviter.blocks(&invitee.player_id) && !invitee.blocks(&inviter.player_id)
}

/// Direct chat is refused when the recipient blocked or muted the sender,
/// or when the recipient turned whispers off.
pub fn whisper_allowed(recipient: &SocialSafety, sender_id: &str, allow_whispers: bool) -> bool {
    allow_whispers && !recipient.blocks(sender_id) && !recipient.mutes(sender_id)
}

/// Voice is refused when the listener blocked or muted the speaker.
pub fn voice_allowed(listener: &SocialSafety, speaker_id: &str) -> bool {
    !listener.blocks(speaker_id) && !listener.mutes(speaker_id)
}

/// Copy legacy communication-preference blocks into the relationship owner.
/// Existing relationship blocks are kept. Returns ids that still need a write.
pub fn reconcile_blocks(
    relationship_blocked: &[String],
    preference_blocked: &[String],
) -> Vec<String> {
    preference_blocked
        .iter()
        .filter(|id| !relationship_blocked.iter().any(|held| held == *id))
        .cloned()
        .collect()
}
