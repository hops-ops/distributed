//! Native equivalent of Avatar::practice after the final travel and twist
//! passes. Also exposes the baked GLB animation channels for source audits.
#![cfg(not(target_arch = "wasm32"))]
use crate::{
    avatar_keys::Cursor,
    motion_bank::{Frame, NAMES},
    sparring::Hand,
    twist::Segment,
};
use glam::{DQuat as Q, DVec3 as V};
use serde_json::Value;
use std::collections::HashMap;

const COUNT: usize = 88;
const CLIPS: [&str; 5] = ["Idle", "Walk", "Slash", "Combo", "Flight"];

pub(crate) struct LocalPose<'a> {
    slots: &'a HashMap<String, usize>,
    rotations: [Q; COUNT],
}

impl LocalPose<'_> {
    pub fn get(&self, joint: &str) -> Option<Q> {
        self.slots.get(joint).map(|&i| self.rotations[i])
    }
}

struct Track {
    slot: usize,
    times: Vec<f64>,
    keys: Vec<Q>,
}

impl Track {
    fn sample(&self, time: f64) -> Q {
        let q = Cursor::seek(&self.times, time).rotation(&self.keys);
        // A single enabled channel has full influence in the live mixer.
        if q.w < 0. {
            -q
        } else {
            q
        }
    }
}

struct Clip {
    name: &'static str,
    duration: f64,
    rotations: Vec<Track>,
}

impl Clip {
    fn time(&self, seconds: f64) -> f64 {
        if self.name == "Slash" {
            seconds.clamp(0., self.duration)
        } else {
            seconds.rem_euclid(self.duration)
        }
    }
}

struct Limb {
    controls: [usize; 3],
    upper: Segment,
    lower: Segment,
    proximal: [usize; 3],
    distal: [usize; 3],
}

impl Limb {
    fn bake(&self, q: &mut [Q; COUNT]) {
        let [a, b, c] = self.controls;
        let ([swing, bend], upper) = self.upper.bake(q[a], q[b]);
        let lower = self.lower.helpers(self.lower.angle(q[c]));
        q[a] = swing;
        q[b] = bend;
        for (i, rotation) in self
            .proximal
            .into_iter()
            .zip(upper)
            .chain(self.distal.into_iter().zip(lower))
        {
            q[i] = rotation;
        }
    }
}

fn index(n: &Value) -> usize {
    n.as_u64().unwrap() as usize
}

fn read_floats(doc: &Value, bytes: &[u8], accessor: &Value, width: usize) -> Vec<f64> {
    let a = &doc["accessors"][index(accessor)];
    assert_eq!(a["componentType"], 5126);
    let v = &doc["bufferViews"][index(&a["bufferView"])];
    let start = v["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = v["byteStride"].as_u64().unwrap_or((width * 4) as u64) as usize;
    (0..index(&a["count"]))
        .flat_map(|i| {
            (0..width).map(move |j| {
                let at = start + i * stride + 4 * j;
                f64::from(f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()))
            })
        })
        .collect()
}

pub(crate) struct SkinPose {
    slots: HashMap<String, usize>,
    rest: [Q; COUNT],
    clips: [Clip; 5],
    controls: [usize; NAMES.len()],
    limbs: [Limb; 4],
    digits: [super::FingerDigit; 10],
    finger_slots: [[usize; 4]; 10],
    eyes: [usize; 2],
    face_duration: f64,
}

impl SkinPose {
    pub fn load(name: &str) -> Self {
        let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
        let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let doc: Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
        let bin = &bytes[28 + size..];
        let nodes = doc["nodes"].as_array().unwrap();
        let joint_nodes: [usize; COUNT] = doc["skins"][0]["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(index)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let slots: HashMap<String, usize> = joint_nodes
            .iter()
            .enumerate()
            .map(|(slot, &i)| (nodes[i]["name"].as_str().unwrap().to_string(), slot))
            .collect();
        assert_eq!(slots.len(), COUNT);
        let rest = joint_nodes.map(|i| {
            nodes[i]["rotation"].as_array().map_or(Q::IDENTITY, |q| {
                Q::from_array(std::array::from_fn(|i| q[i].as_f64().unwrap())).normalize()
            })
        });
        let offset = |joint: &str| {
            let node = &nodes[joint_nodes[slots[joint]]];
            V::from_array(std::array::from_fn(|i| {
                node["translation"][i].as_f64().unwrap()
            }))
        };
        let eyes = ["left_eye", "right_eye"].map(|joint| slots[joint]);
        let expression = |target: &Value| {
            target["path"] == "weights"
                || eyes
                    .iter()
                    .any(|&slot| joint_nodes[slot] == index(&target["node"]))
        };
        let duration = |a: &Value, facial: bool| {
            a["channels"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| expression(&c["target"]) == facial)
                .map(|c| {
                    let s = &a["samplers"][index(&c["sampler"])];
                    doc["accessors"][index(&s["input"])]["max"][0]
                        .as_f64()
                        .unwrap()
                })
                .fold(0., f64::max)
        };
        let animations = doc["animations"].as_array().unwrap();
        let find = |clip: &str| animations.iter().find(|a| a["name"] == clip).unwrap();
        let clips = CLIPS.map(|name| {
            let a = find(name);
            let rotations = a["channels"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| c["target"]["path"] == "rotation")
                .filter_map(|c| {
                    let node = index(&c["target"]["node"]);
                    let slot = slots.get(nodes[node]["name"].as_str().unwrap()).copied()?;
                    let s = &a["samplers"][index(&c["sampler"])];
                    assert_eq!(s["interpolation"], "LINEAR");
                    let times = read_floats(&doc, bin, &s["input"], 1);
                    let keys: Vec<_> = read_floats(&doc, bin, &s["output"], 4)
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|q| Q::from_array(*q).normalize())
                        .collect();
                    assert_eq!(times.len(), keys.len());
                    Some(Track { slot, times, keys })
                })
                .collect();
            Clip {
                name,
                duration: duration(a, false),
                rotations,
            }
        });
        let face_duration = duration(find("Idle"), true);
        let controls = NAMES.map(|joint| slots[joint]);
        let limbs = [
            ("right", ["arm", "elbow", "hand"]),
            ("left", ["arm", "elbow", "hand"]),
            ("right", ["leg", "knee", "foot"]),
            ("left", ["leg", "knee", "foot"]),
        ]
        .map(|(side, names)| {
            let names = names.map(|joint| format!("{side}_{joint}"));
            let bind = |joint: usize| {
                let helpers = [1, 2, 3].map(|i| format!("{}_twist_{i}", names[joint]));
                let segment = Segment::bind(
                    offset(&names[joint + 1]),
                    helpers.each_ref().map(|name| offset(name)),
                )
                .unwrap();
                (segment, helpers.map(|name| slots[&name]))
            };
            let (upper, proximal) = bind(0);
            let (lower, distal) = bind(1);
            Limb {
                controls: names.map(|name| slots[&name]),
                upper,
                lower,
                proximal,
                distal,
            }
        });
        let digits = super::finger_digits(name);
        let finger_slots = digits
            .each_ref()
            .map(|digit| digit.names.each_ref().map(|name| slots[name]));
        let mut written = [false; COUNT];
        for slot in controls
            .into_iter()
            .chain(eyes)
            .chain(finger_slots.into_iter().flatten())
            .chain(
                limbs
                    .iter()
                    .flat_map(|limb| limb.proximal.into_iter().chain(limb.distal)),
            )
        {
            assert!(!std::mem::replace(&mut written[slot], true));
        }
        assert!(written.into_iter().all(|joint| joint));
        Self {
            slots,
            rest,
            clips,
            controls,
            limbs,
            digits,
            finger_slots,
            eyes,
            face_duration,
        }
    }

    pub fn authored_clips(&self) -> impl Iterator<Item = (&str, f64)> {
        self.clips.iter().map(|clip| (clip.name, clip.duration))
    }

    /// Direct source deformation channels, already baked by the GLB
    /// exporter. Idle eyes use their own loop as in the live mixer.
    pub fn authored(&self, clip_name: &str, seconds: f64) -> LocalPose<'_> {
        let clip = self
            .clips
            .iter()
            .find(|clip| clip.name == clip_name)
            .unwrap();
        let mut rotations = self.rest;
        for track in &clip.rotations {
            if !self.eyes.contains(&track.slot) {
                rotations[track.slot] = track.sample(clip.time(seconds));
            }
        }
        self.eyes(&mut rotations, seconds);
        LocalPose {
            slots: &self.slots,
            rotations,
        }
    }

    /// As in the game, decode the baked upper twist before constraining
    /// the control joints, then distribute the final twist exactly once.
    pub fn conditioned(
        &self,
        clip_name: &str,
        seconds: f64,
        rig: &crate::sparring::Body<'_>,
    ) -> LocalPose<'_> {
        let mut pose = self.authored(clip_name, seconds);
        let q = &mut pose.rotations;
        for limb in &self.limbs {
            let [a, b, _] = limb.controls;
            [q[a], q[b]] = limb.upper.decode(q[a], q[b], q[limb.proximal[1]]);
        }
        let mut frame = Frame {
            hips: V::ZERO,
            q: self.controls.map(|i| q[i]),
        };
        crate::anatomy::constrain(&mut frame, rig.arms, rig.legs);
        for (slot, value) in self.controls.into_iter().zip(frame.q) {
            q[slot] = value;
        }
        for (digit, slots) in self.digits.iter().zip(self.finger_slots) {
            for (name, i) in digit.names.iter().zip(slots) {
                q[i] = crate::anatomy::finger(name, q[i]);
            }
        }
        for limb in &self.limbs {
            limb.bake(q);
        }
        pose
    }

    fn eyes(&self, rotations: &mut [Q; COUNT], seconds: f64) {
        let time = seconds.rem_euclid(self.face_duration);
        for track in &self.clips[0].rotations {
            if self.eyes.contains(&track.slot) {
                rotations[track.slot] = track.sample(time);
            }
        }
    }

    /// The practice mixer enables Idle and FACE, then overrides the body
    /// controls and finger grips before distributing the final limb twist.
    pub fn baked(&self, frame: &Frame, hands: [Hand; 2], seconds: f64) -> LocalPose<'_> {
        // Controls, helper bones and fingers cover all the remaining
        // skin joints. Only evaluate the Idle tracks we actually keep.
        let mut pose = LocalPose {
            slots: &self.slots,
            rotations: self.rest,
        };
        self.eyes(&mut pose.rotations, seconds);
        for (slot, rotation) in self.controls.into_iter().zip(frame.q) {
            pose.rotations[slot] = rotation;
        }
        for (digit, slots) in self.digits.iter().zip(self.finger_slots) {
            for (slot, rotation) in slots
                .into_iter()
                .zip(digit.rotations(hands[digit.side], seconds))
            {
                pose.rotations[slot] = rotation;
            }
        }
        for limb in &self.limbs {
            limb.bake(&mut pose.rotations);
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{motion_bank, skin_quality::SkinQuality};

    #[test]
    fn native_pose_supplies_the_whole_skin_and_respects_source_twist() {
        for rig in ["kael", "lyra"] {
            let loader = SkinPose::load(rig);
            let skin = SkinQuality::load(rig);
            let mut frame = motion_bank::Clip::Idle.sample(0.);
            // A nonzero axial twist verifies that the elbow inherits the
            // twist removed from the arm control.
            frame.q[7] = Q::from_scaled_axis(V::new(0.46, -0.63, 0.75));
            frame.q[8] = Q::from_scaled_axis(V::new(0.38, -0.27, 0.84));
            let baked = loader.baked(&frame, [Hand::new(0.); 2], 0.45);
            let arm = baked.get("right_arm").unwrap();
            let elbow = baked.get("right_elbow").unwrap();
            assert!(arm.dot(frame.q[7]).abs() < 1. - 1e-6);
            assert!((arm * elbow).dot(frame.q[7] * frame.q[8]).abs() > 1. - 1e-10);
            let helper = baked.get("right_arm_twist_2").unwrap();
            assert!(helper.dot(Q::IDENTITY).abs() < 1. - 1e-6);
            let first = baked.get("right_arm_twist_1").unwrap();
            let third = baked.get("right_arm_twist_3").unwrap();
            assert!((first * helper).dot(third).abs() > 1. - 1e-10);
            let digit = &loader.digits[1];
            let fingers = digit.rotations(Hand::new(0.), 0.45);
            for (name, expected) in digit.names.iter().zip(fingers) {
                assert!(baked.get(name).unwrap().dot(expected).abs() > 1. - 1e-10);
            }
            assert!(skin.joint_names().all(|name| baked
                .get(name)
                .is_some_and(|q| q.is_finite() && q.is_normalized())));
            for (name, duration) in loader.authored_clips() {
                let source = loader.authored(name, duration * 0.43);
                assert!(skin.joint_names().all(|name| source
                    .get(name)
                    .is_some_and(|q| q.is_finite() && q.is_normalized())));
                let idle = loader.authored("Idle", duration * 0.43);
                for eye in ["left_eye", "right_eye"] {
                    assert!(
                        source.get(eye).unwrap().dot(idle.get(eye).unwrap()).abs() > 1. - 1e-10
                    );
                }
            }
        }
    }
}
