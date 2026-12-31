//! Sample the armed action plan and fit the weapon or shield to an admitted
//! contact. The simulation remains the source of hit, guard and parry results.
use super::{smooth, Action, Body, Bout, Pose, PI, Q, V};
use crate::{locomotion::bend, melee::align, motion_bank::Clip};
use game_sim::mobpit::sparring::{Animation, HandPose, Ik, Movement, ResultKind, HZ};

pub(super) fn standing(bout: &Bout, rig: &Body<'_>, i: usize, t: f64, moving: f64) -> Pose {
    let p = bout.players[i];
    let sign = f64::from(bout.facing(i));
    let spec = p.action.spec(bout.armed);
    let cue = f64::from(spec.contact.unwrap_or(1));
    let duration = f64::from(spec.duration.max(1));
    let feedback = bout.feedback;
    let impact_age =
        (f64::from(bout.tick.saturating_sub(feedback.tick)) + t.fract()) / f64::from(HZ);
    let block = (feedback.kind == ResultKind::Blocked && feedback.who == 1 - i)
        || (feedback.kind == ResultKind::Parried && feedback.who == i);
    let recoil = f64::from(block) * smooth((0.225 - impact_age) / 0.2);
    let walk = (matches!(spec.movement, Movement::Walk { .. }) && moving > 0.).then(|| {
        let mut gait = Clip::Guard.sample(t * 0.006);
        gait.blend(
            &Clip::Walk.sample(f64::from(p.travel) * sign / 1420.),
            moving,
        );
        gait
    });
    let frame = rig
        .arms
        .mat_frame(spec.animation, t, cue, duration, walk, recoil);
    let mut pose = Pose::new(frame, 0.);
    pose.equipment = spec.equipment;
    pose.hands = spec.hands.map(|hand| match hand {
        HandPose::Fist => super::Hand::striking(),
        HandPose::Grip => super::Hand::new(1.),
        _ => super::Hand::new(0.),
    });
    pose.strain = if spec.contact.is_some() {
        (PI * (t / duration).min(1.)).sin()
    } else {
        0.25 * recoil
    };
    if matches!(
        spec.animation,
        Animation::SwordSlash | Animation::SwordCleave
    ) {
        let time = (t - cue) / f64::from(HZ);
        if (-0.12..0.14).contains(&time) {
            pose.sweep = Some((time, spec.animation == Animation::SwordCleave));
        }
    }
    if block && impact_age < 0.225 {
        pose.shield_impact = Some((impact_age, feedback.kind == ResultKind::Parried));
    }
    if sign < 0. {
        pose.turn(PI);
    }
    pose.frame.hips.z += f64::from(p.x) / 1000.;
    pose
}

// The sword's hilt and edge basis match the welded equipment in the GLB.
pub(super) fn blade(rig: &Body<'_>) -> (V, V, V) {
    let grip = rig.arms.knuckle.normalize();
    let edge = (rig.arms.blade - grip * rig.arms.blade.dot(grip)).normalize();
    let hilt = grip * 0.071 - grip.cross(edge) * 0.034;
    (grip, edge, hilt)
}

pub(super) fn shield(rig: &Body<'_>, pose: &Pose) -> V {
    let a = rig.arm(pose, 1);
    let fore = rig.arms.fore[1];
    let outward = fore.cross(rig.arms.upper[1]).normalize();
    a.elbow + a.fore * (fore * 0.57 + outward * 0.177)
}

fn blade_contact(rig: &Body<'_>, pose: &mut Pose, target: V, sign: f64, weight: f64) {
    let a = rig.arm(pose, 0);
    let (grip, edge, hilt) = blade(rig);
    let start = a.hand + a.wrist * hilt;
    // At close range place a shallow arc along the target's front so the
    // remaining tip can pass across its silhouette. Farther away strike
    // near the point, preserving a limited amount of travel beyond contact.
    let need = ((target.z - a.socket.z) * sign - 0.31).max(0.);
    let along = (need * 0.913 / (need + 0.09)).clamp(0.43, 0.89);
    let desired = (target - start).normalize_or(V::Z * sign);
    let in_plane = desired.with_z(0.).normalize_or(V::X * sign);
    let depth = (0.09 / (0.913 - along)).min(0.999);
    let ahead = (desired.z * sign).clamp(0., depth);
    let direction = in_plane * (1. - ahead * ahead).sqrt() + V::Z * (ahead * sign);
    let grip = align(edge, grip, direction, a.wrist * grip);
    // Weight the authored contact into the nearest reachable wrist.
    fit_arm(
        rig,
        pose,
        0,
        target - grip * (hilt + edge * along),
        grip,
        weight,
    );
}

fn shield_contact(rig: &Body<'_>, pose: &mut Pose, target: V, facing: V, weight: f64) {
    let upper = rig.arms.upper[1];
    let fore = rig.arms.fore[1];
    let normal = fore.cross(upper).normalize();
    let on = fore * 0.57 + normal * 0.177;
    let original = rig.arm(pose, 1);
    // For a shield the contact lies between the elbow and wrist. Solve a
    // virtual forearm that ends at its face instead of the fist.
    let short_of =
        (target.distance(original.socket) - upper.length() - on.length()).clamp(0., 0.16);
    pose.frame.hips += facing * short_of * weight;
    let a = rig.arm(pose, 1);
    let pole = (a.elbow - a.socket).normalize_or(-V::Y) + V::new(0.2, -0.55, 0.);
    let (b, c) = bend(upper.length(), on.length(), target - a.socket, pole);
    let arm = Q::from_rotation_arc(a.arm * upper.normalize(), b) * a.arm;
    let forearm = align(on, normal, c, facing);
    pose.frame.q[11] = pose.frame.q[11].slerp(a.parent.inverse() * arm, weight);
    pose.frame.q[12] = pose.frame.q[12].slerp(arm.inverse() * forearm, weight);
}

fn fit_arm(rig: &Body<'_>, pose: &mut Pose, side: usize, target: V, wrist: Q, weight: f64) {
    let a = rig.arm(pose, side);
    let upper = rig.arms.upper[side];
    let fore = rig.arms.fore[side];
    let pole = (a.elbow - a.socket).normalize_or(-V::Y)
        + V::new(if side == 0 { -0.22 } else { 0.22 }, -0.55, 0.);
    let (b, c) = bend(upper.length(), fore.length(), target - a.socket, pole);
    let arm = Q::from_rotation_arc(a.arm * upper.normalize(), b) * a.arm;
    let forearm = Q::from_rotation_arc(a.fore * fore.normalize(), c) * a.fore;
    let base = 7 + 4 * side;
    pose.frame.q[base] = pose.frame.q[base].slerp(a.parent.inverse() * arm, weight);
    pose.frame.q[base + 1] = pose.frame.q[base + 1].slerp(arm.inverse() * forearm, weight);
    pose.frame.q[base + 2] = pose.frame.q[base + 2].slerp(forearm.inverse() * wrist, weight);
}

pub(super) fn meet(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout, alpha: f64) {
    for i in 0..2 {
        let p = bout.players[i];
        let other = 1 - i;
        let target = bout.players[other];
        let spec = p.action.spec(bout.armed);
        let shield_bash = matches!(spec.animation, Animation::ShieldBash);
        if !matches!(spec.ik, Ik::Weapon | Ik::Shield) || spec.contact.is_none() {
            continue;
        }
        if bout.gap() > spec.reach || (target.action == Action::Slip && target.age < 7) {
            continue;
        }
        let cue = f64::from(spec.contact.unwrap_or_default());
        let age = f64::from(p.age) + alpha;
        let end = f64::from(spec.active.map_or(cue as u16, |w| w[1]));
        let feedback = bout.feedback;
        let recent = f64::from(bout.tick.saturating_sub(feedback.tick)) + alpha;
        let our_hit = feedback.action == p.action && recent <= age - cue + 1.0;
        if our_hit
            && (feedback.kind == ResultKind::Missed && feedback.who == i
                || feedback.kind == ResultKind::Evaded && feedback.who == other)
        {
            continue;
        }
        let recoil = if our_hit && feedback.kind == ResultKind::Blocked && feedback.who == i {
            smooth((3. - recent) / 3.)
        } else {
            1.
        };
        let amount = smooth((age - cue + 3.5) / 3.5) * smooth((end + 4. - age) / 4.) * recoil;
        if amount <= 0. {
            continue;
        }
        let sign = f64::from(bout.facing(i));
        let guarded = target.action == Action::Cover
            || (bout.feedback.kind == ResultKind::Parried
                && bout.feedback.action == p.action
                && bout.tick.saturating_sub(bout.feedback.tick) < 5);
        let mut goal = if guarded {
            shield(&rigs[other], &poses[other])
        } else {
            rigs[other].torso(&poses[other]).0 + V::new(0., -0.13, -0.098 * sign)
        };
        // A bash contacts with the plane or boss of the shield. The sword
        // draws across the line of the torso or meets the defender's shield.
        goal.z -= 0.018 * sign;
        if shield_bash {
            shield_contact(&rigs[i], &mut poses[i], goal, V::Z * sign, amount);
        } else {
            blade_contact(&rigs[i], &mut poses[i], goal, sign, amount);
        }
    }
}
