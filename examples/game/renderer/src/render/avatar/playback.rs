//! The Vesper rig has six independently timed actions. Compile their tracks
//! once per model. Players keep clocks, scene handles and reusable scratch
//! space, so sampling needs no key validation, hash table or per-key allocation.
use super::{error, keys::Cursor, Arc, Object3D, Quaternion, Scene, CLIPS};
use distributed_game_three::three_rs_wasm::{
    animation::{Clip, Interpolation, Property, Track},
    math::Vector3,
};
use std::collections::HashMap;

const FACE: usize = CLIPS.len();
const ACTIONS: usize = FACE + 1;

struct Timeline {
    action: usize,
    times: Vec<f64>,
}

enum Keys {
    Rotation(Vec<Quaternion>),
    Components(Vec<f64>),
    // The two bundled models use linear interpolation throughout. Retain
    // three-rs sampling for any future stepped or cubic tracks.
    Other(Track),
}

struct Binding {
    target: Object3D,
    property: Property,
    rest: Vec<f64>,
    layers: Vec<(usize, Keys)>,
}

pub(super) struct Bank {
    durations: [f64; ACTIONS],
    timelines: Vec<Timeline>,
    bindings: Vec<Binding>,
    grip: Vec<(Object3D, Option<Object3D>, Quaternion)>,
}

impl Bank {
    pub fn new(scene: &Scene, mut clips: Vec<Arc<Clip>>) -> Result<Self, String> {
        let mut bank = Self {
            durations: [0.; ACTIONS],
            timelines: Vec::new(),
            bindings: Vec::new(),
            grip: Vec::new(),
        };
        let mut indices = HashMap::new();
        for (slot, name) in CLIPS.into_iter().enumerate() {
            let i = clips
                .iter()
                .position(|c| c.name == name)
                .ok_or("missing player animation")?;
            let clip = Arc::unwrap_or_clone(clips.swap_remove(i));
            let mut left = HashMap::new();
            if name == "Slash" {
                for track in &clip.tracks {
                    let node = scene.get(track.target).map_err(error)?;
                    if let Some(finger) = node.name.strip_prefix("left_hand_") {
                        left.insert(finger, track.target);
                    }
                }
            }
            for track in clip.tracks {
                let target = track.target;
                let property = track.property;
                let node = scene.get(target).map_err(error)?;
                // Give eyes and morphs the Idle expression on an independent clock.
                let expression = property == Property::Weights
                    || matches!(node.name.as_str(), "left_eye" | "right_eye");
                if expression && name != "Idle" {
                    continue;
                }
                let action = if expression { FACE } else { slot };
                if name == "Slash"
                    && property == Property::Rotation
                    && node.name.starts_with("right_hand_")
                {
                    // Keep fingers curled around the same hilt in every action.
                    bank.grip.push((
                        target,
                        left.get(&node.name["right_hand_".len()..]).copied(),
                        Quaternion::from_slice(&track.sample(0.).map_err(error)?),
                    ));
                }
                let index = *indices.entry((target, property)).or_insert_with(|| {
                    let rest = match property {
                        Property::Position => node.position.to_array().to_vec(),
                        Property::Scale => node.scale.to_array().to_vec(),
                        Property::Rotation => node.quaternion.to_array().to_vec(),
                        Property::Weights => node.morph_weights.clone(),
                    };
                    bank.bindings.push(Binding {
                        target,
                        property,
                        rest,
                        layers: Vec::new(),
                    });
                    bank.bindings.len() - 1
                });
                if bank.bindings[index].rest.len() != track.values[0].len() {
                    return Err("invalid Vesper animation binding width".into());
                }
                bank.durations[action] = bank.durations[action].max(*track.times.last().unwrap());
                let timeline = bank
                    .timelines
                    .iter()
                    .position(|t| t.action == action && t.times == track.times)
                    .unwrap_or_else(|| {
                        bank.timelines.push(Timeline {
                            action,
                            times: track.times.clone(),
                        });
                        bank.timelines.len() - 1
                    });
                let keys = match track.interpolation {
                    Interpolation::Linear if property == Property::Rotation => Keys::Rotation(
                        track
                            .values
                            .iter()
                            .map(|v| Quaternion::from_slice(v).normalize())
                            .collect(),
                    ),
                    Interpolation::Linear => {
                        Keys::Components(track.values.into_iter().flatten().collect())
                    }
                    _ => Keys::Other(track),
                };
                bank.bindings[index].layers.push((timeline, keys));
            }
        }
        Ok(bank)
    }

    pub fn bind(&self, nodes: &HashMap<Object3D, Object3D>) -> Mixer {
        let width = self
            .bindings
            .iter()
            .map(|b| b.rest.len())
            .max()
            .unwrap_or(0);
        Mixer {
            actions: self.durations.map(|duration| Action {
                time: 0.,
                duration,
                weight: 1.,
            }),
            cursors: vec![Cursor::default(); self.timelines.len()],
            targets: self.bindings.iter().map(|b| nodes[&b.target]).collect(),
            grip: self
                .grip
                .iter()
                .map(|&(id, mirror, q)| (nodes[&id], mirror.map(|m| nodes[&m]), q))
                .collect(),
            sample: vec![0.; width],
            result: vec![0.; width],
        }
    }
}

pub(super) struct Action {
    pub time: f64,
    pub weight: f64,
    pub duration: f64,
}

pub(super) struct Mixer {
    pub actions: [Action; ACTIONS],
    cursors: Vec<Cursor>,
    targets: Vec<Object3D>,
    grip: Vec<(Object3D, Option<Object3D>, Quaternion)>,
    sample: Vec<f64>,
    result: Vec<f64>,
}

impl Mixer {
    pub fn update(
        &mut self,
        bank: &Bank,
        scene: &mut Scene,
        armed: bool,
        hold: Option<f64>,
    ) -> Result<(), String> {
        for (i, action) in self.actions.iter_mut().enumerate() {
            if !action.time.is_finite() || !action.weight.is_finite() || action.weight < 0. {
                return Err("invalid Vesper animation action".into());
            }
            action.time = if action.duration == 0. {
                0.
            } else if CLIPS.get(i) == Some(&"Slash") {
                action.time.clamp(0., action.duration)
            } else {
                action.time.rem_euclid(action.duration)
            };
        }
        for (cursor, timeline) in self.cursors.iter_mut().zip(&bank.timelines) {
            let action = &self.actions[timeline.action];
            if action.weight > 0. {
                *cursor = Cursor::seek(&timeline.times, action.time);
            }
        }
        for (binding, &target) in bank.bindings.iter().zip(&self.targets) {
            let action = |timeline: usize| &self.actions[bank.timelines[timeline].action];
            let total: f64 = binding.layers.iter().map(|(i, _)| action(*i).weight).sum();
            let result = &mut self.result[..binding.rest.len()];
            let sample = &mut self.sample[..binding.rest.len()];
            result.fill(0.);
            let mut rotation = Quaternion::IDENTITY;
            let mut weight = 0.;
            // Keep the three-rs action order, including the rest pose for
            // missing tracks, and normalize overfull component weights.
            let mut blend = |v: &[f64], w: f64| {
                if binding.property == Property::Rotation {
                    let q = Quaternion::from_slice(v).normalize();
                    // The first sample has full influence. Take the same
                    // hemisphere as slerp(identity, q, 1) without trig.
                    rotation = if weight == 0. {
                        if q.w < 0. {
                            -q
                        } else {
                            q
                        }
                    } else {
                        rotation.slerp(q, w / (weight + w))
                    };
                    weight += w;
                } else {
                    for (out, x) in result.iter_mut().zip(v) {
                        *out += w * x / total.max(1.);
                    }
                }
            };
            for (i, keys) in &binding.layers {
                let a = action(*i);
                if a.weight == 0. {
                    continue;
                }
                let cursor = self.cursors[*i];
                match keys {
                    Keys::Rotation(q) => sample.copy_from_slice(&cursor.rotation(q).to_array()),
                    Keys::Components(v) => cursor.components(v, sample),
                    Keys::Other(track) => {
                        sample.copy_from_slice(&track.sample(a.time).map_err(error)?)
                    }
                }
                blend(sample, a.weight);
            }
            if total < 1. {
                blend(&binding.rest, 1. - total);
            }
            let node = scene.get_mut(target).map_err(error)?;
            match binding.property {
                Property::Position => node.position = Vector3::from_slice(result),
                Property::Scale => node.scale = Vector3::from_slice(result),
                Property::Rotation => node.quaternion = rotation.normalize(),
                Property::Weights => node.morph_weights.copy_from_slice(result),
            }
            node.matrix_auto_update = true;
            node.matrix_world_needs_update = true;
        }
        if armed || hold.is_some() {
            for &(id, mirror, rot) in &self.grip {
                let node = scene.get_mut(id).map_err(error)?;
                node.quaternion = hold.map_or(rot, |t| node.quaternion.slerp(rot, t));
                node.matrix_world_needs_update = true;
                if let (Some(hand), Some(amount)) = (mirror, hold) {
                    let other = scene.get_mut(hand).map_err(error)?;
                    let pose = Quaternion::from_xyzw(rot.x, -rot.y, -rot.z, rot.w);
                    other.quaternion = other.quaternion.slerp(pose, amount);
                    other.matrix_world_needs_update = true;
                }
            }
        }
        Ok(())
    }
}
