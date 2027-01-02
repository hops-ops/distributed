//! Sample the armed action plan and fit the weapon or shield to an admitted
//! contact. The simulation remains the source of hit, guard and parry results.
use super::{shield, smooth, Action, Body, Bout, Pose, PI, Q, V};
use crate::{locomotion::bend, melee::align};
use game_sim::mobpit::sparring::{Animation, HandPose, ResultKind, HZ};

pub(super) fn standing(bout: &Bout, rig: &Body<'_>, i: usize, t: f64) -> Pose {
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
    ) + t
        - f64::from(p.age))
        / f64::from(HZ);
    let block = (feedback.kind == ResultKind::Blocked && feedback.who == 1 - i)
        || (feedback.kind == ResultKind::Parried && feedback.who == i);
    let recoil = f64::from(block) * smooth(impact_age / 0.05) * smooth((0.225 - impact_age) / 0.18);
    let frame = rig.arms.mat_frame(spec.animation, t, cue, duration, recoil);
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

// Vesper welds the leather grip nearly perpendicular to the knuckles.
// Let it run diagonally across the palm. The blade and the mesh rotate
// around the centre of the grip, leaving room for the thumb and pinky.
fn palm(rig: &crate::melee::Rig) -> (V, V, V) {
    let forward = rig.knuckle.normalize();
    let edge = (rig.blade - forward * rig.blade.dot(forward)).normalize();
    (forward, edge, forward.cross(edge))
}

pub(crate) fn sword_mount(rig: &crate::melee::Rig) -> (V, Q) {
    let (forward, _, normal) = palm(rig);
    let original = forward * 0.071 - normal * 0.034;
    let grip = forward * 0.063 - normal * 0.034;
    let rotation = Q::from_axis_angle(normal, -23_f64.to_radians());
    (grip - rotation * original, rotation)
}

pub(super) fn blade(rig: &Body<'_>) -> (V, V, V) {
    let (forward, edge, normal) = palm(rig.arms);
    let (shift, turn) = sword_mount(rig.arms);
    (
        turn * forward,
        turn * edge,
        shift + turn * (forward * 0.071 - normal * 0.034),
    )
}

pub(super) fn shield(rig: &Body<'_>, pose: &Pose) -> V {
    let a = rig.arm(pose, 1);
    let fore = rig.arms.fore[1];
    let outward = fore.cross(rig.arms.upper[1]).normalize();
    let axis = fore.normalize();
    let twist = crate::anatomy::roll(pose.frame.q[13], axis);
    let mount = Q::from_axis_angle(axis, twist);
    a.elbow + a.fore * (fore * 0.57 + mount * (outward * 0.177))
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
    let (grip, edge, hilt) = blade(rig);
    Sword {
        hilt: arm.hand + arm.wrist * hilt,
        edge: arm.wrist * edge,
        fist: arm.wrist * grip,
    }
}

pub(super) const BLADE_LENGTH: f64 = 0.913;

pub(super) fn target_point(
    rig: &Body<'_>,
    pose: &Pose,
    guard: bool,
    action: Action,
    sign: f64,
) -> V {
    if guard {
        return shield(rig, pose) - V::Z * sign * if action == Action::Bash { 0.018 } else { 0.04 };
    }
    let (chest, _) = rig.torso(pose);
    chest
        + V::new(
            0.065 * sign,
            match action {
                Action::Cleave => 0.11,
                Action::Slash => 0.04,
                Action::Bash => 0.03,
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
    (blocked, cover): (bool, f64),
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
            // A hand below the contact point turns this into a scoop.
            // Lead with the hilt just above the opponent's shoulder line.
            socket
                + direction(-0.21, target.y - socket.y + 0.067, 0.46)
                    .lerp(direction(-0.435, target.y - socket.y + 0.016, 0.14), cover),
            key(direction(-0.14, -0.48, 0.36), direction(0.55, -0.16, 0.8)),
            key(direction(-0.22, 0.04, 0.31), direction(0.3, 0.88, 0.36)),
            6.,
        )
    } else {
        (
            key(direction(-0.23, 0.15, 0.28), direction(-0.72, 0.72, -0.16)),
            socket
                + direction(-0.16, -0.24, 0.48)
                    .lerp(direction(-0.409, target.y - socket.y + 0.020, 0.16), cover),
            key(direction(0.09, -0.40, 0.33), direction(0.87, -0.43, 0.35)),
            // Fold the elbow on the rebound. A long lever carries the
            // tip back across the face if the defender lowers the shield.
            key(direction(-0.14, 0.08, 0.17), direction(-0.63, 0.32, 0.69)),
            5.,
        )
    };
    let fist = if cleave {
        wind.fist = direction(0.38, 0.72, 0.5);
        rebound.fist = direction(0.04, -0.15, 0.92);
        follow.fist = direction(-0.50, -0.86, 0.55);
        direction(-0.42 + 0.16 * cover, -0.85, 0.75)
    } else {
        wind.fist = direction(0.22, 0.62, 0.9);
        rebound.fist = direction(0.16, -0.6, 0.94);
        follow.fist = direction(0.24, -0.91, 0.42);
        direction(-0.4, -0.8, 2.)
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
    let scale = rig.scale();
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
        torso.min(shield(rig, pose).z * sign - 0.045)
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

    let reach = sword.hilt - orientation * hilt - arm.socket;
    let axis = reach.normalize_or(V::Z * sign);
    // Carry the elbow out to the sword side. Forcing it down through
    // impact makes the wrist take the bend instead.
    let pole = Q::from_rotation_arc(V::Z * sign, axis) * (-V::X * sign);
    let (a, b) = bend(upper.length(), fore.length(), reach, pole);
    let chain = crate::anatomy::Limb::arm(upper, fore);
    pose.frame.q[7..10].copy_from_slice(&chain.grip(arm.parent, a, b, reach, orientation, 24.));
}

// Closest pair on finite segments, including zero-length core volumes.
fn segment_pair(a: super::spacing::Capsule, b: super::spacing::Capsule) -> (f64, f64) {
    let x = a.b - a.a;
    let y = b.b - b.a;
    let d = a.a - b.a;
    let xx = x.length_squared();
    let yy = y.length_squared();
    if xx < 1e-12 {
        return (
            0.,
            if yy < 1e-12 {
                0.
            } else {
                (d.dot(y) / yy).clamp(0., 1.)
            },
        );
    }
    if yy < 1e-12 {
        return ((-d.dot(x) / xx).clamp(0., 1.), 0.);
    }
    a.nearest(b)
}

// In a plane perpendicular to combat, a capsule has a continuous
// silhouette. Expand it sideways, leaving its longitudinal radius
// untouched, and taper the retreat according to the actual 3D gap.
fn capsule_retreat(
    a: super::spacing::Capsule,
    b: super::spacing::Capsule,
    forward: V,
    radius: f64,
    padding: f64,
) -> f64 {
    let radius = radius.max(0.001);
    let (t, u) = segment_pair(a, b);
    let separation = a.point(t).distance(b.point(u));
    if separation >= radius + padding {
        return 0.;
    }
    let flat = |c: super::spacing::Capsule| super::spacing::Capsule {
        a: c.a.with_z(0.),
        b: c.b.with_z(0.),
        ..c
    };
    let (t, u) = segment_pair(flat(a), flat(b));
    let delta = a.point(t) - b.point(u);
    let lateral = delta.with_z(0.).length();
    if lateral >= radius + padding {
        return 0.;
    }
    let weight = if padding > 0. {
        smooth((radius + padding - separation) / padding)
    } else {
        1.
    };
    let factor = radius / (radius + padding);
    let scale = |c: super::spacing::Capsule| super::spacing::Capsule {
        a: c.a * V::new(factor, factor, 1.),
        b: c.b * V::new(factor, factor, 1.),
        ..c
    };
    let (a, b) = (scale(a), scale(b));
    // The closest projected pair supplies a point inside the swept
    // volume. Its exit along the line of combat is the desired retreat.
    let mut low = delta.dot(forward);
    let mut high = (low + 1.1).max(0.55);
    for _ in 0..12 {
        let mid = (low + high) * 0.5;
        let shift = forward * mid;
        let moved = super::spacing::Capsule {
            a: a.a - shift,
            b: a.b - shift,
            ..a
        };
        let (t, u) = segment_pair(moved, b);
        if moved.point(t).distance_squared(b.point(u)) < radius * radius {
            low = mid;
        } else {
            high = mid;
        }
    }
    high.clamp(0., 0.55) * weight
}

// Keep the complete gripped blade on the near side of obstacles. Translate
// the desired hilt before solving the two-bone arm; the direction and grip
// of the authored cut are carried through this clearance adjustment.
fn weapon_retreat(
    sword: Sword,
    rig: &Body<'_>,
    pose: &Pose,
    sign: f64,
    buffer: f64,
    padding: f64,
    predict_panel: bool,
) -> f64 {
    let forward = V::Z * sign;
    let capsule = super::spacing::Capsule {
        a: sword.hilt,
        b: sword.hilt + sword.edge * BLADE_LENGTH,
        radius: 0.013,
    };
    let panel = shield::panel(rig, pose);
    let start = capsule.a - sword.edge * 0.174;
    let mut distance = if predict_panel {
        panel.sword_retreat(start, capsule.b, forward, buffer)
    } else {
        shield::retreat(
            |d| {
                panel.blade_depth_with_margin(start - forward * d, capsule.b - forward * d, buffer)
                    > 0.0005
            },
            0.55,
        )
    };
    for segment in super::spacing::inner(rig, pose).iter().flatten() {
        distance = distance.max(capsule_retreat(
            capsule,
            *segment,
            forward,
            capsule.radius + segment.radius - 0.006 + buffer,
            padding,
        ));
    }
    for (center, radius) in cores(rig, pose) {
        let core = super::spacing::Capsule {
            a: center,
            b: center,
            radius,
        };
        distance = distance.max(capsule_retreat(
            capsule,
            core,
            forward,
            radius - 0.025 + buffer,
            padding,
        ));
    }
    distance
}

pub(super) fn deflected(bout: &Bout, i: usize) -> bool {
    let p = bout.players[i];
    let f = bout.feedback;
    p.resolved()
        && f.action == p.action
        && (f.kind == ResultKind::Blocked && f.who == i
            || f.kind == ResultKind::Parried && f.who == 1 - i)
}

fn defended(bout: &Bout, i: usize) -> bool {
    bout.players[1 - i].action == Action::Cover || deflected(bout, i)
}

pub(super) fn meet(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    bout: &Bout,
    contact: &[Option<Pose>; 2],
    entry: &[Option<Pose>; 2],
    alpha: f64,
) {
    for i in 0..2 {
        let p = bout.players[i];
        let age = f64::from(p.age) + alpha;
        let sign = f64::from(bout.facing(i));
        let target = f64::from(p.action == Action::Cover);
        let start = entry[i].as_ref().map_or(0., |pose| {
            let panel = shield::panel(&rigs[i], pose);
            ((panel.normal.z * sign - 0.65) / 0.35).clamp(0., 1.)
        });
        let cover = start
            + (target - start)
                * smooth(if target > 0. {
                    (age + 0.75) / 2.
                } else {
                    age / 6.
                });
        let prep = if p.action == Action::Bash {
            let cue = f64::from(p.action.spec(true).contact.unwrap());
            smooth(age / 4.) * smooth((cue + 9. - age) / 4.)
        } else {
            0.
        };
        shield::posture(&rigs[i], &mut poses[i], sign, cover.max(prep));
        // When a bash breaks guard, the support arm is still braced on
        // release. Unload it from the frozen contact before dropping it.
        if let Some(start) = &entry[i].filter(|_| p.action == Action::Stagger && age < 8.) {
            let arm = crate::anatomy::Limb::arm(rigs[i].arms.upper[1], rigs[i].arms.fore[1]);
            let q = arm.between(
                &start.frame.q[11..14],
                &poses[i].frame.q[11..14],
                smooth((age - 2.) / 6.),
            );
            poses[i].frame.q[11..14].copy_from_slice(&q);
        }
    }
    let mutual_bash = bout.players.iter().all(|p| {
        p.action == Action::Bash
            && f64::from(p.age) + alpha < f64::from(p.action.spec(true).contact.unwrap()) + 4.
    });
    let meeting = (poses[0].frame.hips.z + poses[1].frame.hips.z) * 0.5;
    for i in 0..2 {
        let p = bout.players[i];
        let cue = f64::from(p.action.spec(true).contact.unwrap_or_default());
        let age = f64::from(p.age) + alpha;
        let sign = f64::from(bout.facing(i));
        if matches!(p.action, Action::Cleave | Action::Slash) {
            let drive = smooth((age / cue - 0.36) / 0.64) * smooth((cue + 8. - age) / 8.);
            rigs[i].drive(&mut poses[i], 0, V::Z * (sign * 0.011 * drive));
        }
        if p.action != Action::Bash {
            continue;
        }
        if let Some(stop) = &contact[i] {
            let w = smooth((cue + 5. - age) / 5.);
            let frame = &mut poses[i].frame;
            frame.hips = frame.hips.lerp(stop.frame.hips, w);
            for k in 0..=13 {
                frame.q[k] = frame.q[k].slerp(stop.frame.q[k], w);
            }
            continue;
        }
        let opponent = bout.players[1 - i];
        let miss = bout.gap() > p.action.spec(true).reach
            || (opponent.action == Action::Slip && opponent.age < 7);
        let amount = smooth(age / cue) * smooth((cue + 4. - age) / 4.);
        if amount > 0. {
            let blocked = !miss && defended(bout, i);
            if blocked && !mutual_bash {
                shield::brace(&rigs[1 - i], &mut poses[1 - i], -sign, amount);
            }
            let goal = if mutual_bash {
                // Opposing bashes carry two rigid plates toward the same
                // plane. Meet them in the middle rather than letting each
                // arm independently pursue the opposite chest.
                let own = shield(&rigs[i], &poses[i]);
                let other = shield(&rigs[1 - i], &poses[1 - i]);
                own.lerp(other, 0.3).with_z(meeting)
            } else if miss {
                // Even a whiff extends to the full reach of the shield arm.
                rigs[i].arm(&poses[i], 1).socket + V::new(-0.10 * sign, -0.08, 0.50 * sign)
            } else {
                target_point(&rigs[1 - i], &poses[1 - i], blocked, p.action, sign)
            };
            shield::bash(
                &rigs[i],
                &mut poses[i],
                goal,
                sign,
                blocked || mutual_bash,
                amount,
            );
        }
    }
    shield::space(poses, rigs, bout);
}

/// A late guard can reach the blade while the wielder is still catching
/// up to it. Pivot the gripped blade about the wrist up to the final
/// shield plane, within the wrist limits. The elbow stays on its hinge.
pub(super) fn intercept(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout) {
    shield::clearance(poses, rigs, bout);
    for i in 0..2 {
        let parried =
            bout.players[i].action == Action::Stagger && bout.feedback.kind == ResultKind::Parried;
        if !defended(bout, i) && !parried {
            continue;
        }
        let target = shield::panel(&rigs[1 - i], &poses[1 - i]);
        let normal = target.normal;
        let rig = &rigs[i];
        let sword = fitted_sword(rig, &poses[i]);
        let tip = sword.hilt + sword.edge * BLADE_LENGTH;
        let distance = (tip - target.center).dot(normal);
        let approach = -sword.edge.dot(normal);
        let margin = 0.042;
        if approach < 0.2 || distance >= margin {
            continue;
        }
        let plane = tip - sword.edge * ((margin - distance) / approach).min(BLADE_LENGTH);
        let weight = 1. - smooth((target.distance(plane) - 0.040) / 0.34);
        if weight <= 0. {
            continue;
        }
        let a = rig.arm(&poses[i], 0);
        let v = tip - a.hand;
        let deflect = V::Y;
        let axis = v
            .cross(normal)
            .lerp(deflect, smooth((approach - 0.72) / 0.22))
            .normalize_or(deflect);
        let cosine = v.normalize().dot(normal);
        let goal = (cosine + (margin - distance) / v.length()).clamp(-1., 1.);
        let angle = (cosine.clamp(-1., 1.).acos() - goal.acos()).min(0.22) * weight;
        let turn = Q::from_axis_angle(axis, angle);
        let joints = &mut poses[i].frame.q[7..10];
        joints[2] = a.fore.inverse() * turn * a.wrist;
        crate::anatomy::Limb::arm(rig.arms.upper[0], rig.arms.fore[0]).constrain(joints);
    }
    clearance(poses, rigs, bout);
}

// A broad follow-through sometimes grazes the edge of the wielder's
// shield while the blade returns to guard. A small wrist deflection can
// clear the plate without changing the planted torso or the arm's reach.
fn own_shield_clearance(rig: &Body<'_>, pose: &mut Pose, sign: f64) {
    let panel = shield::panel(rig, pose);
    let depth = |pose: &Pose| {
        let sword = fitted_sword(rig, pose);
        panel.blade_depth_with_margin(
            sword.hilt - sword.edge * 0.174,
            sword.hilt + sword.edge * BLADE_LENGTH,
            0.006,
        )
    };
    if depth(pose) <= 0.0005 {
        return;
    }
    let arm = rig.arm(pose, 0);
    let sword = fitted_sword(rig, pose);
    let lever = sword.hilt + sword.edge * BLADE_LENGTH - arm.hand;
    let limb = crate::anatomy::Limb::arm(rig.arms.upper[0], rig.arms.fore[0]);
    let axes = [V::Z * sign, V::Y, -V::X * sign, -V::Y, -V::Z * sign]
        .map(|direction| lever.cross(direction).normalize_or(V::Y));
    for angle in [0.025, 0.050, 0.075, 0.10, 0.14, 0.18] {
        for axis in axes {
            let mut candidate = *pose;
            candidate.frame.q[9] = arm.fore.inverse() * Q::from_axis_angle(axis, angle) * arm.wrist;
            limb.constrain(&mut candidate.frame.q[7..10]);
            if depth(&candidate) > 0.0005 {
                continue;
            }
            let blade = fitted_sword(rig, &candidate);
            let safe = cores(rig, &candidate).into_iter().all(|(center, radius)| {
                let delta = center - blade.hilt;
                (delta - blade.edge * delta.dot(blade.edge).clamp(0., BLADE_LENGTH)).length()
                    >= radius - 0.025
            });
            if safe {
                pose.frame.q[7..10].copy_from_slice(&candidate.frame.q[7..10]);
                return;
            }
        }
    }
}

/// Resolve the residual contacts after all joint constraints, including
/// between adjacent rendered samples. The limb angles are already feasible;
/// move the pair only as much as required by their physical equipment.
pub(super) fn clearance(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout) {
    for i in 0..2 {
        let sign = f64::from(bout.facing(i));
        shield::own_clearance(&rigs[i], &mut poses[i], sign);
        own_shield_clearance(&rigs[i], &mut poses[i], sign);
    }
    // Predict the contact envelope once. A second prediction would
    // accumulate retreat while the already-cleared blade is still near
    // the other limb; only a true residual intersection needs another pass.
    for pass in 0..2 {
        shield::clearance(poses, rigs, bout);
        let residual = (0..2)
            .map(|i| {
                weapon_retreat(
                    fitted_sword(&rigs[i], &poses[i]),
                    &rigs[1 - i],
                    &poses[1 - i],
                    f64::from(bout.facing(i)),
                    0.003,
                    if pass == 0 { 0.12 } else { 0. },
                    pass == 0,
                )
            })
            .fold(0., f64::max);
        if residual <= 0. {
            break;
        }
        shield::shift_apart(poses, V::Z * f64::from(bout.facing(0)), residual);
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
        let bounced = deflected(bout, i);
        let guard = defended(bout, i);
        let cover = if guard {
            smooth((f64::from(bout.players[1 - i].age) + alpha + 1.4) / 2.)
        } else {
            0.
        };
        let target = target_point(opponent, &poses[1 - i], false, p.action, sign).lerp(
            target_point(opponent, &poses[1 - i], guard, p.action, sign),
            cover,
        );
        let limit = front_limit(opponent, &poses[1 - i], false, sign) * (1. - cover)
            + front_limit(opponent, &poses[1 - i], guard, sign) * cover;
        // A miss still follows a real swing capped by arm and blade length.
        // Do not follow a target who stepped out past the weapon.
        let socket = rig.arm(&poses[i], 0).socket;
        let reach =
            (rig.arms.upper[0].length() + rig.arms.fore[0].length() + BLADE_LENGTH - 0.04).max(1.);
        let target = socket
            + (target - socket).normalize_or(V::Z * sign) * target.distance(socket).min(reach);
        // A shorter fighter strikes lower on the same chest or panel.
        // Keep the lead wrist below its loaded bend at either stature.
        let target = target - V::Y * (opponent.rest.y - rig.rest.y).max(0.);
        let previous = entry[i].map(|pose| fitted_sword(rig, &pose));
        let mut sword = authored_path(socket, bout, i, target, age, (bounced, cover), previous);
        for _ in 0..2 {
            avoid_self(&mut sword, rig, &poses[i], sign);
            // The support arm may still be crossing the chest on the
            // return from guard. Carry the sword to the outside of its
            // own shield instead of drawing it through the panel.
            let own = shield::panel(rig, &poses[i]);
            let outside = -V::X * sign;
            let separation = shield::retreat(
                |d| {
                    own.blade_depth_with_margin(
                        sword.hilt - sword.edge * 0.174 + outside * d,
                        sword.hilt + sword.edge * BLADE_LENGTH + outside * d,
                        0.012,
                    ) > 0.0005
                },
                0.23,
            );
            sword.hilt += outside * separation;
            wall(&mut sword, limit, sign);
            sword.hilt -= V::Z
                * (sign * weapon_retreat(sword, opponent, &poses[1 - i], sign, 0.010, 0., true));
            let fist = sword.fist;
            fit_sword(rig, &mut poses[i], sword, sign);
            // Recheck the physical point after the finite arm's IK limit.
            sword = fitted_sword(rig, &poses[i]);
            sword.fist = fist;
        }
    }
}

/// During a fall carry the gripped sword outward, aligned above the mat,
/// instead of letting the unarmed death clip sweep it through the torso.
pub(super) fn resting(rig: &Body<'_>, pose: &mut Pose, weight: f64) {
    if weight <= 0. {
        return;
    }
    let arm = rig.arm(pose, 0);
    let torso = rig.torso(pose).1;
    let side = torso * -V::X;
    let down = torso * -V::Y;
    let out = side.with_y(0.).normalize_or(-V::X);
    let along = (torso * V::Y).with_y(0.).normalize_or(V::Z);
    let edge = (out * 0.92 + along * 0.25 + V::Y * 0.08).normalize();
    let old = fitted_sword(rig, pose);
    let fist = (old.fist - edge * old.fist.dot(edge)).normalize_or(V::Y);
    let (bind_grip, bind_edge, bind_hilt) = blade(rig);
    let orientation = align(bind_edge, bind_grip, edge, fist);
    let target = arm.socket + side * 0.37 + down * 0.10;
    let hilt = target.with_y(target.y.max(0.17));
    let upper = rig.arms.upper[0];
    let fore = rig.arms.fore[0];
    let reach = hilt - orientation * bind_hilt - arm.socket;
    let (above, below) = bend(upper.length(), fore.length(), reach, side * 0.65 + down);
    let limb = crate::anatomy::Limb::arm(upper, fore);
    let mut goal = limb.grip(arm.parent, above, below, reach, orientation, 36.);
    limb.constrain(&mut goal);
    let old_q = [pose.frame.q[7], pose.frame.q[8], pose.frame.q[9]];
    let q = limb.between(&old_q, &goal, weight);
    pose.frame.q[7..10].copy_from_slice(&q);
}
