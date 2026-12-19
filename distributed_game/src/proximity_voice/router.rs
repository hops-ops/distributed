//! Hearing-radius router: chunk-grid scoped proximity plus party/guild radio.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::VoiceChannel;
use crate::spatial_audio::{compute_distance_gain, distance, DistanceModel};
use crate::world::chunk_grid::{ChunkGrid, DEFAULT_OBSERVE_RADIUS};
#[cfg(feature = "cell")]
use crate::world::player_presence::{PlayerPresence, STATUS_OFFLINE};
#[cfg(not(feature = "cell"))]
const STATUS_OFFLINE: &str = "offline";

/// Default hearing radius (world units).
pub const DEFAULT_MAX_DISTANCE: f32 = 32.0;
/// Default reference distance for attenuation.
pub const DEFAULT_REF_DISTANCE: f32 = 1.0;
/// Default rolloff.
pub const DEFAULT_ROLLOFF: f32 = 1.0;
/// Radio channels play at this gain (no spatial falloff).
pub const RADIO_GAIN: f32 = 1.0;

/// Per-listener hearing curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HearingConfig {
    /// Hard cutoff for proximity (world units).
    pub max_distance: f32,
    /// Distance at which attenuation begins.
    pub ref_distance: f32,
    /// Attenuation slope past `ref_distance`.
    pub rolloff_factor: f32,
    /// When false, this participant neither hears nor emits proximity voice.
    pub allow_proximity: bool,
    /// Distance model used for proximity gain.
    pub distance_model: DistanceModel,
}

impl Default for HearingConfig {
    fn default() -> Self {
        Self {
            max_distance: DEFAULT_MAX_DISTANCE,
            ref_distance: DEFAULT_REF_DISTANCE,
            rolloff_factor: DEFAULT_ROLLOFF,
            allow_proximity: true,
            distance_model: DistanceModel::Inverse,
        }
    }
}

/// One participant the router can hear or be heard by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceParticipantState {
    /// Principal / player id.
    pub player_id: String,
    /// World position `[x, y, z]`. Chunk lookup uses `x` and `z` (Y-up).
    pub position: [f32; 3],
    /// Currently transmitting.
    pub is_speaking: bool,
    /// Local mute (the player muted themselves).
    pub is_self_muted: bool,
    /// Moderator / server mute.
    pub is_server_muted: bool,
    /// Channels this participant is joined to.
    pub active_channels: Vec<VoiceChannel>,
    /// Speakers this listener refuses to hear.
    pub blocked_players: Vec<String>,
    /// Hearing curve and proximity opt-in.
    pub hearing_config: HearingConfig,
}

impl VoiceParticipantState {
    /// A participant at `position` on the proximity channel of `zone_id`.
    pub fn new(
        player_id: impl Into<String>,
        position: [f32; 3],
        zone_id: impl Into<String>,
    ) -> Self {
        Self {
            player_id: player_id.into(),
            position,
            is_speaking: true,
            is_self_muted: false,
            is_server_muted: false,
            active_channels: vec![VoiceChannel::Proximity {
                zone_id: zone_id.into(),
            }],
            blocked_players: Vec::new(),
            hearing_config: HearingConfig::default(),
        }
    }

    fn muted_as_speaker(&self) -> bool {
        self.is_self_muted || self.is_server_muted
    }

    fn proximity_zone(&self) -> Option<&str> {
        self.active_channels
            .iter()
            .find_map(|channel| match channel {
                VoiceChannel::Proximity { zone_id } => Some(zone_id.as_str()),
                _ => None,
            })
    }
}

/// Coarse presence the router uses to drop offline speakers. Built from
/// [`PlayerPresence`] when the `cell` feature is on, or supplied by the host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoicePresence {
    /// Principal.
    pub player_id: String,
    /// Zone the presence cell last recorded.
    pub zone_id: String,
    /// False when the presence status is offline.
    pub online: bool,
}

impl VoicePresence {
    /// Snapshot a [`PlayerPresence`] cell. `None` when the cell has no
    /// transition yet.
    #[cfg(feature = "cell")]
    pub fn from_player_presence(
        player_id: impl Into<String>,
        presence: &PlayerPresence,
    ) -> Option<Self> {
        let current = presence.current()?;
        Some(Self {
            player_id: player_id.into(),
            zone_id: current.zone.clone(),
            online: current.status != STATUS_OFFLINE,
        })
    }

    /// Build from a presence status string (`online` / `away` / `offline`).
    pub fn from_status(
        player_id: impl Into<String>,
        zone_id: impl Into<String>,
        status: &str,
    ) -> Self {
        Self {
            player_id: player_id.into(),
            zone_id: zone_id.into(),
            online: status != STATUS_OFFLINE,
        }
    }
}

/// How the listener hears this speaker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HearVia {
    /// Spatial proximity (distance-attenuated).
    Proximity,
    /// Shared party channel.
    Party,
    /// Shared squad channel.
    Squad,
    /// Shared guild channel.
    Guild,
    /// Global channel.
    Global,
}

/// Coarse occlusion hint for the client spatializer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcclusionHint {
    /// Clear line of hearing.
    #[default]
    None,
    /// Different chunk, or a host-marked partial occluder.
    Partial,
    /// Host-marked fully occluded pair.
    Full,
}

/// One audible speaker in a listener's plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudibleSpeaker {
    /// Speaker id.
    pub speaker_id: String,
    /// Distance in world units (`0` for radio-only when positions coincide).
    pub distance: f32,
    /// Linear gain in `0..=1`.
    pub gain: f32,
    /// Occlusion hint for the client.
    pub occlusion: OcclusionHint,
    /// Why this speaker is in the plan.
    pub hear_via: HearVia,
}

/// Who one listener should subscribe to this tick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceSubscriptionPlan {
    /// Listener this plan belongs to.
    pub listener_id: String,
    /// Audible speakers, ordered by `speaker_id`.
    pub speakers: Vec<AudibleSpeaker>,
}

/// Track-subscription changes between two plans.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceSubscriptionDelta {
    /// Newly audible speakers.
    pub subscribe: Vec<AudibleSpeaker>,
    /// Speakers that dropped out (ids).
    pub unsubscribe: Vec<String>,
    /// Still audible, but gain / via / occlusion changed.
    pub update: Vec<AudibleSpeaker>,
}

impl VoiceSubscriptionDelta {
    /// True when the SFU has nothing to do.
    pub fn is_empty(&self) -> bool {
        self.subscribe.is_empty() && self.unsubscribe.is_empty() && self.update.is_empty()
    }
}

/// Diff `previous` against `next` so the SFU only touches changed tracks.
pub fn compute_subscription_delta(
    previous: &VoiceSubscriptionPlan,
    next: &VoiceSubscriptionPlan,
) -> VoiceSubscriptionDelta {
    let prev: BTreeMap<&str, &AudibleSpeaker> = previous
        .speakers
        .iter()
        .map(|s| (s.speaker_id.as_str(), s))
        .collect();
    let nxt: BTreeMap<&str, &AudibleSpeaker> = next
        .speakers
        .iter()
        .map(|s| (s.speaker_id.as_str(), s))
        .collect();
    let mut delta = VoiceSubscriptionDelta::default();
    for (id, speaker) in &nxt {
        match prev.get(id) {
            None => delta.subscribe.push((*speaker).clone()),
            Some(old) if speaker_changed(old, speaker) => delta.update.push((*speaker).clone()),
            Some(_) => {}
        }
    }
    for id in prev.keys() {
        if !nxt.contains_key(id) {
            delta.unsubscribe.push((*id).to_string());
        }
    }
    delta
}

fn speaker_changed(a: &AudibleSpeaker, b: &AudibleSpeaker) -> bool {
    a.hear_via != b.hear_via
        || a.occlusion != b.occlusion
        || (a.gain - b.gain).abs() > 1e-4
        || (a.distance - b.distance).abs() > 1e-3
}

/// Builds per-listener subscription plans from participants, optional
/// presence, and a chunk grid.
#[derive(Clone)]
pub struct ProximityVoiceRouter {
    grid: ChunkGrid,
    observe_radius: u32,
    sanctioned: HashSet<String>,
    presence: HashMap<String, VoicePresence>,
    occluded: HashSet<(String, String)>,
    safety: Option<std::sync::Arc<dyn super::safety::VoiceSafetyPolicy>>,
}

impl ProximityVoiceRouter {
    /// Router over `grid`. Proximity candidates are limited to the
    /// listener's chunk neighbourhood.
    pub fn new(grid: ChunkGrid) -> Self {
        Self {
            grid,
            observe_radius: DEFAULT_OBSERVE_RADIUS,
            sanctioned: HashSet::new(),
            presence: HashMap::new(),
            occluded: HashSet::new(),
            safety: None,
        }
    }

    /// Consume the shared block / mute policy.
    pub fn with_safety(
        mut self,
        safety: std::sync::Arc<dyn super::safety::VoiceSafetyPolicy>,
    ) -> Self {
        self.safety = Some(safety);
        self
    }

    /// Neighbourhood radius used to scope proximity (clamped by the grid).
    pub fn with_observe_radius(mut self, radius: u32) -> Self {
        self.observe_radius = radius;
        self
    }

    /// Players with an active voice-mute sanction (cannot be heard).
    pub fn set_sanctioned(&mut self, player_ids: impl IntoIterator<Item = String>) {
        self.sanctioned = player_ids.into_iter().collect();
    }

    /// Replace the presence snapshot used to drop offline speakers.
    pub fn set_presence(&mut self, records: impl IntoIterator<Item = VoicePresence>) {
        self.presence = records
            .into_iter()
            .map(|record| (record.player_id.clone(), record))
            .collect();
    }

    /// Mark a listener/speaker pair as fully occluded.
    pub fn set_occluded_pair(
        &mut self,
        listener_id: impl Into<String>,
        speaker_id: impl Into<String>,
    ) {
        self.occluded
            .insert((listener_id.into(), speaker_id.into()));
    }

    /// Plan for every participant (each is a listener).
    pub fn plan_all(&self, participants: &[VoiceParticipantState]) -> Vec<VoiceSubscriptionPlan> {
        participants
            .iter()
            .map(|listener| self.plan_for(listener, participants))
            .collect()
    }

    /// Plan for one listener against the current participant set.
    pub fn plan_for(
        &self,
        listener: &VoiceParticipantState,
        participants: &[VoiceParticipantState],
    ) -> VoiceSubscriptionPlan {
        let mut speakers = Vec::new();
        let listener_chunk = self.chunk_of(listener.position);
        let neighborhood: BTreeSet<_> = listener_chunk
            .map(|chunk| {
                self.grid
                    .neighborhood(chunk, self.observe_radius)
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default();

        for speaker in participants {
            if speaker.player_id == listener.player_id {
                continue;
            }
            if let Some(audible) = self.audible(listener, speaker, &neighborhood) {
                speakers.push(audible);
            }
        }
        speakers.sort_by(|a, b| a.speaker_id.cmp(&b.speaker_id));
        VoiceSubscriptionPlan {
            listener_id: listener.player_id.clone(),
            speakers,
        }
    }

    fn audible(
        &self,
        listener: &VoiceParticipantState,
        speaker: &VoiceParticipantState,
        neighborhood: &BTreeSet<crate::world::chunk_grid::ChunkCoord>,
    ) -> Option<AudibleSpeaker> {
        if speaker.muted_as_speaker() {
            return None;
        }
        if self.sanctioned.contains(&speaker.player_id) {
            return None;
        }
        if listener
            .blocked_players
            .iter()
            .any(|id| id == &speaker.player_id)
        {
            return None;
        }
        if let Some(safety) = &self.safety {
            if safety.blocked(&listener.player_id, &speaker.player_id)
                || safety.muted(&listener.player_id, &speaker.player_id)
                || safety.speaker_sanctioned(&speaker.player_id)
            {
                return None;
            }
        }
        if let Some(presence) = self.presence.get(&speaker.player_id) {
            if !presence.online {
                return None;
            }
        }

        let dist = distance(listener.position, speaker.position);
        if let Some(via) = shared_radio(listener, speaker) {
            return Some(AudibleSpeaker {
                speaker_id: speaker.player_id.clone(),
                distance: dist,
                gain: RADIO_GAIN,
                occlusion: OcclusionHint::None,
                hear_via: via,
            });
        }

        if !listener.hearing_config.allow_proximity || !speaker.hearing_config.allow_proximity {
            return None;
        }
        let listener_zone = listener.proximity_zone()?;
        let speaker_zone = speaker.proximity_zone()?;
        if listener_zone != speaker_zone {
            // Adjacent chunks still share hearing: both must be on *a*
            // proximity channel, and the speaker must sit in the listener's
            // chunk neighbourhood. Zone ids may differ across a border.
            if listener_chunk_mismatch(self, listener, speaker, neighborhood) {
                return None;
            }
        } else if listener_chunk_mismatch(self, listener, speaker, neighborhood) {
            return None;
        }

        let max_distance = listener.hearing_config.max_distance;
        if !dist.is_finite() || dist > max_distance {
            return None;
        }
        let gain = compute_distance_gain(
            dist,
            listener.hearing_config.ref_distance,
            listener.hearing_config.max_distance,
            listener.hearing_config.rolloff_factor,
            listener.hearing_config.distance_model,
        );
        if gain <= 0.0 {
            return None;
        }
        Some(AudibleSpeaker {
            speaker_id: speaker.player_id.clone(),
            distance: dist,
            gain,
            occlusion: self.occlusion_for(listener, speaker),
            hear_via: HearVia::Proximity,
        })
    }

    fn occlusion_for(
        &self,
        listener: &VoiceParticipantState,
        speaker: &VoiceParticipantState,
    ) -> OcclusionHint {
        if self
            .occluded
            .contains(&(listener.player_id.clone(), speaker.player_id.clone()))
        {
            return OcclusionHint::Full;
        }
        match (
            self.chunk_of(listener.position),
            self.chunk_of(speaker.position),
        ) {
            (Some(a), Some(b)) if a != b => OcclusionHint::Partial,
            _ => OcclusionHint::None,
        }
    }

    fn chunk_of(&self, position: [f32; 3]) -> Option<crate::world::chunk_grid::ChunkCoord> {
        self.grid.chunk_at(position[0], position[2]).ok()
    }
}

fn listener_chunk_mismatch(
    router: &ProximityVoiceRouter,
    listener: &VoiceParticipantState,
    speaker: &VoiceParticipantState,
    neighborhood: &BTreeSet<crate::world::chunk_grid::ChunkCoord>,
) -> bool {
    let _ = listener;
    match router.chunk_of(speaker.position) {
        Some(chunk) => !neighborhood.is_empty() && !neighborhood.contains(&chunk),
        None => true,
    }
}

fn shared_radio(
    listener: &VoiceParticipantState,
    speaker: &VoiceParticipantState,
) -> Option<HearVia> {
    for channel in &listener.active_channels {
        if !speaker.active_channels.contains(channel) {
            continue;
        }
        match channel {
            VoiceChannel::Party { .. } => return Some(HearVia::Party),
            VoiceChannel::Squad { .. } => return Some(HearVia::Squad),
            VoiceChannel::Guild { .. } => return Some(HearVia::Guild),
            VoiceChannel::Global => return Some(HearVia::Global),
            VoiceChannel::Proximity { .. } => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::chunk_grid::ChunkGrid;

    fn grid() -> ChunkGrid {
        ChunkGrid::new(32.0).unwrap()
    }

    fn router() -> ProximityVoiceRouter {
        ProximityVoiceRouter::new(grid())
    }

    fn player(id: &str, x: f32, z: f32) -> VoiceParticipantState {
        VoiceParticipantState::new(id, [x, 0.0, z], "chunk.0.0")
    }

    #[test]
    fn distance_cutoff_drops_speakers_beyond_max_distance() {
        let listener = player("alice", 0.0, 0.0);
        let near = player("bob", 4.0, 0.0);
        let far = player("cara", 40.0, 0.0);
        let plan = router().plan_for(&listener, &[listener.clone(), near, far]);
        assert_eq!(plan.speakers.len(), 1);
        assert_eq!(plan.speakers[0].speaker_id, "bob");
        assert_eq!(plan.speakers[0].hear_via, HearVia::Proximity);
        assert!(plan.speakers[0].gain < 1.0);
    }

    #[test]
    fn chunk_grid_scoping_ignores_speakers_outside_the_neighbourhood() {
        // chunk_size 32, radius 1: speaker at x=80 is chunk (2, 0), outside
        // the 3×3 around (0, 0). Give them a huge hearing radius so only
        // chunk scoping can exclude them.
        let mut listener = player("alice", 1.0, 1.0);
        listener.hearing_config.max_distance = 200.0;
        let mut far_chunk = player("zed", 80.0, 1.0);
        far_chunk.hearing_config.max_distance = 200.0;
        far_chunk.active_channels = vec![VoiceChannel::Proximity {
            zone_id: "chunk.2.0".into(),
        }];
        let plan = router().plan_for(&listener, &[listener.clone(), far_chunk]);
        assert!(plan.speakers.is_empty(), "{plan:?}");
    }

    #[test]
    fn adjacent_chunk_speakers_inside_radius_are_audible() {
        let mut listener = player("alice", 31.0, 1.0);
        listener.hearing_config.max_distance = 32.0;
        let mut neighbour = player("bob", 33.0, 1.0);
        neighbour.active_channels = vec![VoiceChannel::Proximity {
            zone_id: "chunk.1.0".into(),
        }];
        let plan = router().plan_for(&listener, &[listener.clone(), neighbour]);
        assert_eq!(plan.speakers.len(), 1);
        assert_eq!(plan.speakers[0].occlusion, OcclusionHint::Partial);
    }

    #[test]
    fn blocked_muted_and_sanctioned_speakers_are_excluded() {
        let mut listener = player("alice", 0.0, 0.0);
        listener.blocked_players.push("bob".into());
        let bob = player("bob", 2.0, 0.0);
        let mut cara = player("cara", 2.0, 0.0);
        cara.is_self_muted = true;
        let mut dan = player("dan", 2.0, 0.0);
        dan.is_server_muted = true;
        let eve = player("eve", 2.0, 0.0);
        let mut router = router();
        router.set_sanctioned(["eve".into()]);
        let plan = router.plan_for(&listener, &[listener.clone(), bob, cara, dan, eve]);
        assert!(plan.speakers.is_empty(), "{plan:?}");
    }

    #[test]
    fn proximity_disabled_on_either_side_blocks_spatial_hearing() {
        let mut listener = player("alice", 0.0, 0.0);
        listener.hearing_config.allow_proximity = false;
        let bob = player("bob", 2.0, 0.0);
        let plan = router().plan_for(&listener, &[listener.clone(), bob.clone()]);
        assert!(plan.speakers.is_empty());

        let listener = player("alice", 0.0, 0.0);
        let mut bob = bob;
        bob.hearing_config.allow_proximity = false;
        let plan = router().plan_for(&listener, &[listener.clone(), bob]);
        assert!(plan.speakers.is_empty());
    }

    #[test]
    fn party_radio_overrides_distance_cutoff() {
        let mut listener = player("alice", 0.0, 0.0);
        listener.active_channels.push(VoiceChannel::Party {
            party_id: "raid".into(),
        });
        let mut far = player("bob", 80.0, 0.0);
        far.active_channels.push(VoiceChannel::Party {
            party_id: "raid".into(),
        });
        let plan = router().plan_for(&listener, &[listener.clone(), far]);
        assert_eq!(plan.speakers.len(), 1);
        assert_eq!(plan.speakers[0].hear_via, HearVia::Party);
        assert_eq!(plan.speakers[0].gain, RADIO_GAIN);
    }

    #[test]
    fn guild_radio_does_not_leak_to_non_members() {
        let mut listener = player("alice", 0.0, 0.0);
        listener.active_channels.push(VoiceChannel::Guild {
            guild_id: "owls".into(),
        });
        let far = player("bob", 80.0, 0.0);
        let plan = router().plan_for(&listener, &[listener.clone(), far]);
        assert!(plan.speakers.is_empty());
    }

    #[test]
    fn offline_presence_drops_the_speaker() {
        let listener = player("alice", 0.0, 0.0);
        let bob = player("bob", 2.0, 0.0);
        let mut router = router();
        router.set_presence([VoicePresence {
            player_id: "bob".into(),
            zone_id: "chunk.0.0".into(),
            online: false,
        }]);
        let plan = router.plan_for(&listener, &[listener.clone(), bob]);
        assert!(plan.speakers.is_empty());
    }

    #[test]
    fn subscription_delta_reports_subscribe_update_and_unsubscribe() {
        let previous = VoiceSubscriptionPlan {
            listener_id: "alice".into(),
            speakers: vec![
                AudibleSpeaker {
                    speaker_id: "bob".into(),
                    distance: 2.0,
                    gain: 0.8,
                    occlusion: OcclusionHint::None,
                    hear_via: HearVia::Proximity,
                },
                AudibleSpeaker {
                    speaker_id: "cara".into(),
                    distance: 3.0,
                    gain: 0.5,
                    occlusion: OcclusionHint::None,
                    hear_via: HearVia::Proximity,
                },
            ],
        };
        let next = VoiceSubscriptionPlan {
            listener_id: "alice".into(),
            speakers: vec![
                AudibleSpeaker {
                    speaker_id: "bob".into(),
                    distance: 4.0,
                    gain: 0.4,
                    occlusion: OcclusionHint::None,
                    hear_via: HearVia::Proximity,
                },
                AudibleSpeaker {
                    speaker_id: "dan".into(),
                    distance: 1.0,
                    gain: 1.0,
                    occlusion: OcclusionHint::None,
                    hear_via: HearVia::Proximity,
                },
            ],
        };
        let delta = compute_subscription_delta(&previous, &next);
        assert_eq!(delta.subscribe.len(), 1);
        assert_eq!(delta.subscribe[0].speaker_id, "dan");
        assert_eq!(delta.unsubscribe, vec!["cara".to_string()]);
        assert_eq!(delta.update.len(), 1);
        assert_eq!(delta.update[0].speaker_id, "bob");
        let same = compute_subscription_delta(&next, &next);
        assert!(same.is_empty());
    }

    #[test]
    fn from_status_marks_offline() {
        let presence = VoicePresence::from_status("bob", "chunk.0.0", "offline");
        assert!(!presence.online);
        let online = VoicePresence::from_status("bob", "chunk.0.0", "online");
        assert!(online.online);
    }
}
