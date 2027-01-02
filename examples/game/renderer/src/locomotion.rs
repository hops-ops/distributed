//! Vesper moves in metres. One cycle runs from a right heel strike to
//! the next right heel strike, with the left foot half a cycle behind.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion, Vector3};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Quaternion, DVec3 as Vector3};
use std::f64::consts::{PI, TAU};

mod support;
pub(crate) mod transition;
pub(crate) use support::Support;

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
            let bearing = if s.replica || s.attacking {
                within_a_turn(vy.atan2(vx) - self.heading)
            } else {
                0.
            };
            // Redirect the next step without snapping a leg across the body.
            // A stationary player can start in any direction immediately.
            let delta = within_a_turn(bearing - self.direction);
            self.direction = if self.moving < 0.05 {
                bearing
            } else {
                within_a_turn(self.direction + delta.clamp(-16. * dt, 16. * dt))
            };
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
            // Side steps cover less ground. Allow a quicker shuffle so a
            // short player can still keep up with full-speed strafing.
            let cadence = 1.95 + 0.65 * self.direction.sin().abs();
            let step = (distance + self.pending).min(cadence * stride * dt);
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

    pub fn run(&self) -> f64 {
        smooth((self.speed - 1.15) / 3.45)
    }

    pub fn gait(&self, length: f64) -> Gait {
        let run = self.run();
        let (side, front) = self.direction.sin_cos();
        let side = side.abs();
        let back = (-front).max(0.);
        let scale = length / 0.85;
        // Walk's feet cover 0.65 leg lengths in 61% of the cycle.
        // A shuffle takes shorter, wider steps so the trailing boot can
        // gather under the hips without crossing the leading leg.
        let longitudinal = 0.65 * length + 0.33 * scale * run - (0.05 + 0.18 * run) * scale * back;
        let lateral = (0.35 + 0.095 * run) * scale;
        let contact = longitudinal + (lateral - longitudinal) * side;
        let stride =
            (0.65 / 0.61 * length + 2.05 * scale * run) * (1. - (0.26 - 0.06 * run) * side);
        Gait {
            phase: self.phase,
            direction: self.direction,
            fast: smooth((self.speed - 3.15) / 1.5) * 0.54,
            run,
            stride,
            scale,
            duty: contact / stride,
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
        let drop = walk
            + (run - walk) * self.run
            + self.direction.sin().abs() * (0.065 - 0.026 * self.run);
        let sway = -(0.030 - 0.018 * self.run) * cycle.sin();
        rest + self.scale * Vector3::new(sway, -drop, 0.)
    }

    /// Add the run to the fitted walk in shoulder space. The sword needs
    /// its own steady wrist. With free hands, let the wrist follow the
    /// forearm and open the elbows for balance during lateral steps.
    pub fn carry(&self, body: &mut crate::motion_bank::Frame, weight: f64, free: bool) {
        if weight < 0.001 {
            return;
        }
        let lean = self.lean * weight;
        body.q[1] = Quaternion::from_rotation_x(lean) * body.q[1];
        body.q[4] = Quaternion::from_rotation_x(-0.78 * lean) * body.q[4];
        let pump = weight * self.run;
        let (side, front) = self.direction.sin_cos();
        let lateral = side.abs();
        let beat = (TAU * self.phase - 0.21).cos();
        for (start, sign) in [(7, -1.), (11, 1.)] {
            let swing = -sign * beat;
            let angles = if free {
                // Cancel the walk's forward swing on a shuffle and reverse
                // it on a backpedal. The opposite hand leads the knee.
                let arm = 0.18 + 0.14 * lateral + (0.44 * front - 0.26) * swing;
                let fore = -1.18 + 0.17 * lateral + (0.64 * front - 0.22) * swing;
                [arm, fore, fore + 0.02]
            } else {
                [
                    0.20 + 0.18 * swing,
                    -0.61 + 0.05 * swing,
                    -0.09 - 0.17 * swing,
                ]
            };
            // Convert absolute pitches to offsets around each joint's
            // local axis. The bind arms point diagonally on both rigs.
            let mut parent = Quaternion::IDENTITY;
            let mut previous = 0.;
            for (q, pitch) in body.q[start..start + 3].iter_mut().zip(angles) {
                let angle = pitch * pump - lean;
                let original = parent * *q;
                *q = parent.inverse() * Quaternion::from_rotation_x(angle - previous) * original;
                parent = original;
                previous = angle;
            }
            if free {
                body.q[start] =
                    Quaternion::from_rotation_z(sign * 0.32 * pump * lateral) * body.q[start];
            }
        }
    }

    // Heel first going forward, ball first backing up. The boot always
    // rolls along its own axis, even when travelling diagonally.
    fn foot(&self, phase: f64) -> Step {
        let (side, front) = self.direction.sin_cos();
        let swing = ((phase - self.duty) / (1. - self.duty)).max(0.);
        let toe = ((phase - self.duty - 0.05) / 0.43).clamp(-0.5, 0.5);
        let heel = (phase.min(1. - phase) / 0.24).min(0.5);
        let push = (PI * toe).cos().powi(2);
        let strike = (PI * heel).cos().powi(2);
        let trailing = smooth(swing / 0.23) * smooth((0.74 - swing) / 0.43);
        let forward = front.max(0.);
        let mut pitch = forward * ((0.52 + 0.46 * self.run) * push - 0.17 * strike)
            + (-front).max(0.) * (0.27 * strike - 0.11 * push);
        pitch += self.run * trailing * (0.32 + 0.82 * forward - pitch);
        let arc = PI * (swing + self.run * 0.17 * (PI * swing).sin());
        let lift = self.scale * (0.06 + (0.105 + 0.15 * forward) * self.run) * arc.sin().powi(2);
        let span = self.duty * self.stride;
        let start = 0.5 * span + forward * ((0.255 + 0.06 * self.run) * self.scale - 0.5 * span);
        let z = front * (start + self.stride * (smooth(swing) - phase));
        // The forward swing can overtake the hip. Across the body use
        // only the span between takeoff and the next plant.
        let x = side
            * if phase <= self.duty {
                0.5 * span - self.stride * phase
            } else {
                span * (smooth(swing) - 0.5)
            };
        // Only blend the captured swing back in once the sole clears the floor.
        let release = (0.10 + 0.28 * forward) * (PI * swing).sin().powi(2) * smooth(lift / 0.10);
        Step {
            sole: Vector3::new(x, lift, z),
            pitch,
            weight: 1. - release,
            swing,
        }
    }
}

pub(crate) struct Step {
    pub sole: Vector3,
    pub pitch: f64,
    pub weight: f64,
    swing: f64,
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

    pub fn rest_ankle(&self, rest: Vector3) -> Vector3 {
        rest + self.socket + self.thigh + self.shin
    }

    /// Keep the two legs half a stride apart.
    fn target(&self, gait: &Gait) -> Step {
        let phase = (gait.phase + if self.socket.x > 0. { 0.5 } else { 0. }).fract();
        let mut step = gait.foot(phase);
        let width = self.socket.x * (1.05 - 0.23 * gait.run);
        step.sole.x += width
            + self.socket.x.signum()
                * (0.15 + 0.024 * gait.run)
                * gait.scale
                * gait.direction.sin().abs();
        step
    }

    /// Roll around the loaded heel or toe *after* blending the pitch.
    /// Interpolating ankle positions cuts through the floor when braking.
    pub fn ankle(&self, step: &Step, height: f64) -> Vector3 {
        let pivot = if step.pitch > 0. { 0.197 } else { -0.074 } * self.toe.length() / 0.145;
        let (sin, cos) = step.pitch.sin_cos();
        step.sole
            + Vector3::new(
                0.,
                pivot * sin + height * cos,
                pivot * (1. - cos) + height * sin,
            )
    }

    /// A sudden turn can put the anchor beyond a straight leg. Shorten
    /// the step horizontally before sampling the terrain under the boot.
    pub fn limit_reach(&self, ankle: Vector3, hips: Vector3, rotation: Quaternion) -> Vector3 {
        let socket = hips + rotation * self.socket;
        let delta = ankle - socket;
        let length = self.length() - 0.001;
        if delta.length_squared() > length * length {
            let span = (length * length - delta.y * delta.y).max(0.).sqrt();
            let planar = delta.with_y(0.).clamp_length_max(span);
            (socket + planar).with_y(ankle.y)
        } else {
            ankle
        }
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
    // A physical hinge cannot fold both bones back onto each other.
    // Leave room at extension too, so the pole continues to define a plane.
    let span = |angle: f64| (a * a + b * b + 2. * a * b * angle.cos()).sqrt();
    let distance = reach
        .length()
        .clamp(span(2.44), (a + b - 0.001).max(span(2.44)));
    let along = (a * a - b * b + distance * distance) / (2. * distance);
    let perpendicular = pole - axis * pole.dot(axis);
    let bend = if perpendicular.length_squared() < 1e-12 {
        axis.any_orthonormal_vector()
    } else {
        perpendicular.normalize()
    };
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

    #[test]
    fn a_parallel_pole_does_not_collapse_the_hinge() {
        for axis in [Vector3::X, Vector3::new(1., 2., 3.).normalize()] {
            for pole in [axis, -axis, Vector3::ZERO] {
                let (a, b) = bend(0.31, 0.27, axis * 0.33, pole);
                assert!((a * 0.31 + b * 0.27).distance(axis * 0.33) < 1e-8);
                assert!(a.cross(b).length() > 0.5);
            }
        }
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
    fn a_free_wrist_follows_the_forearm_and_the_opposite_hand_leads() {
        use crate::motion_bank::Clip;
        use crate::rig_fixture::{hand, player};

        for name in ["kael", "lyra"] {
            let (rig, rest, legs) = player(name);
            for direction in [0., PI] {
                let motion = Motion {
                    direction,
                    speed: 5.,
                    ..Default::default()
                };
                let mut gait = motion.gait(legs[0].length());
                for (phase, lead) in [(0., 1.), (0.5, -1.)] {
                    gait.phase = phase;
                    let mut body = Clip::Walk.sample(phase);
                    let original = body.q;
                    gait.carry(&mut body, 0., true);
                    assert_eq!(body.q, original);
                    gait.carry(&mut body, 1., true);
                    let [right, left] = [0, 1].map(|i| hand(&rig, i, &body, rest).0);
                    assert!(
                        (left.z - right.z) * lead * direction.cos() > 0.15,
                        "{name} at {phase}, heading {direction}: {right}, {left}"
                    );
                    assert!(rig.fore[0].angle_between(body.q[9] * rig.knuckle) < 0.2);
                }
            }
        }
    }

    #[test]
    fn both_rigs_gather_the_trailing_boot_without_crossing_or_scuffing() {
        use crate::motion_bank::Clip;

        for name in ["kael", "lyra"] {
            let (_, rest, legs) = crate::rig_fixture::player(name);
            for speed in [1.2, 1.8, 3., 4., 5.] {
                for heading in -6..=6 {
                    let motion = Motion {
                        direction: f64::from(heading) * PI / 6.,
                        speed,
                        ..Default::default()
                    };
                    let mut gait = motion.gait(legs[0].length());
                    for i in 0..120 {
                        gait.phase = f64::from(i) / 120.;
                        let pose = Clip::stride(gait.phase, gait.direction, gait.run, gait.fast);
                        let hips =
                            gait.pelvis(rest) + Vector3::X * pose.hips.x.clamp(-0.05, 0.05) * 0.30;
                        let rotation = Quaternion::IDENTITY.slerp(pose.q[0], 0.68);
                        let ankles = [0, 1].map(|k| {
                            let leg = &legs[k];
                            let step = leg.target(&gait);
                            let height = leg.rest_ankle(rest).y;
                            let target = leg.limit_reach(leg.ankle(&step, height), hips, rotation);
                            let ik = leg.solve(target, step.pitch, hips, rotation);
                            let mut joint = rotation;
                            let mut at = hips + rotation * leg.socket;
                            for (i, segment) in
                                [leg.thigh, leg.shin, Vector3::ZERO].into_iter().enumerate()
                            {
                                joint *= pose.q[14 + k * 4 + i].slerp(ik[i], step.weight);
                                at += joint * segment;
                            }
                            let low = [-0.074, 0.197].map(|z| {
                                let pivot = z * leg.toe.length() / 0.145;
                                (at + joint * Vector3::new(0., -height, pivot)).y
                            });
                            let sole = low[0].min(low[1]);
                            assert!(
                                sole >= -0.005 && (step.swing > 0. || sole < 0.005),
                                "{name} {speed} m/s, heading {heading}/12, frame {i}, sole {sole}"
                            );
                            at
                        });
                        let [right, left] = ankles;
                        assert!(
                            right.x < left.x && right.distance(left) > 0.12,
                            "{name} {speed} m/s, heading {heading}/12, frame {i}: {ankles:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reversing_a_strafe_redirects_the_next_step_without_turning_the_aim() {
        let (_, rest, legs) = crate::rig_fixture::player("lyra");
        for hz in [20, 30, 60, 120] {
            let dt = 1. / f64::from(hz);
            let mut motion = Motion::default();
            let mut support = Support::default();
            let mut origin = Vector3::ZERO;
            let mut previous = 0.;
            for i in 0..2 * hz {
                let side = if i < hz { 5. } else { -5. };
                let input = Sample {
                    velocity: [0., side],
                    replica: true,
                    ..sample(5. * dt)
                };
                motion.advance(input, dt, 0.75);
                let velocity = -Vector3::Z * side;
                origin += velocity * dt;
                support.advance(origin, motion.heading, velocity, dt, false);
                assert_eq!(motion.heading, 0.);
                let gait = motion.gait(0.75);
                let [right, left] = support
                    .steps(legs.each_ref(), &gait, rest, Vector3::ONE, motion.moving)
                    .map(|step| step.sole);
                assert!(left.x > right.x, "{hz} Hz, frame {i}: {right}, {left}");
                if i > 0 {
                    assert!(within_a_turn(gait.direction - previous).abs() <= 16. * dt + 1e-9);
                }
                if i == hz - 1 || i == 2 * hz - 1 {
                    assert!((gait.direction.sin() - side.signum()).abs() < 1e-6);
                    assert!(motion.pending < 1e-5);
                }
                previous = gait.direction;
            }
        }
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
                    let step = leg.target(&gait);
                    let target = leg.ankle(&step, height);
                    let [hip, knee, ankle] = leg.solve(target, step.pitch, pelvis, rotation);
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
