//! One stage coordinate system for both performers. +Z points to screen right
//! in the model space beneath the Vesper mount. The author of a throw can
//! cross the receiver without a 180-degree flip halfway through the clip.
mod armed;
mod bank;
pub(crate) mod clothesline;
mod contact;
mod knockout;
mod leg_grip;
mod outfit;
mod reaction;
use outfit::fit_outfits;
#[cfg(target_arch = "wasm32")]
pub(crate) use reaction::reaction;
mod shield;
mod spacing;
pub(crate) mod street;
pub(crate) mod stumble;
mod support;
mod trajectory;
mod whip;
pub(crate) use armed::sword_mount;
pub use contact::Hand;
pub(crate) use shield::{fit_straps, shield_mount};
#[cfg(all(test, not(target_arch = "wasm32")))]
mod quality;
#[cfg(test)]
mod tests;

#[cfg(test)]
use crate::motion_bank::Clip;
use crate::{
    locomotion::{smooth, Leg},
    melee::Rig,
    motion_bank::Frame,
};
pub use bank::Bank;
use bank::Take;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
use game_sim::mobpit::{
    fight::PAIRED_STAND_START,
    sparring::{Action, Bout, Equipment, Exchange, Fighter, GRIP_OPEN},
};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::PI;
use support::Footwork;

pub struct Body<'a> {
    pub rest: V,
    pub arms: &'a Rig,
    pub legs: [&'a Leg; 2],
    pub neck: V,
    pub head: V,
}

// Fit authored heights and contact patches to the bind pelvis height.
const REFERENCE_HIP_HEIGHT: f64 = 0.965_150_535;

impl Body<'_> {
    fn scale(&self) -> f64 {
        self.rest.y / REFERENCE_HIP_HEIGHT
    }
}

#[derive(Clone, Copy)]
pub struct Pose {
    pub frame: Frame,
    pub hands: [Hand; 2],
    pub strain: f64,
    pub equipment: Equipment,
    pub sweep: Option<(f64, bool)>,
    pub shield_impact: Option<(f64, bool)>,
    pub soles: [V; 2],
    pub knocked_out: bool,
}

impl Pose {
    fn new(frame: Frame, curl: f64) -> Self {
        Self {
            frame,
            hands: [Hand::new(curl); 2],
            strain: 0.,
            equipment: Equipment::None,
            sweep: None,
            shield_impact: None,
            soles: [V::ZERO; 2],
            knocked_out: false,
        }
    }

    fn striking(frame: Frame) -> Self {
        Self {
            hands: [Hand::striking(); 2],
            ..Self::new(frame, 0.)
        }
    }

    fn turn(&mut self, angle: f64) {
        let q = Q::from_rotation_y(angle);
        self.frame.hips = q * self.frame.hips;
        self.frame.q[0] = q * self.frame.q[0];
    }

    fn mix(&mut self, other: &Self, t: f64) {
        if t <= 0. {
            return;
        }
        self.frame.blend(&other.frame, t);
        for (a, b) in self.hands.iter_mut().zip(other.hands) {
            a.blend(b, t);
        }
        self.strain += (other.strain - self.strain) * t;
        self.knocked_out |= other.knocked_out;
    }
}

#[derive(Default, Clone)]
pub struct Director {
    entry: [Option<Pose>; 2],
    feet: [Footwork; 2],
    entering_stance: [bool; 2],
    trajectory: Option<Box<trajectory::Trajectory>>,
    outfit_scale: Option<[V; 2]>,
    outfitted: Option<Box<trajectory::Trajectory>>,
    pins: [[Option<support::Pin>; 2]; 2],
    contact: [Option<Pose>; 2],
    knockout: Option<knockout::Knockout>,
}

impl Director {
    /// Fitting happens once per accepted movement, before interpolation.
    /// Always keep the source path for the next action's unscaled entry.
    pub(crate) fn set_outfits(&mut self, scales: [V; 2]) {
        let scales = (scales != [V::ONE; 2]).then_some(scales);
        if self.outfit_scale != scales {
            self.outfit_scale = scales;
            self.outfitted = None;
        }
    }

    /// Live waves supply the room's lethal contact tick. A scored spar
    /// has both fighters' health and contact history in the bout itself.
    pub fn confirm_knockout(&mut self, tick: Option<u32>) {
        if let Some(tick) = tick {
            self.knockout
                .get_or_insert(knockout::Knockout { tick, fall: None });
        }
    }

    pub fn sample(&self, bank: &Bank, bout: &Bout, rigs: &[Body<'_>; 2], alpha: f64) -> [Pose; 2] {
        if let Some(path) = &self.outfitted {
            return path.sample(rigs, alpha);
        }
        let mut poses = self.original(bank, bout, rigs, alpha);
        if let Some(scales) = self.outfit_scale {
            fit_outfits(rigs, &mut poses, scales);
        }
        poses
    }

    fn original(&self, bank: &Bank, bout: &Bout, rigs: &[Body<'_>; 2], alpha: f64) -> [Pose; 2] {
        match &self.trajectory {
            Some(path) => path.sample(rigs, alpha),
            None => self.solve(bank, bout, rigs, alpha, None),
        }
    }

    fn solve(
        &self,
        bank: &Bank,
        bout: &Bout,
        rigs: &[Body<'_>; 2],
        alpha: f64,
        prior: Option<&[Pose; 2]>,
    ) -> [Pose; 2] {
        let mut cast = self.raw(bank, bout, rigs, alpha);
        if let Some(fall) = self.knockout.as_ref().and_then(|ko| ko.fall.as_ref()) {
            let down = fall.receiver;
            let up = 1 - down;
            cast[down] = fall.pose(&rigs[down], bout.tick, alpha);
            crate::anatomy::constrain(&mut cast[up].frame, rigs[up].arms, rigs[up].legs);
            for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
                if let Some(last) = prior {
                    crate::anatomy::follow(&mut pose.frame, &last[i].frame, rig.arms, rig.legs);
                    for (hand, previous) in pose.hands.iter_mut().zip(last[i].hands) {
                        hand.follow(previous);
                    }
                }
                rig.floor(pose);
            }
            knockout::clearance(&mut cast, rigs, bout, prior, alpha, fall);
            return cast;
        }
        if bout.exchange.is_some() {
            for (i, pose) in cast.iter_mut().enumerate() {
                let mut pins = self.pins[i];
                rigs[i].supports(pose, &mut pins, false);
                rigs[i].floor(pose);
            }
        }
        for (pose, rig) in cast.iter_mut().zip(rigs) {
            crate::anatomy::constrain(&mut pose.frame, rig.arms, rig.legs);
            rig.floor(pose);
        }
        if bout.exchange.is_some() || bout.players.iter().any(|p| p.action == Action::Shoot) {
            // Planting and constraining the torso can close the gap again.
            // Remove the residual before refitting the hands.
            contact::separate(&mut cast, rigs);
            for (pose, rig) in cast.iter_mut().zip(rigs) {
                rig.floor(pose);
            }
        }
        if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Shoulder) {
            support::carry_on_back(&mut cast, rigs, pair.lead, f64::from(pair.age) + alpha);
        }
        if !bout.armed {
            spacing::resolve(&mut cast, rigs, bout, prior, alpha);
        }
        if let Some(pair) = bout
            .exchange
            .filter(|p| matches!(p.action, Action::Hip | Action::Shoulder))
        {
            // Fit the grips to the receiving arm after its own limits move
            // the sleeve. No subsequent lower-body pass should undo them.
            contact::hold_throw(&mut cast, rigs, pair, f64::from(pair.age) + alpha);
            let i = pair.lead;
            for side in 0..2 {
                let k = 7 + 4 * side;
                let rig = rigs[i].arms;
                crate::anatomy::Limb::arm(rig.upper[side], rig.fore[side])
                    .constrain(&mut cast[i].frame.q[k..]);
            }
        }
        if !bout.armed {
            contact::clearance(&mut cast, rigs, bout);
        }
        for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
            if let Some(last) = prior {
                crate::anatomy::follow(&mut pose.frame, &last[i].frame, rig.arms, rig.legs);
                for (hand, previous) in pose.hands.iter_mut().zip(last[i].hands) {
                    hand.follow(previous);
                }
            }
            rig.floor(pose);
        }
        if bout.armed {
            armed::intercept(&mut cast, rigs, bout);
        } else {
            spacing::resolve(&mut cast, rigs, bout, prior, alpha);
            contact::clearance(&mut cast, rigs, bout);
            contact::sleeve(&mut cast, rigs, bout, alpha);
            for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
                // A free reach can lift the upper arm again during
                // partner clearance. Return excess collar rotation to
                // the humerus before filtering that motion over time.
                if bout.exchange.is_none() {
                    for side in [0, 1] {
                        crate::anatomy::clavicle(&mut pose.frame.q, rig.arms, side);
                    }
                }
                if let Some(last) = prior {
                    crate::anatomy::follow(&mut pose.frame, &last[i].frame, rig.arms, rig.legs);
                }
                rig.floor(pose);
            }
            spacing::finish(&mut cast, rigs, bout, alpha, 1.);
        }
        if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Mount) {
            rigs[pair.lead].kneel(&mut cast[pair.lead]);
        }
        if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Bridge) {
            support::bridge(&mut cast, rigs, pair.lead, f64::from(pair.age) + alpha);
        }
        cast
    }

    fn raw(&self, bank: &Bank, bout: &Bout, rigs: &[Body<'_>; 2], alpha: f64) -> [Pose; 2] {
        let mut cast = std::array::from_fn(|i| {
            let p = bout.players[i];
            let age = f64::from(p.age) + alpha;
            let facing = f64::from(bout.facing(i));
            let mut pose = if bout.armed {
                armed::standing(bout, &rigs[i], i, age)
            } else if let Some(pair) = bout.exchange {
                let t = if pair.action == Action::Clinch && bout.grip_open() != GRIP_OPEN {
                    let open = f64::from(bout.grip_open());
                    age.min(open) * f64::from(GRIP_OPEN) / open + (age - open).max(0.)
                } else {
                    age
                };
                paired(bank, pair, i, t)
            } else if p.action == Action::Rise {
                rise(bank, bout.feedback, i, &p, facing, age)
            } else {
                standing(bank, &p, facing, age)
            };
            pose.frame.hips += self.feet[i].drift(alpha);
            // Only vertical displacement follows stature. Scaling the shared
            // horizontal coordinates independently would separate the grips.
            pose.frame.hips.y *= rigs[i].scale();
            let entry = self.entry[i].or_else(|| {
                // The checkpoint can begin midway through a mount. Its
                // latest hit identifies the throw and the midpoint gives
                // its final displacement, even at a clamped mat edge.
                let pair = bout.exchange?;
                if pair.action != Action::Mount
                    || !matches!(bout.feedback.action, Action::Reap | Action::Slam)
                {
                    return None;
                }
                Some(landing_pose(
                    bank,
                    &rigs[i],
                    bout,
                    pair.sign,
                    pair.center,
                    i,
                ))
            });
            if let Some(source) = entry {
                let duration = match p.action {
                    Action::Rise => 12.,
                    Action::Clinch
                    | Action::Bridge
                    | Action::Sprawl
                    | Action::Shoulder
                    | Action::Hip
                    | Action::Reap
                    | Action::Slam
                    | Action::Whip
                    | Action::Knee => 6.,
                    Action::Mount => f64::from(Action::Mount.duration()),
                    Action::Control => 10.,
                    Action::Hit | Action::Fold if self.entering_stance[i] => 4.5,
                    Action::Fold | Action::Ground => 3.,
                    Action::Hit | Action::Cover | Action::Kick => 2.,
                    _ => 4.,
                };
                pose.mix(&source, 1. - smooth(age / duration));
            }
            pose
        });
        let stances: [_; 2] = std::array::from_fn(|i| {
            let p = bout.players[i];
            let t = f64::from(p.age) + alpha;
            rigs[i].stance(
                f64::from(p.x) / 1000.,
                f64::from(bout.facing(i)),
                self.feet[i].steps(p.action, p.age, alpha),
                support::push_off(p.action, t),
            )
        });
        for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
            rig.floor(pose);
            // Seat near-ground source poses once, before IK. Repeating
            // this on an interpolated lift can pull it back to the mat.
            let lift = pose.soles[0].y.min(pose.soles[1].y);
            let standing = smooth((rig.rest.y + pose.frame.hips.y - 0.7) / 0.12);
            let drop = standing * lift * (1. - smooth((lift - 0.018) / 0.060));
            pose.frame.hips.y -= drop;
            for sole in &mut pose.soles {
                sole.y -= drop;
            }
            let p = bout.players[i];
            if let Some(pair) = bout.exchange.filter(|p| p.action == Action::Whip) {
                whip::plant(bank, pair, i, rig, pose, f64::from(pair.age) + alpha);
            } else if Footwork::grounded(p.action) {
                let t = f64::from(p.age) + alpha;
                let fade = if self.entering_stance[i] {
                    smooth(t / 4.)
                } else {
                    1.
                };
                rig.settle(pose, &stances[i], fade);
            }
        }
        if bout.armed {
            armed::meet(&mut cast, rigs, bout, &self.contact, &self.entry, alpha);
        } else {
            spacing::approach(&mut cast, rigs, bout);
            contact::meet(&mut cast, rigs, bout, alpha, &stances);
            spacing::approach(&mut cast, rigs, bout);
        }
        for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
            let p = bout.players[i];
            let t = f64::from(p.age) + alpha;
            let weight = match p.action {
                action if Footwork::grounded(action) => 1.,
                Action::Rise => smooth((t - 26.) / 8.),
                Action::Reach | Action::Lift | Action::Shoot => 1. - smooth(t / 5.),
                _ => 0.,
            };
            let fade = if self.entering_stance[i] {
                smooth(t / 4.)
            } else {
                1.
            };
            if weight > 0. {
                rig.plant(pose, &stances[i], weight * fade);
                rig.floor(pose);
            }
            if p.action == Action::Rise {
                if bout.feedback.action == Action::Bridge && bout.feedback.who != i {
                    let fold = smooth(t / 4.) * smooth((13. - t) / 5.);
                    let q = &mut pose.frame.q;
                    for (j, leg) in rig.legs.iter().enumerate() {
                        let k = 14 + 4 * j;
                        let span = q[0] * q[k] * (leg.thigh + q[k + 1] * leg.shin);
                        let draw = span.with_x(span.x * (1. - 0.86 * fold));
                        let turn = Q::from_rotation_arc(span.normalize(), draw.normalize());
                        q[k] = q[0].inverse() * turn * q[0] * q[k];
                    }
                }
                if let Some(entry) = self.entry[i].as_ref() {
                    rig.stand_from_top(pose, entry, t, support::post_weight(bout, i, t));
                }
                rig.brace(pose);
            }
        }
        if bout.armed {
            armed::weapons(&mut cast, rigs, bout, &self.entry, alpha);
        }
        cast
    }

    /// Capture the outgoing pose exactly at the transition, independent of
    /// frame rate. Seeking a demo only has to replay the controller inputs.
    pub fn step(&mut self, bank: &Bank, bout: &mut Bout, rigs: &[Body<'_>; 2], inputs: [u16; 2]) {
        if bout.winner.is_some() {
            return;
        }
        let before = bout.clone();
        bout.step(inputs);
        if before.hit_stop > 0 && bout.hit_stop > 0 {
            return;
        }

        let outgoing_alpha = if before.hit_stop > 0 { 0. } else { 1. };
        let mut start = self.original(bank, &before, rigs, outgoing_alpha);
        let down = if let Some(loser) = bout.spar_loser() {
            self.confirm_knockout(Some(bout.feedback.tick));
            loser
        } else {
            // In a wave, only the raider can enter a confirmed KO hold.
            1
        };
        if let Some(ko) = &mut self.knockout {
            // Keep a paired throw on its admitted path. Standing knee
            // and kick attacks can release into the fall at impact.
            let standing = bout
                .exchange
                .is_none_or(|pair| matches!(pair.action, Action::Knee | Action::Kick));
            if ko.fall.is_none() && bout.tick >= ko.tick && bout.hit_stop == 0 && standing {
                let cold = self.trajectory.is_none();
                let receiver = bout.players[down];
                let elapsed = if cold
                    && matches!(receiver.action, Action::Rise | Action::Ready)
                    && bout.feedback.action.ends_grounded()
                {
                    // Rejoin after the throw. The checkpoint now contains
                    // the get-up clock, not the earlier paired animation.
                    let midpoint = (bout.players[1 - down].x + receiver.x) / 2;
                    let sign = if matches!(
                        bout.feedback.action,
                        Action::Shoulder | Action::Hip | Action::Bridge
                    ) {
                        -bout.facing(1 - down)
                    } else {
                        bout.facing(1 - down)
                    };
                    start[down] = landing_pose(bank, &rigs[down], bout, sign, midpoint, down);
                    u32::from(receiver.age)
                        + if receiver.action == Action::Ready {
                            u32::from(Action::Rise.duration())
                        } else {
                            0
                        }
                } else if cold {
                    bout.tick.saturating_sub(ko.tick).saturating_sub(6)
                } else {
                    0
                };
                let fall =
                    knockout::Fall::begin(bank, &rigs[down], down, start[down], bout.tick, elapsed);
                if cold && (elapsed > 0 || receiver.action == Action::Rise) {
                    start[down] = fall.pose(&rigs[down], bout.tick, 0.);
                }
                ko.fall = Some(fall);
            }
        }
        for i in 0..2 {
            let p = bout.players[i];
            let change = p.action != before.players[i].action || p.age < before.players[i].age;
            if change {
                self.entry[i] = Some(start[i]);
                self.entering_stance[i] = !Footwork::grounded(before.players[i].action);
                self.contact[i] = None;
            } else if before.hit_stop > 0 && p.action == Action::Bash {
                // The victim may drop their guard on this very tick. Release
                // from the frozen contact instead of chasing the new chest.
                self.contact[i] = Some(start[i]);
            }
        }
        // Capture the entire outgoing pair before advancing either foot.
        for (i, p) in bout.players.iter().enumerate() {
            let old = &before.players[i];
            let change = old.action != p.action || p.age < old.age;
            if before.hit_stop == 0 || change {
                self.feet[i].advance(old, p, bout.facing(i), change, outgoing_alpha);
            }
        }
        if bout.exchange.is_some() {
            let mut poses = self.raw(bank, bout, rigs, 0.);
            for (i, pose) in poses.iter_mut().enumerate() {
                rigs[i].supports(pose, &mut self.pins[i], true);
            }
        } else {
            self.pins = Default::default();
        }
        // Finish a segment once. A new guard, capture or release changes
        // the next half-tick goal, never the endpoint already being drawn.
        // Effects and decisions still start on the exact simulation tick.
        if bout.armed {
            for (i, p) in start.iter_mut().enumerate() {
                let fx = armed::standing(bout, &rigs[i], i, f64::from(bout.players[i].age));
                if i != down || self.knockout.as_ref().is_none_or(|ko| bout.tick < ko.tick) {
                    p.sweep = fx.sweep;
                    p.shield_impact = fx.shield_impact;
                } else {
                    p.sweep = None;
                    p.shield_impact = None;
                }
            }
        }
        // Reuse the second half of the previous tick as the history for
        // the next one, even if the browser skipped a draw.
        let mut path = self
            .trajectory
            .take()
            .unwrap_or_else(|| Box::new(trajectory::Trajectory::new(start)));
        let fall = self.knockout.as_ref().and_then(|ko| ko.fall.as_ref());
        path.advance(start, rigs, bout, fall, |t, prior| {
            self.solve(bank, bout, rigs, t, Some(prior))
        });
        if let Some(scales) = self.outfit_scale {
            let fitted = self.outfitted.get_or_insert_with(|| {
                let mut initial = start;
                fit_outfits(rigs, &mut initial, scales);
                Box::new(trajectory::Trajectory::new(initial))
            });
            fitted.fit(&path, rigs, bout, scales);
        }
        self.trajectory = Some(path);
    }
}

fn guard(bank: &Bank, t: f64) -> Pose {
    let mut pose =
        Pose::striking(bank.sample(Take::Boxing, false, (13. + 12. * (t * 0.085).sin()) / 110.));
    let breath = (t * 0.124).sin();
    pose.frame.q[2] *= Q::from_rotation_x(0.023 * breath);
    pose.frame.q[4] *= Q::from_rotation_x(-0.018 * breath);
    pose.frame.hips.x += 0.012 * breath;
    pose
}

fn standing(bank: &Bank, p: &Fighter, sign: f64, t: f64) -> Pose {
    let mut pose = guard(bank, t);
    let phase = (t / f64::from(p.action.duration().max(1))).min(1.);
    match p.action {
        Action::Ready | Action::Cover => {
            if p.action == Action::Cover {
                pose =
                    Pose::striking(bank.sample(Take::Cover, false, 0.47 + 0.35 * (t * 0.14).sin()));
            }
        }
        Action::Jab | Action::Cross | Action::Hook | Action::Uppercut => {
            let (source, first, contact, last) = match p.action {
                Action::Jab => (Take::Boxing, 29. / 110., 44. / 110., 56. / 110.),
                Action::Cross => (Take::Boxing, 55. / 110., 67. / 110., 79. / 110.),
                Action::Hook => (Take::Boxing, 78. / 110., 89. / 110., 1.),
                _ => (Take::Uppercut, 0., 36. / 62., 1.),
            };
            let cue = f64::from(p.action.contact().unwrap_or(1));
            let point = if t < cue {
                first + (contact - first) * t / cue
            } else {
                contact + (last - contact) * (t - cue) / (f64::from(p.action.duration()) - cue)
            };
            pose = Pose::striking(bank.sample(source, false, point));
            pose.strain = (phase * PI).sin();
        }
        Action::BodyShot => {
            // The partner can still step out. Keep the actor in their own
            // foot sockets and align the left hook to the lower ribs.
            let contact = f64::from(p.action.contact().unwrap_or(1));
            let reach = (t / contact).min(1.);
            let recover = ((t - contact) / f64::from(Action::Fold.duration())).clamp(0., 1.);
            // Lead with the trunk, leaving the fist time to catch up to
            // the shoulder when the torso turns through the last 45°.
            let turn = reach * (1. + 0.7 * (1. - reach));
            let point = (39. * turn + 45. * recover) / 84.;
            pose = Pose::striking(bank.sample(Take::BodyShot, false, point));
            pose.frame.hips.z += 0.42 - 0.09 * (smooth(reach) + smooth(recover));
            pose.strain = (phase * PI).sin();
        }
        Action::Fold => {
            // Use the second role only on a landed hit. A blocked, missed
            // or parried punch leaves the defender in their own stance.
            pose = Pose::striking(bank.sample(Take::BodyShot, true, (39. + 45. * phase) / 84.));
            pose.turn(PI);
            pose.frame.hips.z += 0.51 + 0.15 * smooth(phase);
            pose.strain = 1. - smooth(phase);
        }
        Action::Slip | Action::Stagger | Action::Hit => {
            let weight = if p.action == Action::Hit {
                1. - smooth(phase)
            } else {
                (phase * PI).sin()
            };
            let slip = p.action == Action::Slip;
            let turn = if slip { 0.24 } else { -0.18 };
            pose.frame.q[1] *= Q::from_rotation_x(turn * weight);
            pose.frame.q[3] *= Q::from_rotation_z((if slip { -0.24 } else { 0.15 }) * weight);
            pose.frame.q[4] *= Q::from_rotation_x(-0.29 * weight);
            pose.frame.hips.y -= weight * if slip { 0.09 } else { 0.024 };
            if !slip {
                pose.strain = weight;
            }
        }
        Action::Reach | Action::Lift | Action::Shoot => {
            let (clip, end) = match p.action {
                Action::Reach => (Take::Clinch, 0.12),
                Action::Shoot => (Take::Shot, 0.11),
                _ => (Take::PushKick, 0.19),
            };
            let cue = f64::from(p.action.contact().unwrap_or(1));
            let mut entry = Pose::new(bank.sample(clip, false, end * (t / cue).min(1.)), 0.45);
            if p.action == Action::Lift {
                entry.hands = [Hand::striking(); 2];
            }
            entry.frame.hips.z += match p.action {
                Action::Reach => 0.60,
                Action::Shoot => 0.66,
                _ => 0.63,
            };
            let weight = smooth(t / (cue * 0.55))
                * (1. - smooth((t - cue) / (f64::from(p.action.duration()) - cue)));
            pose.mix(&entry, weight);
        }
        _ => {}
    }
    if sign < 0. {
        pose.turn(PI);
    }
    pose.frame.hips.z += f64::from(p.x) / 1000.;
    pose
}

fn paired(bank: &Bank, p: Exchange, who: usize, t: f64) -> Pose {
    if p.action == Action::Whip {
        return whip::pose(bank, p, who, t);
    }
    let phase = (t / f64::from(p.action.duration())).min(1.);
    let (take, point) = match p.action {
        Action::Clinch => (
            Take::Clinch,
            if t < f64::from(GRIP_OPEN) {
                0.12 + 0.20 * t / f64::from(GRIP_OPEN)
            } else {
                0.32 + 0.18 * (0.5 - 0.5 * ((t - f64::from(GRIP_OPEN)) * 0.095).cos())
            },
        ),
        Action::Knee => (Take::Knee, phase),
        Action::Shoulder => (Take::Shoulder, phase),
        Action::Hip => (Take::Hip, phase),
        Action::Reap => (Take::Reap, phase),
        Action::Double => (Take::Shot, 0.11 + 0.89 * phase),
        Action::Mount => (Take::Ground, 0.),
        Action::Control => (Take::Ground, 0.08 * phase),
        Action::Ground => (Take::Ground, 0.08 + 0.92 * phase),
        Action::Bridge => (Take::Bridge, phase),
        Action::Sprawl => (Take::Sprawl, phase),
        Action::Slam => (Take::Slam, phase),
        Action::Kick => (Take::PushKick, 0.19 + 0.81 * phase),
        Action::Break => (Take::Clinch, 0.6 + phase * 0.4),
        _ => unreachable!("not a paired movement"),
    };
    let second = who != p.lead;
    let frame = bank.sample(take, second, point);
    let mut pose = match p.action {
        Action::Kick => Pose::striking(frame),
        Action::Ground if !second => {
            // The right hand punches while the left can still control the guard.
            let mut pose = Pose::new(frame, 0.32);
            pose.hands[0] = Hand::striking();
            pose
        }
        _ => Pose::new(frame, 0.32),
    };
    if p.action == Action::Bridge {
        pose.frame.hips.z -= 0.11;
    } else if matches!(p.action, Action::Mount | Action::Control | Action::Ground) {
        // Ground clips start facing back along the mat. Offset them
        // from the landing midpoint shared by all three entries.
        pose.turn(PI);
        pose.frame.hips.z += 0.12;
    }
    if p.sign < 0 {
        pose.turn(PI);
    }
    // Fit the entire pair to the available runout. The shot carries both
    // bodies forward during its drive. Ground work inherits the same offset,
    // including a bridge where the two roles and facing have exchanged.
    let travel = match p.action {
        Action::Clinch => 0.,
        // Travel starts two ticks into the original entry and ends at
        // impact. Delaying the correction would push the receiver outside.
        Action::Double => {
            ((t + 2.) / (f64::from(p.action.impact().unwrap_or_default()) + 2.)).min(1.)
        }
        Action::Mount | Action::Control | Action::Ground | Action::Bridge => 1.,
        _ => smooth(phase),
    };
    pose.frame.hips.z += (f64::from(p.center) + travel * f64::from(p.landing().adjustment)) / 1000.;
    pose.strain = if matches!(p.action, Action::Clinch | Action::Control) {
        0.2
    } else {
        0.68
    };
    pose
}

/// Reconstruct a release from the clamped landing midpoint. A checkpoint
/// may no longer include the entry or the preceding throw's trajectory.
fn landing_pose(
    bank: &Bank,
    rig: &Body<'_>,
    bout: &Bout,
    sign: i32,
    midpoint: i32,
    who: usize,
) -> Pose {
    let mut pair = Exchange {
        action: bout.feedback.action,
        lead: bout.feedback.who,
        sign,
        age: bout.landing_age(),
        center: 0,
        counter: false,
        whip_direction: 0,
    };
    pair.center = midpoint - pair.landing().midpoint();
    let mut pose = paired(bank, pair, who, f64::from(pair.age));
    pose.frame.hips.y *= rig.scale();
    pose
}

fn rise(
    bank: &Bank,
    landing: game_sim::mobpit::sparring::Feedback,
    who: usize,
    p: &Fighter,
    sign: f64,
    t: f64,
) -> Pose {
    let mut pose = guard(bank, t);
    let mut angle = if sign < 0. { PI } else { 0. };
    if landing.action == Action::Sprawl {
        // Both fighters push back through a low stance. The shooter
        // starts on hands and knees, so a supine get-up would flip them.
        let second = landing.who != who;
        let mut low = Pose::new(bank.sample(Take::Sprawl, second, 0.), 0.34);
        if second {
            low.turn(PI);
        }
        low.frame.hips.z += 0.61;
        pose.mix(&low, 1. - smooth((t - 7.) / 18.));
    } else if landing.who != who {
        // A shoulder throw lands with the feet away from the thrower,
        // a slam across the mat. Turn through the crouch on the way up.
        let reverse = match landing.action {
            Action::Shoulder | Action::Hip => PI,
            Action::Slam => PI * 0.5,
            _ => 0.,
        };
        angle += reverse * (1. - smooth((t - 11.) / 19.));
        let mut getup = Pose::new(
            bank.sample(
                Take::Stand,
                false,
                ((t - f64::from(PAIRED_STAND_START)) / 29.).clamp(0., 1.),
            ),
            0.22,
        );
        getup.mix(&pose, smooth((t - 25.) / 10.));
        pose = getup;
    }
    pose.turn(angle);
    pose.frame.hips.z += f64::from(p.x) / 1000.;
    pose
}
