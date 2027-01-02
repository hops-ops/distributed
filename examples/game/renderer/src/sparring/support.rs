//! Pin the lower end of a shoe while it bears weight. Track the same
//! material point through heel/toe changes, even on a rotating ankle.
//! Transfer support to the back or shoulder during ground work and throws.
use super::{smooth, Action, Body, Fighter, Pose, Q, V};
use crate::locomotion::bend;
use game_sim::mobpit::sparring::Movement;

// The fighter on top needs a fixed pivot while pushing to their feet.
// The street motor can take over at tick nine. For a full recovery on
// the mat, transfer to the other foot and step back into the guard.
pub(super) fn post_weight(bout: &super::Bout, i: usize, t: f64) -> f64 {
    if bout.feedback.who == i
        && matches!(
            bout.feedback.action,
            Action::Double | Action::Ground | Action::Mount
        )
    {
        1. - smooth((t - 9.) / 6.)
    } else {
        0.
    }
}

/// Roll and turn the rear shoe around the ball of the foot as the hips
/// uncoil. The heel comes up last, then settles as the fighter recovers.
pub(super) fn push_off(action: Action, t: f64) -> f64 {
    if !matches!(
        action,
        Action::Cleave
            | Action::Slash
            | Action::Bash
            | Action::Cross
            | Action::Hook
            | Action::Uppercut
            | Action::BodyShot
    ) {
        return 0.;
    }
    let spec = action.spec(true);
    let cue = f64::from(spec.contact.unwrap());
    let end = f64::from(spec.duration);
    let power = match action {
        Action::Cross | Action::Uppercut => 1.85,
        _ => 1.,
    };
    power * smooth((t / cue - 0.42) / 0.72) * smooth((end - t) / (end - cue - 2.))
}

/// A combat stance moves one foot at a time. Both coordinates are measured
/// from that foot's stance anchor. Moving the simulation root shifts both
/// offsets equally in the opposite direction, so the support shoe stays put.
#[derive(Default, Clone)]
pub(super) struct Footwork {
    from: [V; 2],
    delta: V,
    shuffle: Option<Shuffle>,
}

#[derive(Clone)]
struct Shuffle {
    side: usize,
    age: u8,
    goal: V,
}

fn stride(from: V, to: V, phase: f64) -> V {
    let u = phase.clamp(0., 1.);
    let rise = (std::f64::consts::PI * u).sin() * (to.z - from.z).abs().min(0.20) * 0.22;
    // A cancel can begin halfway through a step. The previous height
    // and the new swing describe the same shoe.
    let point = from.lerp(to, smooth(u));
    point.with_y(point.y.max(rise))
}

impl Footwork {
    const STEP: u8 = 5;

    pub(super) fn grounded(action: Action) -> bool {
        matches!(
            action,
            Action::Ready
                | Action::Cover
                | Action::Hit
                | Action::Stagger
                | Action::Slip
                | Action::Jab
                | Action::Cross
                | Action::Hook
                | Action::Uppercut
                | Action::BodyShot
                | Action::Fold
                | Action::Slash
                | Action::Cleave
                | Action::Bash
        )
    }

    pub(super) fn advance(
        &mut self,
        old: &Fighter,
        p: &Fighter,
        facing: i32,
        change: bool,
        alpha: f64,
    ) {
        if !Self::grounded(old.action) || !Self::grounded(p.action) {
            *self = Self::default();
            return;
        }
        let d = V::Z * (f64::from(p.x - old.x) / 1000.);
        // Slipping back uses the same alternating support as a shuffle.
        // Independent recoil curves used to pick both feet up together.
        let shuffling = |action| matches!(action, Action::Ready | Action::Cover | Action::Slip);
        let walking = shuffling(p.action);
        if walking && shuffling(old.action) {
            // A raised shield doesn't restart the step already under way.
            if let Some(step) = &mut self.shuffle {
                step.age += 1;
                if step.age == Self::STEP {
                    self.from[step.side] = step.goal;
                    self.shuffle = None;
                }
            }
        } else if change {
            self.from = self.steps(old.action, old.age, alpha);
            self.shuffle = None;
        }
        self.delta = d;
        self.from.iter_mut().for_each(|at| *at -= d);
        if let Some(step) = &mut self.shuffle {
            step.goal -= d;
        } else if walking {
            // Lead with the near shoe when starting, then pick up the shoe
            // farthest behind. This includes forced movement at close range.
            let error = self.from.map(|v| v.length());
            let side = if let Some(side) = self.airborne() {
                side
            } else if (error[0] - error[1]).abs() < 0.001 {
                usize::from(d.z * f64::from(facing) > 0.)
            } else {
                usize::from(error[1] > error[0])
            };
            if error[side] > 0.001 {
                let goal = match p.action.spec(false).movement {
                    Movement::Recoil { ticks, .. } => {
                        // Leading the mat position by a whole stride near
                        // the end of a dodge forces an extra step back.
                        let ahead = ticks
                            .saturating_sub(p.age.saturating_add(1))
                            .min(u16::from(Self::STEP));
                        (d * f64::from(ahead)).clamp_length_max(0.36)
                    }
                    _ => (d * f64::from(Self::STEP)).clamp_length_max(0.23),
                };
                self.shuffle = Some(Shuffle { side, age: 0, goal });
            }
        }
    }

    fn airborne(&self) -> Option<usize> {
        self.from.iter().position(|p| p.y > 0.001)
    }

    #[cfg(test)]
    pub(super) fn moving(&self) -> bool {
        self.shuffle.is_some()
    }

    pub(super) fn drift(&self, alpha: f64) -> V {
        self.delta * (alpha - 1.)
    }

    pub(super) fn steps(&self, action: Action, age: u16, alpha: f64) -> [V; 2] {
        let (first, follow, duration) = match action {
            Action::Stagger | Action::Hit | Action::Fold => (0, 5., 5.),
            Action::Jab | Action::Cross | Action::Hook | Action::Uppercut | Action::BodyShot => {
                (1, (f64::from(action.contact().unwrap()) - 5.).max(2.5), 5.)
            }
            Action::Cleave | Action::Slash | Action::Bash => {
                (1, f64::from(action.spec(true).contact.unwrap()) + 2., 6.)
            }
            _ => {
                let mut shoes = self.from;
                if let Some(step) = &self.shuffle {
                    shoes[step.side] = stride(
                        shoes[step.side],
                        step.goal,
                        (f64::from(step.age) + alpha) / f64::from(Self::STEP),
                    );
                }
                return shoes;
            }
        };
        // Take up the current tick's displacement continuously. Hit stop
        // freezes both material points, including the foot in flight.
        // Finish an interrupted step before lifting the other foot.
        let first = self.airborne().unwrap_or(first);
        let goal = self.drift(alpha);
        std::array::from_fn(|side| {
            let (start, span) = if side == first {
                (0., follow.min(duration))
            } else {
                (follow, duration)
            };
            let t = f64::from(age) + alpha - start;
            stride(self.from[side], goal, t / span)
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pin {
    at: V,
    local: V,
    ticks: u8,
}

impl Pin {
    fn strength(self, current: V) -> f64 {
        let lift = smooth((current.y - 0.012) / 0.047);
        let step = smooth((current.distance(self.at) - 0.042) / 0.085);
        (1. - lift.max(step)) * smooth(f64::from(self.ticks) / 3.)
    }
}

/// Approximate the convex sole of the four rigid Vesper sneaker meshes.
/// The bind ankle gives each shoe's own height. The toe vector sets its
/// horizontal scale. The first coordinate is mirrored on the left.
const SOLE: [[f64; 3]; 8] = [
    [-0.928, -0.989, 1.915],
    [0.102, -0.929, 2.474],
    [-0.584, -0.997, -0.291],
    [-0.674, -0.922, 2.411],
    [0.379, -0.955, -0.867],
    [0.622, -0.995, -0.251],
    [-0.179, -0.959, -0.918],
    [0.421, -1., 2.048],
];

impl Body<'_> {
    pub(super) fn sole(&self, i: usize, ankle: V, turn: Q) -> V {
        let leg = self.legs[i];
        let height = leg.rest_ankle(self.rest).y;
        let scale = leg.toe.length() / 1.9;
        let sign = if i == 0 { 1. } else { -1. };
        let up = turn.inverse() * V::Y;
        let mut point = V::NEG_Y * height;
        // Prefer the ankle centre at level contact, so a flat shoe
        // doesn't alternate between its front and rear corners.
        for [x, y, z] in SOLE {
            let p = V::new(sign * x * scale, y * height, z * scale);
            if up.dot(p - point) < -1e-7 {
                point = p;
            }
        }
        ankle + turn * point
    }

    // Hip socket, ankle and shoe orientation in stage space.
    pub(super) fn shoe_pose(&self, pose: &Pose, i: usize) -> (V, V, Q) {
        let leg = self.legs[i];
        let q = &pose.frame.q;
        let k = 14 + i * 4;
        let socket = self.rest + pose.frame.hips + q[0] * leg.socket;
        let thigh = q[0] * q[k];
        let shin = thigh * q[k + 1];
        let ankle = socket + thigh * leg.thigh + shin * leg.shin;
        (socket, ankle, shin * q[k + 2])
    }

    pub(super) fn supports(&self, pose: &mut Pose, pins: &mut [Option<Pin>; 2], capture: bool) {
        for (i, slot) in pins.iter_mut().enumerate() {
            let (socket, ankle, shoe) = self.shoe_pose(pose, i);
            if capture {
                *slot = match *slot {
                    Some(pin) if pin.strength(ankle + shoe * pin.local) > 0. => Some(Pin {
                        ticks: pin.ticks.saturating_add(1),
                        ..pin
                    }),
                    _ if pose.soles[i].y < 0.016 => Some(Pin {
                        at: pose.soles[i].with_y(0.),
                        local: shoe.inverse() * (pose.soles[i] - ankle),
                        ticks: 1,
                    }),
                    _ => None,
                };
                continue;
            }
            let Some(pin) = *slot else { continue };
            let pivot = ankle + shoe * pin.local;
            let weight = pin.strength(pivot);
            if weight <= 0. {
                continue;
            }
            let target = ankle + (pin.at - pivot).with_y(-pose.soles[i].y) * weight;
            self.set_ankle(pose, i, target - socket);
        }
    }

    /// Refit the knee in the current bend plane. Leave the shoe facing
    /// the same way in stage space until the joint limits run.
    pub(super) fn set_ankle(&self, pose: &mut Pose, i: usize, goal: V) {
        let leg = self.legs[i];
        let k = 14 + 4 * i;
        let q = &mut pose.frame.q;
        let thigh = q[0] * q[k];
        let shin = thigh * q[k + 1];
        let shoe = shin * q[k + 2];
        let (a, b) = bend(
            leg.thigh.length(),
            leg.shin.length(),
            goal,
            thigh * leg.thigh,
        );
        let hip = Q::from_rotation_arc(thigh * leg.thigh.normalize(), a) * thigh;
        let calf = Q::from_rotation_arc(shin * leg.shin.normalize(), b) * shin;
        q[k] = q[0].inverse() * hip;
        q[k + 1] = hip.inverse() * calf;
        q[k + 2] = calf.inverse() * shoe;
    }

    // The shoulder blade, back of the rib cage, pelvis and elbow can
    // each take weight at a different point in the bridge and turnover.
    fn back_height(&self, p: &Pose) -> f64 {
        let (chest, turn) = self.torso(p);
        let scale = self.scale();
        let mut low = self.rest.y + p.frame.hips.y - 0.117;
        // Posterior rib cage and shoulder blades in the upper spine frame.
        for sign in [-1., 1.] {
            for (x, y, z) in [
                (0.04, 0.0, -0.113),
                (0.083, 0.123, -0.131),
                (0.108, 0.174, -0.112),
                (0.133, 0.202, -0.095),
            ] {
                let point = chest + turn * V::new(sign * x * scale, y * scale, z);
                low = low.min(point.y);
            }
        }
        let roll = (turn * V::X).y.abs();
        let radius = 0.095 - 0.040 * smooth(roll / 0.66);
        for side in 0..2 {
            let arm = self.arm(p, side);
            low = low
                .min(arm.socket.y - radius * scale)
                .min(arm.elbow.y - 0.052)
                .min(arm.hand.y - 0.047);
            let leg = self.legs[side];
            let q = p.frame.q;
            let knee =
                self.rest + p.frame.hips + q[0] * (leg.socket + q[14 + 4 * side] * leg.thigh);
            low = low.min(knee.y - 0.066);
        }
        low
    }

    /// When the player pushes away from a takedown the toes are tucked
    /// behind the knees. Roll the supporting shoe down around its planted tip
    /// instead of sliding that foot forward with the straightening shin.
    pub(super) fn stand_from_top(&self, p: &mut Pose, from: &Pose, t: f64, weight: f64) {
        // Prefer the front (right) foot if both are already down. The
        // outer reap can roll a performer onto just the left shoe.
        let i = usize::from(from.soles[1].y <= from.soles[0].y + 0.01);
        if weight <= 0. || from.soles[i].y > 0.04 {
            return;
        }
        // Set the other foot down under a bent knee before releasing
        // the planted toes. Leave clearance for the hips to extend.
        let load = smooth((t - 2.) / 5.) * weight;
        let drop = 0.057 * load;
        p.frame.hips.y -= drop;
        self.post_foot(p, 1 - i, (drop - p.soles[1 - i].y) * load);

        let (_, start, shoe) = self.shoe_pose(from, i);
        let mark = shoe.inverse() * (from.soles[i] - start);
        let (socket, ankle, turn) = self.shoe_pose(p, i);
        let pivot = ankle + turn * mark;
        let offset = (from.soles[i] - pivot).with_y(-self.sole(i, ankle, turn).y);
        let lift = 0.055 * 4. * weight * (1. - weight);
        self.set_ankle(p, i, ankle - socket + offset * weight + V::Y * lift);
    }

    /// A kneeling entry transfers support from toes to knees. Blending
    /// standing and kneeling rotations alone can lift both above the mat.
    pub(super) fn kneel(&self, pose: &mut Pose) {
        let gap = self
            .back_height(pose)
            .min(pose.soles[0].y)
            .min(pose.soles[1].y);
        pose.frame.hips.y -= gap.clamp(0., 0.055);
        self.floor(pose);
    }

    fn post_foot(&self, p: &mut Pose, i: usize, dy: f64) {
        if dy.abs() < 1e-7 {
            return;
        }
        let leg = self.legs[i];
        let k = 14 + 4 * i;
        let q = &p.frame.q;
        let thigh = q[0] * q[k];
        let shin = thigh * q[k + 1];
        let goal = thigh * leg.thigh + shin * leg.shin + V::Y * dy;
        self.set_ankle(p, i, goal);
        crate::anatomy::Limb::leg(leg).constrain(&mut p.frame.q[k..]);
    }
}

pub(super) fn bridge(cast: &mut [Pose; 2], rigs: &[Body<'_>; 2], lead: usize, t: f64) {
    let weight = smooth((t - 4.) / 5.) * smooth((34. - t) / 5.);
    if weight == 0. {
        return;
    }
    let plant = smooth((t - 5.) / 3.) * smooth((23. - t) / 3.);
    // Fold the posting leg by up to 22 cm to let the shoulder reach the
    // mat. Otherwise a straight leg can hold the entire pair in the air.
    let sink = [0, 1].map(|i| {
        let rig = &rigs[i];
        let p = &cast[i];
        let mut h = rig.back_height(p);
        for (s, sole) in p.soles.iter().enumerate() {
            let free = if i == lead && s == 1 { plant } else { 0. };
            h = h.min(sole.y + 0.22 * free);
        }
        h
    });
    let shared = sink[0].min(sink[1]).max(0.) * weight;
    // While the foot takes the load, allow up to 14 mm of relative
    // travel and 4 mm of give where the raised sleeve meets the mat.
    let travel = (sink[lead].max(0.) * weight - shared).min(0.014);
    let mut drop = shared + (travel + 0.004) * plant;
    let p = &mut cast[lead];
    let rig = &rigs[lead];
    // Begin tucking the chin when the head pivot reaches 154 mm.
    // Bound the remaining drop against the chin and crown on both rigs.
    let gap = rig.head_point(p).y - 0.154;
    if gap < drop {
        let extra = ((drop - gap) / rig.head.length()).min(0.68);
        let neck = Q::from_rotation_x(extra) * p.frame.q[4];
        let angle = neck.angle_between(Q::IDENTITY);
        p.frame.q[4] = Q::IDENTITY.slerp(neck, 1.15 / angle.max(1.15));
    }
    for (p, r) in cast.iter().zip(rigs) {
        let top = r.torso(p).1 * p.frame.q[4] * p.frame.q[5] * V::Y;
        let head = r.head_point(p);
        let scale = r.scale();
        let low = (head.y - 0.095).min(head.y + (top.y * 0.089 - 0.104) * scale);
        drop = drop.min(low.max(0.));
    }
    for (i, p) in cast.iter_mut().enumerate() {
        if i == lead && plant > 0. {
            rigs[i].post_foot(p, 1, (drop - p.soles[1].y) * plant);
        }
        p.frame.hips.y -= if i == lead { drop } else { drop.min(shared) };
        rigs[i].floor(p);
    }
}

/// Seat the receiver's chest on the thrower's upper back. The captured
/// pair shares one stage, but the two bodies have different spine lengths.
pub(super) fn carry_on_back(cast: &mut [Pose; 2], rigs: &[Body<'_>; 2], lead: usize, t: f64) {
    let weight = smooth((t - 12.) / 5.) * smooth((30. - t) / 2.);
    if weight == 0. {
        return;
    }
    let other = 1 - lead;
    let (base, back) = rigs[lead].torso(&cast[lead]);
    let (center, chest) = rigs[other].torso(&cast[other]);
    let a = rigs[lead].scale();
    let b = rigs[other].scale();
    let normal = ((chest * V::Z) + (back * V::Z) * 0.45).normalize_or(chest * V::Z);
    // Rounded support patches, from the back of the rib cage to the
    // shoulder blades. The load travels over the collar during the roll.
    let belly = rigs[other].rest + cast[other].frame.hips;
    let hips = cast[other].frame.q[0];
    let rear = |x, y, z, r| (base + back * V::new(x, y, z) * a, r * a);
    let front = |x, y, z, r| (center + chest * V::new(x * b, y * b, z), r);
    let waist = |x| (belly + hips * V::new(x * b, 0.084 * b, 0.040), 0.10);
    let z = 0.064 + (1. - b) * 0.09;
    let supports = [
        rear(0., 0.211, 0.022, 0.104),
        rear(-0.070, 0.077, -0.018, 0.100),
        rear(0.070, 0.077, -0.018, 0.100),
        rear(-0.055, 0.162, -0.006, 0.105),
        rear(0.055, 0.162, -0.006, 0.105),
        rear(-0.065, 0.217, -0.016, 0.068),
        rear(0.065, 0.217, -0.016, 0.068),
    ];
    let load = [
        front(-0.081, 0.045, z, 0.094),
        front(0.081, 0.045, z, 0.094),
        front(-0.060, -0.077, 0.053, 0.106),
        front(0.060, -0.077, 0.053, 0.106),
        waist(-0.064),
        waist(0.064),
    ];
    // Project the smallest gap onto the direction of travel. Bound the
    // correction for glancing contacts, then release as the hips roll over.
    // Each shirt compresses about 5 mm under load. Fit both the street
    // and close-up meshes without a jump when their detail changes.
    let compression = 2. * 0.005;
    let mut gap: f64 = 0.10;
    for (x, r) in supports {
        for (y, u) in load {
            let d = x - y;
            let cosine = d.normalize_or(normal).dot(normal);
            gap = gap.min((d.length() - r - u + compression) / cosine.max(0.63));
        }
    }
    let pull = smooth((28.5 - t) / 1.5);
    let shift = normal * gap.clamp(-0.085, 0.10 * pull) * weight;
    let shift = shift + super::spacing::carry_clearance(cast, rigs, lead, shift) * weight;
    let p = &mut cast[other];
    let r = &rigs[other];
    for side in 0..2 {
        let plant = 1. - smooth(p.soles[side].y / 0.10);
        r.post_foot(p, side, -plant * shift.y);
    }
    p.frame.hips += shift;
    r.floor(p);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_releases_on_lift_or_push_off() {
        let pin = Pin {
            at: V::ZERO,
            local: V::ZERO,
            ticks: 4,
        };
        assert_eq!(pin.strength(V::Z * 0.03), 1.);
        assert_eq!(pin.strength(V::Y * 0.06), 0.);
        assert_eq!(pin.strength(V::Z * 0.14), 0.);
    }
}
