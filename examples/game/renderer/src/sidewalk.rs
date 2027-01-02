//! Presentation-only body language for the bounded visible sidewalk population.
//! Positions, routes and collisions belong to game_sim. A glance never turns
//! a capsule, interrupts a walk or initiates dialogue.

use crate::locomotion::{smooth, within_a_turn};
use crate::motion_bank::Frame;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Quaternion;
use game_sim::grid::{hash32, unit};
#[cfg(not(target_arch = "wasm32"))]
use glam::DQuat as Quaternion;
use std::f64::consts::{PI, TAU};

pub const LIMIT: usize = 12;

#[derive(Clone, Copy)]
pub struct Nearby {
    pub key: u32,
    pub at: [f64; 2],
    pub height: f64,
    pub face: f64,
    pub speed: f64,
}

#[derive(Clone, Copy)]
pub struct Attention {
    key: u32,
    visitor: bool,
    bearing: f64,
    weight: f64,
    nod: bool,
}

/// Compare the selected walkers and at most one local player. A close
/// companion on the visible side of the body wins over a distant stranger.
/// No candidate behind the body or within personal space can force a turn.
pub fn attention(
    who: Nearby,
    others: &[Option<Nearby>],
    visitor: Option<Nearby>,
) -> Option<Attention> {
    others
        .iter()
        .flatten()
        .copied()
        .map(|p| (p, false))
        .chain(visitor.map(|p| (p, true)))
        .filter_map(|(p, visitor)| {
            if (!visitor && p.key == who.key) || (p.height - who.height).abs() > 0.85 {
                return None;
            }
            let [x, y] = [p.at[0] - who.at[0], p.at[1] - who.at[1]];
            let distance = x.hypot(y);
            let bearing = y.atan2(x);
            let angle = within_a_turn(bearing - who.face).abs();
            let weight = smooth((distance - 0.65) / 0.55)
                * smooth((3.8 - distance) / 1.3)
                * smooth((1.48 - angle) / 0.43);
            if weight < 0.08 {
                return None;
            }
            // Facing each other, or walking together, permits a quiet nod.
            // A sprinting player can be noticed without drawing a greeting.
            let reciprocates = within_a_turn(bearing + PI - p.face).abs() < 1.25
                || within_a_turn(who.face - p.face).abs() < 0.65;
            let nod = distance < 2.7 && p.speed < 1.9 && who.speed < 1.55 && reciprocates;
            let score = distance + angle * 0.45 - if visitor { 0.35 } else { 0. };
            Some((
                score,
                Attention {
                    key: p.key,
                    visitor,
                    bearing,
                    weight,
                    nod,
                },
            ))
        })
        .min_by(|(a, p), (b, q)| a.total_cmp(b).then_with(|| p.key.cmp(&q.key)))
        .map(|(_, focus)| focus)
}

#[derive(Clone, Copy)]
pub struct Cue {
    pub key: u32,
    seconds: f64,
    speed: f64,
    curb: Option<f64>,
    pub attention: Option<Attention>,
}

impl Cue {
    pub fn new(key: u32, seconds: f64, speed: f64, crossing: bool, local: [f32; 2]) -> Self {
        // Zebra walkers traverse one axis between -3.69 and +3.69 m,
        // beside the other avenue at ±4.731 m. Only while waiting near
        // the end of the crossing do they check along the road.
        let [x, y] = local.map(f32::abs);
        let curb = (crossing && speed < 0.24 && x.min(y) > 3.35).then_some(if x > y {
            0.
        } else {
            PI * 0.5
        });
        Self {
            key,
            seconds,
            speed,
            curb,
            attention: None,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Pose {
    /// Relative yaw and downward pitch of the attention.
    gaze: [f64; 2],
    /// Torso tilt, torso turn and right/left elbow relaxation.
    rest: [f64; 4],
}

impl Pose {
    fn clear(&self) -> bool {
        self.gaze == [0.; 2] && self.rest == [0.; 4]
    }

    fn damp(&mut self, target: Self, dt: f64, release: f64) {
        for (value, wanted) in self
            .gaze
            .iter_mut()
            .chain(&mut self.rest)
            .zip(target.gaze.into_iter().chain(target.rest))
        {
            let rate = if wanted.abs() > value.abs() {
                8.5
            } else {
                release
            };
            *value += (wanted - *value) * (1. - (-dt * rate).exp());
            if value.abs() < 0.0001 && wanted == 0. {
                *value = 0.;
            }
        }
    }

    fn apply(self, body: &mut Frame) {
        let [yaw, pitch] = self.gaze;
        let [lean, turn, right, left] = self.rest;
        if self.clear() {
            return;
        }
        let mut joint = |index: usize, y: f64, x: f64, z: f64| {
            body.q[index] = Quaternion::from_rotation_y(y)
                * Quaternion::from_rotation_x(x)
                * Quaternion::from_rotation_z(z)
                * body.q[index];
        };
        // Share a small turn over the chest with most of the glance in
        // the head and neck. Feet and pelvis remain on their authored path.
        joint(1, yaw * 0.035 + turn * 0.42, 0., lean * 0.45);
        joint(2, yaw * 0.055 + turn * 0.36, 0., lean * 0.35);
        joint(3, yaw * 0.08 + turn * 0.22, 0., lean * 0.20);
        joint(4, yaw * 0.28, pitch * 0.35, -lean * 0.16);
        joint(5, yaw * 0.55 - turn * 0.45, pitch * 0.65, -lean * 0.32);
        for (shoulder, arm, elbow, sign, ease) in [(6, 7, 8, -1., right), (10, 11, 12, 1., left)] {
            joint(shoulder, sign * ease * 0.15, 0., sign * ease * 0.13);
            joint(arm, 0., -ease * 0.35, sign * ease * 0.20);
            joint(elbow, 0., -ease, 0.);
        }
    }
}

#[derive(Clone, Copy)]
struct Glance {
    key: u32,
    visitor: bool,
    age: f64,
    duration: f64,
    nod: bool,
}

#[derive(Default)]
pub struct Social {
    pose: Pose,
    focus: Option<Glance>,
    cooldown: f64,
}

impl Social {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether they nod to somebody, and whether that is the player who looks on.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub fn greets(&self) -> Option<bool> {
        self.focus.filter(|f| f.nod).map(|f| f.visitor)
    }

    /// Time is in seconds. An absent cue is a non-pedestrian, interrupted
    /// or reactive pose. Release the gesture promptly while the reactive
    /// animation takes over. Reduced motion uses `reset` immediately.
    pub fn advance(&mut self, cue: Option<Cue>, heading: f64, dt: f64, held: bool, weight: f64) {
        if held {
            return;
        }
        let dt = dt.clamp(0., 0.1);
        let Some(cue) = cue else {
            self.focus = None;
            self.cooldown = 0.;
            if !self.pose.clear() {
                self.pose.damp(Pose::default(), dt, 14.);
            }
            return;
        };
        self.cooldown = (self.cooldown - dt).max(0.);
        let temperament = f64::from(unit(hash32(cue.key)));
        let phase = f64::from(unit(hash32(cue.key ^ 0x984e_4b91))) * TAU;
        let nods = |a: Attention| a.nod && (a.visitor || hash32(cue.key ^ a.key) % 3 != 0);
        if let Some(focus) = &mut self.focus {
            focus.age += dt;
            // People notice each other from farther away than they nod.
            let same = |a: &Attention| (a.key, a.visitor) == (focus.key, focus.visitor);
            if !focus.nod && cue.attention.filter(same).is_some_and(nods) {
                focus.nod = true;
                focus.age = focus.age.min(0.22);
            }
            if focus.age >= focus.duration {
                self.focus = None;
                self.cooldown = 2.8 + temperament * 3.5;
            }
        } else if self.cooldown == 0. {
            if let Some(a) = cue.attention {
                self.focus = Some(Glance {
                    key: a.key,
                    visitor: a.visitor,
                    age: 0.,
                    duration: 1.2 + 0.55 * temperament,
                    nod: nods(a),
                });
            }
        }

        let mut target = Pose::default();
        let idle = smooth((0.5 - cue.speed) / 0.5);
        let favored = if temperament > 0.5 { 1. } else { -1. };
        let t = cue.seconds;
        // Long asymmetric shifts, layered on the authored idle. The arms
        // keep loose elbows and settle independently instead of mirroring.
        let sway = (t * 0.58 + phase).sin() * 0.62 + (t * 0.29 + phase * 1.7).sin() * 0.38;
        let settle = |p: f64| {
            let value = 0.5 + 0.5 * (t * 0.51 + phase + p).sin();
            value * value * value
        };
        target.rest = [
            idle * (favored * 0.025 + sway * 0.026),
            idle * (favored * 0.032 + sway * 0.035),
            idle * (0.025 + (0.075 - 0.035 * favored) * settle(0.)),
            idle * (0.025 + (0.075 + 0.035 * favored) * settle(2.6)),
        ];
        target.gaze = [0.035 * sway * idle, 0.018 * (t * 0.74 + phase).sin() * idle];
        if let Some((focus, attention)) = self
            .focus
            .zip(cue.attention)
            .filter(|(f, a)| f.key == a.key && f.visitor == a.visitor)
        {
            let hold = pulse(focus.age, 0.22, focus.duration, 0.42) * attention.weight;
            let yaw = within_a_turn(attention.bearing - heading).clamp(-1.02, 1.02);
            target.gaze[0] += yaw * hold;
            // A nod peaks once after the glance arrives, without repeating
            // a greeting at every head turn. Walking arms keep their gait.
            if focus.nod && attention.nod {
                let nod = pulse(focus.age - 0.4, 0.18, 0.52, 0.31);
                target.gaze[1] += 0.20 * nod * attention.weight;
                target.rest[0] += 0.025 * yaw.signum() * hold * idle;
            }
        } else if let Some(road) = cue.curb {
            let period = 3.25 + temperament * 0.9;
            let scan = (t + phase).rem_euclid(period * 2.);
            let side = if scan < period { 0. } else { PI };
            let glance = pulse(scan % period, 0.35, 1.65, 0.44);
            let yaw = within_a_turn(road + side - heading).clamp(-0.9, 0.9);
            target.gaze[0] += idle * glance * yaw;
            target.gaze[1] += idle * glance * 0.07;
        }
        for value in target.gaze.iter_mut().chain(&mut target.rest) {
            *value *= weight.clamp(0., 1.);
        }
        self.pose.damp(target, dt, 5.5);
    }

    pub fn apply(&self, body: &mut Frame) {
        self.pose.apply(body);
    }
}

fn pulse(t: f64, rise: f64, duration: f64, release: f64) -> f64 {
    smooth(t / rise) * smooth((duration - t) / release)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion_bank::Clip;

    fn walker(key: u32, at: [f64; 2], face: f64, speed: f64) -> Nearby {
        Nearby {
            key,
            at,
            height: 0.,
            face,
            speed,
        }
    }

    #[test]
    fn attention_skips_self_distant_and_behind_and_notices_local_company() {
        let who = walker(1, [0., 0.], 0., 0.);
        let beside = walker(2, [1.6, 0.8], PI, 0.8);
        let behind = walker(3, [-1., 0.], 0., 0.);
        let far = walker(4, [8., 0.], PI, 0.);
        let player = walker(5, [1.8, 0.7], PI, 0.);
        let mut candidates = [None; LIMIT];
        candidates[..4].copy_from_slice(&[Some(behind), Some(who), Some(far), Some(beside)]);
        let a = attention(who, &candidates, Some(player)).unwrap();
        assert!(a.visitor && a.nod);
        assert_eq!(a.key, 5);
        assert_eq!(attention(who, &candidates, None).unwrap().key, 2);
        assert!(attention(who, &candidates[..3], None).is_none());
        let sprint = walker(5, [1.8, 0.7], PI, 5.);
        assert!(!attention(who, &[], Some(sprint)).unwrap().nod);
        let rooftop = Nearby {
            height: 3.,
            ..player
        };
        assert!(attention(who, &[], Some(rooftop)).is_none());
    }

    #[test]
    fn a_nearby_player_gets_a_brief_eased_glance_not_a_continuous_stare() {
        let mut social = Social::default();
        let mut cue = Cue::new(85, 100., 0., false, [0., 0.]);
        cue.attention = attention(
            walker(85, [0., 0.], 0., 0.),
            &[],
            Some(walker(2, [1.1, 1.2], PI, 0.)),
        );
        let mut max_yaw: f64 = 0.;
        let mut max_nod: f64 = 0.;
        let mut prev = 0.;
        for i in 0..=180 {
            cue.seconds = 100. + f64::from(i) / 60.;
            social.advance(Some(cue), 0., 1. / 60., false, 1.);
            let [yaw, pitch] = social.pose.gaze;
            assert!((yaw - prev).abs() < 0.15, "frame {i}: {yaw}");
            max_yaw = max_yaw.max(yaw);
            max_nod = max_nod.max(pitch);
            prev = yaw;
        }
        assert!(max_yaw > 0.55 && max_yaw < 1.1);
        assert!(max_nod > 0.08 && max_nod < 0.23);
        assert!(social.focus.is_none());
        assert!(social.pose.gaze[0].abs() < 0.06);
    }

    #[test]
    fn whoever_walks_up_to_a_player_greets_them_once() {
        let player = walker(2, [6., 0.5], PI, 0.);
        for key in 0..20 {
            let mut social = Social::default();
            let (mut nods, mut greeted, mut prev) = (0, false, 0.);
            for i in 0..60 * 5 {
                let t = f64::from(i) / 60.;
                let mut cue = Cue::new(key, t, 1.2, false, [0., 0.]);
                cue.attention = attention(walker(key, [1.2 * t, 0.], 0., 1.2), &[], Some(player));
                social.advance(Some(cue), 0., 1. / 60., false, 1.);
                let greets = social.greets() == Some(true);
                nods += i32::from(greets && !greeted);
                greeted = greets;
                let [yaw, _] = social.pose.gaze;
                assert!((yaw - prev).abs() < 0.15, "{key}: {yaw} after {prev}");
                prev = yaw;
            }
            assert_eq!(nods, 1, "{key}");
        }
    }

    #[test]
    fn curb_checks_are_only_for_stopped_crossing_walkers() {
        assert!(Cue::new(9, 80., 0., true, [4.73, -3.69]).curb.is_some());
        assert!(Cue::new(9, 80., 1.2, true, [4.73, -3.69]).curb.is_none());
        assert!(Cue::new(9, 80., 0., true, [4.73, 1.]).curb.is_none());
        assert!(Cue::new(9, 80., 0., false, [4.73, -3.69]).curb.is_none());
        let mut social = Social::default();
        let mut turns = [0_f64; 2];
        for i in 0..600 {
            let cue = Cue::new(9, f64::from(i) / 60., 0., true, [4.73, -3.69]);
            social.advance(Some(cue), PI * 0.5, 1. / 60., false, 1.);
            turns[0] = turns[0].min(social.pose.gaze[0]);
            turns[1] = turns[1].max(social.pose.gaze[0]);
        }
        assert!(turns[0] < -0.55 && turns[1] > 0.55);
    }

    #[test]
    fn rest_is_personal_deterministic_and_never_changes_leg_contacts() {
        let mut a = Social::default();
        let mut b = Social::default();
        let mut other = Social::default();
        for i in 0..120 {
            let t = f64::from(i) / 60.;
            let cue = Cue::new(88, t, 0., false, [4., 8.]);
            a.advance(Some(cue), 0., 1. / 60., false, 1.);
            b.advance(Some(cue), 0., 1. / 60., false, 1.);
            other.advance(
                Some(Cue::new(89, t, 0., false, [4., 8.])),
                0.,
                1. / 60.,
                false,
                1.,
            );
        }
        assert_eq!(a.pose.rest, b.pose.rest);
        assert_ne!(a.pose.rest, other.pose.rest);
        let pose = Clip::Idle.sample(0.4);
        let mut shown = pose;
        a.apply(&mut shown);
        assert_eq!(shown.hips, pose.hips);
        assert_eq!(shown.q[0], pose.q[0]);
        assert_eq!(&shown.q[14..], &pose.q[14..]);
        assert_ne!(&shown.q[1..14], &pose.q[1..14]);
        let prior = a.pose.rest;
        a.advance(None, 0., 1. / 60., false, 1.);
        assert_ne!(a.pose.rest, prior);
        assert_ne!(a.pose.rest, [0.; 4]);
        for _ in 0..60 {
            a.advance(None, 0., 1. / 60., false, 1.);
        }
        let mut interrupted = pose;
        a.apply(&mut interrupted);
        assert_eq!(interrupted.q, pose.q);
        b.reset();
        b.apply(&mut interrupted);
        assert_eq!(interrupted.q, pose.q);
    }
}
