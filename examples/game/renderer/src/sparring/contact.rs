//! Small, bounded corrections in the shared mat frame. Contact follows an
//! admitted action and never changes the outcome in the simulation.
use super::{Action, Body, Bout, Exchange, Pose, Q, V};
use crate::locomotion::{bend, smooth};

struct Arm {
    socket: V,
    parent: Q,
    arm: Q,
    fore: Q,
    wrist: Q,
    elbow: V,
    hand: V,
    grip: V,
}

impl Body<'_> {
    fn torso(&self, pose: &Pose) -> (V, Q) {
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

    fn arm(&self, pose: &Pose, side: usize) -> Arm {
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

    // In a boxing stance the toes of the rear shoe turn out and the lead
    // foot points at the partner. Keep the anchors independent of root drift.
    fn stance(&self, x: f64, facing: f64) -> (f64, [V; 2]) {
        let turn = if facing < 0. {
            std::f64::consts::PI
        } else {
            0.
        };
        let scale = self.rest.y / 0.965150535;
        let anchor = |v: V| Q::from_rotation_y(turn) * v * scale + V::new(0., 0.082, x);
        (
            turn,
            [
                anchor(V::new(-0.13, 0., -0.28)),
                anchor(V::new(0.14, 0., 0.215)),
            ],
        )
    }

    // Lower the pelvis just enough to leave both knees slightly bent.
    // Otherwise breathing straightens the shorter leg and drags its shoe.
    pub(super) fn settle(&self, pose: &mut Pose, x: f64, facing: f64, weight: f64) {
        let (_, targets) = self.stance(x, facing);
        let hips = self.rest + pose.frame.hips;
        let mut drop: f64 = 0.;
        for (leg, ankle) in self.legs.iter().zip(targets) {
            let delta = hips + pose.frame.q[0] * leg.socket - ankle;
            let run = delta.with_y(0.).length_squared();
            let length = leg.length() - 0.015;
            let height = (length * length - run).max(0.).sqrt();
            drop = drop.max(delta.y - height);
        }
        pose.frame.hips.y -= weight * drop.min(0.12);
    }

    pub(super) fn plant(&self, pose: &mut Pose, x: f64, facing: f64, strength: f64) {
        if strength <= 0. {
            return;
        }
        let (turn, targets) = self.stance(x, facing);
        let base = Q::from_rotation_y(turn);
        let hips = self.rest + pose.frame.hips;
        let q = &mut pose.frame.q;
        for (i, leg) in self.legs.iter().enumerate() {
            let k = 14 + i * 4;
            let thigh = q[0] * q[k];
            let shin = thigh * q[k + 1];
            let socket = hips + q[0] * leg.socket;
            let ankle = leg.limit_reach(targets[i], hips, q[0]);
            let pole = base * V::new(if i == 0 { -0.85 } else { 0.16 }, 0., 1.);
            let (a, b) = bend(leg.thigh.length(), leg.shin.length(), ankle - socket, pole);
            let hip = Q::from_rotation_arc(thigh * leg.thigh.normalize(), a) * thigh;
            let knee = Q::from_rotation_arc(shin * leg.shin.normalize(), b) * shin;
            let toe = Q::from_rotation_y(turn + if i == 0 { -0.96 } else { -0.1 });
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
            let sole = |z| ankle + foot * V::new(0., -0.082, z);
            let heel = sole(-0.074);
            let toe = sole(0.197);
            let pivot = if heel.y < toe.y + 0.0000001 {
                heel
            } else {
                toe
            };
            pose.soles[i] = pivot;
            low = low.min(pivot.y).min(knee.y - 0.066);
        }
        // Also seat a hovering support foot in a grounded stance. An airborne
        // partner follows the throw until a real joint reaches the mat.
        let correction = if low > 0. && hips.y > 0.76 && low < 0.10 {
            -low * (1. - smooth((low - 0.05) / 0.05))
        } else {
            -low.min(0.)
        };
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

    fn reach(&self, pose: &mut Pose, i: usize, target: V, weight: f64, punch: bool) {
        if weight <= 0. {
            return;
        }
        let a = self.arm(pose, i);
        let (upper, lower) = (self.arms.upper[i], self.arms.fore[i]);
        let direction = (target - a.socket).normalize_or(V::Z);
        let grip = if punch {
            Q::from_rotation_arc(a.wrist * a.grip.normalize(), direction) * a.wrist
        } else {
            a.wrist
        };
        let wrist = target - grip * a.grip;
        let out = if i == 0 { -1. } else { 1. };
        let pole = (a.elbow - a.socket).normalize_or(-V::Y) + V::new(0.15 * out, -0.45, 0.);
        let (arm, fore) = bend(upper.length(), lower.length(), wrist - a.socket, pole);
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
fn hold_throw(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], p: Exchange, t: f64) {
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
    rigs[i].reach(&mut poses[i], 1, sleeve + normal * 0.056, hold, false);
    if p.action == Action::Hip {
        // The shirt grip turns with the belt and releases before the sleeve
        // so the throwing arm can open as the hips pass overhead.
        let f = &poses[other].frame;
        let waist = rigs[other].rest + f.hips + f.q[0] * V::new(0.19, 0.144, -0.046);
        let wrap = engage * smooth((26. - t) / 5.);
        rigs[i].reach(&mut poses[i], 0, waist, wrap, false);
    }
}

pub(super) fn meet(poses: &mut [Pose; 2], rigs: &[Body<'_>; 2], bout: &Bout, alpha: f64) {
    if let Some(p) = bout.exchange {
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
                    if covered { 0.211 } else { 0.107 },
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
            0.72
        } else {
            1. - smooth((t - 5.) / 14.)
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
                    rigs[i].reach(&mut poses[i], side, collar, smooth(t / 6.), false);
                    continue;
                }
                let axis = b.elbow - b.socket;
                let near = b.socket
                    + axis * ((hand - b.socket).dot(axis) / axis.length_squared()).clamp(0., 1.);
                let dist = hand.distance(near);
                let amount = weight * (1. - smooth((dist - 0.16) / 0.10));
                let goal = near + (hand - near).normalize_or(V::Y) * 0.061;
                rigs[i].reach(&mut poses[i], side, goal, amount, false);
            }
        }
        if matches!(p.action, Action::Shoulder | Action::Hip) {
            hold_throw(poses, rigs, p, t);
        }
        return;
    }
    for i in 0..2 {
        let p = bout.players[i];
        let side = match p.action {
            Action::Jab | Action::Hook | Action::BodyShot => 1,
            Action::Uppercut | Action::Cross => 0,
            _ => continue,
        };
        let Some(cue) = p.action.contact() else {
            continue;
        };
        if bout.gap() > p.action.reach() || bout.players[1 - i].action == Action::Slip {
            continue;
        }
        let t = f64::from(p.age) + alpha - f64::from(cue);
        let amount = 1. - smooth(t.abs() / 4.3);
        if amount == 0. {
            continue;
        }
        let sign = f64::from(bout.facing(i));
        let goal = if p.action == Action::BodyShot {
            rigs[1 - i].ribs(&poses[1 - i], sign)
        } else {
            rigs[1 - i].head_point(&poses[1 - i]) + V::new(0., 0.012, -0.097 * sign)
        };
        let a = rigs[i].arm(&poses[i], side);
        let delta = goal - a.socket;
        let reach =
            rigs[i].arms.upper[side].length() + rigs[i].arms.fore[side].length() + a.grip.length()
                - 0.005;
        let shift = delta.normalize_or(V::Z) * (delta.length() - reach).clamp(0., 0.145) * amount;
        poses[i].frame.hips += shift.with_y(0.);
        rigs[i].reach(&mut poses[i], side, goal, amount, true);
    }
}
