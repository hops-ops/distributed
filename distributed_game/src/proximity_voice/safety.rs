//! Shared block and mute policy consumed by the voice router.
//!
//! Hosts fill this from the game toolkit's relationship lists
//! (`blocked`, directional `muted`) and sanction mute. The router asks
//! the policy before a speaker is planned. SFU delivery and browser audio
//! stay behind their adapters.

use std::collections::{HashMap, HashSet};

/// Whether `listener` may hear `speaker`.
pub trait VoiceSafetyPolicy: Send + Sync {
    /// Listener has blocked the speaker.
    fn blocked(&self, listener_id: &str, speaker_id: &str) -> bool;
    /// Listener muted the speaker in one direction.
    fn muted(&self, listener_id: &str, speaker_id: &str) -> bool;
    /// Speaker has an active voice-mute sanction.
    fn speaker_sanctioned(&self, speaker_id: &str) -> bool;
}

/// Snapshot of the shared block / mute / sanction lists.
#[derive(Clone, Debug, Default)]
pub struct SharedVoiceSafety {
    blocked: HashMap<String, HashSet<String>>,
    muted: HashMap<String, HashSet<String>>,
    sanctioned: HashSet<String>,
}

impl SharedVoiceSafety {
    /// Empty policy.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record that `listener` blocked `speaker`.
    pub fn block(&mut self, listener: impl Into<String>, speaker: impl Into<String>) {
        self.blocked
            .entry(listener.into())
            .or_default()
            .insert(speaker.into());
    }

    /// Record that `listener` muted `speaker` (one direction).
    pub fn mute(&mut self, listener: impl Into<String>, speaker: impl Into<String>) {
        self.muted
            .entry(listener.into())
            .or_default()
            .insert(speaker.into());
    }

    /// Record an active voice-mute sanction.
    pub fn sanction(&mut self, speaker: impl Into<String>) {
        self.sanctioned.insert(speaker.into());
    }
}

impl VoiceSafetyPolicy for SharedVoiceSafety {
    fn blocked(&self, listener_id: &str, speaker_id: &str) -> bool {
        self.blocked
            .get(listener_id)
            .is_some_and(|set| set.contains(speaker_id))
    }

    fn muted(&self, listener_id: &str, speaker_id: &str) -> bool {
        self.muted
            .get(listener_id)
            .is_some_and(|set| set.contains(speaker_id))
    }

    fn speaker_sanctioned(&self, speaker_id: &str) -> bool {
        self.sanctioned.contains(speaker_id)
    }
}

/// Applies subscription plans in generation order.
///
/// A reply from an older generation is dropped, and a blocked speaker is
/// never restored by a late subscribe.
#[derive(Clone, Debug, Default)]
pub struct SubscriptionGate {
    generation: u64,
    blocked: HashSet<String>,
}

impl SubscriptionGate {
    /// Gate with no applied plan yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Speakers that must stay unsubscribed.
    pub fn set_blocked(&mut self, speakers: impl IntoIterator<Item = String>) {
        self.blocked = speakers.into_iter().collect();
    }

    /// Accept `generation` when it is newer than the last applied plan.
    /// Returns the speakers that may be subscribed after dropping blocked ids.
    pub fn accept(&mut self, generation: u64, subscribe: &[String]) -> Option<Vec<String>> {
        if generation <= self.generation {
            return None;
        }
        self.generation = generation;
        Some(
            subscribe
                .iter()
                .filter(|speaker| !self.blocked.contains(*speaker))
                .cloned()
                .collect(),
        )
    }
}
