//! Meet a companion where it stands. The room controls whether the
//! greeting is active. The hand follows the *posed* animal in this view,
//! including interpolated motion, the fur and the ground under its paws.
use crate::locomotion::{smooth, Leg};
use crate::melee::{align, Rig};
use crate::motion_bank::Frame;
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
use game_sim::mobpit::companion::{CAT, GOAT, GREETING, GREETING_STEP, HAWK, OWL};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Ends of a short stroke and a point above its start, all relative
/// to the owner's feet in world axes.
pub(crate) type Contact = [V; 3];

/// Avatar offsets in the order of the animation bank (right, then left).
pub(crate) struct Stance<'a> {
    pub rig: &'a Rig,
    pub legs: [&'a Leg; 2],
    pub rest: V,
    pub stature: [f64; 3],
    pub heading: f64,
}

const DURATION: f64 = (GREETING * GREETING_STEP) as f64 / 30.;

#[derive(Default)]
pub(crate) struct Greeting {
    phase: f64,
    blend: f64,
}

impl Greeting {
    // A room stamp lasts four ticks. Fill in repeated stamps and bound
    // extrapolation if the player's next update is delayed.
    pub fn advance(&mut self, stamp: u8, dt: f64) {
        if stamp > 0 {
            let target = 1. - f64::from(stamp) / f64::from(GREETING);
            if self.blend == 0. || self.phase > target + 0.23 {
                self.phase = target;
                self.blend = 0.;
            } else {
                self.phase = (self.phase + dt / DURATION).clamp(target, target + 0.0625);
            }
            self.blend = (self.blend + dt * 3.2).min(1.);
        } else {
            self.blend = (self.blend - dt * 4.6).max(0.);
        }
    }

    pub fn envelope(&self, start: f64, full: f64, release: f64) -> f64 {
        smooth((self.phase - start) / (full - start))
            * smooth((1. - self.phase) / release)
            * smooth(self.blend)
    }

    /// A single breath or syllable, in seconds since the invitation.
    /// Silent and remote players see the same movement as the owner.
    pub fn pulse(&self, start: f64, peak: f64, fall: f64, end: f64) -> f64 {
        let t = self.phase * DURATION;
        smooth((t - start) / (peak - start)) * smooth((end - t) / (end - fall)) * smooth(self.blend)
    }

    // The keeper acknowledges the landing first. The bird answers a
    // moment later. Both read the same room clock across all viewers.
    pub fn nod(&self, delay: f64) -> f64 {
        let t = self.phase - delay;
        smooth((t - 0.32) / 0.115) * smooth((0.553 - t) / 0.118)
    }
}

#[derive(Default)]
pub(crate) struct Visit {
    contact: Option<Contact>,
    approach: f64,
    kind: u8,
    timing: Greeting,
    reduced: bool,
}

impl Visit {
    const TRAVEL: f64 = 1.42;

    pub fn advance(
        &mut self,
        kind: u8,
        stamp: u8,
        contact: Option<Contact>,
        dt: f64,
        reduced: bool,
    ) {
        if kind != self.kind {
            *self = Self {
                kind,
                ..Self::default()
            };
        }
        self.reduced = reduced;
        let can_reach = contact.is_some() || matches!(kind, HAWK | OWL);
        let prior = self.timing.phase;
        self.timing.advance(if can_reach { stamp } else { 0 }, dt);
        self.approach = if stamp == 0 || !can_reach || reduced || self.timing.phase < prior {
            0.
        } else {
            (self.approach + dt).min(Self::TRAVEL)
        };
        if stamp > 0 && can_reach {
            self.contact = contact;
        } else if self.timing.blend == 0. {
            self.contact = None;
        }
    }

    /// Keep the fingers open and the shield out of the way through
    /// the release, including a quick walk out of a kneel.
    pub fn hands_busy(&self) -> bool {
        self.contact.is_some()
    }

    pub fn framing(&self) -> f64 {
        // Move in on elapsed time, never jump to contact on a delayed
        // opening stamp. Start home while the animal is still in reach.
        smooth(self.approach.min((1. - self.timing.phase) * DURATION) / Self::TRAVEL)
    }

    pub fn pose(
        &self,
        stance: Stance<'_>,
        ground: impl Fn(f64, f64) -> Option<f64>,
        body: &mut Frame,
        hips: &mut V,
    ) {
        let Some(points) = self.contact else {
            if matches!(self.kind, HAWK | OWL) && self.timing.blend > 0. {
                let turn = self.timing.envelope(0.09, 0.30, 0.23);
                let nod = if self.reduced {
                    0.
                } else {
                    self.timing.nod(0.)
                };
                // The eye is forward of the head pivot. Incline the
                // neck away from the breast before looking up, with a
                // steeper angle on the narrower shoulder.
                let neck = Q::from_rotation_z(-0.224 - (1. - stance.scale()) * 1.19)
                    * Q::from_rotation_y(-0.51)
                    * Q::from_rotation_x(-0.23);
                let pitch = -0.542 - (1. - stance.scale()) * 0.76 + 0.157 * nod;
                let gaze = Q::from_rotation_z(-0.12)
                    * Q::from_rotation_y(-1.36)
                    * Q::from_rotation_x(pitch);
                body.q[4] = body.q[4].slerp(neck, turn);
                body.q[5] = body.q[5].slerp(neck.inverse() * gaze, turn);
            }
            return;
        };
        let Stance {
            rig,
            legs,
            rest,
            stature: [width, height, depth],
            heading,
        } = stance;
        let t = self.timing.phase;
        let envelope = |a, b, c| self.timing.envelope(a, b, c);
        let weight = envelope(0.060, 0.313, 0.204);
        let hand = envelope(0.033, 0.281, 0.168);
        let anchored = envelope(0., 0.052, 0.038);
        if anchored <= 1e-5 {
            return;
        }
        let local = Q::from_rotation_y(-heading - FRAC_PI_2);
        let [a, b, n] = points.map(|p| {
            let p = local * p;
            V::new(p.x / width, p.y / height, p.z / depth)
        });
        let middle = (a + b) * 0.5;
        let sign = middle.x.signum();
        let arm = usize::from(sign > 0.);
        let cat = self.kind == CAT;

        let scale = stance.scale();
        let swing = if self.reduced { 0. } else { 1. };
        let wave = ((t - 0.32) * TAU * 4.31).cos() * swing;
        let rub = stroke(rig, self.kind, [a, b, n], sign, wave);
        // Turn through the waist instead of dragging either foot with
        // the shoulders. Sink lower and sit back to reach the cat.
        let yaw = sign * if cat { 0.94 } else { 0.81 };
        let pitch = if cat {
            1.025 + 0.67 * (height - 1.).max(0.)
        } else {
            0.741
        };
        let lean = Q::from_rotation_y(yaw) * Q::from_rotation_x(pitch);
        let pelvis = Q::from_rotation_y(yaw * 0.25) * Q::from_rotation_x(pitch * 0.39);
        let spine = pelvis.inverse() * lean;
        let mut goal = *body;
        goal.q[0] = pelvis;
        let part = Q::IDENTITY.slerp(spine, 1. / 3.);
        goal.q[1..=3].fill(part);
        let look = Q::from_rotation_y(sign * 0.21) * Q::from_rotation_x(0.229 + 0.031 * wave);
        goal.q[4] = Q::IDENTITY.slerp(look, 0.45);
        goal.q[5] = Q::IDENTITY.slerp(look, 0.55);
        goal.q[6] = Q::IDENTITY;
        goal.q[10] = Q::IDENTITY;
        let shoulder = |arm: usize| {
            let mut q = Q::IDENTITY;
            let mut p = V::ZERO;
            for (bone, offset) in [0, 1, 2, 3, 6 + arm * 4].into_iter().zip(rig.chain[arm]) {
                q *= goal.q[bone];
                p += q * offset;
            }
            p
        };
        let socket = [shoulder(0), shoulder(1)];
        let seat = if cat {
            rest + V::new(
                sign * (0.128 + 0.32 * (1. - width)),
                -0.478 - 0.235 * (width - 1.),
                -0.111 + 0.06 * (width - 1.),
            ) * scale
        } else {
            let base = rest + V::new(sign * 0.065, -0.107, -0.098) * scale;
            let reach = rig.upper[arm].length() + rig.fore[arm].length();
            let toward = rub.neutral - base - socket[arm];
            base + toward.normalize_or(V::ZERO) * (toward.length() - reach + 0.054).clamp(0., 0.264)
        };
        let (sin, cos) = heading.sin_cos();
        let floor = |p: V| {
            ground(
                p.z * depth * cos - p.x * width * sin,
                p.z * depth * sin + p.x * width * cos,
            )
            .unwrap_or(0.)
                / height
        };
        let seat = if cat {
            seat + V::Y * floor(V::new(sign * 0.38, 0., 0.06) * scale)
        } else {
            seat
        };
        let hips_now = hips.lerp(seat, weight);
        for j in 0..=5 {
            body.q[j] = body.q[j].slerp(goal.q[j], weight);
        }
        for (j, leg) in legs.into_iter().enumerate() {
            let side = if j == 0 { -1. } else { 1. };
            let base = 14 + j * 4;
            let kneel = if cat && j == arm { weight } else { 0. };
            let step = if cat && j != arm {
                envelope(0.024, 0.204, 0.144)
            } else {
                0.
            };
            let (foot, angle) = stance.plant(leg, kneel, step, &floor);
            let target = leg.solve_with_knee(foot, angle, hips_now, body.q[0], 0.13 + 0.371 * step);
            for (q, sole) in body.q[base..base + 3].iter_mut().zip(target) {
                *q = q.slerp(sole, anchored);
            }

            let active = j == arm;
            let end = if active {
                rub.wrist
            } else if cat {
                let knee = hips_now + body.q[0] * (leg.socket + target[0] * leg.thigh);
                knee + V::new(side * 0.058, 0.115, -0.124) * scale
            } else {
                seat + V::new(side * 0.334, -0.076, 0.184) * scale
            };
            let pole = if active && cat {
                V::new(-side * 0.17, -1.12, -1.49)
            } else {
                V::new(side * 0.85, -0.52, -1.)
            };
            let turn = if active {
                Some(rub.turn)
            } else if cat {
                Some(align(
                    V::new(-side * rig.knuckle.x, rig.knuckle.y, rig.knuckle.z),
                    V::new(-side * rig.blade.x, rig.blade.y, rig.blade.z),
                    V::new(side * 0.33, -0.57, 0.79),
                    V::new(-side, 0., 0.),
                ))
            } else {
                None
            };
            let base = 6 + j * 4;
            let arm_pose = arm_pose(rig, j, end - seat - socket[j], pole, lean, turn);
            for (q, aim) in body.q[base..base + 4].iter_mut().zip(arm_pose) {
                *q = q.slerp(aim, if active { hand } else { weight });
            }
        }
        *hips = hips_now;
    }
}

impl Stance<'_> {
    fn scale(&self) -> f64 {
        self.rest.y / 0.9652
    }

    // The supporting foot steps ahead first. Otherwise the front ankle
    // would have to flex by more than sixty degrees to keep the heel down.
    fn plant(&self, leg: &Leg, kneel: f64, step: f64, floor: &impl Fn(V) -> f64) -> (V, f64) {
        let side = leg.socket.x.signum();
        let scale = self.scale();
        let lift = (step * PI).sin();
        let angle = 1.17 * kneel + lift * (0.12 - 0.28 * step);
        let flat = self.rest + leg.socket + leg.thigh + leg.shin;
        let mut foot = flat + V::new(side * 0.097, 0., -0.27) * (scale * kneel);
        foot += V::new(side * 0.042, 0., 0.385) * (scale * step);
        // Vesper shoes pivot at the ankle. Roll the heel up over
        // the toe box and clear the ground on the way back.
        let toe = Q::from_rotation_x(angle) * V::new(leg.toe.x, -0.071 * scale, 0.216 * scale);
        foot.y = flat.y.max(-toe.y) + 0.031 * scale * (kneel * PI).sin();
        foot.y += floor(foot + toe * kneel) + 0.057 * lift * scale;

        (foot, angle)
    }
}

// The hand follows the crown, except on a goat where the knuckles
// travel along the cheek, below the ear and well clear of the horn.
struct Stroke {
    wrist: V,
    neutral: V,
    turn: Q,
}

fn stroke(rig: &Rig, kind: u8, [a, b, n]: Contact, sign: f64, wave: f64) -> Stroke {
    let cat = kind == CAT;
    let goat = kind == GOAT;
    let along = (b - a).normalize();
    let normal = ((n - a) - along * along.dot(n - a)).normalize();
    let across = V::new(sign, 0., 0.);
    let caress = 0.5 + 0.38 * wave;
    let skin = a.lerp(b, caress);
    let palm = skin + normal * (if cat { 0.022 } else { 0.027 });
    let direction = if goat {
        along - V::Y * 0.31
    } else if cat {
        along * 1.06 + across * 0.605
    } else {
        along * 0.69 + across * 0.93
    };
    let fingers = (direction - normal * direction.dot(normal)).normalize();
    let mirror = |p: V| if sign < 0. { p } else { V::new(-p.x, p.y, p.z) };
    let hand_q = align(
        mirror(rig.knuckle),
        mirror(rig.blade),
        fingers,
        fingers.cross(normal) * if goat { -sign } else { sign },
    );
    let wrist = palm - hand_q * mirror(rig.knuckle) * 0.81;

    Stroke {
        wrist,
        neutral: wrist + (a + b) * 0.5 - skin,
        turn: hand_q,
    }
}

// Keep the elbow hinge in the bend plane. Distribute roll along
// the forearm so the wrist only has to bend, never twist in place.
fn arm_pose(rig: &Rig, j: usize, reach: V, pole: V, lean: Q, hand: Option<Q>) -> [Q; 4] {
    let (u, v) = crate::locomotion::bend(rig.upper[j].length(), rig.fore[j].length(), reach, pole);
    let upper = align(rig.upper[j], rig.fore[j], u, v);
    let axis = rig.fore[j].normalize();
    let fore = match hand {
        Some(q) => Q::from_rotation_arc(q * axis, v) * q,
        None => upper * Q::from_rotation_arc(axis, upper.inverse() * v),
    };
    [
        Q::IDENTITY,
        lean.inverse() * upper,
        upper.inverse() * fore,
        fore.inverse() * hand.unwrap_or(fore),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::companion::DOG;

    #[test]
    fn greeting_a_bird_turns_the_head_and_leaves_the_hands_free() {
        let (rig, rest, legs) = crate::rig_fixture::player("lyra");
        for kind in [HAWK, OWL] {
            let mut visit = Visit::default();
            for frame in 0..90 {
                visit.advance(kind, GREETING - frame / 8, None, 1. / 60., false);
            }
            let mut pose = crate::motion_bank::Clip::Idle.sample(0.);
            let idle = pose;
            let mut hips = rest;
            visit.pose(
                Stance {
                    rig: &rig,
                    legs: legs.each_ref(),
                    rest,
                    stature: [1.; 3],
                    heading: 0.,
                },
                |_, _| None,
                &mut pose,
                &mut hips,
            );
            let look = pose.q[4] * pose.q[5] * V::Z;
            assert!(look.x < -0.65 && look.y > 0.1);
            assert_eq!(pose.q[6..], idle.q[6..]);
            assert_eq!(hips, rest);
            assert!(!visit.hands_busy());
            assert!(visit.framing() > 0.99);
        }
    }

    #[test]
    fn the_camera_ramps_on_local_time_and_leaves_before_the_last_stamp() {
        for hz in [30, 60, 120] {
            let dt = 1. / f64::from(hz);
            let mut visit = Visit::default();
            let ticks = i32::from(GREETING_STEP) * hz / 30;
            let mut last = 0.;
            for i in 0..ticks * i32::from(GREETING) {
                let stamp = GREETING - (i / ticks) as u8;
                visit.advance(OWL, stamp, None, dt, false);
                let weight = visit.framing();
                assert!((weight - last).abs() < 1.1 * dt, "{hz} Hz, frame {i}");
                if i == 2 * hz {
                    assert_eq!(weight, 1.);
                }
                last = weight;
            }
            assert!(last < 0.002);
            // No zero stamp between invitations. A delayed first
            // packet must not cut back to the previous close-up.
            visit.advance(OWL, GREETING - 8, None, dt, false);
            assert!(visit.framing() < 0.002);
            visit.advance(OWL, 19, None, dt, true);
            assert_eq!(visit.framing(), 0.);
        }
    }

    #[test]
    fn repeated_or_skipped_stamps_and_walking_away_release_the_grip() {
        let mut v = Visit::default();
        let touching = Some([V::X, V::Y, V::Z]);
        for _ in 0..120 {
            v.advance(CAT, 17, touching, 1. / 60., false);
        }
        assert!(v.hands_busy());
        let t = 1. - 17. / f64::from(GREETING);
        assert!(v.timing.phase >= t && v.timing.phase <= t + 0.063);
        v.advance(CAT, 11, touching, 1. / 60., false);
        assert!(v.timing.phase >= 1. - 11. / f64::from(GREETING));
        v.advance(CAT, 0, None, 1. / 60., false);
        assert!(v.hands_busy() && v.timing.blend < 1.);
        assert_eq!(v.framing(), 0.);
        for _ in 0..14 {
            v.advance(CAT, 0, None, 1. / 60., false);
        }
        assert!(!v.hands_busy());
        v.advance(CAT, GREETING, touching, 1. / 60., true);
        assert!(v.hands_busy() && v.timing.phase < 0.01);
        v.advance(DOG, 0, None, 1. / 60., false);
        assert!(!v.hands_busy());
    }
}
