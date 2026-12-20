//! Proximity voice control plane: channels, participant state, a
//! hearing-radius router over [`crate::world::chunk_grid`], and a
//! pluggable [`VoiceRoomProvider`] (in-memory for tests; LiveKit JWTs
//! with the `voice` feature).
//!
//! The router never carries audio. Each tick it builds a
//! [`VoiceSubscriptionPlan`] per listener — which speakers are audible,
//! at what gain, via proximity or party/guild radio — and
//! [`compute_subscription_delta`] so an SFU only updates tracks that
//! changed. Spatial panning of those tracks is [`crate::spatial_audio`].

mod provider;
mod router;
mod safety;

pub use provider::{
    InMemoryVoiceProvider, VoiceProviderError, VoiceRoomProvider, VoiceRoomToken,
    VoiceSubscriptionSync, VoiceTokenRequest, VoiceTrackUpdate,
};
#[cfg(feature = "voice")]
pub use provider::{LiveKitSubscriptionUpdate, LiveKitVoiceProvider};
pub use router::{
    compute_subscription_delta, AudibleSpeaker, HearVia, HearingConfig, OcclusionHint,
    ProximityVoiceRouter, VoiceParticipantState, VoicePresence, VoiceSubscriptionDelta,
    VoiceSubscriptionPlan,
};
pub use safety::{SharedVoiceSafety, SubscriptionGate, VoiceSafetyPolicy};

use serde::{Deserialize, Serialize};

/// Where a participant is transmitting / listening.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VoiceChannel {
    /// Local hearing around a zone / chunk (`zone_id` is the proximity room).
    Proximity {
        /// Zone or chunk id the speaker is in.
        zone_id: String,
    },
    /// Party radio (not distance-limited).
    Party {
        /// Party id.
        party_id: String,
    },
    /// Squad radio (not distance-limited).
    Squad {
        /// Squad id.
        squad_id: String,
    },
    /// Guild radio (not distance-limited).
    Guild {
        /// Guild id.
        guild_id: String,
    },
    /// World-wide broadcast channel.
    Global,
}

impl VoiceChannel {
    /// True for party / squad / guild / global (radio, not spatial).
    pub fn is_radio(&self) -> bool {
        !matches!(self, Self::Proximity { .. })
    }
}
