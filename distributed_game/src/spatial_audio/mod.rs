//! Renderer-agnostic 3D spatial audio: listener pose, emitters, and the
//! distance / cone / pan / Doppler math a client (or a headless test)
//! applies each frame.
//!
//! Nothing here talks to a sound card. [`SpatialAudioScene`] holds the
//! listener and the active emitters and returns a [`SpatialFrame`] of
//! per-emitter gains, pans and playback rates. A browser client with the
//! `web-audio` feature feeds that frame into [`web_audio::WebAudioSpatialEngine`].
//!
//! Distance models match the Web Audio `PannerNode` definitions
//! (`linear`, `inverse`, `exponential`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[cfg(all(target_arch = "wasm32", feature = "web-audio"))]
pub mod web_audio;

/// Speed of sound in world units per second (air, ~20 °C).
pub const SPEED_OF_SOUND: f32 = 343.0;
/// Default Doppler exaggeration (Web Audio `dopplerFactor`).
pub const DEFAULT_DOPPLER_FACTOR: f32 = 1.0;

/// How gain falls off with distance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistanceModel {
    /// Linear falloff between `ref_distance` and `max_distance`.
    Linear,
    /// Inverse-distance (Web Audio default).
    #[default]
    Inverse,
    /// Exponential falloff.
    Exponential,
}

/// What is producing the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EmitterKind {
    /// A WebRTC voice track from another player.
    VoiceTrack,
    /// A positional world sound (footsteps, a door, a spell).
    WorldSfx,
    /// A looping ambient bed.
    Ambient,
}

/// Where the listener is, which way they face, and how they are moving.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListenerTransform {
    /// World position `[x, y, z]`.
    pub position: [f32; 3],
    /// Forward unit vector.
    pub forward: [f32; 3],
    /// Up unit vector.
    pub up: [f32; 3],
    /// World velocity (units / second), for Doppler.
    pub velocity: [f32; 3],
}

impl Default for ListenerTransform {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
        }
    }
}

/// One sound source in the world.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialEmitter {
    /// Stable id (player id for a voice track, entity id for SFX).
    pub emitter_id: String,
    /// Voice, world SFX, or ambient.
    pub kind: EmitterKind,
    /// World position `[x, y, z]`.
    pub position: [f32; 3],
    /// Forward unit vector of the emitter (cone axis).
    pub orientation: [f32; 3],
    /// World velocity (units / second).
    pub velocity: [f32; 3],
    /// Linear gain before spatialization (`1.0` = unchanged).
    pub gain: f32,
    /// Distance at which attenuation begins.
    pub ref_distance: f32,
    /// Distance at which a linear model reaches silence; ignored by inverse
    /// / exponential except as a hard cutoff when `> 0`.
    pub max_distance: f32,
    /// How quickly gain falls off past `ref_distance`.
    pub rolloff_factor: f32,
    /// Distance attenuation curve.
    pub distance_model: DistanceModel,
    /// Inner cone half-angle in degrees (full gain inside).
    pub cone_inner_angle_deg: f32,
    /// Outer cone half-angle in degrees (`cone_outer_gain` outside).
    pub cone_outer_angle_deg: f32,
    /// Gain outside the outer cone (`0.0` = silent behind the emitter).
    pub cone_outer_gain: f32,
    /// Low-pass cutoff in Hz when the path is occluded (`0` = no filter).
    pub occlusion_lowpass_hz: f32,
}

impl SpatialEmitter {
    /// A voice emitter at `position` with typical hearing defaults.
    pub fn voice(emitter_id: impl Into<String>, position: [f32; 3]) -> Self {
        Self {
            emitter_id: emitter_id.into(),
            kind: EmitterKind::VoiceTrack,
            position,
            orientation: [0.0, 0.0, -1.0],
            velocity: [0.0, 0.0, 0.0],
            gain: 1.0,
            ref_distance: 1.0,
            max_distance: 32.0,
            rolloff_factor: 1.0,
            distance_model: DistanceModel::Inverse,
            cone_inner_angle_deg: 360.0,
            cone_outer_angle_deg: 360.0,
            cone_outer_gain: 0.0,
            occlusion_lowpass_hz: 0.0,
        }
    }
}

/// Per-emitter result of one scene evaluation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialEmitterFrame {
    /// Emitter this frame belongs to.
    pub emitter_id: String,
    /// Distance from the listener.
    pub distance: f32,
    /// Combined gain (emitter gain × distance × cone), clamped to `0..=1`.
    /// Headless tests and non-panner backends use this. A Web Audio
    /// `PannerNode` already applies distance and cone, so that backend
    /// writes [`source_gain`](Self::source_gain) to the `GainNode`.
    pub gain: f32,
    /// Emitter source gain before distance / cone (`SpatialEmitter::gain`).
    pub source_gain: f32,
    /// Stereo pan in `-1` (left) ..= `1` (right).
    pub pan: f32,
    /// Playback rate after Doppler (`1.0` = no shift).
    pub doppler_rate: f32,
    /// Low-pass cutoff to apply, if the emitter requested occlusion.
    pub occlusion_lowpass_hz: f32,
}

/// Listener plus every emitter's frame for this tick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialFrame {
    /// Listener pose used for this evaluation.
    pub listener: ListenerTransform,
    /// One entry per active emitter, ordered by `emitter_id`.
    pub emitters: Vec<SpatialEmitterFrame>,
}

/// Listener and active emitters. Call [`evaluate`](Self::evaluate) each
/// audio frame (or each game tick in a headless test).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpatialAudioScene {
    listener: ListenerTransform,
    emitters: BTreeMap<String, SpatialEmitter>,
    doppler_factor: f32,
    speed_of_sound: f32,
}

impl SpatialAudioScene {
    /// Empty scene with the default listener pose.
    pub fn new() -> Self {
        Self {
            listener: ListenerTransform::default(),
            emitters: BTreeMap::new(),
            doppler_factor: DEFAULT_DOPPLER_FACTOR,
            speed_of_sound: SPEED_OF_SOUND,
        }
    }

    /// Override Doppler factor and speed of sound.
    pub fn with_doppler(mut self, doppler_factor: f32, speed_of_sound: f32) -> Self {
        self.doppler_factor = doppler_factor;
        self.speed_of_sound = speed_of_sound;
        self
    }

    /// Current listener pose.
    pub fn listener(&self) -> ListenerTransform {
        self.listener
    }

    /// Replace the listener pose.
    pub fn set_listener(&mut self, listener: ListenerTransform) {
        self.listener = listener;
    }

    /// Insert or replace an emitter.
    pub fn upsert_emitter(&mut self, emitter: SpatialEmitter) {
        self.emitters.insert(emitter.emitter_id.clone(), emitter);
    }

    /// Drop an emitter. Returns whether it was present.
    pub fn remove_emitter(&mut self, emitter_id: &str) -> bool {
        self.emitters.remove(emitter_id).is_some()
    }

    /// Active emitters, ordered by id.
    pub fn emitters(&self) -> impl Iterator<Item = &SpatialEmitter> {
        self.emitters.values()
    }

    /// Compute distance, cone, pan and Doppler for every emitter.
    pub fn evaluate(&self) -> SpatialFrame {
        let emitters = self
            .emitters
            .values()
            .map(|emitter| {
                let distance = distance(self.listener.position, emitter.position);
                let dist_gain = compute_distance_gain(
                    distance,
                    emitter.ref_distance,
                    emitter.max_distance,
                    emitter.rolloff_factor,
                    emitter.distance_model,
                );
                let cone = compute_cone_gain(
                    emitter.position,
                    emitter.orientation,
                    self.listener.position,
                    emitter.cone_inner_angle_deg,
                    emitter.cone_outer_angle_deg,
                    emitter.cone_outer_gain,
                );
                let source_gain = emitter.gain.clamp(0.0, 1.0);
                let gain = (source_gain * dist_gain * cone).clamp(0.0, 1.0);
                SpatialEmitterFrame {
                    emitter_id: emitter.emitter_id.clone(),
                    distance,
                    gain,
                    source_gain,
                    pan: compute_stereo_pan(self.listener, emitter.position),
                    doppler_rate: compute_doppler_rate(
                        self.listener,
                        emitter.position,
                        emitter.velocity,
                        self.doppler_factor,
                        self.speed_of_sound,
                    ),
                    occlusion_lowpass_hz: emitter.occlusion_lowpass_hz,
                }
            })
            .collect();
        SpatialFrame {
            listener: self.listener,
            emitters,
        }
    }
}

/// Euclidean distance between two world points.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Distance attenuation matching the Web Audio `PannerNode` models.
///
/// Returns `1.0` at or inside `ref_distance`. Non-finite inputs yield `0.0`.
pub fn compute_distance_gain(
    distance: f32,
    ref_distance: f32,
    max_distance: f32,
    rolloff_factor: f32,
    model: DistanceModel,
) -> f32 {
    if !distance.is_finite()
        || !ref_distance.is_finite()
        || !max_distance.is_finite()
        || !rolloff_factor.is_finite()
    {
        return 0.0;
    }
    let ref_distance = ref_distance.max(f32::EPSILON);
    let rolloff = rolloff_factor.max(0.0);
    let d = distance.max(0.0);
    if d <= ref_distance {
        return 1.0;
    }
    if max_distance > 0.0 && d >= max_distance && model == DistanceModel::Linear {
        return 0.0;
    }
    let gain = match model {
        DistanceModel::Linear => {
            let max_d = if max_distance > ref_distance {
                max_distance
            } else {
                ref_distance
            };
            1.0 - rolloff * (d - ref_distance) / (max_d - ref_distance)
        }
        DistanceModel::Inverse => ref_distance / (ref_distance + rolloff * (d - ref_distance)),
        DistanceModel::Exponential => (d / ref_distance).powf(-rolloff),
    };
    let mut gain = gain.clamp(0.0, 1.0);
    if max_distance > 0.0 && d >= max_distance && model != DistanceModel::Linear {
        gain = 0.0;
    }
    gain
}

/// Cone attenuation: `1.0` inside the inner cone, `outer_gain` outside the
/// outer cone, linear blend in between. Angles are full cone widths in
/// degrees (Web Audio convention: `360` disables the cone).
pub fn compute_cone_gain(
    emitter_position: [f32; 3],
    emitter_orientation: [f32; 3],
    listener_position: [f32; 3],
    inner_angle_deg: f32,
    outer_angle_deg: f32,
    outer_gain: f32,
) -> f32 {
    if inner_angle_deg >= 360.0 && outer_angle_deg >= 360.0 {
        return 1.0;
    }
    let to_listener = [
        listener_position[0] - emitter_position[0],
        listener_position[1] - emitter_position[1],
        listener_position[2] - emitter_position[2],
    ];
    let Some(dir) = normalize(to_listener) else {
        return 1.0;
    };
    let Some(axis) = normalize(emitter_orientation) else {
        return 1.0;
    };
    let cos = (dir[0] * axis[0] + dir[1] * axis[1] + dir[2] * axis[2]).clamp(-1.0, 1.0);
    let angle = cos.acos().to_degrees();
    let inner = (inner_angle_deg * 0.5).max(0.0);
    let outer = (outer_angle_deg * 0.5).max(inner);
    if angle <= inner {
        1.0
    } else if angle >= outer {
        outer_gain.clamp(0.0, 1.0)
    } else {
        let t = (angle - inner) / (outer - inner).max(f32::EPSILON);
        (1.0 + t * (outer_gain.clamp(0.0, 1.0) - 1.0)).clamp(0.0, 1.0)
    }
}

/// Stereo pan from the listener's right vector: `-1` left, `+1` right.
pub fn compute_stereo_pan(listener: ListenerTransform, source: [f32; 3]) -> f32 {
    let to_source = [
        source[0] - listener.position[0],
        source[1] - listener.position[1],
        source[2] - listener.position[2],
    ];
    let Some(dir) = normalize(to_source) else {
        return 0.0;
    };
    let Some(forward) = normalize(listener.forward) else {
        return 0.0;
    };
    let Some(up) = normalize(listener.up) else {
        return 0.0;
    };
    let right = cross(forward, up);
    let Some(right) = normalize(right) else {
        return 0.0;
    };
    (dir[0] * right[0] + dir[1] * right[1] + dir[2] * right[2]).clamp(-1.0, 1.0)
}

/// Doppler playback rate. Clamped to a sane `0.125..=8` range so a
/// degenerate closing speed cannot explode the rate.
pub fn compute_doppler_rate(
    listener: ListenerTransform,
    source_position: [f32; 3],
    source_velocity: [f32; 3],
    doppler_factor: f32,
    speed_of_sound: f32,
) -> f32 {
    if doppler_factor <= 0.0 || speed_of_sound <= 0.0 {
        return 1.0;
    }
    let to_source = [
        source_position[0] - listener.position[0],
        source_position[1] - listener.position[1],
        source_position[2] - listener.position[2],
    ];
    let Some(dir) = normalize(to_source) else {
        return 1.0;
    };
    let listener_speed = dot(listener.velocity, dir);
    let source_speed = dot(source_velocity, dir);
    let denom = speed_of_sound + doppler_factor * source_speed;
    if denom.abs() < f32::EPSILON {
        return 1.0;
    }
    let rate = (speed_of_sound + doppler_factor * listener_speed) / denom;
    if rate.is_finite() {
        rate.clamp(0.125, 8.0)
    } else {
        1.0
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Gain a Web Audio `GainNode` should apply when the `PannerNode` owns
/// distance and cone attenuation. Using [`SpatialEmitterFrame::gain`]
/// here would attenuate twice.
pub fn web_audio_gain_node_value(emitter: &SpatialEmitter) -> f32 {
    emitter.gain.clamp(0.0, 1.0)
}

/// Effective gain after the panner (distance × cone) and the GainNode
/// (source gain only). Matches [`SpatialAudioScene::evaluate`]'s `gain`.
pub fn web_audio_effective_gain(listener: ListenerTransform, emitter: &SpatialEmitter) -> f32 {
    let dist = distance(listener.position, emitter.position);
    let dist_gain = compute_distance_gain(
        dist,
        emitter.ref_distance,
        emitter.max_distance,
        emitter.rolloff_factor,
        emitter.distance_model,
    );
    let cone = compute_cone_gain(
        emitter.position,
        emitter.orientation,
        listener.position,
        emitter.cone_inner_angle_deg,
        emitter.cone_outer_angle_deg,
        emitter.cone_outer_gain,
    );
    (web_audio_gain_node_value(emitter) * dist_gain * cone).clamp(0.0, 1.0)
}

fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < f32::EPSILON {
        None
    } else {
        Some([v[0] / len, v[1] / len, v[2] / len])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    #[test]
    fn distance_gain_is_full_inside_ref_distance() {
        approx(
            compute_distance_gain(0.5, 1.0, 32.0, 1.0, DistanceModel::Inverse),
            1.0,
        );
        approx(
            compute_distance_gain(1.0, 1.0, 32.0, 1.0, DistanceModel::Linear),
            1.0,
        );
    }

    #[test]
    fn linear_gain_hits_zero_at_max_distance() {
        approx(
            compute_distance_gain(32.0, 1.0, 32.0, 1.0, DistanceModel::Linear),
            0.0,
        );
        let mid = compute_distance_gain(16.5, 1.0, 32.0, 1.0, DistanceModel::Linear);
        assert!(mid > 0.4 && mid < 0.6, "mid={mid}");
    }

    #[test]
    fn inverse_gain_halves_when_distance_doubles_past_ref() {
        // ref / (ref + rolloff * (d - ref)) = 1 / (1 + 1*(2-1)) = 0.5
        approx(
            compute_distance_gain(2.0, 1.0, 0.0, 1.0, DistanceModel::Inverse),
            0.5,
        );
    }

    #[test]
    fn exponential_gain_follows_power_law() {
        // (4/1)^(-1) = 0.25
        approx(
            compute_distance_gain(4.0, 1.0, 0.0, 1.0, DistanceModel::Exponential),
            0.25,
        );
    }

    #[test]
    fn inverse_hard_cutoff_at_max_distance() {
        approx(
            compute_distance_gain(40.0, 1.0, 32.0, 1.0, DistanceModel::Inverse),
            0.0,
        );
    }

    #[test]
    fn cone_is_open_at_360_and_attenuates_behind() {
        approx(
            compute_cone_gain(
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, -2.0],
                360.0,
                360.0,
                0.0,
            ),
            1.0,
        );
        // Listener behind an emitter facing -Z: outer gain.
        approx(
            compute_cone_gain(
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, 2.0],
                60.0,
                90.0,
                0.1,
            ),
            0.1,
        );
        // Listener in front: full gain.
        approx(
            compute_cone_gain(
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0],
                [0.0, 0.0, -2.0],
                60.0,
                90.0,
                0.1,
            ),
            1.0,
        );
    }

    #[test]
    fn stereo_pan_is_right_when_source_is_on_listener_right() {
        let listener = ListenerTransform {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
        };
        // Right of a -Z-facing listener is +X.
        approx(compute_stereo_pan(listener, [4.0, 0.0, 0.0]), 1.0);
        approx(compute_stereo_pan(listener, [-4.0, 0.0, 0.0]), -1.0);
        approx(compute_stereo_pan(listener, [0.0, 0.0, -4.0]), 0.0);
    }

    #[test]
    fn doppler_rate_rises_when_listener_closes_on_source() {
        let mut listener = ListenerTransform {
            velocity: [0.0, 0.0, -34.3],
            ..ListenerTransform::default()
        };
        // Default forward is -Z; source sits at -Z. Closing means listener
        // velocity toward the source, i.e. negative Z.
        let rate = compute_doppler_rate(
            listener,
            [0.0, 0.0, -10.0],
            [0.0, 0.0, 0.0],
            1.0,
            SPEED_OF_SOUND,
        );
        assert!(rate > 1.0, "rate={rate}");
        listener.velocity = [0.0, 0.0, 34.3];
        let receding = compute_doppler_rate(
            listener,
            [0.0, 0.0, -10.0],
            [0.0, 0.0, 0.0],
            1.0,
            SPEED_OF_SOUND,
        );
        assert!(receding < 1.0, "receding={receding}");
    }

    #[test]
    fn scene_evaluate_orders_emitters_and_applies_gain() {
        let mut scene = SpatialAudioScene::new();
        scene.set_listener(ListenerTransform::default());
        scene.upsert_emitter(SpatialEmitter::voice("b", [0.0, 0.0, -2.0]));
        scene.upsert_emitter(SpatialEmitter::voice("a", [0.0, 0.0, -2.0]));
        let frame = scene.evaluate();
        assert_eq!(frame.emitters.len(), 2);
        assert_eq!(frame.emitters[0].emitter_id, "a");
        assert_eq!(frame.emitters[1].emitter_id, "b");
        approx(frame.emitters[0].distance, 2.0);
        assert!(frame.emitters[0].gain < 1.0);
        assert!(scene.remove_emitter("a"));
        assert_eq!(scene.evaluate().emitters.len(), 1);
    }

    #[test]
    fn web_audio_gain_node_keeps_source_gain_and_effective_matches_scene() {
        let mut emitter = SpatialEmitter::voice("a", [0.0, 0.0, -2.0]);
        emitter.gain = 0.8;
        let listener = ListenerTransform::default();
        let node = web_audio_gain_node_value(&emitter);
        approx(node, 0.8);
        let effective = web_audio_effective_gain(listener, &emitter);
        let mut scene = SpatialAudioScene::new();
        scene.set_listener(listener);
        scene.upsert_emitter(emitter);
        let frame = scene.evaluate();
        approx(frame.emitters[0].source_gain, 0.8);
        approx(frame.emitters[0].gain, effective);
        assert!(
            frame.emitters[0].gain < node,
            "scene gain includes distance; GainNode must not reuse it"
        );
    }
}
