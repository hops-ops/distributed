//! One stage coordinate system for both performers. +Z points to screen right
//! in the model space beneath the Vesper mount. The author of a throw can
//! cross the receiver without a 180-degree flip halfway through the clip.
mod armed;
mod bank;
mod contact;
mod support;
pub use contact::Hand;
#[cfg(test)]
mod tests;

use crate::{
    locomotion::{smooth, Leg},
    melee::Rig,
    motion_bank::{Clip, Frame},
};
pub use bank::Bank;
use bank::Take;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
use game_sim::mobpit::sparring::{Action, Bout, Equipment, Exchange, Fighter, GRIP_OPEN};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::PI;

pub struct Body<'a> {
    pub rest: V,
    pub arms: &'a Rig,
    pub legs: [&'a Leg; 2],
    pub neck: V,
    pub head: V,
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
    }
}

#[derive(Default)]
pub struct Director {
    entry: [Option<Pose>; 2],
    pins: [[Option<support::Pin>; 2]; 2],
    previous: Option<Exchange>,
    moving: [f64; 2],
    travel: [i32; 2],
}

impl Director {
    pub fn sample(&self, bank: &Bank, bout: &Bout, rigs: &[Body<'_>; 2], alpha: f64) -> [Pose; 2] {
        let mut cast = self.raw(bank, bout, rigs, alpha);
        if bout.exchange.is_some() {
            for (i, pose) in cast.iter_mut().enumerate() {
                let mut pins = self.pins[i];
                rigs[i].supports(pose, &mut pins, false);
                rigs[i].floor(pose);
            }
        }
        cast
    }

    fn raw(&self, bank: &Bank, bout: &Bout, rigs: &[Body<'_>; 2], alpha: f64) -> [Pose; 2] {
        let mut cast = std::array::from_fn(|i| {
            let p = bout.players[i];
            let age = f64::from(p.age) + alpha;
            let facing = f64::from(bout.facing(i));
            let mut pose = if bout.armed {
                armed::standing(bout, &rigs[i], i, age, self.moving[i])
            } else if let Some(pair) = bout.exchange {
                paired(bank, pair, i, age)
            } else if p.action == Action::Rise {
                rise(bank, self.previous, i, &p, facing, age)
            } else {
                standing(bank, &p, facing, age, self.moving[i])
            };
            // Only vertical displacement follows stature. Scaling the shared
            // horizontal coordinates independently would separate the grips.
            pose.frame.hips.y *= rigs[i].rest.y / 0.965150535;
            if let Some(source) = self.entry[i] {
                let duration = match p.action {
                    Action::Rise => 12.,
                    Action::Clinch
                    | Action::Bridge
                    | Action::Sprawl
                    | Action::Shoulder
                    | Action::Hip
                    | Action::Reap
                    | Action::Slam
                    | Action::Knee => 6.,
                    Action::Control => 10.,
                    Action::Fold | Action::Ground => 3.,
                    Action::Hit | Action::Cover | Action::Kick => 2.,
                    _ => 4.,
                };
                pose.mix(&source, 1. - smooth(age / duration));
            }
            pose
        });
        for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
            rig.floor(pose);
            let p = bout.players[i];
            if matches!(p.action, Action::Ready | Action::Cover) {
                let t = f64::from(p.age) + alpha;
                let fade = if self.entry[i].is_some() {
                    smooth(t / 4.)
                } else {
                    1.
                };
                rig.settle(
                    pose,
                    f64::from(p.x) / 1000.,
                    f64::from(bout.facing(i)),
                    (1. - self.moving[i]) * fade,
                );
            }
        }
        if bout.armed {
            armed::meet(&mut cast, rigs, bout, alpha);
        } else {
            contact::meet(&mut cast, rigs, bout, alpha);
        }
        for (i, (pose, rig)) in cast.iter_mut().zip(rigs).enumerate() {
            let p = bout.players[i];
            let t = f64::from(p.age) + alpha;
            let weight = match p.action {
                Action::Ready
                | Action::Cover
                | Action::Hit
                | Action::BodyShot
                | Action::Fold
                | Action::Jab
                | Action::Cross
                | Action::Hook
                | Action::Uppercut
                | Action::Slash
                | Action::Cleave
                | Action::Bash => 1. - self.moving[i],
                Action::Rise => smooth((t - 26.) / 8.),
                Action::Reach | Action::Lift | Action::Shoot => 1. - smooth(t / 5.),
                _ => 0.,
            };
            let fade = if self.entry[i].is_some() {
                smooth(t / 4.)
            } else {
                1.
            };
            if weight > 0. {
                rig.plant(
                    pose,
                    f64::from(p.x) / 1000.,
                    f64::from(bout.facing(i)),
                    weight * fade,
                );
                rig.floor(pose);
            }
            if p.action == Action::Rise {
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
        let before = bout.clone();
        bout.step(inputs);
        if before.armed && before.hit_stop > 0 && bout.hit_stop > 0 {
            return;
        }
        let outgoing_alpha = if before.armed && before.hit_stop > 0 {
            0.
        } else {
            1.
        };
        let mut outgoing = None;
        for i in 0..2 {
            let p = bout.players[i];
            if p.action != before.players[i].action || p.age < before.players[i].age {
                let poses = outgoing
                    .get_or_insert_with(|| self.sample(bank, &before, rigs, outgoing_alpha));
                self.entry[i] = Some(poses[i]);
            }
        }
        if let Some(pair) = bout.exchange {
            self.previous = Some(pair);
            let mut poses = self.raw(bank, bout, rigs, 0.);
            for (i, pose) in poses.iter_mut().enumerate() {
                rigs[i].supports(pose, &mut self.pins[i], true);
            }
        } else {
            self.pins = Default::default();
        }
        for (i, p) in bout.players.iter().enumerate() {
            let walk = p.travel != self.travel[i];
            self.travel[i] = p.travel;
            self.moving[i] = (self.moving[i] + if walk { 0.23 } else { -0.19 }).clamp(0., 1.);
        }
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

fn standing(bank: &Bank, p: &Fighter, sign: f64, t: f64, walk: f64) -> Pose {
    let mut pose = guard(bank, t);
    let phase = (t / f64::from(p.action.duration().max(1))).min(1.);
    match p.action {
        Action::Ready | Action::Cover => {
            if p.action == Action::Cover {
                pose =
                    Pose::striking(bank.sample(Take::Cover, false, 0.47 + 0.35 * (t * 0.14).sin()));
            }
            if walk > 0. {
                let gait = Clip::Walk.sample(f64::from(p.travel) * sign / 1420.);
                let original = pose.frame.q[0];
                for i in [0, 14, 15, 16, 17, 18, 19, 20, 21] {
                    pose.frame.q[i] = pose.frame.q[i].slerp(gait.q[i], walk);
                }
                // Retain the high guard while moving the hips out of a
                // bladed boxing stance into the distance-indexed walk.
                let compensate = gait.q[0].inverse() * original;
                pose.frame.q[1] = pose.frame.q[1].slerp(compensate * pose.frame.q[1], walk);
                pose.frame.hips = pose.frame.hips.lerp(gait.hips, walk);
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
            let point = (39. * reach + 45. * recover) / 84.;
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
        pose.frame.hips.z -= 1.59;
    } else if matches!(p.action, Action::Control | Action::Ground) {
        // This take starts facing back along the mat. Keep the bottom
        // partner's hips where the double-leg put them, facing the lead.
        pose.turn(PI);
        pose.frame.hips.z += 1.60;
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
        Action::Control | Action::Ground | Action::Bridge => 1.,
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

fn rise(
    bank: &Bank,
    previous: Option<Exchange>,
    who: usize,
    p: &Fighter,
    sign: f64,
    t: f64,
) -> Pose {
    let mut pose = guard(bank, t);
    let mut angle = if sign < 0. { PI } else { 0. };
    if let Some(pair) = previous {
        if pair.action == Action::Sprawl {
            // Both fighters push back through a low stance. The shooter
            // starts on hands and knees, so a supine get-up would flip them.
            let second = pair.lead != who;
            let mut low = Pose::new(bank.sample(Take::Sprawl, second, 0.), 0.34);
            if second {
                low.turn(PI);
            }
            low.frame.hips.z += 0.61;
            pose.mix(&low, 1. - smooth((t - 7.) / 18.));
        } else if pair.lead != who {
            // A shoulder throw lands with the feet away from the thrower,
            // a slam across the mat. Turn through the crouch on the way up.
            let reverse = match pair.action {
                Action::Shoulder | Action::Hip => PI,
                Action::Slam => PI * 0.5,
                _ => 0.,
            };
            angle += reverse * (1. - smooth((t - 11.) / 19.));
            let mut getup = Pose::new(
                bank.sample(Take::Stand, false, ((t - 4.) / 29.).clamp(0., 1.)),
                0.22,
            );
            getup.mix(&pose, smooth((t - 25.) / 10.));
            pose = getup;
        }
    }
    pose.turn(angle);
    pose.frame.hips.z += f64::from(p.x) / 1000.;
    pose
}
