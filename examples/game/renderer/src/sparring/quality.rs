//! Run the client's real input programs through the controller, baked Vesper
//! skeleton and CPU skin. The report retains the worst sample per defect so
//! the web reviewer can seek to the same fractional tick, camera and character.
use super::*;
use crate::{
    motion_bank::NAMES,
    rig_fixture::{
        player,
        skin_pose::{LocalPose, SkinPose},
    },
    skin_quality::{JointQuality, SkinQuality},
};
use game_sim::mobpit::sparring::{Mode, HZ};
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, fs};

#[derive(Serialize)]
struct Extreme {
    drill: String,
    tick: f64,
    player: usize,
    swap: bool,
    value: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    rest: Option<f64>,
}

#[derive(Default, Serialize)]
struct Joint {
    worst: BTreeMap<&'static str, Extreme>,
    frames: usize,
    samples: usize,
    rings: usize,
    max_angle: f64,
    max_step: f64,
    max_speed: Option<f64>,
    min_section: Option<f64>,
    min_volume: Option<f64>,
    min_area: Option<f64>,
    max_stretch: Option<f64>,
    collapsed: Option<f64>,
    stretched: Option<f64>,
    inverted: Option<f64>,
}

impl Joint {
    fn record(&mut self, at: Sample<'_>, m: &JointQuality, q: Q, step: f64, speed: Option<f64>) {
        self.frames += 1;
        self.samples = m.samples;
        self.rings = m.rings;
        let angle = q.angle_between(Q::IDENTITY).to_degrees();
        let sample = |value, rest| Extreme {
            drill: at.drill.to_owned(),
            tick: at.tick,
            player: at.player,
            swap: at.swap,
            value,
            rest,
        };
        if self.frames == 1 || angle > self.max_angle {
            self.max_angle = angle;
            self.worst.insert("max_angle", sample(angle, None));
        }
        if let Some(speed) = speed.filter(|&v| self.max_speed.is_none_or(|old| v > old)) {
            self.max_speed = Some(speed);
            self.worst.insert("max_speed", sample(speed, None));
        }
        if step > self.max_step {
            self.max_step = step;
            self.worst.insert("max_step", sample(step, None));
        }
        for (key, bound, measurement, rest, minimum) in [
            (
                "min_section",
                &mut self.min_section,
                m.cross_section_ratio,
                None,
                true,
            ),
            (
                "min_volume",
                &mut self.min_volume,
                m.volume_ratio,
                None,
                true,
            ),
            (
                "min_area",
                &mut self.min_area,
                m.min_area_ratio,
                m.min_area_rest_m2,
                true,
            ),
            (
                "max_stretch",
                &mut self.max_stretch,
                m.max_edge_stretch,
                m.max_stretch_rest_m,
                false,
            ),
            (
                "collapsed",
                &mut self.collapsed,
                m.collapsed_fraction,
                None,
                false,
            ),
            (
                "stretched",
                &mut self.stretched,
                m.stretched_fraction,
                None,
                false,
            ),
            (
                "inverted",
                &mut self.inverted,
                m.inverted_fraction,
                None,
                false,
            ),
        ] {
            if let Some(value) = measurement {
                if bound.is_none_or(|old| if minimum { value < old } else { value > old }) {
                    *bound = Some(value);
                    self.worst.insert(key, sample(value, rest));
                }
            }
        }
    }
}

#[derive(Default)]
struct Audit {
    joints: BTreeMap<String, Joint>,
    worst: BTreeMap<String, Value>,
    frames: usize,
    metrics: BTreeMap<String, f64>,
}

#[derive(Clone, Copy)]
struct Sample<'a> {
    drill: &'a str,
    tick: f64,
    swap: bool,
    player: usize,
}

struct History {
    turns: [Q; HISTORY],
    origin: V,
}

impl Audit {
    fn flag(&mut self, at: Sample<'_>, joint: &str, reason: &str, severity: f64) {
        let Sample {
            drill,
            tick,
            swap,
            player,
        } = at;
        let key = format!("{drill}/{player}/{swap}/{joint}/{reason}");
        if let Some(item) = self.worst.get_mut(&key) {
            item["count"] = json!(item["count"].as_u64().unwrap() + 1);
            if severity > item["severity"].as_f64().unwrap() {
                item["tick"] = json!(tick);
                item["severity"] = json!(severity);
            }
        } else {
            self.worst.insert(key, json!({ "drill": drill, "player": player, "tick": tick, "swap": swap, "joint": joint, "reason": reason, "severity": severity, "count": 1 }));
        }
    }

    fn measure(
        &mut self,
        at: Sample<'_>,
        skin: &SkinQuality,
        pose: LocalPose<'_>,
        translation: Option<V>,
        previous: &mut Vec<History>,
    ) {
        skin.angles.check(
            |name| pose.get(name).unwrap(),
            |name, metric, value, limit| {
                self.maximum(&format!("{name} {metric}"), value);
                if value > limit {
                    self.flag(at, name, metric, value);
                }
            },
        );
        let measurements = skin.evaluate(|name| pose.get(name));
        assert_eq!(measurements.len(), 88);
        self.frames += 1;
        for (i, m) in measurements.iter().enumerate() {
            let name = m.joint.as_str();
            let q = pose.get(name).unwrap();
            assert!(q.is_normalized(), "{name} in {} at {}", at.drill, at.tick);
            let origin = m.origin + translation.unwrap_or_default();
            assert!(origin.is_finite());
            let (step, speed) = if let Some(last) = previous.get_mut(i) {
                // Retain a full sixtieth of a second, also checking each
                // shorter interval for a transient spike or reversal.
                let change = last
                    .turns
                    .iter()
                    .map(|v| q.angle_between(*v))
                    .fold(0., f64::max)
                    .to_degrees();
                last.turns.rotate_left(1);
                last.turns[HISTORY - 1] = q;
                // Only the playable pair has world-space root motion. Source
                // clips have no shared reference for a world-space speed.
                let speed = translation.map(|_| origin.distance(last.origin) * RATE);
                last.origin = origin;
                (change, speed)
            } else {
                previous.push(History {
                    turns: [q; HISTORY],
                    origin,
                });
                (0., None)
            };
            self.joints
                .entry(name.into())
                .or_default()
                .record(at, m, q, step, speed);
            if let Some(v) = speed.filter(|&v| v > MAX_SPEED) {
                self.flag(at, name, "pivot speed (m/s)", v);
            }
            if step > 40. {
                self.flag(at, name, "angular step", step);
            }
            for (why, severity) in m.failures() {
                self.flag(at, name, why, severity);
            }
        }
    }

    fn geometry(
        &mut self,
        at: Sample<'_>,
        rigs: &[Body<'_>; 2],
        poses: &[Pose; 2],
        bout: &Bout,
        stationary: bool,
    ) {
        let i = at.player;
        let j = 1 - i;
        let (body, pose) = (&rigs[i], &poses[i]);
        let stationary = stationary && !pose.knocked_out;
        assert!(pose.frame.hips.is_finite());
        let hips = body.rest + pose.frame.hips;
        let head = body.head_point(pose);
        let chest = body.torso(pose).0;
        let scale = body.scale();
        let q = pose.frame.q;
        let mut center = hips * 0.15 + chest * 0.37 + head * 0.08;
        let mut support = [V::ZERO; 2];
        let mut check = |name: &str, what: &str, value: f64, limit: f64| {
            self.maximum(what, value);
            if value > limit {
                self.flag(at, name, what, value);
            }
        };
        let inner = [0, 1].map(|p| spacing::inner(&rigs[p], &poses[p]));
        for (name, metric, value) in penetration(&inner, i) {
            check(name, metric, value, 0.010);
        }
        // Conservative inner volumes allow the surface contacts in grappling.
        // Check the final bones, after the receiving pose and pins have moved.
        let cores = |p: usize| {
            let rig = &rigs[p];
            let f = &poses[p];
            let r = rig.scale();
            [
                (rig.head_point(f), 0.087 * r),
                (rig.torso(f).0, 0.105 * r),
                (rig.rest + f.frame.hips, 0.10 * r),
            ]
        };
        for ((p, r), joint) in cores(i).into_iter().zip(["head", "spine_3", "hips"]) {
            for (other, r2) in cores(j) {
                check(
                    joint,
                    "core penetration (m)",
                    r + r2 - p.distance(other),
                    0.012,
                );
            }
        }
        for (side, leg) in body.legs.iter().enumerate() {
            let arm = body.arm(pose, side);
            let k = 14 + 4 * side;
            let thigh = q[0] * q[k];
            let shin = thigh * q[k + 1];
            let shoe = shin * q[k + 2];
            let socket = hips + q[0] * leg.socket;
            let knee = socket + thigh * leg.thigh;
            let ankle = knee + shin * leg.shin;
            let sole = body.sole(side, ankle, shoe);
            check(NAMES[k + 2], "sole depth (m)", -sole.y, 0.001);
            assert!(sole.distance(pose.soles[side]) < 0.0001);
            support[side] = (ankle + shoe * V::Z * 0.05).with_y(0.);
            center += (socket + knee) * 0.05
                + (knee + ankle) * 0.025
                + (arm.socket + arm.elbow) * 0.015
                + (arm.elbow + arm.hand) * 0.010;
            for (joint, point) in [
                (k - 6, arm.elbow),
                (k - 5, arm.hand),
                (k + 1, knee),
                (k + 2, ankle),
            ] {
                for (p, r) in cores(i) {
                    check(
                        NAMES[joint],
                        "self penetration (m)",
                        r - point.distance(p),
                        0.012,
                    );
                }
                for (p, r) in cores(j) {
                    check(
                        NAMES[joint],
                        "opponent penetration (m)",
                        r - point.distance(p),
                        0.012,
                    );
                }
            }
            if stationary {
                check(NAMES[k + 2], "stationary shoe lift (m)", sole.y, 0.012);
            }
        }
        let action = bout.players[i].action;
        if Footwork::grounded(action) && !pose.knocked_out {
            // Walking and evasion may lift either shoe. They should
            // transfer weight to the other foot before it leaves the mat.
            let side = usize::from(pose.soles[1].y < pose.soles[0].y);
            check(
                NAMES[16 + side * 4],
                "support shoe lift (m)",
                pose.soles[side].y,
                0.012,
            );
        }
        if stationary {
            let delta = support[1] - support[0];
            let t = (center - support[0]).dot(delta) / delta.length_squared().max(1e-8);
            let offset = center
                .with_y(0.)
                .distance(support[0] + delta * t.clamp(0., 1.));
            check("hips", "standing balance offset (m)", offset, 0.12 * scale);
        }
        if pose.equipment == Equipment::SwordShield {
            // The shoulder and hand can be clear even while the far end of
            // a tipped shield cuts across a face. Measure the full outline.
            let panel = shield::panel(body, pose);
            let other = shield::panel(&rigs[j], &poses[j]);
            let toward = V::Z * (poses[j].frame.hips.z - poses[i].frame.hips.z).signum();
            check(
                "left_elbow",
                "shield overlap (m)",
                -shield::gap(panel, other, toward),
                0.001,
            );
            for (why, p) in [
                ("shield through self (m)", i),
                ("shield through opponent (m)", j),
            ] {
                for (point, r) in armed::cores(&rigs[p], &poses[p]) {
                    check("left_elbow", why, r - panel.distance(point), 0.012);
                }
            }
            let arm = body.arm(pose, 0);
            let (_, edge, hilt) = armed::blade(body);
            let start = arm.hand + arm.wrist * hilt;
            let edge = arm.wrist * edge;
            let blade = spacing::Capsule {
                a: start,
                b: start + edge * armed::BLADE_LENGTH,
                radius: 0.013,
            };
            for (owner, hull) in inner.iter().enumerate() {
                let own = owner == i;
                for (chain, parts) in hull.iter().enumerate() {
                    for (part, &segment) in parts.iter().enumerate() {
                        let name = NAMES[JOINTS[chain][part]];
                        if !(own && chain == 0 && part >= 1) {
                            let why = if own {
                                "blade through own limb (m)"
                            } else {
                                "blade through opposing limb (m)"
                            };
                            check(name, why, depth(blade, segment), 0.010);
                        }
                        if !(own && chain == 1 && part >= 1) {
                            let why = if own {
                                "shield through own limb (m)"
                            } else {
                                "shield through opposing limb (m)"
                            };
                            let separation = (0..=8)
                                .map(|k| panel.distance(segment.point(f64::from(k) / 8.)))
                                .fold(f64::INFINITY, f64::min);
                            check(name, why, segment.radius - separation, 0.010);
                        }
                    }
                }
            }
            for (why, p) in [
                ("blade through own shield (m)", i),
                ("blade through opposing shield (m)", j),
            ] {
                let shield = shield::panel(&rigs[p], &poses[p]);
                check(
                    "right_hand",
                    why,
                    shield.blade_depth(start - edge * 0.174, blade.b),
                    0.001,
                );
            }
            // The ordinary blade tolerance allows the authored hit.
            // A stopped cut must stay clear even if the shield drops.
            if matches!(action, Action::Slash | Action::Cleave) && armed::deflected(bout, i) {
                let (face, radius) = armed::cores(&rigs[j], &poses[j])[0];
                let distance = blade_distance(start, edge, face);
                check(
                    "right_hand",
                    "deflected blade inside head margin (m)",
                    radius + 0.025 - distance,
                    0.,
                );
            }
            for (why, p) in [
                ("blade through self (m)", i),
                ("blade through opponent (m)", j),
            ] {
                for (point, r) in armed::cores(&rigs[p], &poses[p]) {
                    let miss = blade_distance(start, edge, point);
                    check("right_hand", why, r - miss, 0.035);
                }
            }
        }
    }

    fn maximum(&mut self, key: &str, value: f64) {
        let m = self.metrics.entry(key.into()).or_default();
        *m = m.max(value);
    }
}

// The arm, leg and trunk capsules use the named proximal joint.
// Test every pair, including chains the solver couldn't move. Exempt
// only connections that must overlap in a correctly assembled body.
const JOINTS: [[usize; 3]; 5] = [
    [7, 8, 9],
    [11, 12, 13],
    [14, 15, 16],
    [18, 19, 20],
    [0, 3, 5],
];

fn blade_distance(base: V, edge: V, point: V) -> f64 {
    let d = point - base;
    (d - edge * d.dot(edge).clamp(0., armed::BLADE_LENGTH)).length()
}

fn depth(a: spacing::Capsule, b: spacing::Capsule) -> f64 {
    let (s, t) = a.nearest(b);
    a.radius + b.radius - a.point(s).distance(b.point(t))
}

fn penetration(
    inner: &[[[spacing::Capsule; 3]; 5]; 2],
    i: usize,
) -> [(&'static str, &'static str, f64); 2] {
    [i, 1 - i].map(|j| {
        let label = if i == j {
            "own limb penetration (m)"
        } else {
            "opposing limb penetration (m)"
        };
        let mut worst = ("", label, 0.);
        for (a, part) in inner[i].iter().enumerate() {
            for (b, other) in inner[j].iter().enumerate() {
                if i == j && a >= b {
                    continue;
                }
                for (s, &x) in part.iter().enumerate() {
                    for (t, &y) in other.iter().enumerate() {
                        if i == j && b == 4 && t < 2 && s == 0 {
                            continue;
                        }
                        let d = depth(x, y);
                        if d > worst.2 {
                            worst = (NAMES[JOINTS[a][s]], label, d);
                        }
                    }
                }
            }
        }
        worst
    })
}

#[test]
fn capsules_find_crossings_and_parallel_contact_away_from_the_endpoints() {
    use spacing::Capsule;
    let line = |a, b| Capsule { a, b, radius: 0.03 };
    let arm = line(-V::X, V::X);
    for (other, expected) in [
        (line(-V::Y, V::Y), 0.06),
        (
            line(V::X * 0.5 + V::Y * 0.04, V::X * 2. + V::Y * 0.04),
            0.02,
        ),
        (line(V::Z * 0.12, V::Z * 0.12 + V::X), -0.06),
    ] {
        assert!((depth(arm, other) - expected).abs() < 1e-9);
        assert!((depth(other, arm) - expected).abs() < 1e-9);
    }
}

#[test]
fn shield_outline_clips_the_whole_segment() {
    let p = shield::Panel {
        center: V::ZERO,
        axis: V::Y,
        normal: V::Z,
    };
    for (a, b, depth) in [
        (-V::Z, V::Z, 0.032),
        (-V::X, V::X, 0.032),
        (-V::X + 0.03 * V::Z, V::X + 0.03 * V::Z, 0.002),
        (-V::X + 0.5 * V::Y, V::X + 0.5 * V::Y, 0.),
        (V::Z, V::Z * 0.04, 0.),
    ] {
        assert!((p.blade_depth(a, b) - depth).abs() < 1e-8);
        assert!((p.blade_depth(b, a) - depth).abs() < 1e-8);
    }
}

type Program = (String, bool, Vec<[u16; 2]>);

const RIGS: [&str; 2] = ["kael", "lyra"];
const SUBSTEPS: usize = 8;
const HISTORY: usize = (HZ as usize * SUBSTEPS) / 60;
const RATE: f64 = HZ as f64 * SUBSTEPS as f64;
// Regression budget for popping between pose samples, including takedowns.
// This is an animation diagnostic, not a physiological speed limit.
const MAX_SPEED: f64 = 20.;

struct Cast {
    bones: [(Rig, V, [Leg; 2]); 2],
    avatars: [SkinPose; 2],
    skins: [SkinQuality; 2],
    bank: Bank,
}

impl Cast {
    fn load() -> Self {
        Self {
            bones: RIGS.map(player),
            avatars: RIGS.map(SkinPose::load),
            skins: RIGS.map(SkinQuality::load),
            bank: Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec())
                .unwrap(),
        }
    }

    fn replay(
        &self,
        mat: &mut [Audit; 2],
        (drill, armed, inputs): &Program,
        measure: impl Fn(f64) -> bool,
    ) {
        let start = if *armed {
            Bout::armed(Mode::Versus)
        } else {
            Bout::new(Mode::Versus)
        };
        self.replay_from(mat, drill, inputs, start, measure);
    }

    fn replay_from(
        &self,
        mat: &mut [Audit; 2],
        drill: &str,
        inputs: &[[u16; 2]],
        start: Bout,
        measure: impl Fn(f64) -> bool,
    ) {
        assert!(!inputs.is_empty());
        for swap in [false, true] {
            let order = [usize::from(swap), usize::from(!swap)];
            let rigs = order.map(|i| tests::rig(RIGS[i], &self.bones[i]));
            let mut bout = start.clone();
            let mut director = Director::default();
            let mut previous = [Vec::new(), Vec::new()];
            for f in 0..=inputs.len() * SUBSTEPS {
                if f > 0 && f % SUBSTEPS == 0 {
                    director.step(&self.bank, &mut bout, &rigs, inputs[f / SUBSTEPS - 1]);
                }
                let sample_tick = f as f64 / SUBSTEPS as f64;
                if !measure(sample_tick) {
                    previous.iter_mut().for_each(Vec::clear);
                    continue;
                }
                let alpha = if bout.hit_stop > 0 || bout.winner.is_some() {
                    0.
                } else {
                    sample_tick.fract()
                };
                let tick = if bout.hit_stop > 0 {
                    bout.feedback.tick
                } else {
                    bout.tick
                };
                let clock = (f64::from(tick) + alpha) / f64::from(HZ);
                let poses = director.sample(&self.bank, &bout, &rigs, alpha);
                for (p, pose) in poses.iter().enumerate() {
                    let id = order[p];
                    let at = Sample {
                        drill,
                        tick: sample_tick,
                        swap,
                        player: p,
                    };
                    let local = self.avatars[id].baked(&pose.frame, pose.hands, clock);
                    mat[id].measure(
                        at,
                        &self.skins[id],
                        local,
                        Some(pose.frame.hips),
                        &mut previous[p],
                    );
                    let fighter = bout.players[p];
                    let stationary = matches!(fighter.action, Action::Ready | Action::Cover)
                        && fighter.age >= 7
                        && !director.feet[p].moving();
                    mat[id].geometry(at, &rigs, &poses, &bout, stationary);
                }
            }
        }
    }
}

// Probe motions between the 240 Hz correction samples. Testing only the
// anchors misses a wrist threading the ribs and knees crossing in a bridge.
#[test]
fn contacts_remain_clear_and_continuous_between_anchors() {
    use game_sim::mobpit::sparring::{DOWN, GRAB, GUARD, HEAVY, LEFT, LIGHT, RIGHT, WRESTLE};
    const N: usize = 16;
    let bones = RIGS.map(player);
    let bank =
        Bank::parse(include_bytes!("../../vesper/motion/sparring/poses.bin").to_vec()).unwrap();
    let mut bridge = vec![[0; 2]; 134];
    bridge[0][1] = GRAB | DOWN;
    bridge[73][0] = GRAB;
    let mut shoulder = vec![[0; 2]; 62];
    shoulder[0][0] = GRAB;
    shoulder[30][0] = HEAVY;
    // Queue the throw during the reach. The earlier grip changes the
    // path the head takes past the carrier's collar.
    let mut buffered = vec![[WRESTLE; 2]; 50];
    buffered[0][0] |= GRAB;
    buffered[2][0] |= HEAVY;
    let mut knee = vec![[0; 2]; 59];
    knee[0][0] = GRAB;
    knee[30][0] = LIGHT;
    // Both hands were clear at the endpoints but crossed on release.
    let mut escape = vec![[0, LEFT]; 30];
    escape[0][0] = RIGHT | GRAB;
    escape[15][1] |= GRAB;
    let mut bash = vec![[0, GUARD]; 35];
    bash[..4].fill([RIGHT, GUARD]);
    bash[10][0] = GRAB;
    let mut parry = vec![[0; 2]; 38];
    parry[0][1] = HEAVY;
    parry[13][0] = GUARD;
    parry[23][0] = LIGHT;
    for (name, armed, inputs, windows) in [
        ("bridge", false, bridge, &[4..20, 87..92, 129..134][..]),
        ("shoulder", false, shoulder, &[40..48, 55..62]),
        ("buffered shoulder", false, buffered, &[38..41, 42..49]),
        ("boxing", false, vec![[LIGHT, 0]; 24], &[3..7, 15..24]),
        ("escape", false, escape, &[9..16, 23..29]),
        ("knee", false, knee, &[40..45, 54..59]),
        ("bash", true, bash, &[0..5, 15..31]),
        ("parry", true, parry, &[12..19, 30..38]),
    ] {
        for order in [[0, 1], [1, 0]] {
            let rigs = order.map(|i| tests::rig(RIGS[i], &bones[i]));
            let mut bout = if armed {
                Bout::armed(Mode::Versus)
            } else {
                Bout::new(Mode::Versus)
            };
            let mut director = Director::default();
            let mut end = director.sample(&bank, &bout, &rigs, 1.);
            for (tick, &keys) in inputs.iter().enumerate() {
                director.step(&bank, &mut bout, &rigs, keys);
                let start = director.sample(&bank, &bout, &rigs, 0.);
                for (a, b) in start.iter().zip(end) {
                    assert_eq!(a.frame.q, b.frame.q, "{name} at tick {tick}");
                    assert_eq!(a.frame.hips, b.frame.hips, "{name} at tick {tick}");
                }
                end = director.sample(&bank, &bout, &rigs, 1.);
                if !windows.iter().any(|window| window.contains(&tick)) {
                    continue;
                }
                let hulls = |poses: &[Pose; 2]| [0, 1].map(|i| spacing::inner(&rigs[i], &poses[i]));
                let mut last = hulls(&start);
                for f in 1..=N {
                    let alpha = f as f64 / N as f64;
                    let poses = director.sample(&bank, &bout, &rigs, alpha);
                    let inner = hulls(&poses);
                    let at = tick as f64 + 1. + alpha;
                    for i in 0..2 {
                        for (joint, label, depth) in penetration(&inner, i) {
                            assert!(depth <= 0.010, "{name} {at} P{i} {joint} {label} {depth}");
                        }
                        for (j, (current, old)) in inner[i]
                            .iter()
                            .flatten()
                            .zip(last[i].iter().flatten())
                            .enumerate()
                        {
                            let speed = current.a.distance(old.a).max(current.b.distance(old.b))
                                * f64::from(HZ)
                                * N as f64;
                            let joint = NAMES[JOINTS[j / 3][j % 3]];
                            assert!(speed <= MAX_SPEED, "{name} {at} P{i} {joint} {speed} m/s");
                        }
                    }
                    last = inner;
                }
            }
        }
    }
}

// The arm and leg checks can pass even with the load floating above
// the supporting fighter. Check the default clothed meshes directly.
#[test]
fn the_shoulders_carry_weight_through_a_throw_and_a_bridge() {
    let cast = Cast::load();
    for tee in ["Crew neck T-shirt", "Crew neck T-shirt fine"] {
        check_throw_support(&cast, tee);
    }
}

fn check_throw_support(cast: &Cast, tee: &str) {
    use crate::skin_quality::surfaces::Surfaces;
    use game_sim::mobpit::sparring::{DOWN, GRAB, HEAVY};
    let skins =
        [0, 1].map(|i| Surfaces::load(RIGS[i], cast.bones[i].1.y / REFERENCE_HIP_HEIGHT, tee));
    for order in [[0, 1], [1, 0]] {
        let rigs = order.map(|i| tests::rig(RIGS[i], &cast.bones[i]));
        for (bridge, samples) in [
            (
                false,
                &[
                    48., 49., 50., 51., 51.5, 52., 52.5, 53., 53.5, 54., 54.5, 55., 55.5, 56.,
                    56.5, 57., 57.375, 58.,
                ][..],
            ),
            (
                true,
                &[
                    83., 85., 88., 89.875, 91., 93., 95., 96., 98., 100., 102., 104.,
                ][..],
            ),
        ] {
            let mut bout = Bout::new(Mode::Versus);
            let mut director = Director::default();
            let mut tick = 0;
            for &time in samples {
                while (tick + 1) as f64 <= time {
                    let keys = match (bridge, tick) {
                        (true, 0) => [0, GRAB | DOWN],
                        (true, 73) | (false, 0) => [GRAB, 0],
                        (false, 30) => [HEAVY, 0],
                        _ => [0, 0],
                    };
                    director.step(&cast.bank, &mut bout, &rigs, keys);
                    tick += 1;
                }
                let poses = director.sample(&cast.bank, &bout, &rigs, time.fract());
                let [a, b] = [0, 1].map(|i| {
                    let id = order[i];
                    let p = poses[i];
                    let pose = cast.avatars[id].baked(&p.frame, p.hands, time / f64::from(HZ));
                    // The shirt's left key comes first. The rig stores the right arm first.
                    let lift = [1, 0].map(|side| {
                        let j = 6 + 4 * side;
                        let upper =
                            p.frame.q[j] * p.frame.q[j + 1] * rigs[i].arms.upper[side].normalize();
                        crate::shirt_fit::lifted(-upper.y as f32) as f32
                    });
                    skins[id].project(&cast.skins[id], p.frame.hips, |n| pose.get(n), lift)
                });
                let name = RIGS[order[0]];
                if bridge {
                    let low = a.lowest.min(b.lowest);
                    assert!(
                        (-0.008..0.035).contains(&low),
                        "{name} roll contact {low} at {time}"
                    );
                    if time <= 93. {
                        let back = a.back.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
                        assert!(
                            a.face >= 0. && back < 0.022 && a.sole[1].abs() < 0.005,
                            "{name} at {time} back {back} face {} shoe {}",
                            a.face,
                            a.sole[1]
                        );
                    }
                } else {
                    let gap = a
                        .back
                        .iter()
                        .flat_map(|p| b.front.iter().map(move |q| p.distance_squared(*q)))
                        .fold(f32::INFINITY, f32::min)
                        .sqrt();
                    assert!(gap < 0.020, "{name} lost {tee} contact at {time}: {gap} m");
                }
            }
        }
    }
}

// A wrist outside the thigh can leave the thumb and all four fingers
// inside it. Inspect both sides of the grip and the opening hand at release.
#[test]
fn hands_cup_the_thigh_and_clear_the_shorts_on_release() {
    use crate::skin_quality::surfaces::Surfaces;
    use game_sim::mobpit::sparring::{DOWN, GRAB, HEAVY, UP};
    let cast = Cast::load();
    let outfits = [0, 1].map(|i| {
        Surfaces::load(
            RIGS[i],
            cast.bones[i].1.y / REFERENCE_HIP_HEIGHT,
            "Crew neck T-shirt",
        )
    });
    for order in [[0, 1], [1, 0]] {
        let rigs = order.map(|i| tests::rig(RIGS[i], &cast.bones[i]));
        let [lead, receiver] = order;
        for (slam, samples) in [
            (false, &[8.5, 9., 22., 24., 28., 35., 37., 41., 54.][..]),
            (
                true,
                &[
                    40., 48., 54.5, 62., 64.875, 65., 68., 70., 72., 74.125, 76.5, 78.,
                ][..],
            ),
        ] {
            let mut bout = Bout::new(Mode::Versus);
            let mut director = Director::default();
            let mut tick = 0;
            for &time in samples {
                while (tick + 1) as f64 <= time {
                    let keys = match (slam, tick) {
                        (false, 0) => [DOWN | GRAB, 0],
                        (true, 0) => [GRAB, 0],
                        (true, 30) => [UP | HEAVY, 0],
                        _ => [0, 0],
                    };
                    director.step(&cast.bank, &mut bout, &rigs, keys);
                    tick += 1;
                }
                let poses = director.sample(&cast.bank, &bout, &rigs, time.fract());
                let local = [0, 1].map(|i| {
                    let p = poses[i];
                    cast.avatars[order[i]].baked(&p.frame, p.hands, time / f64::from(HZ))
                });
                // A hand can keep perfect contact while the loaded shoulder folds.
                if slam {
                    let arm = cast.skins[lead]
                        .evaluate(|key| local[0].get(key))
                        .into_iter()
                        .find(|m| m.joint == "right_arm")
                        .unwrap();
                    assert!(!arm.fails(), "{} at {time}: {arm:?}", RIGS[lead]);
                }
                let f = &poses[1].frame;
                for (side, hand) in ["right_hand", "left_hand"].into_iter().enumerate() {
                    if slam && side == 1 {
                        continue;
                    }
                    let points = cast.skins[lead]
                        .patch_points(hand, poses[0].frame.hips, |key| local[0].get(key));
                    let leg = rigs[1].legs[1 - side];
                    let hip = rigs[1].rest + f.hips + f.q[0] * leg.socket;
                    let axis = f.q[0] * f.q[14 + 4 * (1 - side)] * leg.thigh;
                    let offset = |p: V| {
                        let t = (axis.dot(p - hip) / axis.length_squared()).clamp(0., 1.);
                        p - hip - axis * t
                    };
                    let arm = rigs[0].arm(&poses[0], side);
                    let sign = if side == 0 { 1. } else { -1. };
                    let mut edge = rigs[0].arms.blade;
                    edge.x *= sign;
                    let palm = arm.wrist * edge.cross(arm.grip).normalize() * sign;
                    let inward = -offset(arm.hand + arm.wrist * arm.grip).normalize();
                    let inner = points
                        .iter()
                        .map(|p| offset(p.as_dvec3()).length())
                        .fold(f64::INFINITY, f64::min);
                    let (gap, depth) = outfits[receiver].shorts_contact(
                        &cast.skins[receiver],
                        f.hips,
                        |n| local[1].get(n),
                        &points,
                    );
                    let label = (RIGS[lead], bout.players[0].action, time, hand);
                    // Keep the whole hand outside the thigh core even
                    // when the closest garment vertex is on the hem.
                    assert!(
                        inner > 0.065 && depth < 0.015,
                        "{label:?} core distance {inner}, cloth depth {depth}"
                    );
                    let held = if slam {
                        time <= 65.
                    } else {
                        (22.0..=35.0).contains(&time)
                    };
                    if held {
                        assert!(
                            gap < 0.020 && palm.dot(inward) > 0.90,
                            "{label:?} gap {gap}, palm cosine {}",
                            palm.dot(inward)
                        );
                    } else if slam && time >= 76. {
                        let bend = (arm.hand - arm.elbow).angle_between(arm.wrist * arm.grip);
                        assert!(bend < 0.84, "{label:?} wrist bend {bend}");
                    }
                }
            }
        }
    }
}

// A body shot can bring the defender's head right into a missed jab.
// Check the knuckles and the face at the cue and between simulation steps.
#[test]
fn an_out_of_range_jab_clears_a_ducking_head() {
    use game_sim::mobpit::sparring::{ResultKind, DOWN, LEFT, LIGHT, RIGHT};
    let cast = Cast::load();
    for order in [[0, 1], [1, 0]] {
        let rigs = order.map(|i| tests::rig(RIGS[i], &cast.bones[i]));
        let mut bout = Bout::new(Mode::Versus);
        let mut director = Director::default();
        for tick in 0..20 {
            let keys = match tick {
                0..=2 => [LEFT, RIGHT],
                12 => [LIGHT, 0],
                14 => [0, DOWN | LIGHT],
                _ => [0, 0],
            };
            director.step(&cast.bank, &mut bout, &rigs, keys);
        }
        assert_eq!(bout.feedback.action, Action::Jab);
        assert_eq!(bout.feedback.kind, ResultKind::Missed);
        for alpha in [0., 0.5] {
            let poses = director.sample(&cast.bank, &bout, &rigs, alpha);
            let clock = (f64::from(bout.tick) + alpha) / f64::from(HZ);
            let points = |player: usize, name: &str| {
                let id = order[player];
                let p = poses[player];
                let pose = cast.avatars[id].baked(&p.frame, p.hands, clock);
                cast.skins[id].patch_points(name, p.frame.hips, |key| pose.get(key))
            };
            let fist = points(0, "left_hand");
            let head = points(1, "head");
            let gap = fist
                .iter()
                .flat_map(|a| head.iter().map(move |b| a.distance_squared(*b)))
                .fold(f32::INFINITY, f32::min)
                .sqrt();
            assert!(
                (0.02..0.18).contains(&gap),
                "{} jab clearance {gap} at {clock}",
                RIGS[order[0]]
            );
        }
    }
}

// A slash stopped by the shield could graze the face six ticks later
// when the defender stepped forward. Measure the skin through the return.
#[test]
fn a_blocked_slash_clears_the_face_after_guard_release() {
    use game_sim::mobpit::sparring::{ResultKind, GUARD, LEFT, LIGHT, RIGHT};
    let cast = Cast::load();
    for order in [[0, 1], [1, 0]] {
        let rigs = order.map(|i| tests::rig(RIGS[i], &cast.bones[i]));
        let mut bout = Bout::armed(Mode::Versus);
        let mut director = Director::default();
        let mut closest = f64::INFINITY;
        for tick in 0..27 {
            let keys = match tick {
                0..=1 => [RIGHT, LEFT],
                2 => [LIGHT, GUARD | LEFT],
                3..=11 => [0, GUARD | LEFT],
                12..=13 => [0, LEFT],
                _ => [RIGHT, LEFT],
            };
            director.step(&cast.bank, &mut bout, &rigs, keys);
            if bout.hit_stop > 0 || !armed::deflected(&bout, 0) {
                continue;
            }
            assert_eq!(bout.feedback.kind, ResultKind::Blocked);
            assert_eq!(bout.feedback.action, Action::Slash);
            for n in 0..SUBSTEPS {
                let alpha = n as f64 / SUBSTEPS as f64;
                let poses = director.sample(&cast.bank, &bout, &rigs, alpha);
                let arm = rigs[0].arm(&poses[0], 0);
                let (_, edge, hilt) = armed::blade(&rigs[0]);
                let base = arm.hand + arm.wrist * hilt;
                let edge = arm.wrist * edge;
                let id = order[1];
                let p = poses[1];
                let clock = (f64::from(bout.tick) + alpha) / f64::from(HZ);
                let pose = cast.avatars[id].baked(&p.frame, p.hands, clock);
                for point in cast.skins[id].patch_points("head", p.frame.hips, |key| pose.get(key))
                {
                    closest = closest.min(blade_distance(base, edge, point.as_dvec3()));
                }
            }
        }
        assert!(
            closest.is_finite() && closest > 0.03,
            "{} rebound clearance {closest}",
            RIGS[order[0]]
        );
    }
}

// The elbow collapsed during the follow-through, well after the contact
// frame. Keep a small real-skin sentinel in the ordinary native test run.
#[test]
fn cleave_contact_and_recovery_preserve_every_joint() {
    use game_sim::mobpit::sparring::{GUARD, HEAVY};
    let cast = Cast::load();
    let mut mat = [Audit::default(), Audit::default()];
    for (lead, parry) in [(0, false), (0, true), (1, true)] {
        let mut inputs = vec![[0; 2]; 30];
        inputs[0][lead] = HEAVY;
        if parry {
            inputs[13][1 - lead] = GUARD;
        }
        let name = if parry { "parry" } else { "cleave" };
        cast.replay(&mut mat, &(name.into(), true, inputs), |t| {
            (14.0..=16.5).contains(&t) || (!parry && (26.5..=29.5).contains(&t))
        });
    }
    for a in mat {
        assert_eq!(a.joints.len(), 88);
        assert_eq!(a.joints.values().filter(|j| j.samples > 0).count(), 78);
        assert!(a.worst.is_empty(), "{:#?}", a.worst);
    }
}

// Independent actions can be interrupted between the fitted poses of
// a drill. Exercise the transition, including the final skin and fingers.
#[test]
fn interrupted_steps_and_contested_entries_preserve_every_joint() {
    use game_sim::mobpit::sparring::{DOWN, EVADE, GRAB, HEAVY, LEFT, LIGHT, RIGHT};
    let cast = Cast::load();
    let mut mat = [Audit::default(), Audit::default()];
    let mut dodge = vec![[0; 2]; 26];
    dodge[0][1] = HEAVY;
    dodge[8][0] = HEAVY;
    dodge[13][0] = EVADE;
    let mut shots = vec![[0; 2]; 18];
    shots[0][0] = GRAB | DOWN;
    shots[3][1] = GRAB | DOWN;
    // The defender walks into the initial level change. Enabling
    // finger clearance immediately used to push their guard into the head.
    let mut advance = vec![[RIGHT, 0]; 12];
    advance[..8].fill([RIGHT, GRAB | DOWN]);
    let mut reach = vec![[0, LEFT]; 14];
    reach[0][0] = RIGHT | GRAB;
    let mut punches = vec![[0; 2]; 20];
    punches[..3].fill([RIGHT, LEFT]);
    punches[3][0] = HEAVY;
    punches[5][1] = HEAVY;
    let body = vec![[DOWN | LIGHT | LEFT, DOWN | HEAVY | LEFT]; 18];
    for (name, armed, inputs, window) in [
        ("dodge", true, dodge, 13.0..=25.0),
        ("double entry", false, shots, 3.0..=17.0),
        ("walk into shot", false, advance, 3.0..=11.0),
        ("collar", false, reach, 7.0..=13.0),
        ("uppercuts", false, punches, 10.0..=19.0),
        ("body", false, body, 10.0..=17.0),
    ] {
        cast.replay(&mut mat, &(name.into(), armed, inputs), |t| {
            window.contains(&t)
        });
    }
    for a in mat {
        assert!(a.worst.is_empty(), "{:#?}", a.worst);
    }
}

#[test]
fn street_combinations_and_mounts_preserve_every_joint() {
    use game_sim::mobpit::sparring::{DOWN, GRAB, HEAVY, LIGHT, MODIFIER, UP, WRESTLE};
    let cast = Cast::load();
    let mut mat = [Audit::default(), Audit::default()];
    let street = || Bout::street(930, None, Default::default(), None);
    let mut punches = [[WRESTLE, 0]; 48];
    for i in [0, 4, 15, 27] {
        punches[i][0] |= LIGHT;
    }
    cast.replay_from(&mut mat, "street combination", &punches, street(), |t| {
        t >= 8.
    });
    for (choice, drill, action, exit) in [
        (
            UP | HEAVY,
            "street slam to mount",
            Action::Slam,
            Action::Mount,
        ),
        (
            DOWN | HEAVY,
            "street reap to mount",
            Action::Reap,
            Action::Ground,
        ),
        (
            MODIFIER | LIGHT,
            "street double-leg",
            Action::Double,
            Action::Double,
        ),
    ] {
        let mut b = street();
        let mut inputs = Vec::new();
        let mut cue = None;
        for i in 0..170 {
            let press = match (i, b.players[0].action) {
                (0, _) => GRAB,
                (3, _) => choice,
                _ if b.mount_choice() == Some(false) => GRAB,
                (_, Action::Control) if exit == Action::Ground => LIGHT,
                (_, Action::Control | Action::Ground) => DOWN,
                (_, Action::Double) => DOWN,
                _ => 0,
            };
            let keys = [WRESTLE | press, 0];
            b.step(keys);
            inputs.push(keys);
            if b.feedback.action == action && b.feedback.tick == b.tick {
                cue = Some(f64::from(b.tick));
            }
            if b.players[0].action == Action::Rise && b.street_can_move() {
                break;
            }
        }
        assert_eq!(b.players[0].action, Action::Rise);
        assert_eq!(b.feedback.action, exit);
        assert!(b.street_can_move());
        let landing = cue.unwrap();
        cast.replay_from(&mut mat, drill, &inputs, street(), |t| {
            (9.0..=22.).contains(&t) || t >= landing - 1.
        });
    }
    for a in mat {
        assert_eq!(a.joints.len(), 88);
        assert!(a.worst.is_empty(), "{:#?}", a.worst);
    }
}

#[test]
#[ignore = "Full skin sweep. Run node scripts/audit-mat.mjs in the game client"]
fn audit_every_program() {
    let programs: Vec<Program> =
        serde_json::from_slice(&fs::read(env::var("MOBPIT_PROGRAMS").unwrap()).unwrap()).unwrap();
    assert!(!programs.is_empty());
    let cast = Cast::load();
    let names = RIGS;
    let avatars = &cast.avatars;
    let skins = &cast.skins;
    let bodies = [0, 1].map(|i| tests::rig(names[i], &cast.bones[i]));
    let mut mat = [Audit::default(), Audit::default()];
    let mut raw = [Audit::default(), Audit::default()];
    let mut corpus = [Audit::default(), Audit::default()];
    let mut coverage = BTreeMap::new();
    for program in &programs {
        eprintln!("Auditing {}", program.0);
        assert!(coverage.insert(&program.0, program.2.len()).is_none());
        cast.replay(&mut mat, program, |_| true);
    }
    use Clip::*;
    for i in 0..2 {
        let rig = &bodies[i];
        for clip in [
            Idle, Walk, Run, BackWalk, BackRun, LeftWalk, RightWalk, LeftRun, RightRun, Jog, Guard,
            Takeoff, Air, Land, Strike, Recover, Hit, Death,
        ] {
            let name = format!("bank/{clip:?}");
            let mut last = Vec::new();
            for f in 0..=(clip.duration() * RATE).ceil() as u32 {
                let time = (f64::from(f) / RATE).min(clip.duration());
                let mut frame = clip.sample(time / clip.duration());
                crate::anatomy::constrain(&mut frame, rig.arms, rig.legs);
                let at = Sample {
                    drill: &name,
                    tick: time * f64::from(HZ),
                    swap: false,
                    player: i,
                };
                let local = avatars[i].baked(&frame, [Hand::new(0.); 2], time);
                corpus[i].measure(at, &skins[i], local, None, &mut last);
            }
        }
        for (clip, duration) in avatars[i].authored_clips() {
            let mut last = Vec::new();
            let mut input = Vec::new();
            let name = format!("glb/{clip}");
            for f in 0..=(duration * RATE).ceil() as u32 {
                let time = (f64::from(f) / RATE).min(duration);
                let at = Sample {
                    drill: &name,
                    tick: time * f64::from(HZ),
                    swap: false,
                    player: i,
                };
                raw[i].measure(
                    at,
                    &skins[i],
                    avatars[i].authored(clip, time),
                    None,
                    &mut input,
                );
                corpus[i].measure(
                    at,
                    &skins[i],
                    avatars[i].conditioned(clip, time, rig),
                    None,
                    &mut last,
                );
            }
        }
    }
    let failures = |audits: &[Audit; 2]| {
        audits
            .iter()
            .flat_map(|a| a.worst.values().cloned())
            .collect::<Vec<_>>()
    };
    let summary = |audits: &[Audit; 2]| {
        [0, 1].map(|i| {
            let a = &audits[i];
            json!({"rig":names[i],"poses":a.frames,"joints":a.joints,"metrics":a.metrics})
        })
    };
    let issues = failures(&mat);
    let source_issues = failures(&corpus);
    let report = json!({"programs":coverage,"hz":HZ,"sampleRate":RATE,"players":summary(&mat),"failures":issues,
        "sources":summary(&corpus),"sourceFindings":source_issues,"unprocessedGlb":failures(&raw)});
    fs::write(
        env::var("MOBPIT_REPORT").unwrap(),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    assert!(
        issues.is_empty() && source_issues.is_empty(),
        "{} Open Mat and {} conditioned source findings. See MOBPIT_REPORT",
        issues.len(),
        source_issues.len()
    );
}
