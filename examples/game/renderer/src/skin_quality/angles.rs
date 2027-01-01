//! Check the actual deformation skeleton. The baked elbow/knee also contains
//! upper-limb twist. Decode that rotation before judging the hinge, and
//! independently verify the direction and fraction of every helper.
use super::Joint;
use crate::{anatomy, motion_bank::NAMES, twist::Segment};
use glam::{DQuat as Q, DVec3 as V};

struct Link {
    axis: V,
    segment: Segment,
    names: [String; 3],
}

pub(crate) struct Angles {
    limbs: [[Link; 2]; 4],
    extra: Vec<(String, f64)>,
}

const BASES: [usize; 4] = [7, 11, 14, 18];

impl Angles {
    pub(super) fn bind(nodes: &[Joint]) -> Self {
        let offset = |name: &str| {
            nodes
                .iter()
                .find(|n| n.name == name)
                .unwrap()
                .offset
                .as_dvec3()
        };
        let limbs = BASES.map(|k| {
            [k, k + 1].map(|i| {
                let names = [1, 2, 3].map(|j| format!("{}_twist_{j}", NAMES[i]));
                let axis = offset(NAMES[i + 1]);
                Link {
                    segment: Segment::bind(axis, names.each_ref().map(|n| offset(n))).unwrap(),
                    axis: axis.normalize(),
                    names,
                }
            })
        });
        let extra = nodes
            .iter()
            .filter_map(|n| {
                let name = &n.name;
                let limit = if name.contains("_hand_") {
                    if name.ends_with("_4") {
                        0.
                    } else {
                        anatomy::finger_limit(name)
                    }
                } else if name.ends_with("_eye") {
                    12.
                } else {
                    return None;
                };
                Some((name.clone(), limit))
            })
            .collect::<Vec<_>>();
        assert_eq!(extra.len(), 42);
        Self { limbs, extra }
    }

    pub(crate) fn check(
        &self,
        rotation: impl Fn(&str) -> Q,
        mut report: impl FnMut(&str, &'static str, f64, f64),
    ) {
        // Allow for quantization when replaying signed 16-bit rotations.
        const EPS: f64 = 0.01;
        let degrees = |q: Q| q.angle_between(Q::IDENTITY).to_degrees();
        let q = NAMES.map(&rotation);
        for (k, limit) in [
            (1, 49.),
            (2, 49.),
            (3, 49.),
            (4, 66.),
            (5, 72.),
            (6, 32.),
            (10, 32.),
            (17, 69.),
            (21, 69.),
        ] {
            report(NAMES[k], "swing", degrees(q[k]), limit);
        }
        for (name, limit) in &self.extra {
            report(name, "local rotation", degrees(rotation(name)), limit + EPS);
        }
        for (k, [upper, lower]) in BASES.into_iter().zip(&self.limbs) {
            let a = upper.axis;
            let b = lower.axis;
            let [base, hinge] = upper
                .segment
                .decode(q[k], q[k + 1], rotation(&upper.names[1]));
            let end = q[k + 2];
            let arm = k < 14;
            let twist = anatomy::roll(base, a);
            let distal = anatomy::roll(end, b);
            let bend = hinge * b;
            let forward = (b - a * a.dot(b)).normalize();
            let normal = a.cross(forward);
            // Measure the distance outside the hinge sector. This stays
            // defined all the way to extension, unlike a pole azimuth.
            let advance = forward.dot(bend);
            let spread = normal.dot(bend).abs();
            let freedom = if arm { 0.85_f64 } else { 0.56_f64 };
            let excess = spread * freedom.cos() - advance * freedom.sin();
            let outside = |v: f64| v.clamp(0., 1.).asin().to_degrees();
            for (offset, key, value, limit) in [
                (
                    0,
                    "axial",
                    twist.abs().to_degrees(),
                    if arm { 113. } else { 78. },
                ),
                (
                    0,
                    "swing",
                    a.angle_between(base * a).to_degrees(),
                    if arm { 147. } else { 151. },
                ),
                (
                    1,
                    "hinge roll",
                    anatomy::roll(hinge, b).abs().to_degrees(),
                    EPS,
                ),
                (1, "reverse bend", outside(-advance), 0.5),
                (1, "lateral bend", outside(excess), 6.),
                (
                    1,
                    "flexion",
                    a.angle_between(hinge * b).to_degrees(),
                    if arm { 137. } else { 139. },
                ),
                (
                    2,
                    "distal tilt",
                    b.angle_between(end * b).to_degrees(),
                    if arm { 66. } else { 61. },
                ),
                (
                    2,
                    "distal roll",
                    distal.abs().to_degrees(),
                    if arm { 107. } else { 60. },
                ),
            ] {
                report(NAMES[k + offset], key, value, limit);
            }
            for (link, roll) in [(upper, twist), (lower, distal)] {
                for (name, expected) in link.names.iter().zip(link.segment.helpers(roll)) {
                    let difference = rotation(name).angle_between(expected).to_degrees();
                    report(name, "helper mismatch", difference, 2. * EPS);
                }
            }
        }
    }
}

#[test]
fn bad_rotations_are_detected_across_the_deformation_rig() {
    use super::SkinQuality;
    use std::collections::BTreeSet;
    for model in ["kael", "lyra"] {
        let rig = SkinQuality::load(model);
        let corrupt = |joint: &str, value: Q| {
            let mut findings = BTreeSet::new();
            rig.angles.check(
                |name| if name == joint { value } else { Q::IDENTITY },
                |name, metric, actual, limit| {
                    if actual > limit {
                        findings.insert((name.to_owned(), metric));
                    }
                },
            );
            findings
        };
        // A throw can turn the entire pelvis upside down. All other local
        // rotations, including the helper joints and tips, have limits.
        let half_turn = Q::from_rotation_z(std::f64::consts::PI);
        assert!(corrupt("hips", half_turn).is_empty());
        for joint in rig.joint_names().filter(|n| *n != "hips") {
            let bad = corrupt(joint, half_turn);
            assert!(
                bad.iter().any(|(name, _)| name == joint),
                "{model} {joint} escaped detection: {bad:?}"
            );
        }

        for (k, [upper, lower]) in BASES.into_iter().zip(&rig.angles.limbs) {
            let hinge = NAMES[k + 1];
            let axis = upper.axis.cross(lower.axis).normalize();
            for (key, rotation) in [
                ("hinge roll", Q::from_axis_angle(lower.axis, 0.1)),
                (
                    "reverse bend",
                    Q::from_rotation_arc(lower.axis, Q::from_axis_angle(axis, -0.16) * upper.axis),
                ),
                (
                    "lateral bend",
                    Q::from_rotation_arc(lower.axis, (upper.axis + axis * 0.72).normalize()),
                ),
            ] {
                assert!(
                    corrupt(hinge, rotation).contains(&(hinge.to_owned(), key)),
                    "{model} {hinge} {key}"
                );
            }
        }
    }
}
