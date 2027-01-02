//! Vesper controls are local rotations in an aligned A-pose. Limit the
//! direction a bone can point separately from roll around its long axis.
//! All angles here are animation envelopes relative to that bind pose.
use crate::{locomotion::Leg, melee::Rig, motion_bank::Frame};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};

/// Signed twist in [-pi, pi]. q and -q must give the same helper weights.
pub(crate) fn roll(q: Q, axis: V) -> f64 {
    let mut axial = q.xyz().dot(axis);
    if q.w < 0. || (q.w == 0. && axial < 0.) {
        axial = -axial;
    }
    if axial.abs() + q.w.abs() < 1e-10 {
        0.
    } else {
        2. * axial.atan2(q.w.abs())
    }
}

fn cone(q: Q, axis: V, swing: f64, twist: f64) -> Q {
    let angle = roll(q, axis);
    let tilt = q * Q::from_axis_angle(axis, -angle);
    cap(tilt, swing) * Q::from_axis_angle(axis, angle.clamp(-twist, twist))
}

pub(crate) const WRIST_BEND: f64 = 1.15;

// The lower-arm axis is a unit vector in the wrist's bind space.
// A loaded hand can need a smaller cone than a free hand.
pub(crate) fn wrist(q: Q, axis: V, bend: f64) -> Q {
    cone(q, axis, bend, 1.86)
}

fn cap(q: Q, radians: f64) -> Q {
    if q.w.abs() >= (radians * 0.5).cos() {
        q
    } else {
        Q::IDENTITY.slerp(q, radians / q.angle_between(Q::IDENTITY))
    }
}

/// A closed fist needs slightly less curl at the index PIP than the
/// other fingers to clear the opposed thumb on both Vesper hands.
pub(crate) fn finger_limit(name: &str) -> f64 {
    if name.ends_with("_middle_1") || name == "left_hand_pinky_1" {
        74_f64
    } else if name.ends_with("_pinky_1") {
        83.
    } else if name.ends_with("_index_2") {
        88.
    } else if name.ends_with("_2") {
        100.
    } else if name.ends_with("_3") {
        78.
    } else {
        90.
    }
}

pub(crate) fn finger(name: &str, q: Q) -> Q {
    cap(q, finger_limit(name).to_radians())
}

#[derive(Clone, Copy)]
pub(crate) struct Limb {
    upper: V,
    lower: V,
    length_ratio: f64,
    arm: bool,
}

impl Limb {
    pub fn arm(upper: V, fore: V) -> Self {
        Self {
            upper: upper.normalize(),
            lower: fore.normalize(),
            length_ratio: upper.length() / fore.length(),
            arm: true,
        }
    }

    pub fn leg(leg: &Leg) -> Self {
        Self {
            upper: leg.thigh.normalize(),
            lower: leg.shin.normalize(),
            length_ratio: leg.thigh.length() / leg.shin.length(),
            arm: false,
        }
    }

    /// Choose a bend plane for a rigid grip. Aiming the elbow against the
    /// knuckles makes it change sides when the grip crosses the reach axis.
    /// Instead swivel about the shoulder-to-wrist line. Every candidate
    /// reaches the same point, with a pure hinge and the same hand direction.
    pub fn grip(
        self,
        parent: Q,
        upper: V,
        lower: V,
        reach: V,
        hand: Q,
        preferred_bend_deg: f64,
    ) -> [Q; 3] {
        let shoulder = crate::melee::align(self.upper, self.lower, upper, lower);
        let hinge = Q::from_rotation_arc(self.lower, (shoulder.inverse() * lower).normalize());
        let axis = reach.normalize_or(upper);
        // A weighted mean avoids popping between two equally good planes.
        let mut sum = 0.;
        let mut angle = 0.;
        for step in -8..=8 {
            let t = (step as f64 * 14.).to_radians();
            let arm = Q::from_axis_angle(axis, t) * shoulder;
            let wrist = (arm * hinge).inverse() * hand;
            let pronation = roll(wrist, self.lower).to_degrees();
            let twist = roll(parent.inverse() * arm, self.upper).to_degrees();
            let flex = self.lower.angle_between(wrist * self.lower).to_degrees();
            let over = |a: f64, limit: f64| ((a.abs() - limit).max(0.) / 10.).powi(2);
            let cost = over(pronation, 86.)
                + over(twist, 95.)
                // Leave travel for the wrist to absorb a rebound. Loading
                // the grip close to its hard limit produces a limp hand.
                + over(flex, preferred_bend_deg)
                + (t * 0.6).powi(2)
                + (pronation / 130.).powi(2)
                + (flex / 65.).powi(2);
            let weight = (1. + cost).powi(-3);
            sum += weight;
            angle += t * weight;
        }
        let arm = Q::from_axis_angle(axis, angle / sum) * shoulder;
        [
            parent.inverse() * arm,
            hinge,
            (arm * hinge).inverse() * hand,
        ]
    }

    /// A surface grip may request a roll beyond the pronation stop.
    /// When the wrapped angle crosses pi, stay at the nearer stop instead
    /// of turning the palm through the sleeve to the opposite extreme.
    pub fn grip_roll(self, previous: Q, wrist: Q) -> Q {
        let angle = roll(wrist, self.lower);
        let prior = roll(previous, self.lower);
        if (angle - prior).abs() > std::f64::consts::PI && angle.abs() >= 1.86 - 1e-6 {
            wrist * Q::from_axis_angle(self.lower, -2. * angle)
        } else {
            wrist
        }
    }

    /// Keep the endpoint and its orientation while removing axial rotation
    /// from the elbow/knee. Only shorten an infeasible goal. The distal roll
    /// belongs to the wrist/ankle channel that drives the three twist helpers.
    pub(crate) fn constrain(self, q: &mut [Q]) {
        let (a, b) = (self.upper, self.lower);
        let (upper, mid, end) = (q[0], q[1], q[2]);
        let tip = upper * mid * end;
        let fore = upper * mid * b;
        let axial = roll(upper, a);
        let swing = upper * Q::from_axis_angle(a, -axial);
        let local = swing.inverse() * fore;
        let bend = a.angle_between(local);
        // The side of the bind elbow (or knee) defines positive flexion.
        // Near extension the plane is ill-conditioned; keep the authored roll.
        let plane = |v: V| (v - a * a.dot(v)).normalize_or_zero();
        let x = plane(b);
        let y = plane(local);
        let heading = a.dot(x.cross(y)).atan2(x.dot(y));
        let limit = if self.arm { 1.96 } else { 1.35 };
        let freedom = if self.arm { 0.85 } else { 0.56 };
        let weight = crate::locomotion::smooth((bend - 0.14) / 0.45);
        let phase = heading - axial;
        let diff = phase.sin().atan2(phase.cos());
        let preferred = axial + weight * (diff - diff.clamp(-freedom, freedom));
        let twist = preferred.clamp(-limit, limit);
        q[0] = cap(swing, if self.arm { 2.55 } else { 2.62 }) * Q::from_axis_angle(a, twist);
        let tilt = (heading - twist).sin().atan2((heading - twist).cos());
        let angle = tilt + weight * (tilt.clamp(-freedom, freedom) - tilt);
        // At the humeral roll stop the inner sleeve compresses sooner.
        // Reserve the last few degrees of flexion for a relaxed shoulder.
        let arm_limit = 2.38 - 0.1 * crate::locomotion::smooth((twist.abs() - 1.60) / 0.36);
        let radius = bend.min(if self.arm { arm_limit } else { 2.42 });
        let direction = a * radius.cos() + Q::from_axis_angle(a, angle) * x * radius.sin();
        // At extension there is no stable pole. Put the last few degrees
        // on the correct side of the hinge without spinning the whole limb.
        // Leave a small lateral allowance where the bend plane vanishes.
        let across = a.cross(x);
        let side = direction.dot(across);
        let forward = direction.dot(x).max(0.);
        let width = forward * freedom.tan() + 0.050;
        let direction = a * direction.dot(a) + x * forward + across * side.clamp(-width, width);
        q[1] = Q::from_rotation_arc(b, direction.normalize_or(b));
        // A hinge limit must move the elbow around the line of reach
        // instead of sweeping the palm or boot away from its anchor. With
        // a fixed bend both end vectors have the same length. Re-project
        // the upper cone if the shortest correction consumed more roll.
        let reach = upper * (a * self.length_ratio) + fore;
        let aim = reach.normalize_or(a);
        let span = (a * self.length_ratio + q[1] * b).normalize_or(a);
        for _ in 0..3 {
            let from = q[0] * span;
            if from.dot(aim) > 1. - 1e-8 {
                break;
            }
            let next = Q::from_rotation_arc(from, aim) * q[0];
            q[0] = cone(next, a, if self.arm { 2.55 } else { 2.62 }, limit);
        }
        let distal = (q[0] * q[1]).inverse() * tip;
        q[2] = if self.arm {
            wrist(distal, b, WRIST_BEND)
        } else {
            cone(distal, b, 1.05, 1.04)
        };
    }
}

pub(crate) fn clavicle(q: &mut [Q], rig: &Rig, i: usize) {
    let k = 6 + 4 * i;
    // The clavicle is a short lever inside the chest. Excess motion
    // here pulls the armpit from the ribs when raising the upper arm.
    let axis = rig.upper[i].normalize();
    let raise = axis.angle_between(q[k] * q[k + 1] * axis);
    let high = crate::locomotion::smooth((raise - 1.42) / 0.62);
    let clavicle = cap(q[k], 0.55 - 0.43 * high);
    let change = clavicle.inverse() * q[k];
    q[k + 1] = change * q[k + 1];
    q[k] = clavicle;
}

/// After authored clips, contact IK and transitions, before skinning. Root
/// orientation is unconstrained: a throw can legitimately turn upside down.
pub(crate) fn constrain(pose: &mut Frame, rig: &Rig, legs: [&Leg; 2]) {
    let q = &mut pose.q;
    for joint in &mut q[1..4] {
        *joint = cap(*joint, 0.85);
    }
    q[4] = cap(q[4], 1.15);
    q[5] = cap(q[5], 1.25);
    for (i, leg) in legs.into_iter().enumerate() {
        let k = 6 + 4 * i;
        clavicle(q, rig, i);
        Limb::arm(rig.upper[i], rig.fore[i]).constrain(&mut q[k + 1..k + 4]);
        let k = 14 + 4 * i;
        Limb::leg(leg).constrain(&mut q[k..k + 3]);
        q[k + 3] = cap(q[k + 3], 1.2);
    }
}

fn split(q: Q, axis: V) -> (V, f64) {
    let t = roll(q, axis);
    let swing = q * Q::from_axis_angle(axis, -t);
    (
        (if swing.w < 0. { -swing } else { swing }).to_scaled_axis(),
        t,
    )
}

fn mix(axis: V, (a, x): (V, f64), (b, y): (V, f64), t: f64) -> Q {
    Q::from_scaled_axis(a.lerp(b, t)) * Q::from_axis_angle(axis, x + (y - x) * t)
}

impl Limb {
    /// A wrist near the edge of its cone can bend past it on a shortest
    /// quaternion arc. Interpolate swing and roll independently, as for
    /// the temporal limiter below. Both endpoints are already feasible.
    pub(crate) fn between(self, from: &[Q], to: &[Q], t: f64) -> [Q; 3] {
        std::array::from_fn(|i| {
            let axis = if i == 0 { self.upper } else { self.lower };
            mix(axis, split(from[i], axis), split(to[i], axis), t)
        })
    }

    /// Follow the reachable pose in swing and signed roll space. A shortest
    /// quaternion arc between +105 and -105 degrees would pass through 180
    /// and flip every helper. All three controls share the same time step.
    fn follow(self, q: &mut [Q], last: &[Q]) {
        let axes = [self.upper, self.lower, self.lower];
        let from = std::array::from_fn::<_, 3, _>(|i| split(last[i], axes[i]));
        let to = std::array::from_fn::<_, 3, _>(|i| split(q[i], axes[i]));
        let mut cost = 0_f64;
        for ((a, x), (b, y)) in from.into_iter().zip(to) {
            cost = cost.max(a.distance(b).hypot(y - x) / 0.42);
        }
        let span = |p: &[Q]| p[0] * (self.upper * self.length_ratio + p[1] * self.lower);
        let end = |p: &[Q]| p[0] * p[1] * p[2];
        let mut step = 1.;
        // Re-measure the composed endpoint, as simultaneous swing and roll
        // need not take the shortest path through space.
        for _ in 0..3 {
            cost = cost
                .max(span(q).distance(span(last)) / 0.35)
                .max(end(q).angle_between(end(last)) / 0.48);
            if cost <= 1. {
                break;
            }
            step /= cost;
            for (i, axis) in axes.into_iter().enumerate() {
                q[i] = mix(axis, from[i], to[i], step);
            }
            cost = 0.;
        }
    }
}

/// Advance one fixed 1/60-second pose sample, independent of render rate.
pub(crate) fn follow(pose: &mut Frame, last: &Frame, rig: &Rig, legs: [&Leg; 2]) {
    let q = &mut pose.q;
    for k in [0, 1, 2, 3, 4, 5, 6, 10, 17, 21] {
        let max = match k {
            0 => 0.56,
            6 | 10 => 0.085,
            _ => 0.33,
        };
        let delta = last.q[k].angle_between(q[k]);
        if delta > max {
            q[k] = last.q[k].slerp(q[k], max / delta);
        }
    }
    for (i, leg) in legs.into_iter().enumerate() {
        let k = 7 + 4 * i;
        Limb::arm(rig.upper[i], rig.fore[i]).follow(&mut q[k..], &last.q[k..]);
        let k = 14 + 4 * i;
        Limb::leg(leg).follow(&mut q[k..], &last.q[k..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_limits_at_the_roll_seam_and_pole_singularities() {
        let (rig, _, legs) = crate::rig_fixture::player("kael");
        for (side, leg) in legs.iter().enumerate() {
            let arm = Limb::arm(rig.upper[side], rig.fore[side]);
            let axis = arm.lower;
            let stop = Q::from_axis_angle(axis, 1.86);
            let reverse = stop.inverse();
            for input in [reverse, -reverse] {
                let held = arm.grip_roll(stop, input);
                assert!(stop.angle_between(held) < 1e-7);
                assert_eq!(roll(input, axis), roll(reverse, axis));
            }
            let swing = Q::from_axis_angle(axis.any_orthonormal_vector(), std::f64::consts::PI);
            assert_eq!(roll(swing, axis), 0.);
            for chain in [arm, Limb::leg(leg)] {
                let initial = [
                    Q::from_axis_angle(chain.upper, 2.9),
                    Q::from_axis_angle(chain.lower, 3.13),
                    Q::from_rotation_x(2.9),
                ];
                let mut q = initial;
                chain.constrain(&mut q);
                assert!(q.iter().all(|q| q.is_normalized()));
                assert!(roll(q[1], chain.lower).abs() < 1e-7);
                assert!(roll(q[0], chain.upper).abs() <= 1.96 + 1e-7);
                assert!(roll(q[2], chain.lower).abs() <= 1.86 + 1e-7);
                let mut negated = initial.map(|r| -r);
                chain.constrain(&mut negated);
                for (a, b) in q.into_iter().zip(negated) {
                    assert!(a.angle_between(b) < 1e-6);
                }
            }
        }
    }

    #[test]
    fn extracting_forearm_roll_preserves_reachable_hand_and_boot() {
        let (rig, _, legs) = crate::rig_fixture::player("lyra");
        for (side, leg) in legs.iter().enumerate() {
            for limb in [Limb::arm(rig.upper[side], rig.fore[side]), Limb::leg(leg)] {
                let a = limb.upper;
                let b = limb.lower;
                let hinge = Q::from_axis_angle(a.cross(b).normalize(), 0.8);
                let mut q = [
                    Q::from_rotation_y(0.32),
                    hinge * Q::from_axis_angle(b, 0.48),
                    Q::IDENTITY,
                ];
                let point = |q: [Q; 3]| q[0] * (a * limb.length_ratio + q[1] * b);
                let end = |q: [Q; 3]| q[0] * q[1] * q[2];
                let old = q;
                limb.constrain(&mut q);
                assert!(point(q).distance(point(old)) < 1e-6);
                assert!(end(q).angle_between(end(old)) < 1e-6);
                assert!(roll(q[1], b).abs() < 1e-7);
                assert!((roll(q[2], b) - 0.48).abs() < 1e-6);
            }
        }
    }
}
