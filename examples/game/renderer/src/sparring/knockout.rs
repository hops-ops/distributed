//! A visual-only knockout, driven by the authority's lethal contact tick.
//! Match replay continues unchanged. The victim keeps the captured hit
//! pose through hit stop, then falls or remains in an existing landing.
use super::{
    armed, contact, shield, smooth, spacing, Bank, Body, Bout, Frame, Hand, Pose, Take, Q, V,
};
use crate::motion_bank::Clip;
use game_sim::mobpit::sparring::Equipment;

// The source clip takes 1.71 s including its anticipatory sway. A lethal
// strike has supplied that anticipation already. Retiming from just
// before its turn leaves a full fall and ground settle in the KO hold.
const FALL_TICKS: f64 = 20.;
const FIRST: f64 = 0.18;

#[derive(Clone)]
pub(super) struct Knockout {
    pub tick: u32,
    pub fall: Option<Fall>,
}

#[derive(Clone, Copy)]
pub(super) struct Fall {
    pub receiver: usize,
    source: Pose,
    start: u32,
    rest: Option<Frame>,
    yaw: Q,
}

impl Fall {
    pub(super) fn begin(
        bank: &Bank,
        rig: &Body<'_>,
        receiver: usize,
        source: Pose,
        tick: u32,
        elapsed: u32,
    ) -> Self {
        let heading = |v: V| v.x.atan2(v.z);
        let forward = source.frame.q[0] * V::Z;
        let direction = Clip::Death.sample(FIRST).q[0] * V::Z;
        let yaw = Q::from_rotation_y(heading(forward) - heading(direction));
        let pelvis = rig.rest + source.frame.hips;
        let rest = (pelvis.y < 0.55 || rig.head_point(&source).y < 0.70).then(|| {
            // Never replay a standing fall from the ground. Drop the raised
            // guard and legs into the first, relaxed frame of the get-up,
            // or the face-down end of the fall for a sprawled shooter.
            // Keep the landed pelvis and the direction of the actual spine.
            let prone = (rig.torso(&source).1 * V::Z).y < 0.;
            let mut frame = if prone {
                Clip::Death.sample(1.)
            } else {
                bank.sample(Take::Stand, false, 0.)
            };
            frame.hips = source.frame.hips;
            let target = Pose::new(frame, 0.16);
            let angle = heading(rig.head_point(&source) - pelvis)
                - heading(rig.head_point(&target) - pelvis);
            frame.q[0] = Q::from_rotation_y(angle) * frame.q[0];
            frame
        });
        Self {
            receiver,
            source,
            start: tick.saturating_sub(elapsed),
            rest,
            yaw,
        }
    }

    pub(super) fn pose(&self, rig: &Body<'_>, tick: u32, alpha: f64) -> Pose {
        let age = f64::from(tick.saturating_sub(self.start)) + alpha;
        let mut pose = if let Some(rest) = &self.rest {
            let mut pose = self.source;
            pose.frame.blend(rest, smooth(age / 12.));
            pose
        } else {
            let phase = FIRST + (1. - FIRST) * (age / FALL_TICKS).clamp(0., 1.);
            let mut frame = Clip::Death.sample(phase);
            let first = Clip::Death.sample(FIRST);
            let shift = self.yaw * (frame.hips - first.hips).with_y(0.) * rig.scale();
            frame.hips = (self.source.frame.hips + shift).with_y(frame.hips.y * rig.scale());
            frame.q[0] = self.yaw * frame.q[0];
            let mut pose = Pose::new(frame, 0.16);
            pose.equipment = self.source.equipment;
            if pose.equipment == Equipment::SwordShield {
                pose.hands = self.source.hands;
                let weight = smooth((age - 2.) / 8.);
                armed::resting(rig, &mut pose, weight);
                // Let the guard unwind as the shoulder falls. Aiming the blade
                // here would wind the wrist up again before it reaches the mat.
                pose.frame.q[9] = self.source.frame.q[9].slerp(Q::IDENTITY, smooth(age / 13.));
                shield::resting(rig, &mut pose, weight);
            } else {
                pose.hands = [Hand::new(0.16); 2];
            }
            pose.mix(&self.source, 1. - smooth(age / 4.));
            pose
        };
        if self.rest.is_some() && pose.equipment != Equipment::SwordShield {
            for hand in &mut pose.hands {
                hand.blend(Hand::new(0.16), smooth(age / 5.));
            }
        }
        pose.sweep = None;
        pose.shield_impact = None;
        pose.knocked_out = true;
        pose.strain = self.source.strain * (1. - smooth(age / 12.));
        crate::anatomy::constrain(&mut pose.frame, rig.arms, rig.legs);
        let settle = if self.rest.is_some() {
            smooth((age - 6.) / 8.)
        } else {
            smooth((age - 14.) / 7.)
        };
        if settle > 0. {
            let mut rest = pose;
            settle_limbs(rig, &mut rest);
            pose.frame.blend(&rest.frame, settle);
            crate::anatomy::constrain(&mut pose.frame, rig.arms, rig.legs);
        }
        ground(rig, &mut pose, self.rest.is_some() || age >= 15.);
        pose
    }

    pub(super) fn settled(&self, tick: u32, alpha: f64) -> bool {
        self.rest.is_some() || f64::from(tick.saturating_sub(self.start)) + alpha >= 15.
    }
}

/// The last frame of the fall still has both feet in the air. Let the
/// trunk take its weight first, then drop each segment in its existing
/// vertical plane. The ordinary hinges and clearance passes still apply.
fn settle_limbs(rig: &Body<'_>, pose: &mut Pose) {
    fn lower(link: V, height: f64) -> V {
        let y = (height / link.length()).clamp(-1., 1.);
        link.with_y(0.).normalize_or(V::Z) * (1. - y * y).sqrt() + V::Y * y
    }
    let hips = rig.rest + pose.frame.hips;
    let axis = (rig.head_point(pose) - hips).normalize_or(V::Z);
    pose.frame.q[0] =
        Q::from_rotation_arc(axis, axis.with_y(-0.04).normalize_or(axis)) * pose.frame.q[0];
    pose.frame.hips.y -= (hips.y - 0.117)
        .min(rig.head_point(pose).y - 0.108)
        .min(ribs(rig, pose));
    let prone = (rig.torso(pose).1 * V::Z).y < 0.;
    for side in 0..2 {
        let leg = rig.legs[side];
        let k = 14 + 4 * side;
        let q = &mut pose.frame.q;
        let socket = rig.rest + pose.frame.hips + q[0] * leg.socket;
        let thigh = q[0] * q[k];
        let shin = thigh * q[k + 1];
        let shoe = shin * q[k + 2];
        let knee_height = if prone { 0.072 } else { 0.12 };
        let ankle_height = -rig.sole(side, V::ZERO, shoe).y;
        let a = lower(thigh * leg.thigh, knee_height - socket.y);
        let b = lower(shin * leg.shin, ankle_height - knee_height);
        let upper = Q::from_rotation_arc(thigh * leg.thigh.normalize(), a) * thigh;
        let calf = Q::from_rotation_arc(shin * leg.shin.normalize(), b) * shin;
        q[k] = q[0].inverse() * upper;
        q[k + 1] = upper.inverse() * calf;
        q[k + 2] = calf.inverse() * shoe;

        let arm = rig.arm(pose, side);
        let above = lower(arm.elbow - arm.socket, 0.054 - arm.socket.y);
        let armed = pose.equipment == Equipment::SwordShield;
        let wrist = if armed {
            0.074
        } else {
            0.045 - (arm.wrist * arm.grip).y.min(0.)
        };
        let below = lower(arm.hand - arm.elbow, wrist - 0.054);
        rig.place_arm(pose, side, arm, above, below);
    }
    if pose.equipment == Equipment::SwordShield {
        level_sword(rig, pose);
    }
}

/// With the wrist neutral, roll the forearm until the tip rests on
/// the mat. Its height is a sinusoid about the forearm axis.
fn level_sword(rig: &Body<'_>, pose: &mut Pose) {
    let arm = rig.arm(pose, 0);
    let axis = rig.arms.fore[0].normalize();
    let up = arm.fore.inverse() * V::Y;
    let (_, edge, grip) = armed::blade(rig);
    let tip = grip + edge * armed::BLADE_LENGTH;
    let center = axis * axis.dot(tip);
    let a = up.dot(tip - center);
    let b = up.dot(axis.cross(tip));
    let y = 0.014 - arm.hand.y - up.dot(center);
    let phase = b.atan2(a);
    let angle = (y / a.hypot(b).max(1e-6)).clamp(-1., 1.).acos();
    let roll = phase - angle.copysign(phase);
    pose.frame.q[9] = Q::from_axis_angle(axis, roll);
}

/// The standing floor pass checks feet, knees and head. A prone actor also
/// rests on its trunk, shoulders and limbs. Seat those surfaces at the
/// final pose, and never let the held equipment go beneath the mat.
pub(super) fn ground(rig: &Body<'_>, pose: &mut Pose, settle: bool) {
    rig.floor(pose);
    let mut low = pose.soles[0].y.min(pose.soles[1].y);
    // Sole samples follow the actual sneaker. Its rounded collision
    // capsule extends below the toe when the foot points down.
    for (i, chain) in spacing::inner(rig, pose).into_iter().enumerate() {
        let count = if i == 2 || i == 3 { 2 } else { 3 };
        for c in &chain[..count] {
            low = low.min(c.a.y.min(c.b.y) - c.radius);
        }
    }
    low = low.min(ribs(rig, pose));
    if pose.equipment == Equipment::SwordShield {
        let arm = rig.arm(pose, 0);
        let (_, direction, hilt) = armed::blade(rig);
        let hilt = arm.hand + arm.wrist * hilt;
        let edge = arm.wrist * direction;
        let panel = shield::panel(rig, pose);
        low = low
            .min((hilt + edge * armed::BLADE_LENGTH).y - 0.008)
            .min((hilt - edge * 0.174).y - 0.008)
            .min(panel.center.y - panel.support(-V::Y));
    }
    if settle || low < 0. {
        pose.frame.hips.y -= low;
        rig.floor(pose);
    }
}

/// Retain the normal anatomy and volume constraints, excluding the
/// attack/grapple target logic after the victim has begun the fall.
pub(super) fn clearance(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    bout: &Bout,
    prior: Option<&[Pose; 2]>,
    alpha: f64,
    fall: &Fall,
) {
    spacing::resolve(poses, rigs, bout, prior, alpha);
    contact::clearance(poses, rigs, bout);
    if bout.armed {
        armed::clearance(poses, rigs, bout);
    }
    let down = fall.receiver;
    ground(
        &rigs[down],
        &mut poses[down],
        fall.settled(bout.tick, alpha),
    );
    rigs[1 - down].floor(&mut poses[1 - down]);
}

fn ribs(rig: &Body<'_>, pose: &Pose) -> f64 {
    let mut low = f64::INFINITY;
    let (chest, turn) = rig.torso(pose);
    let scale = rig.scale();
    for side in [-1., 1.] {
        for depth in [-1., 1.] {
            for (x, y, z) in [(0.04, 0.0, 0.113), (0.10, 0.12, 0.125), (0.13, 0.20, 0.095)] {
                low = low.min((chest + turn * V::new(side * x, y, depth * z) * scale).y);
            }
        }
    }
    low
}
