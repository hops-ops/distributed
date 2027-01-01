//! Resolve contacts along the entire limb. Two clear elbows and two clear
//! wrists alone say nothing about the forearms crossing between them.
use super::{Action, Body, Bout, Pose, Q, V};
use crate::anatomy::Limb;

#[derive(Clone, Copy)]
pub(super) struct Capsule {
    pub(super) a: V,
    pub(super) b: V,
    pub(super) radius: f64,
}

impl Capsule {
    pub(super) fn point(self, t: f64) -> V {
        self.a.lerp(self.b, t)
    }

    pub(super) fn closest(self, point: V) -> V {
        let direction = self.b - self.a;
        self.point(((point - self.a).dot(direction) / direction.length_squared()).clamp(0., 1.))
    }

    /// Closest points on two finite segments, including parallel shafts.
    pub(super) fn nearest(self, other: Self) -> (f64, f64) {
        let (a, b, d) = (self.b - self.a, other.b - other.a, self.a - other.a);
        let (aa, bb, ab) = (a.length_squared(), b.length_squared(), a.dot(b));
        let (ad, bd) = (a.dot(d), b.dot(d));
        let t = ((ab * bd - bb * ad) / (aa * bb - ab * ab).max(1e-14)).clamp(0., 1.);
        let u = ((bd + t * ab) / bb).clamp(0., 1.);
        (((u * ab - ad) / aa).clamp(0., 1.), u)
    }
}

const TRUNK: usize = 4;
const TORSO: usize = 0;
const HEAD: usize = 2;

fn trunk(body: &Body<'_>, pose: &Pose) -> Chain {
    let (chest, turn) = body.torso(pose);
    let root = body.rest + pose.frame.hips;
    let end = chest + turn * body.neck * 0.86;
    let head = body.head_point(pose);
    let up = turn * pose.frame.q[4] * pose.frame.q[5] * V::Y;
    Chain {
        root,
        joint: chest,
        end,
        radii: [0.105, 0.102, 0.086],
        mobility: 0.,
        tip: [head - end, head + up * 0.08 - end],
    }
}

/// Shift along the contact normal when the receiver is airborne.
/// Restrict the correction to the mat while both fighters support
/// their weight. Ease between these cases as the last foot lifts.
pub(super) struct Separation {
    offset: V,
    lift: f64,
    share: f64,
}

impl Separation {
    pub(super) fn new(poses: &[Pose; 2]) -> Self {
        let [a, b] = poses
            .each_ref()
            .map(|p| super::smooth((p.soles[0].y.min(p.soles[1].y) - 0.02) / 0.085));
        Self {
            offset: V::ZERO,
            lift: a.max(b),
            share: 0.5 + 0.5 * (a - b),
        }
    }

    pub(super) fn push(&mut self, delta: V, radius: f64) {
        let d = delta + self.offset;
        if d.length_squared() >= radius * radius {
            return;
        }
        let flat = d.with_y(0.);
        let width = (radius * radius - d.y * d.y).max(0.).sqrt();
        let lateral = flat.normalize_or(V::X) * (width - flat.length());
        let free = d.normalize_or(V::Y) * (radius - d.length());
        self.offset += lateral.lerp(free, self.lift);
    }

    pub(super) fn apply(self, poses: &mut [Pose; 2], limit: f64, weight: f64) {
        let shift = self.offset.clamp_length_max(limit) * weight;
        poses[0].frame.hips += shift * self.share;
        poses[1].frame.hips -= shift * (1. - self.share);
    }
}

/// A shoulder or a hip socket cannot move by turning its limb. Send
/// those contacts, the ribs and both skulls to the pelvis pass.
pub(super) fn trunk_spacing(poses: &[Pose; 2], rigs: &[Body<'_>; 2], mut push: impl FnMut(V, f64)) {
    let spine = [0, 1].map(|i| trunk(&rigs[i], &poses[i]));
    for a in 0..3 {
        let l = spine[0].bone(a);
        for b in 0..3 {
            let r = spine[1].bone(b);
            let (s, t) = l.nearest(r);
            push(l.point(s) - r.point(t), l.radius + r.radius);
        }
    }
    for side in 0..2 {
        let shoulders = [0, 1].map(|i| rigs[i].arm(&poses[i], side).socket);
        let hips = [0, 1].map(|i| spine[i].root + poses[i].frame.q[0] * rigs[i].legs[side].socket);
        for k in 0..3 {
            let [l, r] = spine.map(|trunk| trunk.bone(k));
            for ([a, b], radius) in [
                (shoulders, if k == HEAD { 0.053 } else { 0.041 }),
                (hips, 0.058),
            ] {
                push(a - r.closest(a), r.radius + radius);
                push(l.closest(b) - b, l.radius + radius);
            }
        }
    }
}

// Four chains and the trunk. Work in world coordinates until the contact
// pass ends. Only rotations are written back, never joint translations.
#[derive(Clone, Copy)]
struct Chain {
    root: V,
    joint: V,
    end: V,
    // Palm/shoe offsets are relative to the wrist/ankle. A world-space
    // grip or sole orientation is maintained while the arm/leg flexes.
    tip: [V; 2],
    radii: [f64; 3],
    mobility: f64,
}

impl Chain {
    fn bone(self, section: usize) -> Capsule {
        let (a, b) = match section {
            0 => (self.root, self.joint),
            1 => (self.joint, self.end),
            _ => (self.end + self.tip[0], self.end + self.tip[1]),
        };
        Capsule {
            a,
            b,
            radius: self.radii[section],
        }
    }

    fn gradient(self, part: usize, at: V, n: V) -> [V; 2] {
        let at = if part == 2 { self.end } else { at };
        [
            (at - self.root).cross(n),
            if part == 0 {
                V::ZERO
            } else {
                (at - self.joint).cross(n)
            },
        ]
    }

    fn rotate(&mut self, gradient: [V; 2], amount: f64) {
        if amount == 0. {
            return;
        }
        let [q, r] = gradient.map(|v| Q::from_scaled_axis((v * amount).clamp_length_max(0.18)));
        let lower = q * r * (self.end - self.joint);
        self.joint = self.root + q * (self.joint - self.root);
        self.end = self.joint + lower;
    }
}

fn chains(body: &Body<'_>, pose: &Pose) -> [Chain; 5] {
    let q = pose.frame.q;
    let hips = body.rest + pose.frame.hips;
    let scale = body.scale();
    std::array::from_fn(|i| {
        let (root, joint, end, tip, radii, mobility) = if i < 2 {
            let a = body.arm(pose, i);
            (
                a.socket,
                a.elbow,
                a.hand,
                [V::ZERO, a.wrist * a.grip],
                [0.044, 0.037, 0.029],
                1.,
            )
        } else if i < 4 {
            let side = i - 2;
            let k = 14 + 4 * side;
            let leg = body.legs[side];
            let root = hips + q[0] * leg.socket;
            let thigh = q[0] * q[k];
            let joint = root + thigh * leg.thigh;
            let end = joint + thigh * q[k + 1] * leg.shin;
            let shoe = thigh * q[k + 1] * q[k + 2];
            let low = -V::Y * (leg.rest_ankle(body.rest).y - 0.037);
            let tip = [
                shoe * (low - V::Z * 0.029),
                shoe * (low + V::Z * leg.toe.length() * 1.1),
            ];
            (root, joint, end, tip, [0.062, 0.044, 0.040], 0.12)
        } else {
            return trunk(body, pose);
        };
        Chain {
            root,
            joint,
            end,
            tip,
            radii: radii.map(|r| r * scale),
            mobility,
        }
    })
}

fn inner_sizes(i: usize) -> [f64; 3] {
    match i {
        0 | 1 => [0.036, 0.030, 0.025],
        2 | 3 => [0.054, 0.036, 0.035],
        _ => [0.098, 0.092, 0.080],
    }
}

/// A shirt can compress against the back during a shoulder throw. The
/// incoming head still needs to pass around the carrier's upper spine.
/// Test the proposed translation before fitting feet and hand contacts.
pub(super) fn carry_clearance(poses: &[Pose; 2], rigs: &[Body<'_>; 2], lead: usize, shift: V) -> V {
    let other = 1 - lead;
    let spine = trunk(&rigs[lead], &poses[lead]).bone(1);
    let mut head = trunk(&rigs[other], &poses[other]).bone(HEAD);
    head.a += shift;
    head.b += shift;
    let (s, t) = spine.nearest(head);
    let d = head.point(t) - spine.point(s);
    let radii = inner_sizes(TRUNK);
    d.normalize_or(V::Y) * (radii[1] + radii[HEAD] - d.length()).max(0.)
}

/// Use the solved centre lines with smaller absolute inner volumes for
/// equipment clearance and measurement. This excludes mobility, action age
/// and history. The residual pass uses the same geometry as the equipment.
pub(super) fn inner(body: &Body<'_>, pose: &Pose) -> [[Capsule; 3]; 5] {
    let parts = chains(body, pose);
    std::array::from_fn(|i| {
        let sizes = inner_sizes(i);
        std::array::from_fn(|s| Capsule {
            radius: sizes[s],
            ..parts[i].bone(s)
        })
    })
}

fn restore(chain: Chain, orig: Chain, pose: &mut Pose, body: &Body<'_>, i: usize) {
    if chain.joint == orig.joint && chain.end == orig.end {
        return;
    }
    let (k, parent, limb) = if i < 2 {
        (
            7 + i * 4,
            body.arm(pose, i).parent,
            Limb::arm(body.arms.upper[i], body.arms.fore[i]),
        )
    } else {
        (
            14 + (i - 2) * 4,
            pose.frame.q[0],
            Limb::leg(body.legs[i - 2]),
        )
    };
    let q = &mut pose.frame.q;
    let a = parent * q[k];
    let b = a * q[k + 1];
    let top = Q::from_rotation_arc(
        (orig.joint - orig.root).normalize(),
        (chain.joint - chain.root).normalize(),
    ) * a;
    let low = Q::from_rotation_arc(
        (orig.end - orig.joint).normalize(),
        (chain.end - chain.joint).normalize(),
    ) * b;
    let tip = b * q[k + 2];
    q[k] = parent.inverse() * top;
    q[k + 1] = top.inverse() * low;
    q[k + 2] = low.inverse() * tip;
    limb.constrain(&mut q[k..]);
}

type Hull = [Chain; 5];

/// The two independent clips can each use most of the distance to the
/// opponent. Reserve space for both guards before fitting their hands,
/// then recheck after the striking shoulder has driven forward. A solo
/// shot dives below the defender and can safely close much farther.
pub(super) fn approach(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout) {
    if bout.exchange.is_some() || bout.players.iter().any(|p| p.action == Action::Rise) {
        return;
    }
    let sign = f64::from(bout.facing(0));
    let [a, b] = [0, 1].map(|i| rigs[i].head_point(&poses[i]).z);
    let active = bout.players.map(|p| {
        p.action.contact().is_some()
            || matches!(p.action, Action::Fold | Action::Hit | Action::Stagger)
    });
    let opposed = active[0] && active[1];
    let either = |action| bout.players.iter().any(|p| p.action == action);
    let space = if either(Action::Fold) {
        0.46
    } else if opposed {
        0.69
    } else if either(Action::Shoot) {
        0.08
    } else if either(Action::Reach) {
        0.45
    } else {
        0.385
    };
    let shift = (space - (b - a) * sign).max(0.) * 0.5 * sign;
    poses[0].frame.hips.z -= shift;
    poses[1].frame.hips.z += shift;
}

fn mobility(current: &mut [Hull; 2], poses: &[Pose; 2], bout: &Bout, alpha: f64) {
    for (i, parts) in current.iter_mut().enumerate() {
        let p = bout.players[i];
        if bout.exchange.is_none() {
            if p.action != Action::Rise {
                parts[2].mobility = 0.;
                parts[3].mobility = 0.;
            } else {
                // Move an unweighted leg first while a toe is planted.
                let weight = super::support::post_weight(bout, i, f64::from(p.age) + alpha);
                for (part, sole) in parts[2..4].iter_mut().zip(poses[i].soles) {
                    part.mobility *= 1. - 0.93 * weight * super::smooth((0.045 - sole.y) / 0.035);
                }
            }
            let hitting = match p.action {
                Action::Jab | Action::Hook | Action::BodyShot => Some(1),
                Action::Uppercut | Action::Cross => Some(0),
                _ => None,
            };
            if let Some(side) = hitting {
                let remaining =
                    (f64::from(p.age) + alpha - f64::from(p.action.contact().unwrap())).abs();
                // A landed strike resists being pushed off target, but
                // even that arm must yield if another limb crosses it.
                let miss = super::contact::misses(bout, i);
                parts[side].mobility = if miss {
                    1.
                } else {
                    super::smooth((remaining - 0.5) / 4.5).max(0.10)
                };
            }
        } else {
            for (side, part) in parts[..2].iter_mut().enumerate() {
                part.mobility = 1. - 0.96 * poses[i].hands[side].wrap;
            }
        }
    }
    if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Whip) {
        let free = 1. - super::whip::grip_weight(f64::from(pair.age) + alpha);
        current[pair.lead][1].mobility *= free.max(0.15);
        current[1 - pair.lead][0].mobility *= free.max(0.05);
    }
    if let Some(pair) = bout
        .exchange
        .filter(|p| matches!(p.action, Action::Shoulder | Action::Hip))
    {
        // Preserve the two limbs that define the sleeve target. Move
        // a free arm out of the way before moving an established grip.
        let t = f64::from(pair.age) + alpha;
        let free = 1.
            - super::smooth((t - 4.) / 6.)
                * super::smooth((f64::from(pair.action.impact().unwrap()) - t - 2.) / 10.);
        current[pair.lead][1].mobility *= free.max(0.15);
        let release = 0.25 * (1. - super::smooth((t - 12.) / 4.)) + super::smooth((t - 19.) / 4.);
        current[1 - pair.lead][0].mobility *= free.max(release).max(0.015);

        if pair.action == Action::Hip {
            current[pair.lead][0].mobility *= free;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Standing,
    Exchange,
    Substep,
}

// The nearest points can slide along two forearms during one step.
// Use the midway segments to pick the two material points, then check
// their relative motion. A tangent to the exclusion sphere lets them
// slide past one another on their original sides instead of bouncing.
fn sliding_contact(old: [Capsule; 2], next: [Capsule; 2], radius: f64) -> Option<(V, V, V)> {
    let [p, q] = old;
    let [l, r] = next;
    let midpoint = |a: Capsule, b: Capsule| Capsule {
        a: (a.a + b.a) * 0.5,
        b: (a.b + b.b) * 0.5,
        ..a
    };
    let (u, v) = midpoint(p, l).nearest(midpoint(q, r));
    let start = p.point(u) - q.point(v);
    let (x, y) = (l.point(u), r.point(v));
    let goal = x - y;
    let motion = goal - start;
    let time = -start.dot(motion) / motion.length_squared().max(1e-12);
    // Let the endpoint solver handle resting contacts and small grazes.
    if time <= 0.
        || time >= 1.
        || (start + time * motion).length_squared() >= (radius - 0.002).powi(2)
    {
        return None;
    }
    let n = start.normalize_or(V::X);
    let side = (goal - n * goal.dot(n)).normalize_or_zero();
    let cosine = radius / start.length().max(radius);
    let normal = (n * cosine + side * (1. - cosine * cosine).sqrt()).normalize_or(n);
    Some((x, y, normal))
}

// Return the linearized update about the root and hinge of each limb.
// The gradient is the moment arm cross the separation normal. Projecting
// in angle space lets a contact slide without stretching a bone.
fn project(
    left: &mut Chain,
    right: &mut Chain,
    previous: [Chain; 2],
    parts: [usize; 2],
    across_hips: bool,
    swept_contact: bool,
    pass: Pass,
) -> bool {
    let [s, t] = parts;
    let l = left.bone(s);
    let r = right.bone(t);
    let (u, v) = l.nearest(r);
    let (x, y) = (l.point(u), r.point(v));
    let d = x - y;
    let radius = l.radius + r.radius;
    if d.length_squared() >= 0.28 * 0.28 {
        return false;
    }
    let before = [previous[0].bone(s), previous[1].bone(t)];
    let old = before[0].point(u) - before[1].point(v);
    // Check for a full crossing between solve samples. Both endpoints
    // can be clear despite one forearm having gone through the other.
    let travel = d - old;
    let t_near = (-old.dot(travel) / travel.length_squared().max(1e-12)).clamp(0., 1.);
    let swept = (swept_contact || d.length_squared() < radius * radius)
        && old.dot(d) < 0.
        && old.length_squared() < 0.04
        && (old + travel * t_near).length_squared() < radius * radius;
    let sliding = if pass == Pass::Substep && !across_hips && d.length_squared() < 0.22 * 0.22 {
        sliding_contact(before, [l, r], radius)
    } else {
        None
    };
    let (x, y, normal) = if let Some(contact) = sliding {
        contact
    } else {
        if !swept && d.length_squared() >= radius * radius {
            return false;
        }
        let normal = if across_hips {
            (left.root - right.root).normalize_or(V::X)
        } else if swept {
            old.normalize_or(V::X)
        } else {
            d.normalize_or(V::X)
        };
        (x, y, normal)
    };
    let d = x - y;
    let ga = left.gradient(s, x, normal);
    let gb = right.gradient(t, y, normal);
    let norm = |g: [V; 2]| g[0].length_squared() + g[1].length_squared();
    let m = left.mobility;
    let n = right.mobility;
    let push = (radius - d.dot(normal)) / (0.002 + norm(ga) * m + norm(gb) * n);
    left.rotate(ga, m * push);
    right.rotate(gb, -n * push);
    true
}

fn adjacent(a: usize, b: usize, s: usize, t: usize) -> bool {
    // Upper arms/thighs share their origin with the trunk.
    b == TRUNK && t != HEAD && (s == 0 || (a >= 2 && t == TORSO && s == 1))
}

fn pair(current: &mut [Hull; 2], previous: &[Hull; 2], i: usize, j: usize, pass: Pass) -> bool {
    let mut dirty = false;
    for a in 0..=TRUNK {
        for b in if i == j { a + 1 } else { 0 }..=TRUNK {
            let mut left = current[i][a];
            let mut right = current[j][b];
            if left.mobility + right.mobility == 0. {
                continue;
            }
            for s in 0..3 {
                for t in 0..3 {
                    if i == j && adjacent(a, b, s, t) {
                        continue;
                    }
                    let hips = i == j && a == 2 && b == 3 && s == 0;
                    let check_path = (pass != Pass::Standing
                        || left.mobility.min(right.mobility) > 0.8)
                        && (a < 2 || b < 2);
                    dirty |= project(
                        &mut left,
                        &mut right,
                        [previous[i][a], previous[j][b]],
                        [s, t],
                        hips,
                        check_path,
                        pass,
                    );
                }
            }
            current[i][a] = left;
            current[j][b] = right;
        }
    }
    dirty
}

pub(super) fn resolve(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    bout: &Bout,
    prior: Option<&[Pose; 2]>,
    alpha: f64,
) {
    let mut current = [0, 1].map(|i| chains(&rigs[i], &poses[i]));
    mobility(&mut current, poses, bout, alpha);
    let initial = current;
    let previous = prior
        .map(|pair| [0, 1].map(|i| chains(&rigs[i], &pair[i])))
        .unwrap_or(initial);
    let lead = bout.exchange.map_or_else(
        || {
            bout.players
                .iter()
                .position(|p| p.action.contact().is_some())
                .unwrap_or(0)
        },
        |p| p.lead,
    );
    let pass = if bout.exchange.is_some() {
        Pass::Exchange
    } else {
        Pass::Standing
    };
    for _ in 0..6 {
        let mut dirty = false;
        for (a, b) in [(lead, lead), (lead, 1 - lead), (1 - lead, 1 - lead)] {
            dirty |= pair(&mut current, &previous, a, b, pass);
        }
        if !dirty {
            break;
        }
    }
    for i in 0..2 {
        for k in 0..4 {
            restore(current[i][k], initial[i][k], &mut poses[i], &rigs[i], k);
        }
    }
}

/// Limit a final projection in local swing/roll space on each chain so
/// a moving hand cannot snap to the other side of an opponent.
pub(super) fn finish(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    bout: &Bout,
    alpha: f64,
    weight: f64,
) {
    let start = *poses;
    super::contact::clearance(poses, rigs, bout);
    super::contact::sleeve(poses, rigs, bout, alpha);
    resolve(poses, rigs, bout, None, alpha);
    for (i, p) in poses.iter_mut().enumerate() {
        let r = &rigs[i];
        for side in 0..2 {
            let arm = Limb::arm(r.arms.upper[side], r.arms.fore[side]);
            let leg = Limb::leg(r.legs[side]);
            for (k, limb) in [(7 + 4 * side, arm), (14 + 4 * side, leg)] {
                let a = &start[i].frame.q[k..k + 3];
                let b = &mut p.frame.q[k..k + 3];
                if a == b {
                    continue;
                }
                let change = a
                    .iter()
                    .zip(b.iter())
                    .map(|(a, b)| a.angle_between(*b))
                    .fold(0., f64::max);
                let limit = 0.135;
                let fraction = weight * (limit / change.max(limit));
                if fraction < 1. {
                    let turn = limb.between(a, b, fraction);
                    b.copy_from_slice(&turn);
                }
            }
        }
        r.floor(p);
    }
    if bout.exchange.is_some()
        || bout
            .players
            .iter()
            .any(|p| matches!(p.action, Action::Shoot | Action::Rise))
    {
        // The moving roots of two chains have no lever arm. At a close
        // carry, finish the shared root correction as a pair.
        let mut shift = Separation::new(poses);
        trunk_spacing(poses, rigs, |d, r| shift.push(d, r));
        for i in 0..2 {
            for s in 0..2 {
                let shoulder = rigs[i].arm(&poses[i], s).socket;
                for other in 0..2 {
                    let arm = rigs[1 - i].arm(&poses[1 - i], other);
                    for bone in [
                        Capsule {
                            a: arm.elbow,
                            b: arm.hand,
                            radius: 0.030,
                        },
                        Capsule {
                            a: arm.hand,
                            b: arm.hand + arm.wrist * arm.grip,
                            radius: 0.026,
                        },
                    ] {
                        let d = shoulder - bone.closest(shoulder);
                        shift.push(if i == 0 { d } else { -d }, bone.radius + 0.036);
                    }
                }
            }
        }
        shift.apply(poses, 0.035, weight);
        rigs[0].floor(&mut poses[0]);
        rigs[1].floor(&mut poses[1]);
        if bout
            .exchange
            .is_some_and(|pair| pair.action == Action::Whip)
        {
            for (rig, pose) in rigs.iter().zip(poses) {
                super::whip::ground(rig, pose);
            }
        }
    }
}

/// A fast swing can reach the other side of an arm while pose fitting
/// and the speed limit disagree. Alternate the two projections, using
/// the previous substep as the known side of the contact.
/// Restoring the hinges never changes lengths or scales a bone.
pub(super) fn residual(poses: &mut [Pose; 2], last: &[Pose; 2], rigs: &[Body<'_>; 2]) -> bool {
    let previous = [0, 1].map(|i| chains(&rigs[i], &last[i]));
    let mut current = [0, 1].map(|i| chains(&rigs[i], &poses[i]));
    for actor in &mut current {
        for (i, part) in actor.iter_mut().enumerate() {
            part.radii = inner_sizes(i);
        }
    }
    let initial = current;
    let mut moved = false;
    for _ in 0..3 {
        let mut dirty = false;
        for (i, j) in [(0, 0), (1, 1), (0, 1)] {
            dirty |= pair(&mut current, &previous, i, j, Pass::Substep);
        }
        if !dirty {
            break;
        }
        moved = true;
    }
    if !moved {
        return false;
    }
    for i in 0..2 {
        for k in 0..4 {
            restore(current[i][k], initial[i][k], &mut poses[i], &rigs[i], k);
        }
        rigs[i].floor(&mut poses[i]);
    }
    true
}
