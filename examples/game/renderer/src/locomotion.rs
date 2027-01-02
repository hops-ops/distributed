//! Vesper moves in metres. One cycle runs from a right heel strike to
//! the next right heel strike, with the left foot half a cycle behind.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion, Vector3};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Quaternion, DVec3 as Vector3};
use std::f64::consts::{PI, TAU};

pub fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// The same direction, at most half a turn to either side.
pub fn within_a_turn(angle: f64) -> f64 {
    angle.sin().atan2(angle.cos())
}

#[derive(Default)]
pub struct Motion {
    pub heading: f64,
    pub phase: f64,
    /// The heel strike reached by this update, in left/right rig order.
    pub landed: Option<usize>,
    pub moving: f64,
    direction: f64,
    speed: f64,
    pending: f64,
    initialized: bool,
    pub attack_time: Option<f64>,
}

pub struct Sample {
    pub distance: f64,
    pub velocity: [f64; 2],
    pub face: f64,
    pub held: bool,
    pub grounded: bool,
    pub attacking: bool,
    pub replica: bool,
    pub strike: bool,
}

impl Motion {
    pub fn advance(&mut self, s: Sample, dt: f64, length: f64) {
        self.landed = None;
        if !self.initialized {
            self.heading = s.face;
            self.initialized = true;
        }
        if s.held {
            return;
        }
        let [vx, vy] = s.velocity;
        // Local prediction updates velocity ahead of the replicated heading.
        // Aim the sword and align watercraft using the game's facing.
        let target = if s.grounded && !s.replica && !s.attacking && vx.hypot(vy) > 0.4 {
            vy.atan2(vx)
        } else {
            s.face
        };
        let turn = within_a_turn(target - self.heading);
        self.heading += if !s.grounded {
            turn
        } else {
            let rate = if s.attacking { 45. } else { 22. };
            (turn * (1. - (-rate * dt).exp())).clamp(-rate * dt, rate * dt)
        };

        // Remote players may be strafing in first person. Follow their
        // replicated aim, and resolve movement in the facing frame.
        if s.grounded && vx.hypot(vy) > 0.4 {
            let angle = vy.atan2(vx) - self.heading;
            self.direction = if s.replica || s.attacking { angle } else { 0. };
        }
        let distance = if s.grounded { s.distance } else { 0. };
        let pace = (distance / dt.max(0.001)).min(14.);
        let blend = 1. - (-18. * dt).exp();
        self.speed += (pace - self.speed) * blend;
        self.moving += ((pace / 0.85).min(1.) - self.moving) * blend;
        // Absorb small frame-to-frame variations in predicted distance.
        // Carry at most 5 cm forward so dashes cannot keep feet cycling
        // after a stop. Additional speed goes into the lean.
        if distance > 0. {
            let stride = self.gait(length).stride;
            let step = (distance + self.pending).min(1.95 * stride * dt);
            self.pending = (distance + self.pending - step).min(0.05);
            let next = self.phase + step / stride;
            self.landed = heel_strike(self.phase, next);
            self.phase = next.fract();
        } else {
            self.pending = 0.;
        }
        if s.strike {
            self.attack_time = Some(0.);
        } else if let Some(t) = self.attack_time {
            self.attack_time = (t + dt < 0.40).then_some(t + dt);
        }
    }

    // Trim the two guard holds in the 2.2 s Slash clip. Reach the sweep in
    // the active swing and let the follow-through use the remaining cooldown.
    pub fn slash(&self) -> (f64, f64) {
        let Some(t) = self.attack_time else {
            return (0., 0.);
        };
        let weight = smooth(t / 0.075) * smooth((0.40 - t) / 0.16);
        let time = 0.54 + 3.4 * t.min(0.15) + 2.8 * (t - 0.15).max(0.);
        (weight, time)
    }

    pub fn gait(&self, length: f64) -> Gait {
        let run = smooth((self.speed - 1.15) / 3.45);
        let side = self.direction.sin().abs();
        let scale = length / 0.85;
        // Walk's feet cover 0.65 leg lengths in 61% of the cycle.
        // Running introduces flight between shorter periods of support.
        let contact = 0.65 * length + 0.33 * scale * run;
        let stride = (0.65 / 0.61 * length + 2.05 * scale * run) * (1. - 0.12 * side);
        Gait {
            phase: self.phase,
            direction: self.direction,
            fast: smooth((self.speed - 3.15) / 1.5) * 0.54,
            run,
            stride,
            scale,
            duty: contact * (1. - 0.23 * side) / stride,
            lean: 0.18 * run + 0.21 * smooth((self.speed - 5.) / 7.),
        }
    }
}

/// The gait starts at the right heel and reaches the left halfway through
/// the cycle. An update can cross at most one strike at the normal pose rate.
fn heel_strike(previous: f64, next: f64) -> Option<usize> {
    if previous < 0.5 && next >= 0.5 {
        Some(0)
    } else if next >= 1. {
        Some(1)
    } else {
        None
    }
}

pub struct Gait {
    pub phase: f64,
    pub run: f64,
    pub fast: f64,
    pub direction: f64,
    pub lean: f64,
    stride: f64,
    scale: f64,
    duty: f64,
}

impl Gait {
    pub fn pelvis(&self, rest: Vector3) -> Vector3 {
        let cycle = self.phase * TAU;
        let walk = 0.020 + 0.013 * (2. * cycle - 0.25).cos();
        let run = 0.068 + 0.035 * (2. * cycle - TAU * self.duty).cos();
        let drop = walk + (run - walk) * self.run;
        let sway = -(0.030 - 0.018 * self.run) * cycle.sin();
        rest + self.scale * Vector3::new(sway, -drop, 0.)
    }

    // Both the heel and toe pivots stay fixed in world space while loaded.
    // During recovery the heel lifts first and the knee carries the foot
    // through. Smoothstep gives matching velocities at toe-off and contact.
    fn foot(&self, phase: f64, height: f64, size: f64) -> (f64, f64, f64) {
        let swing = ((phase - self.duty) / (1. - self.duty)).max(0.);
        let toe = ((phase - self.duty - 0.05) / 0.43).clamp(-0.5, 0.5);
        let heel = (phase.min(1. - phase) / 0.24).min(0.5);
        let pitch =
            (0.52 + 0.46 * self.run) * (PI * toe).cos().powi(2) - 0.17 * (PI * heel).cos().powi(2);
        let pivot = if pitch > 0. { 0.197 } else { -0.074 } * size;
        let (sin, cos) = pitch.sin_cos();
        let arc = PI * (swing + self.run * 0.17 * (PI * swing).sin());
        let lift = self.scale * (0.06 + 0.32 * self.run) * arc.sin().powi(2);
        let y = pivot * sin + height * cos + lift;
        let z = (0.255 + 0.06 * self.run) * self.scale
            + self.stride * (smooth(swing) - phase)
            + pivot * (1. - cos)
            + height * sin;
        // Let the toes trail the shin as the heel comes up, then lift
        // them clear before the leg reaches forward for the next strike.
        let trailing = smooth(swing / 0.23) * smooth((0.74 - swing) / 0.43);
        (y, z, pitch + self.run * trailing * (1.14 - pitch))
    }
}

/// Local +Z-forward offsets from the unanimated rig.
pub struct Leg {
    pub socket: Vector3,
    pub thigh: Vector3,
    pub shin: Vector3,
    pub toe: Vector3,
}

impl Leg {
    pub fn length(&self) -> f64 {
        self.thigh.length() + self.shin.length()
    }

    /// Return an ankle target, its pitch and the weight of the ground
    /// constraint. Release the leg progressively during the swing.
    pub fn target(&self, gait: &Gait, rest: Vector3) -> (Vector3, f64, f64) {
        let phase = (gait.phase + if self.socket.x > 0. { 0.5 } else { 0. }).fract();
        let height = (rest + self.socket + self.thigh + self.shin).y;
        let (y, z, pitch) = gait.foot(phase, height, self.toe.length() / 0.145);
        let (side, front) = gait.direction.sin_cos();
        let width = self.socket.x * (1.05 - 0.23 * gait.run + side.abs() * 0.65);
        let ankle = Vector3::new(width + z * side, y, z * front);
        let release = ((phase - gait.duty) / (1. - gait.duty)).max(0.);
        let weight = 1. - (0.82 - 0.39 * gait.fast) * (PI * release).sin().powi(2);
        (ankle, pitch, weight)
    }

    pub fn solve(
        &self,
        ankle: Vector3,
        pitch: f64,
        hips: Vector3,
        rotation: Quaternion,
    ) -> [Quaternion; 3] {
        self.solve_with_knee(ankle, pitch, hips, rotation, 0.13)
    }

    /// Take a leg, with its foot and toes, from where the bank has it to where the gait has
    /// its foot, as far as that one holds it. Between the two a toe would often be in the
    /// floor as it leaves. Then the foot keeps its tilt, and the knee bends until it is not.
    pub fn plant(
        &self,
        joints: &mut [Quaternion; 4],
        (ankle, pitch, weight): (Vector3, f64, f64),
        hips: Vector3,
        rotation: Quaternion,
        rest: Vector3,
        floor: f64,
    ) {
        let target = self.solve(ankle, pitch, hips, rotation);
        for (joint, q) in joints.iter_mut().zip(target) {
            *joint = joint.slerp(q, weight);
        }
        let [hip, knee, foot, toe] = *joints;
        let upper = rotation * hip;
        let lower = upper * knee;
        let sole = lower * foot;
        let thigh = upper * self.thigh;
        let reach = rotation * self.socket + thigh + lower * self.shin;
        // The heel, the ball and the tip of a boot.
        let size = self.toe.length() / 0.145;
        let height = (rest + self.socket + self.thigh + self.shin).y;
        let under = Vector3::Y * -(height + self.toe.y);
        let heel = Vector3::new(0., -height, -0.074 * size);
        let tip = self.toe + toe * (under + Vector3::Z * (0.197 * size - self.toe.z));
        let low = [heel, self.toe + under, tip].map(|p| (sole * p).y);
        // Whichever of its edges the foot leans on.
        let edge = 0.045 * size * (sole * Vector3::X).y.abs();
        let low = low.into_iter().fold(0., f64::min) - edge;
        let under = floor - (hips + reach).y - low;
        if under > 0. {
            let reach = reach - rotation * self.socket + Vector3::Y * under;
            let (a, b) = (self.thigh.length(), self.shin.length());
            let (up, down) = bend(a, b, reach, thigh);
            let upper = Quaternion::from_rotation_arc(self.thigh.normalize(), up);
            let lower = Quaternion::from_rotation_arc(self.shin.normalize(), down);
            joints[0] = rotation.inverse() * upper;
            joints[1] = upper.inverse() * lower;
            joints[2] = lower.inverse() * sole;
        }
    }

    pub(crate) fn solve_with_knee(
        &self,
        ankle: Vector3,
        pitch: f64,
        hips: Vector3,
        rotation: Quaternion,
        out: f64,
    ) -> [Quaternion; 3] {
        let side = self.socket.x.signum();
        let reach = ankle - hips - rotation * self.socket;
        let (thigh, shin) = bend(
            self.thigh.length(),
            self.shin.length(),
            reach,
            Vector3::new(side * out, 0., 1.),
        );
        let upper = Quaternion::from_rotation_arc(self.thigh.normalize(), thigh);
        let lower = Quaternion::from_rotation_arc(self.shin.normalize(), shin);
        [
            rotation.inverse() * upper,
            upper.inverse() * lower,
            lower.inverse() * Quaternion::from_rotation_x(pitch),
        ]
    }
}

/// Unit directions for a two-segment limb with a preferred bend direction.
pub fn bend(a: f64, b: f64, reach: Vector3, pole: Vector3) -> (Vector3, Vector3) {
    let axis = reach.normalize_or(Vector3::Z);
    let distance = reach.length().clamp((a - b).abs() + 0.001, a + b - 0.001);
    let along = (a * a - b * b + distance * distance) / (2. * distance);
    let bend = (pole - axis * pole.dot(axis)).normalize_or(Vector3::X);
    let joint = axis * along + bend * (a * a - along * along).max(0.).sqrt();
    (joint.normalize(), (axis * distance - joint).normalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heel_strike_matches_gait_phase_and_respects_held_motion() {
        assert_eq!(heel_strike(0.49, 0.5), Some(0));
        assert_eq!(heel_strike(0.99, 1.02), Some(1));
        assert_eq!(heel_strike(0.5, 0.5), None);
        let mut motion = Motion {
            phase: 0.49,
            ..Motion::default()
        };
        let sample = |held, grounded| Sample {
            distance: 0.06,
            velocity: [2., 0.],
            face: 0.,
            held,
            grounded,
            attacking: false,
            replica: false,
            strike: false,
        };
        motion.advance(sample(false, true), 1. / 60., 0.85);
        assert_eq!(motion.landed, Some(0));
        motion.advance(sample(true, true), 1. / 60., 0.85);
        assert_eq!(motion.landed, None);
        motion.advance(sample(false, false), 1. / 60., 0.85);
        assert_eq!(motion.landed, None);
    }

    fn sample(distance: f64) -> Sample {
        Sample {
            distance,
            velocity: [5., 0.],
            face: 0.,
            held: false,
            grounded: true,
            attacking: false,
            replica: false,
            strike: false,
        }
    }

    #[test]
    fn steady_stride_tracks_metres_at_different_frame_rates() {
        for hz in [20, 30, 60, 120] {
            let dt = 1. / f64::from(hz);
            for speed in [1.2, 3., 5.] {
                let mut motion = Motion {
                    speed,
                    ..Default::default()
                };
                let stride = motion.gait(0.81).stride;
                for _ in 0..hz {
                    motion.advance(sample(speed * dt), dt, 0.81);
                }
                assert!((motion.phase - (speed / stride).fract()).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn whoever_turns_on_and_on_still_aims_where_they_look() {
        for turned in -100..=100 {
            let looks = PI / 2. + 0.21 * f64::from(turned);
            let aim = within_a_turn(looks);
            // `PitInput::yaw` holds up to 3.2.
            assert!(aim.abs() <= PI, "{looks} is sent as {aim}");
            assert!((aim.cos() - looks.cos()).hypot(aim.sin() - looks.sin()) < 1e-9);
        }
    }

    #[test]
    fn turn_uses_prediction_and_short_arc_but_respects_combat_aim() {
        let mut motion = Motion::default();
        let mut input = sample(0.08);
        input.face = PI - 0.1;
        input.velocity = [-5., -0.5];
        motion.advance(input, 0.016, 0.85);
        assert!((PI - 0.1..PI).contains(&motion.heading));
        let before = motion.heading;
        motion.advance(
            Sample {
                attacking: true,
                face: PI / 2.,
                ..sample(0.08)
            },
            0.016,
            0.85,
        );
        assert!(motion.heading < before && motion.heading > PI / 2.);
    }

    #[test]
    fn dash_is_bounded_and_stopping_or_leaving_ground_stops_steps() {
        let mut motion = Motion::default();
        motion.advance(sample(0.56), 0.04, 0.85);
        assert!((motion.phase - 1.95 * 0.04).abs() < 1e-6);
        assert!(motion.gait(0.85).lean > 0.18);
        let phase = motion.phase;
        for _ in 0..20 {
            motion.advance(sample(0.), 0.02, 0.85);
        }
        assert_eq!(motion.phase, phase);
        assert!(motion.moving < 0.01);
        motion.advance(
            Sample {
                grounded: false,
                ..sample(0.1)
            },
            0.02,
            0.85,
        );
        assert_eq!(motion.phase, phase);
    }

    #[test]
    fn hit_stop_freezes_both_stride_and_swing_before_recovery() {
        let mut motion = Motion::default();
        motion.advance(
            Sample {
                strike: true,
                ..sample(0.)
            },
            0.01,
            0.85,
        );
        for _ in 0..14 {
            motion.advance(sample(0.05), 0.01, 0.85);
        }
        let (weight, time) = motion.slash();
        assert_eq!(weight, 1.);
        assert!((0.97..1.08).contains(&time));
        let phase = motion.phase;
        motion.advance(
            Sample {
                held: true,
                ..sample(0.08)
            },
            0.05,
            0.85,
        );
        assert_eq!(motion.phase, phase);
        assert_eq!(motion.slash(), (weight, time));
        for _ in 0..27 {
            motion.advance(sample(0.05), 0.01, 0.85);
        }
        assert_eq!(motion.slash().0, 0.);
    }

    #[test]
    fn both_rigs_plant_the_heel_and_roll_over_a_stationary_toe() {
        for name in ["kael", "lyra"] {
            let (_, rest, [leg, _]) = crate::rig_fixture::player(name);
            let height = (rest + leg.socket + leg.thigh + leg.shin).y;
            for speed in [1.2, 2., 3., 4., 5.] {
                let motion = Motion {
                    speed,
                    ..Default::default()
                };
                let mut gait = motion.gait(leg.length());
                if gait.run == 0. {
                    assert!(gait.duty > 0.5);
                }
                if gait.run == 1. {
                    assert!(gait.duty < 0.5);
                }
                for i in 0..120 {
                    gait.phase = if i <= 60 {
                        f64::from(i) / 60. * gait.duty
                    } else {
                        gait.duty + f64::from(i - 60) / 60. * (1. - gait.duty)
                    };
                    let cycle = gait.phase * TAU;
                    let rotation = Quaternion::from_rotation_y(6_f64.to_radians() * cycle.cos())
                        * Quaternion::from_rotation_z(2_f64.to_radians() * cycle.sin());
                    let pelvis = gait.pelvis(rest);
                    let (target, pitch, _) = leg.target(&gait, rest);
                    let [hip, knee, ankle] = leg.solve(target, pitch, pelvis, rotation);
                    let upper = rotation * hip;
                    let lower = upper * knee;
                    let sole = lower * ankle;
                    let foot =
                        pelvis + rotation * leg.socket + upper * leg.thigh + lower * leg.shin;
                    let pivot = if (sole * Vector3::Z).y > 0. {
                        -0.074
                    } else {
                        0.197
                    } * leg.toe.length()
                        / 0.145;
                    let contact = foot + sole * Vector3::new(0., -height, pivot);
                    if i > 60 {
                        assert!(
                            contact.y >= -0.005,
                            "{name} {speed} m/s, sample {i}: foot below ground by {}",
                            -contact.y
                        );
                        continue;
                    }
                    let z = contact.z + gait.phase * gait.stride - pivot;
                    let target = (0.255 + 0.06 * gait.run) * gait.scale;
                    assert!(
                        contact.y.abs() < 0.005 && (z - target).abs() < 0.005,
                        "{name} {speed} m/s, sample {i}: y={}, z error={}",
                        contact.y,
                        z - target
                    );
                }
            }
        }
    }
}
