//! Sweep the ordinary room pose stack, independently of Open Mat.
use super::{
    hand, player,
    skin_pose::{LocalPose, SkinPose},
};
use crate::{
    anatomy,
    locomotion::{Leg, Motion, Sample, Support},
    melee::{Action, Melee, Rig, Solid},
    motion_bank::{Clip, Frame, NAMES},
    performance::{Events, Performance},
    skin_quality::SkinQuality,
    sparring::Hand,
    twist::Segment,
};
use glam::{DQuat as Q, DVec3 as V};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const DT: f64 = 1. / 60.;

struct Source {
    avatar: SkinPose,
    upper: [Segment; 4],
    walk_duration: f64,
    tracks: [HashSet<String>; 4],
    rest: HashMap<String, Q>,
    hilt: HashMap<String, Q>,
}
impl Source {
    fn load(name: &str) -> Self {
        let avatar = SkinPose::load(name);
        let walk_duration = avatar
            .authored_clips()
            .find(|(name, _)| *name == "Walk")
            .unwrap()
            .1;
        let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
        let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let doc: Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
        let nodes = doc["nodes"].as_array().unwrap();
        let offset = |joint: &str| {
            let node = nodes.iter().find(|n| n["name"] == joint).unwrap();
            V::from_array(std::array::from_fn(|i| {
                node["translation"][i].as_f64().unwrap()
            }))
        };
        let upper = [
            ("right_arm", "right_elbow"),
            ("left_arm", "left_elbow"),
            ("right_leg", "right_knee"),
            ("left_leg", "left_knee"),
        ]
        .map(|(a, b)| {
            Segment::bind(
                offset(b),
                [1, 2, 3].map(|i| offset(&format!("{a}_twist_{i}"))),
            )
            .unwrap()
        });
        let tracks = ["Idle", "Walk", "Slash", "Combo"].map(|clip| {
            let animation = doc["animations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|a| a["name"] == clip)
                .unwrap();
            animation["channels"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|channel| channel["target"]["path"] == "rotation")
                .map(|channel| {
                    nodes[channel["target"]["node"].as_u64().unwrap() as usize]["name"]
                        .as_str()
                        .unwrap()
                        .to_string()
                })
                .collect::<HashSet<_>>()
        });
        let rest = doc["skins"][0]["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| {
                let node = &nodes[node.as_u64().unwrap() as usize];
                let name = node["name"].as_str().unwrap().to_string();
                let rotation = node["rotation"].as_array().map_or(Q::IDENTITY, |q| {
                    Q::from_array(std::array::from_fn(|i| q[i].as_f64().unwrap())).normalize()
                });
                (name, rotation)
            })
            .collect();
        let hilt = {
            let slash = avatar.authored("Slash", 0.);
            tracks[2]
                .iter()
                .filter(|name| name.starts_with("right_hand_"))
                .map(|name| (name.clone(), slash.get(name).unwrap()))
                .collect()
        };
        Self {
            avatar,
            upper,
            walk_duration,
            tracks,
            rest,
            hilt,
        }
    }

    fn mix(&self, motion: &Motion, melee: &Melee, rig: &Rig, clock: f64) -> MixerPose<'_> {
        let (attack, time) = motion.slash();
        let walk = motion.moving * (1. - attack);
        let idle = self.avatar.authored("Idle", clock);
        let gait = self
            .avatar
            .authored("Walk", motion.phase * self.walk_duration);
        let strike = self.avatar.authored(
            if rig.sword { "Slash" } else { "Combo" },
            if rig.sword {
                time
            } else {
                melee.punch_time(motion.attack_time.unwrap_or(0.))
            },
        );
        MixerPose {
            source: self,
            layers: [idle, gait, strike],
            tracks: [0, 1, if rig.sword { 2 } else { 3 }],
            weights: [(1. - walk - attack).max(0.), walk, attack],
            armed: rig.sword,
        }
    }

    fn frame(&self, mix: &MixerPose<'_>, hips: V) -> Frame {
        let mut q = NAMES.map(|name| mix.sample(name));
        for (i, k) in [7, 11, 14, 18].into_iter().enumerate() {
            let middle = mix.sample(&format!("{}_twist_2", NAMES[k]));
            [q[k], q[k + 1]] = self.upper[i].decode(q[k], q[k + 1], middle);
        }
        Frame { hips, q }
    }
}

struct MixerPose<'a> {
    source: &'a Source,
    layers: [LocalPose<'a>; 3],
    tracks: [usize; 3],
    weights: [f64; 3],
    armed: bool,
}
impl MixerPose<'_> {
    fn sample(&self, name: &str) -> Q {
        let mut rotation = Q::IDENTITY;
        let mut total = 0.;
        // Missing tracks contribute the bind weight at the end, exactly as
        // the live mixer does. The eye channels use the independent Idle clock.
        for i in 0..3 {
            let weight = self.weights[i];
            if weight > 0. && self.source.tracks[self.tracks[i]].contains(name) {
                rotation =
                    rotation.slerp(self.layers[i].get(name).unwrap(), weight / (total + weight));
                total += weight;
            }
        }
        if total < 1. {
            rotation = rotation.slerp(self.source.rest[name], 1. - total);
        }
        rotation.normalize()
    }
    fn finger(&self, name: &str, curl: Option<f64>) -> Q {
        let animated = anatomy::finger(name, self.sample(name));
        let left = name.starts_with("left_hand_");
        let right = if left {
            name.replacen("left_", "right_", 1)
        } else {
            name.to_string()
        };
        let Some(&grip) = self.source.hilt.get(&right) else {
            return animated;
        };
        if let Some(curl) = curl {
            let grip = if left {
                Hand::mirror_finger(grip)
            } else {
                grip
            };
            // Room locomotion uses curl only; the fist layer has zero weight.
            return Hand::new(curl).finger(name, animated, grip, Q::IDENTITY);
        }
        if self.armed && !left {
            grip
        } else {
            animated
        }
    }
}

fn ankle(frame: &Frame, hips: V, legs: &[Leg; 2], i: usize) -> V {
    let k = 14 + 4 * i;
    let leg = &legs[i];
    hips + frame.q[0] * (leg.socket + frame.q[k] * (leg.thigh + frame.q[k + 1] * leg.shin))
}

fn tip(frame: &Frame, hips: V, rig: &Rig) -> V {
    let (at, q) = hand(rig, 0, frame, hips);
    let palm = rig.knuckle.normalize();
    let edge = (rig.blade - palm * rig.blade.dot(palm)).normalize();
    at + q * (palm * 0.071 - palm.cross(edge) * 0.034 + edge * 0.913)
}

#[allow(clippy::too_many_arguments)]
fn compose(
    source: &Source,
    mix: &MixerPose<'_>,
    rig: &Rig,
    rest: V,
    legs: &[Leg; 2],
    motion: &Motion,
    melee: &Melee,
    performance: &Performance,
    support: &mut Support,
    clock: f64,
) -> (Frame, V) {
    let gait = motion.gait(legs[0].length());
    let (attack, _) = motion.slash();
    let moving = motion.moving;
    let scale = rest.y / 0.9652;
    let idle = Clip::Idle.sample(clock / Clip::Idle.duration()).hips * scale;
    let hips = (rest + idle).lerp(gait.pelvis(rest), moving);
    let mut body = source.frame(mix, (hips - rest) / scale);
    gait.carry(
        &mut body,
        moving * (1. - attack),
        support.active() && !rig.sword && !rig.shield,
    );
    let authored = body;
    performance.compose(
        &mut body,
        &gait,
        moving,
        clock,
        attack,
        motion.attack_time.unwrap_or(0.),
    );
    let load = support.balance(
        &mut body,
        (1. - attack.max(melee.brace())) * performance.ground_weight(),
    );
    let footwork = rig.apply(melee, motion, &mut body);
    if !rig.sword {
        for (q, a) in body.q.iter_mut().take(14).zip(authored.q) {
            *q = q.slerp(a, attack);
        }
        body.hips = body.hips.lerp(authored.hips, attack * (1. - moving * 0.65));
    }
    performance.react(&mut body);
    let mut hips = rest + body.hips * scale;
    hips += rig.meet(melee, &mut body, hips);
    let planted =
        support.weight(moving.max(footwork.weight()).max(load)) * performance.ground_weight();
    if planted > 0.001 {
        // The renderer resolves left then right, including support history.
        let steps = support.steps([&legs[1], &legs[0]], &gait, rest, V::ONE, moving);
        for (i, step) in [1, 0].into_iter().zip(steps) {
            let leg = &legs[i];
            let flat = leg.rest_ankle(rest).y;
            let mut at = leg.ankle(&step, flat);
            if support.active() {
                at = leg.limit_reach(at, hips, body.q[0]);
            }
            let (at, pitch, weight) = footwork.target(
                leg.socket.x.signum(),
                rest,
                flat,
                at,
                step.pitch,
                step.weight,
            );
            let target = leg.solve(at, pitch, hips, body.q[0]);
            let k = 14 + 4 * i;
            for (q, a) in body.q[k..k + 3].iter_mut().zip(target) {
                *q = q.slerp(a, weight * planted);
            }
        }
    }
    (body, hips)
}

#[test]
fn room_motion_stack_preserves_limb_shapes() {
    for name in ["kael", "lyra"] {
        let (mut rig, rest, legs) = player(name);
        let source = Source::load(name);
        let quality = SkinQuality::load(name);
        for scenario in ["locomotion", "unarmed", "sword", "shield", "surface"] {
            rig.sword = matches!(scenario, "sword" | "shield" | "surface");
            rig.shield = scenario == "shield";
            let mut motion = Motion::default();
            let mut melee = Melee::default();
            let mut performance = Performance::default();
            let mut support = Support::default();
            let mut origin = V::ZERO;
            // Three room strikes at 60 Hz, including the continuation
            // and the constrained wall grip. The locomotion run covers
            // forward, lateral, reverse and braking foot support.
            let frames = match scenario {
                "surface" => 64,
                "shield" => 120,
                _ => 96,
            };
            for n in 0..frames {
                let clock = f64::from(n) * DT;
                if scenario == "shield" {
                    // Release the held equipment during recovery and
                    // reacquire it as the player starts walking again.
                    rig.sword = !(96..110).contains(&n);
                    rig.shield = rig.sword;
                }
                let velocity = if scenario == "locomotion" {
                    match n {
                        0..=20 => [1.5, 0.],
                        21..=39 => [5., 0.],
                        40..=58 => [0., 5.],
                        59..=76 => [-4.5, 0.],
                        _ => [0., 0.],
                    }
                } else if scenario == "shield" && !(30..96).contains(&n) {
                    [1.4, 0.]
                } else {
                    [0., 0.]
                };
                let strike = scenario != "locomotion" && matches!(n, 8 | 26 | 44);
                let defense = if scenario == "shield" && (62..96).contains(&n) {
                    if n < 75 {
                        1
                    } else {
                        4
                    }
                } else {
                    0
                };
                let dash = scenario == "shield" && (81..90).contains(&n);
                let attack = motion.attack_time.is_some();
                motion.advance(
                    Sample {
                        distance: f64::hypot(velocity[0], velocity[1]) * DT,
                        velocity,
                        face: 0.,
                        held: false,
                        grounded: true,
                        attacking: attack,
                        replica: true,
                        strike,
                    },
                    DT,
                    legs[0].length(),
                );
                let movement = V::new(velocity[0], 0., -velocity[1]);
                origin += movement * DT;
                if dash {
                    support = Support::default();
                } else {
                    support.advance(origin, motion.heading, movement, DT, false);
                }
                melee.advance(
                    Action {
                        combo: (1 + ((n - 8_i32).max(0) / 18).min(2)) as u8,
                        defense,
                        dashing: dash,
                        direction: 1.2,
                        strike,
                        on_foot: true,
                    },
                    DT,
                );
                if scenario == "surface" && strike {
                    melee.solid = Some(Solid {
                        at: V::new(0.03, 1.04, 0.78),
                        normal: -V::Z,
                        wood: n == 8,
                    });
                }
                performance.advance(
                    Events {
                        hp: if n >= 78 { 0.8 } else { 1. },
                        dash: u8::from(dash),
                        ..Default::default()
                    },
                    DT,
                    motion.slash().0,
                );
                let mixer = source.mix(&motion, &melee, &rig, clock);
                let (before, hips) = compose(
                    &source,
                    &mixer,
                    &rig,
                    rest,
                    &legs,
                    &motion,
                    &melee,
                    &performance,
                    &mut support,
                    clock,
                );
                let mut after = before;
                anatomy::constrain(&mut after, &rig, legs.each_ref());
                assert!(after.q.iter().all(|q| q.is_normalized()));
                let wrist = (0..2)
                    .map(|i| {
                        hand(&rig, i, &before, hips)
                            .0
                            .distance(hand(&rig, i, &after, hips).0)
                    })
                    .fold(0., f64::max);
                let shoe = (0..2)
                    .map(|i| ankle(&before, hips, &legs, i).distance(ankle(&after, hips, &legs, i)))
                    .fold(0., f64::max);
                let blade = if rig.sword {
                    tip(&before, hips, &rig).distance(tip(&after, hips, &rig))
                } else {
                    0.
                };
                assert!(
                    wrist < 0.045,
                    "{name} {scenario} tick {n}: wrist shifted {wrist}"
                );
                assert!(
                    shoe < 0.002,
                    "{name} {scenario} tick {n}: ankle shifted {shoe}"
                );
                assert!(
                    blade < 0.025,
                    "{name} {scenario} tick {n}: blade shifted {blade}"
                );
                if scenario == "surface" && matches!(n, 16 | 34 | 53) {
                    let target = melee.solid.unwrap().at;
                    let (wrist, rotation) = hand(&rig, 0, &after, hips);
                    let palm = rig.knuckle.normalize();
                    let edge = (rig.blade - palm * rig.blade.dot(palm)).normalize();
                    let start = wrist + rotation * (palm * 0.071 - palm.cross(edge) * 0.034);
                    let direction = rotation * edge;
                    let contact =
                        start + direction * (target - start).dot(direction).clamp(0., 0.913);
                    assert!(
                        contact.distance(target) < 0.03,
                        "{name} contact tick {n} missed by {}",
                        contact.distance(target)
                    );
                }
                let (attack, _) = motion.slash();
                let walk = motion.moving * (1. - attack);
                let curl = 0.54 * motion.run() * walk * (1. - melee.brace());
                let curl =
                    (curl > 0.001 && support.active() && !rig.sword && !rig.shield).then_some(curl);
                // Body controls use the posed frame and the same final helper
                // bake as Avatar::practice. Fingers instead retain the actual
                // room mixer blend, including closed-grip overrides.
                let local = source.avatar.baked(&after, [Hand::new(0.); 2], clock);
                let rotations: HashMap<_, _> = quality
                    .joint_names()
                    .map(|joint| {
                        let q = if joint.contains("_hand_") {
                            mixer.finger(joint, curl)
                        } else {
                            local.get(joint).unwrap()
                        };
                        assert!(
                            q.is_normalized(),
                            "{name} {scenario} tick {n}: {joint} is not normalized"
                        );
                        (joint, q)
                    })
                    .collect();
                assert_eq!(rotations.len(), 88);
                let rotation = |joint: &str| rotations.get(joint).copied();
                quality.angles.check(
                    |name| rotation(name).unwrap(),
                    |joint, metric, value, limit| {
                        assert!(
                            value <= limit,
                            "{name} {scenario} tick {n}: {joint} {metric} {value} exceeds {limit}"
                        );
                    },
                );
                let metrics = quality.evaluate(rotation);
                assert_eq!(metrics.len(), 88);
                for joint in metrics {
                    assert!(
                        !joint.fails(),
                        "{name} {scenario} tick {n}: {} {:?}",
                        joint.joint,
                        joint.failures().collect::<Vec<_>>()
                    );
                }
            }
        }
    }
}
