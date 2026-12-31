//! Sample the armed action plan and fit the weapon or shield to an admitted
//! contact. The simulation remains the source of hit, guard and parry results.
use super::{smooth, Action, Body, Bout, Pose, PI, Q, V};
use crate::{locomotion::bend, melee::align, motion_bank::Clip};
use game_sim::mobpit::sparring::{Animation, HandPose, Movement, ResultKind, HZ};

pub(super) fn standing(bout: &Bout, rig: &Body<'_>, i: usize, t: f64, moving: f64) -> Pose {
    let p = bout.players[i];
    let sign = f64::from(bout.facing(i));
    let spec = p.action.spec(bout.armed);
    let cue = f64::from(spec.contact.unwrap_or(1));
    let duration = f64::from(spec.duration.max(1));
    let feedback = bout.feedback;
    let stop = feedback.action.spec(true);
    let stopped = match feedback.kind {
        ResultKind::Blocked => stop.block_stop,
        ResultKind::Parried => stop.parry_stop,
        ResultKind::Landed => stop.hit_stop,
        _ => 0,
    }
    .saturating_sub(bout.hit_stop);
    let impact_age = (f64::from(
        bout.tick
            .saturating_sub(feedback.tick)
            .saturating_sub(u32::from(stopped)),
    ) + t.fract())
        / f64::from(HZ);
    let block = (feedback.kind == ResultKind::Blocked && feedback.who == 1 - i)
        || (feedback.kind == ResultKind::Parried && feedback.who == i);
    let recoil = f64::from(block) * smooth(impact_age / 0.05) * smooth((0.225 - impact_age) / 0.18);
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
        HandPose::Grip => super::Hand::weapon(),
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

// A weapon is animated as a rigid object. Its hilt and edge travel
// together, with the wrist derived from that transform. Interpolating wrist
// and elbow Euler-like poses independently turns a cut into a jab.
#[derive(Clone, Copy)]
struct Sword {
    hilt: V,
    edge: V,
    fist: V,
}

impl Sword {
    fn between(self, next: Self, t: f64) -> Self {
        let swing = Q::from_rotation_arc(self.edge, next.edge);
        self.along(next, t, Q::IDENTITY.slerp(swing, t) * self.edge)
    }

    // Transport both grips onto the moving blade before interpolating
    // the twist. This keeps the crossguard stable when the sword points
    // along the reach of the arm, including on the return to guard.
    fn along(self, next: Self, t: f64, edge: V) -> Self {
        let transport = |key: Self| {
            let fist = Q::from_rotation_arc(key.edge, edge) * key.fist;
            (fist - edge * edge.dot(fist)).normalize()
        };
        let from = transport(self);
        let to = transport(next);
        let twist = edge.dot(from.cross(to)).atan2(from.dot(to));
        Self {
            hilt: self.hilt.lerp(next.hilt, t),
            fist: Q::from_axis_angle(edge, t * twist) * from,
            edge,
        }
    }
}

fn fitted_sword(rig: &Body<'_>, pose: &Pose) -> Sword {
    let arm = rig.arm(pose, 0);
    let (_, edge, hilt) = blade(rig);
    Sword {
        hilt: arm.hand + arm.wrist * hilt,
        edge: arm.wrist * edge,
        fist: arm.wrist * rig.arms.knuckle.normalize(),
    }
}

const BLADE_LENGTH: f64 = 0.913;

pub(super) fn target_point(
    rig: &Body<'_>,
    pose: &Pose,
    guard: bool,
    action: Action,
    sign: f64,
) -> V {
    if guard {
        return shield(rig, pose) - V::Z * sign * 0.018;
    }
    let (chest, _) = rig.torso(pose);
    chest
        + V::new(
            0.065 * sign,
            match action {
                Action::Cleave => 0.15,
                Action::Slash => 0.04,
                _ => -0.13,
            },
            -0.19 * sign,
        )
}

fn finishing_contact(desired: V, target: V, sign: f64, fist: V) -> Sword {
    // Near the tip a cut can meet a surface without leaving most of the
    // blade protruding through it. At closer range take up more of the
    // arm's reach by angling the blade off the line of travel.
    let delta = target - desired;
    let direction = delta
        .with_z((delta.z * sign).max(0.18) * sign)
        .normalize_or(V::Z * sign);
    let along = delta.length().clamp(0.75, 0.9);
    Sword {
        hilt: target - direction * along,
        fist,
        edge: direction,
    }
}

fn authored_path(
    socket: V,
    bout: &Bout,
    index: usize,
    target: V,
    t: f64,
    blocked: bool,
    previous: Option<Sword>,
) -> Sword {
    let p = bout.players[index];
    let sign = f64::from(bout.facing(index));
    let direction = |x: f64, y: f64, z: f64| V::new(x * sign, y, z * sign);
    let key = |hilt: V, edge: V| Sword {
        hilt: socket + hilt,
        edge: edge.normalize(),
        fist: direction(0.08, -0.1, 1.),
    };
    let guard = key(direction(-0.19, -0.25, 0.29), direction(-0.16, 0.96, 0.15));
    if !matches!(p.action, Action::Slash | Action::Cleave) {
        let fade = smooth(
            t / if matches!(p.action, Action::Stagger | Action::Hit) {
                6.
            } else {
                4.
            },
        );
        return previous.map_or(guard, |past| past.between(guard, fade));
    }
    let spec = p.action.spec(bout.armed);
    let cue = f64::from(spec.contact.unwrap_or_default()).max(1.);
    let end = f64::from(spec.duration);
    let cleave = p.action == Action::Cleave;
    let (mut wind, hit_hand, mut follow, mut rebound, follow_ticks) = if cleave {
        (
            key(direction(-0.12, 0.34, 0.16), direction(-0.1, 0.56, -0.83)),
            socket
                + if defended(bout, index) {
                    direction(0.01, -0.39, 0.49)
                } else {
                    direction(-0.14, -0.28, 0.52)
                },
            key(direction(-0.14, -0.48, 0.36), direction(0.55, -0.16, 0.8)),
            key(direction(-0.16, 0.30, 0.24), direction(0.48, 0.24, 0.79)),
            6.,
        )
    } else {
        (
            key(direction(-0.19, 0.13, 0.20), direction(-0.87, 0.49, -0.06)),
            socket + direction(-0.16, -0.24, 0.48),
            key(direction(0.09, -0.40, 0.33), direction(0.87, -0.33, 0.35)),
            key(direction(-0.14, 0.08, 0.24), direction(-0.63, 0.32, 0.69)),
            5.,
        )
    };
    let fist = if cleave {
        wind.fist = direction(0.38, 0.72, 0.5);
        rebound.fist = direction(-0.56, 0.46, 0.85);
        follow.fist = direction(-0.50, -0.86, 0.55);
        direction(-0.24, -0.85, 0.72)
    } else {
        wind.fist = direction(0.15, 0.35, 0.9);
        rebound.fist = direction(0.16, -0.6, 0.94);
        follow.fist = direction(0.24, -0.91, 0.42);
        direction(-0.10, -0.8, 0.83)
    };
    let hit = finishing_contact(hit_hand, target, sign, fist);
    let load = cue * if cleave { 0.39 } else { 0.37 };
    let start = previous.unwrap_or(guard);
    // A cancel can start from the finishing side of the previous cut.
    // Take a shorter windup in that case to keep angular speed continuous.
    let turn = start.edge.dot(wind.edge).clamp(-1., 1.).acos();
    let fraction = (load * 0.32 / turn.max(0.001)).min(1.);
    let wind = start.between(wind, fraction);
    if t < load {
        start.between(wind, smooth(t / load))
    } else if t <= cue {
        let phase = ((t - load) / (cue - load)).clamp(0., 1.);
        let u = (phase + smooth(phase)) * 0.5;
        if !cleave {
            return wind.between(hit, phase);
        }
        // Travel over the crown even when a nearly opposite target would
        // make the shortest 3D rotation pass around the side of the head.
        let elevation = |v: V| v.y.atan2(v.z * sign);
        let pitch = elevation(wind.edge) * (1. - u) + elevation(hit.edge) * u;
        let lateral = wind.edge.x * (1. - u) + hit.edge.x * u;
        let radius = (1. - lateral * lateral).sqrt();
        let edge = V::new(lateral, radius * pitch.sin(), sign * radius * pitch.cos());
        // Carry the hand over the crown on the sword side. A guide
        // through vertical prevents a half-turn between opposite grips.
        let top = direction(-0.15, -0.32, 0.95);
        let guide = if u < 0.5 {
            wind.fist.lerp(top, u * 2.)
        } else {
            top.lerp(hit.fist, u * 2. - 1.)
        };
        Sword {
            edge,
            fist: (guide - edge * guide.dot(edge)).normalize(),
            hilt: wind.hilt.lerp(hit.hilt, u) + V::Y * (0.035 * (PI * u).sin()),
        }
    } else {
        let finish = if blocked { rebound } else { follow };
        let time = t - cue;
        if time <= follow_ticks {
            let phase = time / follow_ticks;
            hit.between(finish, smooth(phase))
        } else {
            finish.between(
                guard,
                smooth((time - follow_ticks) / (end - cue - follow_ticks).max(1.)),
            )
        }
    }
}

pub(super) fn cores(rig: &Body<'_>, pose: &Pose) -> [(V, f64); 4] {
    let scale = rig.rest.y / 0.965150535;
    let chest = rig.torso(pose).0;
    [
        (rig.head_point(pose), 0.125 * scale),
        (chest, 0.195 * scale),
        (chest - V::Y * 0.20 * scale, 0.175 * scale),
        (rig.rest + pose.frame.hips, 0.17 * scale),
    ]
}

pub(super) fn front_limit(rig: &Body<'_>, pose: &Pose, guard: bool, sign: f64) -> f64 {
    let torso = cores(rig, pose)
        .into_iter()
        .map(|(at, radius)| at.z * sign - radius)
        .fold(f64::INFINITY, f64::min);
    if guard {
        torso.min(shield(rig, pose).z * sign + 0.045)
    } else {
        torso + 0.018
    }
}

// Keep the blade's point on this side of the receiving torso or raised
// shield for the entire swing, including the return to guard.
fn wall(sword: &mut Sword, limit: f64, sign: f64) {
    let mut tip = sword.hilt + sword.edge * BLADE_LENGTH;
    if tip.z * sign <= limit && sword.hilt.z * sign <= limit {
        return;
    }
    // Project the point itself along the receiving plane. Pivoting the
    // normalized transverse component would flip from left to right if
    // the blade were ever aimed exactly forward through a raised shield.
    tip.z = (tip.z * sign).min(limit) * sign;
    sword.hilt.z = (sword.hilt.z * sign).min(limit - 0.16) * sign;
    sword.edge = (tip - sword.hilt).normalize_or(sword.edge);
    sword.hilt = tip - sword.edge * BLADE_LENGTH;
}

// A small tangency solve keeps the return arc outside the attacker's
// upper body. The sword's full length matters, not just its point.
fn avoid_self(sword: &mut Sword, rig: &Body<'_>, pose: &Pose, sign: f64) {
    for (center, radius) in cores(rig, pose) {
        let mut delta = center - sword.hilt;
        let distance = delta.length();
        if distance < radius + 0.045 {
            let away = (-delta).normalize_or(-V::X * sign);
            sword.hilt += away * (radius + 0.045 - distance);
            delta = center - sword.hilt;
        }
        let direction = delta.normalize_or(V::X * sign);
        let along = delta.dot(sword.edge);
        if !(0.08..BLADE_LENGTH + radius).contains(&along) {
            continue;
        }
        let clearance = (delta - sword.edge * along.clamp(0., BLADE_LENGTH)).length();
        if clearance >= radius + 0.012 {
            continue;
        }
        let lateral =
            (sword.edge - direction * direction.dot(sword.edge)).normalize_or(-V::X * sign);
        let sine = ((radius + 0.016) / delta.length()).clamp(0., 0.98);
        let tangent = lateral * sine + direction * (1. - sine * sine).sqrt();
        sword.edge = tangent.normalize();
    }
}

fn fit_sword(rig: &Body<'_>, pose: &mut Pose, sword: Sword, sign: f64) {
    let arm = rig.arm(pose, 0);
    let (grip, edge, hilt) = blade(rig);
    let upper = rig.arms.upper[0];
    let fore = rig.arms.fore[0];
    let orientation = align(edge, grip, sword.edge, sword.fist);
    let pole = -(orientation * grip) + V::new(-0.28 * sign, -0.32, 0.);
    let (a, b) = bend(
        upper.length(),
        fore.length(),
        sword.hilt - orientation * hilt - arm.socket,
        pole,
    );
    let arm_rotation = align(upper, fore, a, b);
    // Carry pronation in the forearm instead of rolling the wrist joint.
    let fore_rotation = Q::from_rotation_arc(orientation * fore.normalize(), b) * orientation;
    pose.frame.q[7] = arm.parent.inverse() * arm_rotation;
    pose.frame.q[8] = arm_rotation.inverse() * fore_rotation;
    pose.frame.q[9] = fore_rotation.inverse() * orientation;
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

fn defended(bout: &Bout, i: usize) -> bool {
    let target = bout.players[1 - i];
    let f = bout.feedback;
    target.action == Action::Cover
        || (bout.players[i].resolved()
            && f.action == bout.players[i].action
            && (f.kind == ResultKind::Blocked && f.who == i
                || f.kind == ResultKind::Parried && f.who == 1 - i))
}

pub(super) fn meet(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout, alpha: f64) {
    for i in 0..2 {
        let p = bout.players[i];
        if p.action != Action::Bash || bout.gap() > p.action.spec(true).reach {
            continue;
        }
        let target = bout.players[1 - i];
        if target.action == Action::Slip && target.age < 7 {
            continue;
        }
        let cue = f64::from(p.action.spec(true).contact.unwrap_or_default());
        let age = f64::from(p.age) + alpha;
        let amount = smooth((age - cue + 3.5) / 3.5) * smooth((cue + 4. - age) / 4.);
        if amount > 0. {
            let sign = f64::from(bout.facing(i));
            let goal = target_point(
                &rigs[1 - i],
                &poses[1 - i],
                defended(bout, i),
                p.action,
                sign,
            );
            shield_contact(&rigs[i], &mut poses[i], goal, V::Z * sign, amount);
        }
    }
}

/// The target is sampled after stance/foot fitting so weapons use the same
/// rendered shoulder sockets and floor as the two actual characters.
pub(super) fn weapons(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    bout: &Bout,
    entry: &[Option<Pose>; 2],
    alpha: f64,
) {
    for i in 0..2 {
        let rig = &rigs[i];
        let opponent = &rigs[1 - i];
        let p = bout.players[i];
        let sign = f64::from(bout.facing(i));
        let age = f64::from(p.age) + alpha;
        let guard = defended(bout, i);
        let feedback = bout.feedback;
        let bounced = p.resolved()
            && feedback.action == p.action
            && (feedback.kind == ResultKind::Blocked && feedback.who == i
                || feedback.kind == ResultKind::Parried && feedback.who == 1 - i);
        let target = target_point(opponent, &poses[1 - i], guard, p.action, sign);
        let limit = front_limit(opponent, &poses[1 - i], guard, sign);
        // A miss still follows a real swing capped by arm and blade length.
        // Do not follow a target who stepped out past the weapon.
        let socket = rig.arm(&poses[i], 0).socket;
        let reach =
            (rig.arms.upper[0].length() + rig.arms.fore[0].length() + BLADE_LENGTH - 0.04).max(1.);
        let target = socket
            + (target - socket).normalize_or(V::Z * sign) * target.distance(socket).min(reach);
        let previous = entry[i].map(|pose| fitted_sword(rig, &pose));
        let mut sword = authored_path(socket, bout, i, target, age, bounced, previous);
        for _ in 0..2 {
            avoid_self(&mut sword, rig, &poses[i], sign);
            wall(&mut sword, limit, sign);
            let fist = sword.fist;
            fit_sword(rig, &mut poses[i], sword, sign);
            // Recheck the physical point after the finite arm's IK limit.
            sword = fitted_sword(rig, &poses[i]);
            sword.fist = fist;
        }
    }
}
