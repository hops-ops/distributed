//! Small, bounded corrections in the shared mat frame. Contact follows an
//! admitted action and never changes the outcome in the simulation.
use super::{Action, Body, Bout, Exchange, Pose, Q, V};
use crate::locomotion::{bend, smooth};

pub(super) struct Stance {
    pub(super) base: Q,
    pub(super) ankles: [V; 2],
    pub(super) shoes: [Q; 2],
}

pub(super) struct Arm {
    pub(super) socket: V,
    pub(super) parent: Q,
    pub(super) arm: Q,
    pub(super) fore: Q,
    pub(super) wrist: Q,
    pub(super) elbow: V,
    pub(super) hand: V,
    pub(super) grip: V,
}

impl Body<'_> {
    pub(super) fn torso(&self, pose: &Pose) -> (V, Q) {
        let mut origin = self.rest + pose.frame.hips;
        let mut q = pose.frame.q[0];
        for (i, bone) in self.arms.chain[0][..3].iter().enumerate() {
            origin += q * *bone;
            q *= pose.frame.q[i + 1];
        }
        (origin, q)
    }

    pub(super) fn ribs(&self, pose: &Pose, sign: f64) -> V {
        self.torso(pose).0 + V::new(0.09 * sign, -0.048, -0.086 * sign)
    }

    pub(crate) fn head_point(&self, pose: &Pose) -> V {
        let (chest, q) = self.torso(pose);
        chest + q * self.neck + q * pose.frame.q[4] * self.head
    }

    pub(super) fn arm(&self, pose: &Pose, side: usize) -> Arm {
        let (chest, turn) = self.torso(pose);
        let base = 6 + 4 * side;
        let q = &pose.frame.q;
        let parent = turn * q[base];
        let socket = chest + turn * self.arms.chain[side][3] + parent * self.arms.chain[side][4];
        let arm = parent * q[base + 1];
        let fore = arm * q[base + 2];
        let wrist = fore * q[base + 3];
        let elbow = socket + arm * self.arms.upper[side];
        let hand = elbow + fore * self.arms.fore[side];
        let mut grip = self.arms.knuckle;
        if side == 1 {
            grip.x = -grip.x;
        }
        Arm {
            socket,
            parent,
            arm,
            fore,
            wrist,
            elbow,
            hand,
            grip,
        }
    }

    /// For a committed strike, protract the clavicle and lean before moving
    /// the pelvis. The feet are fitted to the original anchors afterwards.
    pub(super) fn drive(&self, pose: &mut Pose, side: usize, delta: V) {
        let arm = self.arm(pose, side);
        let k = 6 + 4 * side;
        let bone = self.arms.chain[side][4];
        let protract = bone.cross(arm.parent.inverse() * delta) / bone.length_squared();
        pose.frame.q[k] *= Q::from_scaled_axis((protract * 0.33).clamp_length_max(0.23));
        let lean = V::Y.cross(delta.with_y(0.)) * 0.86;
        let mut base = pose.frame.q[0];
        for q in &mut pose.frame.q[1..4] {
            *q = Q::from_scaled_axis(base.inverse() * lean / 3.) * *q;
            base *= *q;
        }
        let progress = self.arm(pose, side).socket - arm.socket;
        pose.frame.hips += (delta - progress).with_y(0.).clamp_length_max(0.095);
    }

    // In a boxing stance the toes of the rear shoe turn out and the lead
    // foot points at the partner. Keep the anchors independent of root drift.
    pub(super) fn stance(&self, x: f64, facing: f64, steps: [V; 2], push_off: f64) -> Stance {
        let turn = if facing < 0. {
            std::f64::consts::PI
        } else {
            0.
        };
        let scale = self.scale();
        let anchor = |i: usize, v: V| {
            Q::from_rotation_y(turn) * v * scale
                + V::new(0., self.legs[i].rest_ankle(self.rest).y, x)
        };
        let targets = [
            anchor(0, V::new(-0.13, 0., -0.28)),
            anchor(1, V::new(0.14, 0., 0.215)),
        ];
        let base = Q::from_rotation_y(turn);
        let mut shoes = [
            Q::from_rotation_y(turn - 0.96),
            Q::from_rotation_y(turn - 0.1),
        ];
        let mut goals = [targets[0] + steps[0], targets[1] + steps[1]];
        if push_off > 0. {
            let flat = shoes[0];
            let toe =
                flat * Q::from_rotation_y(0.29 * push_off) * Q::from_rotation_x(0.23 * push_off);
            // Pivot around one ball-of-foot point. Switching to whichever
            // corner is lowest mid-turn creates a sideways shoe jump.
            let reference = Q::from_rotation_x(0.1);
            let mark = reference.inverse() * self.sole(0, V::ZERO, reference);
            let height = -self.sole(0, V::ZERO, toe).y - self.legs[0].rest_ankle(self.rest).y;
            goals[0] += (flat * mark - toe * mark).with_y(height);
            shoes[0] = toe;
        }
        Stance {
            base,
            shoes,
            ankles: goals,
        }
    }

    // Lower the pelvis just enough to leave both knees slightly bent.
    // Otherwise breathing straightens the shorter leg and drags its shoe.
    pub(super) fn settle(&self, pose: &mut Pose, stance: &Stance, weight: f64) {
        let hips = self.rest + pose.frame.hips;
        let mut drop: f64 = 0.;
        for (leg, ankle) in self.legs.iter().zip(stance.ankles) {
            let delta = hips + pose.frame.q[0] * leg.socket - ankle;
            let run = delta.with_y(0.).length_squared();
            let length = leg.length() - 0.015;
            let height = (length * length - run).max(0.).sqrt();
            drop = drop.max(delta.y - height);
        }
        pose.frame.hips.y -= weight * drop.min(0.12);
    }

    pub(super) fn plant(&self, pose: &mut Pose, stance: &Stance, strength: f64) {
        if strength <= 0. {
            return;
        }
        let Stance {
            base,
            ankles: goals,
            shoes,
        } = *stance;
        let hips = self.rest + pose.frame.hips;
        let q = &mut pose.frame.q;
        for (i, leg) in self.legs.iter().enumerate() {
            let k = 14 + i * 4;
            let thigh = q[0] * q[k];
            let shin = thigh * q[k + 1];
            let socket = hips + q[0] * leg.socket;
            let goal = goals[i];
            let toe = shoes[i];
            let ankle = leg.limit_reach(goal, hips, q[0]);
            let pole = base * V::new(if i == 0 { -0.85 } else { 0.16 }, 0., 1.);
            let (a, b) = bend(leg.thigh.length(), leg.shin.length(), ankle - socket, pole);
            let hip = Q::from_rotation_arc(thigh * leg.thigh.normalize(), a) * thigh;
            let knee = Q::from_rotation_arc(shin * leg.shin.normalize(), b) * shin;
            q[k] = q[k].slerp(q[0].inverse() * hip, strength);
            q[k + 1] = q[k + 1].slerp(hip.inverse() * knee, strength);
            q[k + 2] = q[k + 2].slerp(knee.inverse() * toe, strength);
            q[k + 3] = q[k + 3].slerp(Q::IDENTITY, strength);
        }
    }

    pub(super) fn floor(&self, pose: &mut Pose) {
        let hips = self.rest + pose.frame.hips;
        let q = &pose.frame.q;
        let mut low = (hips.y - 0.092).min(self.head_point(pose).y - 0.095);
        for (i, leg) in self.legs.iter().enumerate() {
            let k = 14 + 4 * i;
            let thigh = q[0] * q[k];
            let shin = thigh * q[k + 1];
            let foot = shin * q[k + 2];
            let knee = hips + q[0] * leg.socket + thigh * leg.thigh;
            let ankle = knee + shin * leg.shin;
            let pivot = self.sole(i, ankle, foot);
            pose.soles[i] = pivot;
            low = low.min(pivot.y).min(knee.y - 0.066);
        }
        // This projection is repeated after IK and interpolation. It must
        // be idempotent. Stance and pins own planting, airborne roots are
        // free to leave the floor until a real contact.
        let correction = -low.min(0.);
        pose.frame.hips.y += correction;
        for foot in &mut pose.soles {
            foot.y += correction;
        }
    }

    // Roll the bent arm about the shoulder-to-wrist axis as the fighter
    // pushes off. Lifting the root here would unseat the hips and shoes.
    pub(super) fn brace(&self, pose: &mut Pose) {
        const HEIGHT: f64 = 0.052;
        for i in 0..2 {
            let a = self.arm(pose, i);
            if a.elbow.y >= HEIGHT {
                continue;
            }
            let axis = (a.hand - a.socket).normalize_or(V::Y);
            let centre = a.socket + axis * (a.elbow - a.socket).dot(axis);
            let radial = a.elbow - centre;
            // On the elbow circle the vertical offset at angle t is
            // radial.y * cos(t) + tangent.y * sin(t).
            let tangent = axis.cross(radial);
            let span = radial.y.hypot(tangent.y);
            if span < 1e-6 {
                continue;
            }
            let peak = tangent.y.atan2(radial.y);
            let desired = ((HEIGHT - centre.y) / span).clamp(-1., 1.).acos();
            let angle = (peak.abs() - desired).clamp(0., 0.7).copysign(peak);
            let roll = Q::from_axis_angle(axis, angle);
            let k = 7 + 4 * i;
            pose.frame.q[k] = a.parent.inverse() * roll * a.arm;
            // The elbow keeps its bend. Undo the roll at the planted palm.
            pose.frame.q[k + 2] = (roll * a.fore).inverse() * a.wrist;
        }
    }

    pub(super) fn reach(&self, pose: &mut Pose, i: usize, target: V, weight: f64, punch: bool) {
        if weight <= 0. {
            return;
        }
        let a = self.arm(pose, i);
        let (upper, lower) = (self.arms.upper[i], self.arms.fore[i]);
        // For a punch the forearm and the closed fist are one link.
        // Solving for the wrist on the shoulder-to-target ray instead
        // leaves a bent elbow with a kink at the hand.
        let distal = lower.length() + if punch { a.grip.length() } else { 0. };
        let end = if punch {
            target
        } else {
            target - a.wrist * a.grip
        };
        let out = if i == 0 { -1. } else { 1. };
        let side = (pose.frame.q[0] * V::X).with_y(0.).normalize_or(V::X);
        let pole = (a.elbow - a.socket).normalize_or(-V::Y) + side * (0.15 * out) - V::Y * 0.45;
        let (arm, fore) = bend(upper.length(), distal, end - a.socket, pole);
        let grip = if punch {
            Q::from_rotation_arc(a.wrist * a.grip.normalize(), fore) * a.wrist
        } else {
            a.wrist
        };
        let arm = Q::from_rotation_arc(a.arm * upper.normalize(), arm) * a.arm;
        let fore = Q::from_rotation_arc(a.fore * lower.normalize(), fore) * a.fore;
        let q = &mut pose.frame.q;
        let base = 7 + 4 * i;
        for (j, r) in [
            a.parent.inverse() * arm,
            arm.inverse() * fore,
            fore.inverse() * grip,
        ]
        .into_iter()
        .enumerate()
        {
            q[base + j] = q[base + j].slerp(r, weight);
        }
    }
}

// Take the right sleeve with the left hand through the lift. Release it
// before impact, when the landing partner needs an arm free to breakfall.
pub(super) fn hold_throw(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], p: Exchange, t: f64) {
    let Some(impact) = p.action.impact() else {
        return;
    };
    let engage = smooth((t - 5.) / 8.);
    let hold = engage * smooth((f64::from(impact) - 3. - t) / 8.);
    if hold == 0. {
        return;
    }
    let i = p.lead;
    let other = 1 - i;
    let b = rigs[other].arm(&poses[other], 0);
    let sleeve = b.elbow.lerp(b.hand, 0.7);
    // Approach the near surface of the forearm from our elbow.
    let along = (b.hand - b.elbow).normalize_or(V::Z);
    let approach = rigs[i].arm(&poses[i], 1).elbow - sleeve;
    let normal = (approach - along * approach.dot(along)).normalize_or(V::Y);
    rigs[i].grasp(
        &mut poses[i],
        1,
        Surface {
            center: sleeve,
            along,
            outward: normal,
            radius: 0.040 * rigs[other].scale(),
        },
        hold,
    );
    if p.action == Action::Shoulder {
        // Thread the free arm underneath the sleeve before turning in.
        // Folding it across the two gripping hands would force the
        // forearm to change sides through the wrist.
        let arm = rigs[i].arm(&poses[i], 0);
        let grip = arm.hand + arm.wrist * arm.grip;
        let goal = grip.with_y(grip.y.min(sleeve.y - 0.22));
        let duck = smooth((t - 6.) / 6.) * smooth((21. - t) / 4.);
        rigs[i].reach(&mut poses[i], 0, goal, duck, false);
        poses[i].hands[0].wrap *= 1. - duck;
    }
    if p.action == Action::Hip {
        // The shirt grip turns with the belt and releases before the sleeve
        // so the throwing arm can open as the hips pass overhead.
        let f = &poses[other].frame;
        let waist = rigs[other].rest + f.hips + f.q[0] * V::new(0.19, 0.144, -0.046);
        let wrap = engage * smooth((26. - t) / 5.);
        let outward = f.q[0] * V::X;
        let surface = Surface {
            center: waist - outward * 0.19,
            along: f.q[0] * V::Y,
            outward,
            radius: 0.174 * rigs[other].scale(),
        };
        rigs[i].grasp(&mut poses[i], 0, surface, wrap);
    }
}

/// Move a held palm with its sleeve after both forearms have cleared.
/// Only correct the distance normal to the sleeve. The throw animation
/// retains the wrist orientation and the direction of the grip.
pub(super) fn sleeve(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout, alpha: f64) {
    let Some(pair) = bout
        .exchange
        .filter(|p| matches!(p.action, Action::Shoulder | Action::Hip | Action::Whip))
    else {
        return;
    };
    let i = pair.lead;
    let t = f64::from(pair.age) + alpha;
    let strength = if pair.action == Action::Whip {
        super::whip::grip_weight(t)
    } else {
        smooth((t - 5.) / 8.) * smooth((f64::from(pair.action.impact().unwrap()) - 3. - t) / 8.)
    };
    let whip = pair.action == Action::Whip;
    let strength = if whip {
        strength
    } else {
        strength * poses[i].hands[1].wrap
    };
    if strength <= 0. {
        return;
    }
    let other = 1 - i;
    let b = rigs[other].arm(&poses[other], 0);
    let at = b.elbow.lerp(b.hand, if whip { 0.84 } else { 0.7 });
    let a = rigs[i].arm(&poses[i], 1);
    let gap = a.hand + a.wrist * a.grip - at;
    let radius = if whip { 0.032 } else { 0.04 } * rigs[other].scale() + 0.016;
    let desired = at + radius * gap.normalize_or(V::Y);
    let wrist = desired - a.wrist * a.grip;
    let upper = a.elbow - a.socket;
    let fore = a.hand - a.elbow;
    let (x, y) = bend(upper.length(), fore.length(), wrist - a.socket, upper);
    let arm = Q::from_rotation_arc(upper.normalize(), x) * a.arm;
    let lower = Q::from_rotation_arc(fore.normalize(), y) * a.fore;
    let q = &mut poses[i].frame.q[11..14];
    let amount = strength * smooth(((gap.length() - radius).abs() - 0.004) / 0.012);
    q[0] = q[0].slerp(a.parent.inverse() * arm, amount);
    q[1] = q[1].slerp(arm.inverse() * lower, amount);
    q[2] = q[2].slerp(lower.inverse() * a.wrist, amount);
    let rig = rigs[i].arms;
    crate::anatomy::Limb::arm(rig.upper[1], rig.fore[1]).constrain(&mut poses[i].frame.q[11..]);
    if whip {
        let arm = rigs[i].arm(&poses[i], 1);
        let miss = ((arm.hand + arm.wrist * arm.grip).distance(at) - radius).abs();
        let wrap = strength * (1. - smooth((miss - 0.025) / 0.065));
        poses[i].hands[1].wrap = poses[i].hands[1].wrap.max(wrap);
    }
}

// Match the simulation's range and evasion window when choosing a
// visual target. Only the simulation can assign a hit or apply damage.
pub(super) fn misses(bout: &Bout, i: usize) -> bool {
    let p = bout.players[i];
    let target = bout.players[1 - i];
    bout.gap() > p.action.reach() || target.action == Action::Slip && target.age < 7
}

pub(super) fn meet(
    poses: &mut [Pose; 2],
    rigs: &[Body<'_>; 2],
    bout: &Bout,
    alpha: f64,
    stances: &[Stance; 2],
) {
    separate(poses, rigs);
    if let Some(p) = bout.exchange {
        if p.action == Action::Whip {
            whip_grip(poses, rigs, p, f64::from(p.age) + alpha);
            return;
        }
        grapple(poses, rigs, p, f64::from(p.age) + alpha);
        if p.action == Action::Ground {
            let bottom = 1 - p.lead;
            let t = f64::from(p.age) + alpha;
            let distance = t - f64::from(p.action.impact().unwrap_or_default());
            let weight = 1. - smooth(distance.abs() / 6.);
            let head = rigs[bottom].head_point(&poses[bottom]);
            let covered = if distance < 0. {
                bout.players[bottom].guarding()
            } else {
                bout.feedback.kind == game_sim::mobpit::sparring::ResultKind::Blocked
            };
            // A raised guard intercepts the glove in front of the face.
            // The outcome is already fixed at the cue, even if guard lifts.
            if covered {
                for side in 0..2 {
                    let flank = if side == 0 { 1. } else { -1. };
                    let target = head
                        + V::new(
                            flank * 0.057 * f64::from(p.sign),
                            0.14,
                            -0.045 * f64::from(p.sign),
                        );
                    rigs[bottom].reach(&mut poses[bottom], side, target, weight, false);
                }
            }
            let aim = head
                + V::new(
                    0.,
                    if covered { 0.211 } else { 0.123 },
                    -0.042 * f64::from(p.sign),
                );
            rigs[p.lead].reach(&mut poses[p.lead], 0, aim, weight, true);
            return;
        }
        // Stabilize the initial collar and upper-arm grip. Let that grip
        // slide as the thrower turns and takes the weight.
        if !matches!(
            p.action,
            Action::Shoulder | Action::Hip | Action::Reap | Action::Clinch | Action::Knee
        ) {
            return;
        }
        let t = f64::from(p.age) + alpha;
        let weight = if p.action == Action::Clinch {
            smooth((t - 4.) / 6.)
        } else if p.action == Action::Knee {
            0.72 * smooth(t / 3.)
        } else {
            // The entry pose already carries the previous grip. Let the
            // hands transfer to the new side when the throw reverses.
            smooth(t / 3.) * (1. - smooth((t - 5.) / 14.))
        };
        for i in [p.lead, 1 - p.lead] {
            for side in 0..2 {
                let a = rigs[i].arm(&poses[i], side);
                let hand = a.hand + a.wrist * a.grip;
                let b = rigs[1 - i].arm(&poses[1 - i], 1 - side);
                if p.action == Action::Knee && i == p.lead {
                    // Settle both palms on the collar, clear of the head.
                    let (chest, turn) = rigs[1 - i].torso(&poses[1 - i]);
                    let collar = chest
                        + turn * V::new(if side == 0 { 0.103 } else { -0.103 }, 0.124, -0.028);
                    let outward = turn * V::Y;
                    let target = Surface {
                        center: collar - outward * 0.078,
                        along: turn * V::X,
                        outward,
                        radius: 0.062 * rigs[1 - i].scale(),
                    };
                    rigs[i].grasp(&mut poses[i], side, target, smooth(t / 6.));
                    continue;
                }
                let axis = b.elbow - b.socket;
                let near = b.socket
                    + axis * ((hand - b.socket).dot(axis) / axis.length_squared()).clamp(0., 1.);
                let dist = hand.distance(near);
                let gate = if p.action == Action::Clinch {
                    smooth((dist - 0.28) / 0.18)
                } else {
                    smooth((dist - 0.16) / 0.10)
                };
                let amount = weight * (1. - gate);
                let surface = Surface {
                    center: near,
                    along: axis.normalize(),
                    outward: (hand - near).normalize_or(V::Y),
                    radius: 0.051 * rigs[1 - i].scale(),
                };
                rigs[i].grasp(&mut poses[i], side, surface, amount);
            }
        }
        return;
    }
    for i in 0..2 {
        let p = bout.players[i];
        let incoming = bout.players[1 - i];
        if matches!(incoming.action, Action::Jab | Action::Cross | Action::Hook)
            && matches!(p.action, Action::Ready | Action::Hit)
        {
            let r = &rigs[i];
            let t = f64::from(incoming.age) + alpha;
            let sign = f64::from(bout.facing(i));
            let weight = smooth(t / 4.) * smooth((f64::from(incoming.action.duration()) - t) / 4.);
            for side in 0..2 {
                let a = r.arm(&poses[i], side);
                let hand = a.hand + a.wrist * a.grip;
                let outside = if side == 0 { -1. } else { 1. };
                let target = hand + V::new(0.12 * sign * outside, 0.03, -0.13 * sign);
                r.reach(&mut poses[i], side, target, weight, false);
            }
        }
        if incoming.action == Action::Shoot {
            let t = f64::from(incoming.age) + alpha;
            let weight = smooth((t - 1.) / 5.) * smooth((12. - t) / 4.);
            let r = &rigs[i];
            // Create space on either side of the incoming head before
            // the defender frames against the shoulders.
            for side in 0..2 {
                let a = r.arm(&poses[i], side);
                let hand = a.hand + a.wrist * a.grip;
                let outside = if side == 0 { -1. } else { 1. };
                let target = hand + V::X * (0.13 * outside * f64::from(bout.facing(i)));
                r.reach(&mut poses[i], side, target, weight, false);
            }
        }
        let side = match p.action {
            Action::Jab | Action::Hook | Action::BodyShot => 1,
            Action::Uppercut | Action::Cross => 0,
            _ => continue,
        };
        let Some(cue) = p.action.contact() else {
            continue;
        };
        let t = f64::from(p.age) + alpha - f64::from(cue);
        if misses(bout, i) {
            // A dipping opponent can move their face into an otherwise
            // missed jab. Shorten only the forward component near the
            // target. Keep the original line of the punch and do not
            // drive the hips to make up the difference.
            let r = &rigs[i];
            let a = r.arm(&poses[i], side);
            let forward = V::Z * f64::from(bout.facing(i));
            let fist = a.hand + a.wrist * a.grip;
            let target = if p.action == Action::BodyShot {
                rigs[1 - i].torso(&poses[1 - i]).0
            } else {
                rigs[1 - i].head_point(&poses[1 - i]) + V::Y * 0.052
            };
            let d = target - fist;
            // Allow room for the face above the head pivot and the
            // curled fingers beyond the knuckle landmark.
            let overrun = 0.237 - d.dot(forward);
            if overrun > 0. {
                let near = 1. - smooth((d.with_z(0.).length() - 0.18) / 0.17);
                let weight = near * (1. - smooth((t.abs() - 2.5) / 3.5)) * smooth(overrun / 0.04);
                r.reach(
                    &mut poses[i],
                    side,
                    fist - forward * overrun.min(0.292),
                    weight,
                    true,
                );
            }
            continue;
        }
        let amount = if p.action == Action::Uppercut {
            1. - smooth(t.abs() / if t < 0. { 5.5 } else { 4.3 })
        } else {
            1. - smooth((t.abs() - 0.75) / if t < 0. { 6.25 } else { 4.5 })
        };
        if amount == 0. {
            continue;
        }
        let sign = f64::from(bout.facing(i));
        let goal = if p.action == Action::BodyShot {
            rigs[1 - i].ribs(&poses[1 - i], sign) - V::Z * (0.018 * sign)
        } else {
            rigs[1 - i].head_point(&poses[1 - i]) + V::new(0., 0.012, -0.122 * sign)
        };
        let a = rigs[i].arm(&poses[i], side);
        let delta = goal - a.socket;
        let reach =
            rigs[i].arms.upper[side].length() + rigs[i].arms.fore[side].length() + a.grip.length()
                - 0.005;
        // Retreat as a unit when the opponent crowds the strike. An
        // elbow close to full flexion cannot shorten the reach any further.
        let upper = rigs[i].arms.upper[side].length();
        let distal = rigs[i].arms.fore[side].length() + a.grip.length();
        let near = (upper * upper + distal * distal + 2. * upper * distal * 2.28_f64.cos()).sqrt();
        let distance = delta.length();
        let residual = distance - distance.clamp(near, reach);
        let shift = delta.normalize_or(V::Z) * residual.clamp(-0.10, 0.145) * amount;
        rigs[i].drive(&mut poses[i], side, shift);
        // Refit the pelvis after transferring weight. Resolve the fist
        // from that new shoulder height without dragging the rear shoe.
        rigs[i].settle(&mut poses[i], &stances[i], 1.);
        let r = &rigs[i];
        r.reach(&mut poses[i], side, goal, amount, true);
        // A turning shoulder can throw the knuckles through the target
        // before the cue. Track the plane leading into and out of contact.
        let arm = r.arm(&poses[i], side);
        let fist = arm.hand + arm.wrist * arm.grip;
        let limit = goal.z * sign - 0.15 * smooth(t.abs() / 5.);
        let excess = fist.z * sign - limit;
        if excess > 0. {
            let weight = smooth(amount * 4.) * smooth(excess / 0.06);
            r.reach(
                &mut poses[i],
                side,
                fist - V::Z * sign * excess,
                weight,
                true,
            );
        }
    }
}

// Dimensions in metres, fitted to the Vesper forearm, T-shirt and shorts.
// Curvature varies across the hand as the fingers turn along the limb.
#[derive(Clone, Copy)]
pub struct Hand {
    curl: f64,
    hilt: bool,
    pub(super) fist: f64,
    pub wrap: f64,
    axis: V,
    curvature: f64,
    // Fraction of a wide thigh grip. The thumb opens past the index.
    pub(super) wide: f64,
}

impl Hand {
    pub(crate) fn new(curl: f64) -> Self {
        Self {
            curl,
            hilt: false,
            fist: 0.,
            wrap: 0.,
            axis: V::X,
            curvature: 0.,
            wide: 0.,
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn ready(curl: f64, fist: f64) -> Self {
        Self {
            fist,
            ..Self::new(curl * (1. - fist))
        }
    }

    pub(super) fn weapon() -> Self {
        Self {
            hilt: true,
            ..Self::new(1.)
        }
    }

    // A hilt leaves room for the weapon. The unarmed combo folds the
    // fingertips into the palm and brings the thumb across the index.
    pub(super) fn striking() -> Self {
        Self {
            fist: 1.,
            ..Self::new(0.)
        }
    }

    pub(super) fn cup_thigh(&mut self, axis: V, weight: f64) {
        self.axis = axis;
        self.curvature = 1. / 0.123;
        self.wrap = weight;
        self.wide = weight;
    }

    pub(super) fn blend(&mut self, other: Self, t: f64) {
        self.fist += (other.fist - self.fist) * t;
        self.curl += (other.curl - self.curl) * t;
        self.wide += (other.wide - self.wide) * t;
        self.wrap += (other.wrap - self.wrap) * t;
        if other.wrap > 0. && self.wrap > 0. {
            // Curvature is meaningful only for the part of the pose that
            // actually grips a surface. Interpolate the two contributions.
            let u = t * other.wrap / self.wrap;
            self.axis = self.axis.lerp(other.axis, u).normalize_or(other.axis);
            self.curvature += (other.curvature - self.curvature) * u;
        }
    }

    pub(super) fn follow(&mut self, last: Self) {
        // The grip target can jump between a sleeve and a waist when a
        // throw begins. The fingers still have to close and open over time.
        let delta = (self.fist - last.fist).abs()
            + (self.curl - last.curl).abs()
            + (self.wrap - last.wrap)
                .abs()
                .max((self.wide - last.wide).abs())
            + self.wrap.min(last.wrap) * (self.curvature - last.curvature).abs() * 0.06;
        if delta > 0.21 {
            self.blend(last, 1. - 0.21 / delta);
        }
    }

    /// Reflection through the rig's sagittal plane. The two wrist bind
    /// spaces are mirrored, so a rotation axis changes handedness.
    pub(crate) fn mirror_finger(q: Q) -> Q {
        Q::from_xyzw(q.x, -q.y, -q.z, q.w)
    }

    fn weapon_finger(name: &str, hilt: Q, fist: Q) -> Option<Q> {
        let (digit, joint) = name.rsplit_once('_')?;
        let joint = joint.parse::<usize>().ok()?.checked_sub(1)?;
        if joint >= 3 {
            return None;
        }
        let left = name.starts_with("left_hand_");
        let digit = digit.rsplit('_').next()?;
        if digit == "thumb" {
            // Vesper's original thumb points beyond the wrapped fingers.
            // Oppose it across the index's middle joint. These local
            // rotations are fitted in the bind hand on both Vesper meshes.
            let opposed = if left {
                [
                    [0.02178, 0.04729, -0.11372, 0.99215],
                    [0.14454, -0.27860, -0.02176, 0.94922],
                    [0.40159, -0.09341, 0.29728, 0.86118],
                ]
            } else {
                [
                    [0.07484, 0.17708, -0.08578, 0.97759],
                    [0.16234, -0.23703, 0.05263, 0.95640],
                    [0.09767, -0.30252, -0.10070, 0.94276],
                ]
            };
            let [x, y, z, w] = opposed[joint];
            let q = Q::from_xyzw(x, y, z, w).normalize();
            return Some(if left { Self::mirror_finger(q) } else { q });
        }
        // The right fingers wrap the actual 19 mm leather cylinder
        // without passing through it. The pinky and ring need a wider arc
        // as their first phalanges are shorter. The shield's left forearm
        // straps bear its weight, leaving that hand in a compact fist.
        let degrees: [f64; 3] = match (left, digit) {
            (false, "index") => [73., 45., 39.],
            (false, "middle") => [63., 63., 49.],
            (false, "ring") => [57., 59., 53.],
            (false, "pinky") => [45., 57., 51.],
            (true, "index") => [80., 92., 52.],
            (true, "middle") => [74., 98., 49.],
            (true, "ring") => [74., 95., 55.],
            (true, "pinky") => [83., 92., 43.],
            _ => return None,
        };
        let authored = if left { fist } else { hilt };
        let axis = authored.xyz().normalize_or(if left { -V::Z } else { V::Z });
        Some(Q::from_axis_angle(axis, degrees[joint].to_radians()))
    }

    fn fist_finger(name: &str, authored: Q) -> Option<Q> {
        let (digit, joint) = name.rsplit_once('_')?;
        let joint = joint.parse::<usize>().ok()?.checked_sub(1)?;
        if joint >= 3 {
            return None;
        }
        let left = name.starts_with("left_hand_");
        let digit = digit.rsplit('_').next()?;
        if digit == "thumb" {
            // Oppose the thumb across the curled index toward the middle
            // finger. Both Vesper bind hands use mirrored rotations; the
            // tip approaches the knuckle pads instead of hanging open.
            let rotations = [
                [0.02452, 0.08505, -0.13933, 0.98628],
                [0.31807, 0.22924, -0.05671, 0.91819],
                [0.45907, 0.29346, 0.21794, 0.80971],
            ];
            let [x, y, z, w] = rotations[joint];
            let q = Q::from_xyzw(x, y, z, w).normalize();
            return Some(if left { Self::mirror_finger(q) } else { q });
        }
        let degrees: [f64; 3] = match digit {
            "index" => [82., 88., 60.],
            "middle" => [74., 98., 56.],
            "ring" => [80., 95., 60.],
            "pinky" => [if left { 74. } else { 83. }, 92., 55.],
            _ => return None,
        };
        let axis = authored.xyz().normalize_or(if left { -V::Z } else { V::Z });
        Some(Q::from_axis_angle(axis, degrees[joint].to_radians()))
    }

    pub fn finger(self, name: &str, idle: Q, closed: Q, fist: Q) -> Q {
        let mut q = self.curl_finger(name, idle, closed, fist);
        if self.wide > 0. && name.contains("_thumb_") {
            // Spread the base of the thumb in the Vesper bind frame. A
            // sleeve grip would bury the thumb pad in the quadriceps.
            let angle = match name.rsplit('_').next() {
                Some("1") => -0.46,
                Some("2") => 0.05,
                Some("3") => 0.15,
                _ => 0.,
            };
            let spread = Q::from_axis_angle(V::new(-0.039, 0.507, 0.861).normalize(), angle);
            let target = if name.starts_with("left") {
                Self::mirror_finger(spread)
            } else {
                spread
            };
            q = q.slerp(target, self.wide);
        }
        crate::anatomy::finger(name, q)
    }

    // Half the angle subtended by each adjacent phalanx gives the
    // rotation between successive chords of the padded contact surface.
    fn curl_finger(self, name: &str, idle: Q, closed: Q, fist: Q) -> Q {
        if self.hilt {
            if let Some(grip) = Self::weapon_finger(name, closed, fist) {
                return grip;
            }
        }
        let fist = if self.fist > 0. {
            Self::fist_finger(name, fist).unwrap_or(fist)
        } else {
            fist
        };
        let base = idle.slerp(closed, self.curl).slerp(fist, self.fist);
        if self.wrap <= 0. {
            return base;
        }
        let Some((digit, joint)) = name.rsplit_once('_') else {
            return base;
        };
        let lengths = match digit.rsplit('_').next() {
            Some("index") => [0.039, 0.024, 0.024],
            Some("middle") => [0.039, 0.037, 0.024],
            Some("ring") => [0.034, 0.034, 0.023],
            Some("pinky") => [0.027, 0.025, 0.020],
            // Oppose the thumb on the other side of the grip.
            _ => return base.slerp(closed, self.wrap * (0.4 + 0.024 * self.curvature).min(1.)),
        };
        let half = |i: usize| (0.5_f64 * lengths[i] * self.curvature).min(0.8).asin();
        let angle = match joint {
            "1" => half(0),
            "2" => half(0) + half(1),
            "3" => half(1) + half(2),
            _ => return base,
        };
        base.slerp(Q::from_axis_angle(self.axis, angle), self.wrap)
    }
}

struct Surface {
    center: V,
    along: V,
    outward: V,
    radius: f64,
}

impl Body<'_> {
    fn grasp(&self, pose: &mut Pose, i: usize, s: Surface, w: f64) {
        if w <= 0. {
            return;
        }
        let previous = pose.frame.q[9 + 4 * i];
        let target = s.center + s.outward * (s.radius + 0.016);
        self.reach(pose, i, target, w, false);
        let a = self.arm(pose, i);
        let mut edge = self.arms.blade;
        if i == 1 {
            edge.x = -edge.x;
        }
        let forward = a.grip.normalize();
        let palm = edge.cross(forward).normalize() * if i == 0 { 1. } else { -1. };
        let inward = a.wrist.inverse() * (-s.outward);
        // Roll about the wrist-to-knuckle line so the grip stays in place.
        // Fade the roll when either direction is equally good.
        let sine = forward.dot(palm.cross(inward));
        let angle = sine.atan2(palm.dot(inward).max(0.18));
        let k = 9 + 4 * i;
        let miss = (a.hand + a.wrist * a.grip).distance(target);
        let weight = w * (1. - smooth((miss - 0.025) / 0.085));
        pose.frame.q[k] *= Q::from_axis_angle(forward, angle.clamp(-1.45, 1.45) * weight);
        // Project the palm onto the wrist limits, then fit the whole arm
        // to the new knuckle offset. The elbow stays on its current side.
        let limb = crate::anatomy::Limb::arm(self.arms.upper[i], self.arms.fore[i]);
        limb.constrain(&mut pose.frame.q[k - 2..=k]);
        pose.frame.q[k] = limb.grip_roll(previous, pose.frame.q[k]);
        let a = self.arm(pose, i);
        let bicep = a.elbow - a.socket;
        let fore = a.hand + a.wrist * a.grip - a.elbow;
        let (u, v) = bend(bicep.length(), fore.length(), target - a.socket, bicep);
        let arm = Q::from_rotation_arc(bicep.normalize(), u) * a.arm;
        let lower = Q::from_rotation_arc(fore.normalize(), v) * a.fore;
        let q = &mut pose.frame.q;
        q[k - 2] = q[k - 2].slerp(a.parent.inverse() * arm, weight);
        q[k - 1] = q[k - 1].slerp(arm.inverse() * lower, weight);
        let parallel = (a.wrist * forward).dot(s.along);
        let hand = &mut pose.hands[i];
        hand.axis = forward.cross(palm).normalize();
        hand.curvature = (1. - parallel * parallel).clamp(0., 1.) / (s.radius + 0.011);
        hand.wrap = weight;
    }
}

// A pulled forearm is relaxed rather than preserving the world-space
// orientation of a guard hand. Fit its hinge directly to the wrist path.
fn dragged_wrist(rig: &Body<'_>, pose: &mut Pose, target: V, weight: f64) {
    if weight <= 0. {
        return;
    }
    let arm = rig.arm(pose, 0);
    let upper = rig.arms.upper[0];
    let fore = rig.arms.fore[0];
    let reach = target - arm.socket;
    let forward = pose.frame.q[0] * V::Z;
    let outside = pose.frame.q[0] * -V::X;
    let pole = -V::Y + outside * 0.65 + forward * 0.22;
    let (above, below) = bend(upper.length(), fore.length(), reach, pole);
    let turn = crate::melee::align(upper, fore, above, below);
    let mut goal = [
        arm.parent.inverse() * turn,
        Q::from_rotation_arc(fore.normalize(), turn.inverse() * below),
        Q::IDENTITY,
    ];
    let limb = crate::anatomy::Limb::arm(upper, fore);
    limb.constrain(&mut goal);
    let q = limb.between(&pose.frame.q[7..10], &goal, weight);
    pose.frame.q[7..10].copy_from_slice(&q);
}

// Carry the receiving wrist as the pair pivots. Use the real forearm
// surface for the grip instead of an unattached midpoint between bodies.
fn whip_grip(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], p: Exchange, t: f64) {
    let i = p.lead;
    let j = 1 - i;
    let pull = smooth((t - 1.) / 4.) * smooth((25. - t) / 4.);
    let b = rigs[j].arm(&poses[j], 0);
    let a = rigs[i].arm(&poses[i], 1);
    // Aim a shared contact between the two shoulders, below the collar.
    // Keeping the receiver's wrist on this path leaves bend in both
    // elbows through the turn and keeps the grip out of the torso.
    let outside = (poses[i].frame.q[0] * V::X).with_y(0.).normalize_or(V::X);
    let wrist = a.socket.lerp(b.socket, 0.52) - V::Y * 0.13 + outside * 0.13;
    dragged_wrist(&rigs[j], &mut poses[j], wrist, pull);

    let b = rigs[j].arm(&poses[j], 0);
    let sleeve = b.elbow.lerp(b.hand, 0.84);
    let along = (b.hand - b.elbow).normalize_or(V::Z);
    let a = rigs[i].arm(&poses[i], 1);
    let approach = a.elbow - sleeve;
    let normal = (approach - along * approach.dot(along)).normalize_or(V::Y);
    let weight = super::whip::grip_weight(t);
    rigs[i].grasp(
        &mut poses[i],
        1,
        Surface {
            center: sleeve,
            along,
            outward: normal,
            radius: 0.032 * rigs[j].scale(),
        },
        weight,
    );

    // The other hand guides the shoulder until the receiver turns;
    // it opens first to avoid trapping the receiving arm under the grip.
    let guide = smooth(t / 3.) * smooth((12. - t) / 6.);
    let b = rigs[j].arm(&poses[j], 1);
    let a = rigs[i].arm(&poses[i], 0);
    let sleeve = b.socket.lerp(b.elbow, 0.42);
    let axis = (b.elbow - b.socket).normalize_or(V::Y);
    let outward = (a.hand - sleeve).normalize_or(V::X);
    rigs[i].grasp(
        &mut poses[i],
        0,
        Surface {
            center: sleeve,
            along: axis,
            outward,
            radius: 0.051 * rigs[j].scale(),
        },
        guide,
    );
}

fn grapple(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], p: Exchange, t: f64) {
    let actor = p.lead;
    let end = match p.action {
        Action::Double => 29.,
        // Release before the legs scissor across the carrying hand.
        Action::Slam => 46.0,
        Action::Sprawl => 25.,
        Action::Bridge => 28.,
        Action::Control | Action::Ground => f64::from(p.action.duration()) + 8.,
        _ => return,
    };
    let w = smooth(t / 7.) * smooth((end - t) / 8.);
    let partner = 1 - actor;
    let rig = &rigs[partner];
    let scale = rig.scale();
    if p.action == Action::Double {
        // Guide the framing hand around the outside of the lead shoulder.
        // A straight blend from a high guard to the underhook threads the
        // wrist through the narrow gap between the arm and rib cage.
        let (chest, turn) = rigs[actor].torso(&poses[actor]);
        let hand = rig.arm(&poses[partner], 0);
        let end = hand.hand + hand.wrist * hand.grip;
        let local = turn.inverse() * (end - chest);
        let release = smooth(t / 2.25) * smooth((7. - t) / 3.);
        let target = chest + turn * local.with_x(local.x.max(0.31 * scale));
        rig.reach(&mut poses[partner], 0, target, release, false);
    }
    for side in 0..2 {
        if p.action == Action::Ground && side == 0 {
            continue;
        }
        if p.action == Action::Double || (p.action == Action::Slam && side == 0) {
            super::leg_grip::hook(
                poses,
                rigs,
                actor,
                side,
                p.action,
                smooth(t / 6.) * smooth((end - t) / 8.),
            );
            continue;
        }
        let arm = rig.arm(&poses[partner], 1 - side);
        let (center, along, radius) = if matches!(p.action, Action::Ground | Action::Control) {
            (
                arm.elbow.lerp(arm.hand, 0.9),
                (arm.hand - arm.elbow).normalize(),
                0.043,
            )
        } else {
            (
                arm.socket.lerp(arm.elbow, 0.18),
                (arm.elbow - arm.socket).normalize(),
                0.067,
            )
        };
        let from = rigs[actor].arm(&poses[actor], side).elbow - center;
        let outward = (from - along * from.dot(along)).normalize_or(V::Y);
        let target = Surface {
            center,
            along,
            outward,
            radius: radius * scale,
        };
        rigs[actor].grasp(&mut poses[actor], side, target, w);
    }
}

// Conservative head and trunk cores. The supported fighter stays grounded
// while the carried partner can slide along the full contact normal. This
// visual separation happens before grips and never affects the simulation.
fn cores(body: &Body<'_>, pose: &Pose) -> [(V, f64); 3] {
    let scale = body.scale();
    [
        (body.head_point(pose), 0.091 * scale),
        (body.torso(pose).0, 0.120 * scale),
        (body.rest + pose.frame.hips, 0.115 * scale),
    ]
}

pub(super) fn separate(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2]) {
    let cores = [0, 1].map(|i| cores(&rigs[i], &poses[i]));
    let mut shift = super::spacing::Separation::new(poses);
    super::spacing::trunk_spacing(poses, rigs, |d, r| shift.push(d, r));
    for (a, ra) in cores[0] {
        for (b, rb) in cores[1] {
            shift.push(a - b, ra + rb);
        }
    }
    shift.apply(poses, 0.10, 1.);
}

/// Keep wrist and elbow centres out of both bodies. The contact solver
/// still owns the knuckles, so a punch or a shirt grip may touch a surface.
pub(super) fn clearance(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout) {
    let hulls = [0, 1].map(|i| cores(&rigs[i], &poses[i]));
    for (pose, rig) in poses.iter_mut().zip(rigs) {
        for side in 0..2 {
            let arm = rig.arm(pose, side);
            let mut goal = arm.hand;
            let elbow = arm.elbow;
            let mut joint = elbow;
            for &(center, radius) in hulls.iter().flatten() {
                let gap = goal - center;
                let d = gap.length();
                let r = radius + 0.018;
                if d < r {
                    let near = (arm.elbow - center).normalize_or(V::Z);
                    let out = (gap + near * (r - d)).normalize_or(near);
                    goal = center + out * r;
                }
                // Project the elbow on the sphere about the shoulder.
                let axis = center - arm.socket;
                let bone = joint - arm.socket;
                if joint.distance_squared(center) < r * r {
                    let angle = (axis.length_squared() + bone.length_squared() - r * r)
                        / (2. * axis.length() * bone.length()).max(1e-10);
                    let away = axis.cross(bone).normalize_or(V::Y);
                    let arc = Q::from_axis_angle(
                        away,
                        (angle.clamp(-1., 1.).acos() - axis.angle_between(bone)).max(0.),
                    );
                    joint = arm.socket + arc * bone;
                }
            }
            if goal == arm.hand && joint == elbow {
                continue;
            }
            let (upper, fore) = (rig.arms.upper[side], rig.arms.fore[side]);
            let (a, b) = if joint == elbow {
                bend(
                    upper.length(),
                    fore.length(),
                    goal - arm.socket,
                    elbow - arm.socket,
                )
            } else {
                (
                    (joint - arm.socket).normalize(),
                    (goal - joint).normalize_or(V::Z),
                )
            };
            rig.place_arm(pose, side, arm, a, b);
        }
    }
    super::leg_grip::clear(poses, rigs, bout);
}

impl Body<'_> {
    // Keep the hand orientation while moving either end of the forearm.
    pub(super) fn place_arm(&self, pose: &mut Pose, side: usize, arm: Arm, a: V, b: V) {
        let (upper, fore) = (self.arms.upper[side], self.arms.fore[side]);
        let above = Q::from_rotation_arc(arm.arm * upper.normalize(), a) * arm.arm;
        let below = Q::from_rotation_arc(arm.fore * fore.normalize(), b) * arm.fore;
        let k = 7 + 4 * side;
        let q = &mut pose.frame.q[k..k + 3];
        q[0] = arm.parent.inverse() * above;
        q[1] = above.inverse() * below;
        q[2] = below.inverse() * arm.wrist;
        crate::anatomy::Limb::arm(upper, fore).constrain(q);
    }
}
