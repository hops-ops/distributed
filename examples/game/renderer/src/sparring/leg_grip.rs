//! Hand clearance during a leg capture. The inner limb solver stops at
//! the knuckles. An open hand projects almost another hand length, and
//! the thumb passes closest to the leg as the fingers start to let go.
use super::{contact::Arm, Action, Body, Bout, Pose, V};
use crate::anatomy::{wrist, WRIST_BEND};
use crate::locomotion::{bend, smooth};

/// Cup the far side of the thigh as the shoulder gets under the load.
/// A straight reach aims the fingertips into the leg. Instead put the
/// knuckles on the surface, the palm inward and the fingers tangent to it.
pub(super) fn hook(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    actor: usize,
    side: usize,
    action: Action,
    weight: f64,
) {
    if weight <= 0. {
        return;
    }
    let rig = &rigs[actor];
    let other = 1 - actor;
    let sections = Section::fit(&rigs[other], &poses[other]);
    let thigh = sections[1 - side];
    // A single arm has to carry the thigh past the head in a slam.
    // Hook nearer the knee so the elbow can stay outside the ear and
    // the armpit stays open. A double leg still cups both legs higher.
    let center = if action == Action::Slam {
        thigh.start + thigh.span * (2. / 3.)
    } else {
        thigh.capture()
    };
    let along = thigh.span.normalize();
    let span = thigh.capture() - sections[side].capture();
    let outside = (span - along * span.dot(along)).normalize_or(V::X);
    let sign = if side == 0 { 1. } else { -1. };
    let front = along.cross(outside) * sign;
    let pose = &mut poses[actor];
    let arm = rig.arm(pose, side);
    let distance = (arm.socket - center).length();
    // Move from the outside (~88 degrees) to behind the leg (~150)
    // over the last 22 cm of the lift. Keep the elbow out and down.
    let angle = 1.53 + 1.08 * smooth((0.438 - distance) / 0.22);
    let normal = outside * angle.sin() + front * angle.cos();
    let tangent = outside * angle.cos() - front * angle.sin();
    let forward = arm.grip.normalize();
    let mut edge = rig.arms.blade;
    edge.x *= sign;
    let palm = edge.cross(forward).normalize() * sign;
    let hand = crate::melee::align(forward, palm, tangent, -normal);
    let reach = center + normal * 0.113 - hand * arm.grip - arm.socket;
    let pole = outside + along * 0.8;
    let (upper, fore) = bend(
        (arm.elbow - arm.socket).length(),
        (arm.hand - arm.elbow).length(),
        reach,
        pole,
    );
    let limb = crate::anatomy::Limb::arm(rig.arms.upper[side], rig.arms.fore[side]);
    let mut target = limb.grip(arm.parent, upper, fore, reach, hand, 43.);
    limb.constrain(&mut target);
    let k = 7 + side * 4;
    target[2] = limb.grip_roll(pose.frame.q[k + 2], target[2]);
    for (q, to) in pose.frame.q[k..].iter_mut().zip(target) {
        *q = q.slerp(to, weight);
    }
    pose.hands[side].cup_thigh(forward.cross(palm).normalize(), weight);
}

// Centres in the bind palm's longitudinal, lateral and inward directions,
// measured in metres on the reference rig. The grip spans the wrist, both
// sides of the palm, the thumb base and tip, and the outer and long fingers.
// 'wrap' is the same contact weight used to articulate the digits.
fn pads(rig: &Body<'_>, arm: &Arm, side: usize, hand: super::Hand) -> [(V, f64); 8] {
    let wrap = hand.wrap;
    let open = hand.wide;
    let forward = arm.grip.normalize();
    let sign = if side == 0 { 1. } else { -1. };
    let mut width = rig.arms.blade;
    width.x *= sign;
    let across = (width - forward * width.dot(forward)).normalize();
    let palm = across.cross(forward) * sign;
    let s = rig.scale();
    [
        (0., 0., 0., 0.036),
        (0.088, 0., 0., 0.034),
        (0.078, -0.039, 0.006, 0.017),
        (0.082 + 0.010 * open, 0.045, 0.060 - 0.036 * open, 0.016),
        (
            0.102 + 0.016 * open,
            0.050 - 0.028 * wrap + 0.042 * open,
            0.074 - 0.040 * open,
            0.013,
        ),
        (0.125, -0.043, 0.042, 0.021),
        (0.144 + 0.034 * wrap, -0.011, 0.069 - 0.028 * wrap, 0.015),
        (0.136 + 0.038 * wrap, 0.015, 0.060 - 0.021 * wrap, 0.014),
    ]
    .map(|(x, y, z, r)| ((forward * x + across * y + palm * z) * s, r * s))
}

#[derive(Clone, Copy)]
struct Section {
    start: V,
    span: V,
    front: V,
    radius: f64,
}

impl Section {
    fn capture(self) -> V {
        self.start + self.span * 0.55
    }

    fn fit(rig: &Body<'_>, pose: &Pose) -> [Self; 3] {
        let f = &pose.frame;
        let hips = rig.rest + f.hips;
        let [a, b] = [0, 1].map(|i| {
            let leg = rig.legs[i];
            let thigh = f.q[0] * f.q[14 + 4 * i];
            Self {
                start: hips + f.q[0] * leg.socket,
                span: thigh * leg.thigh,
                front: thigh * V::Z,
                radius: 0.100,
            }
        });
        // The shorts bridge the two hip sockets. A releasing hand can
        // otherwise slip through the waistband between the thighs.
        [
            a,
            b,
            Self {
                start: a.start,
                span: b.start - a.start,
                front: V::ZERO,
                radius: 0.154 * rig.scale(),
            },
        ]
    }

    // Support and separation can move the leg after the initial IK
    // pass. Keep a loaded grip against the surface while still allowing
    // the hand to slide along the thigh as the knee flexes.
    fn hold(self, grip: V, weight: f64) -> V {
        let axis = self.span.normalize();
        let d = grip - self.capture();
        let radial = d - axis * d.dot(axis);
        let slack = (radial.length() - 0.129).max(0.);
        -radial.normalize_or_zero() * slack * smooth((weight - 0.8) / 0.2)
    }

    fn correction(self, point: V, radius: f64, elbow: V, wide: f64) -> V {
        let t = ((point - self.start).dot(self.span) / self.span.length_squared()).clamp(0., 1.);
        let center = self.start + self.span * t;
        let gap = point - center;
        if gap.length_squared() >= 0.22 * 0.22 {
            return V::ZERO;
        }
        // Both default garments have a similar cut. Allow for the front
        // of the quadriceps, a wider hip and a taper down to the kneecap.
        // The outer cloth has up to 2 cm of ease. Let it compress only
        // under a loaded palm. Restore the full gap as the hand opens.
        let mut width = self.radius + radius - 0.020 * wide;
        if self.front != V::ZERO {
            let a = self.front.dot(gap.normalize_or_zero());
            let bulge = 0.016 * a + 0.011 * a * a;
            width += bulge - (0.024 + bulge * 0.75) * smooth((t - 0.63) / 0.35)
                + 0.017 * smooth((0.22 - t) / 0.18);
        }
        let depth = width - gap.length();
        if depth <= 0. {
            return V::ZERO;
        }
        // A deeply buried pad should come back out on the elbow side.
        let near = (elbow - center).normalize_or_zero();
        (gap + near * (0.6 * depth)).normalize_or(V::Y) * depth
    }
}

pub(super) fn clear(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout) {
    if !bout.players.iter().any(|p| {
        // During the level change the shooter's guard still passes the
        // face. Follow the legs from the start of the reach, six ticks in.
        matches!(
            p.action,
            Action::Slam | Action::Double | Action::Sprawl | Action::Rise
        ) || (p.action == Action::Shoot && p.age >= 6)
    }) {
        return;
    }
    for i in 0..2 {
        // Only the recovering fighter needs clearance after separation.
        if bout.exchange.is_none() && bout.players[i].action == Action::Ready {
            continue;
        }
        let sections = Section::fit(&rigs[1 - i], &poses[1 - i]);
        let rig = &rigs[i];
        let pose = &mut poses[i];
        for side in 0..2 {
            let hand = pose.hands[side];
            let double = hand.wide > 0. && bout.players[i].action == Action::Double;
            // Take up the load with the forearm. On release bring the
            // trailing hand back in line instead of letting it droop.
            let limit = if double {
                Some(WRIST_BEND - 0.18 * hand.wide)
            } else if side == 0
                && bout
                    .exchange
                    .is_some_and(|e| e.lead == i && e.action == Action::Slam && e.age >= 36)
            {
                Some(0.71 + (WRIST_BEND - 0.71) * hand.wide)
            } else {
                None
            };
            let relax = |pose: &mut Pose| {
                if let Some(bend) = limit {
                    let q = &mut pose.frame.q[9 + 4 * side];
                    *q = wrist(*q, rig.arms.fore[side].normalize(), bend);
                }
            };
            relax(pose);
            let mut arm = rig.arm(pose, side);
            let pads = pads(rig, &arm, side, hand);
            // Reproject after wrist limits change the forward reach.
            for _ in 0..3 {
                let mut shift = if double && hand.wide > 0.8 {
                    sections[1 - side].hold(arm.hand + arm.wrist * arm.grip, hand.wide)
                } else {
                    V::ZERO
                };
                for surface in sections {
                    for (offset, radius) in pads {
                        let point = arm.hand + arm.wrist * offset + shift;
                        shift += surface.correction(point, radius, arm.elbow, hand.wide);
                    }
                }
                if shift.length_squared() < 1e-7 {
                    break;
                }
                let upper = arm.elbow - arm.socket;
                let lower = arm.hand - arm.elbow;
                let reach = arm.hand + shift - arm.socket;
                let (a, b) = bend(upper.length(), lower.length(), reach, upper);
                rig.place_arm(pose, side, arm, a, b);
                relax(pose);
                arm = rig.arm(pose, side);
            }
        }
    }
}
