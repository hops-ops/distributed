//! Ground contacts and weight transfer for Vesper. World-space anchors
//! survive a turn of the rig or a change of room coordinates.
use super::{smooth, Gait, Leg, Quaternion as Q, Step, Vector3 as V};
use crate::motion_bank::Frame;
use std::f64::consts::FRAC_PI_2;

#[derive(Default)]
pub(crate) struct Support {
    origin: Option<V>,
    facing: Q,
    recent: V,
    carried: V,
    feet: [Option<V>; 2],
}

impl Support {
    pub fn active(&self) -> bool {
        self.origin.is_some()
    }

    pub fn advance(&mut self, origin: V, heading: f64, velocity: V, dt: f64, reduced: bool) {
        let origin = origin.with_y(0.);
        self.facing = Q::from_rotation_y(heading + FRAC_PI_2);
        // Discard large network corrections at the same threshold as pose::Motion.
        let reset = self
            .origin
            .replace(origin)
            .is_none_or(|old| old.distance(origin) >= 0.75);
        if reset {
            self.feet = Default::default();
        }
        if reset || reduced {
            self.recent = velocity;
            self.carried = velocity;
            return;
        }
        // The difference of two filtered velocities peaks shortly after
        // push-off, then eases to zero even during a sustained sprint.
        // Differentiating consecutive samples would amplify network jitter.
        self.recent = velocity.lerp(self.recent, (-28. * dt).exp());
        self.carried = velocity.lerp(self.carried, (-6.5 * dt).exp());
    }

    /// Lower the hips under load, tilt into acceleration and keep the gaze
    /// mostly level. Return the amount of support needed after a sudden stop.
    pub fn balance(&self, body: &mut Frame, weight: f64) -> f64 {
        if !self.active() || weight <= 0. {
            return 0.;
        }
        let shift = self.facing.inverse()
            * ((self.recent - self.carried) / 2.2).clamp_length_max(1.)
            * weight;
        let load = shift.length();
        if load < 0.001 {
            return 0.;
        }
        let pitch = shift.z * if shift.z > 0. { 0.37 } else { 0.23 };
        let bank = -0.31 * shift.x;
        let tilt = |t| Q::from_rotation_z(bank * t) * Q::from_rotation_x(pitch * t);
        body.hips += V::new(0.064 * shift.x, -0.082 * load, 0.056 * shift.z);
        body.q[0] = tilt(0.32) * body.q[0];
        body.q[1] = tilt(0.68) * body.q[1];
        body.q[4] = tilt(0.72).inverse() * body.q[4];
        for (arm, side) in [(7, -1.), (11, 1.)] {
            let spread = side * 0.085 * load - bank * 0.45;
            body.q[arm] = Q::from_rotation_z(spread) * body.q[arm];
        }
        load
    }

    /// Solve the knee all the way to the floor while the hips are loaded.
    /// Fading the solution with the stride sinks both feet during braking.
    pub fn weight(&self, amount: f64) -> f64 {
        if self.active() {
            smooth(amount / 0.1)
        } else {
            amount
        }
    }

    /// Hold each sole in world space through contact, letting the ankle
    /// pivot around the heel or toe. Resolve the two legs together so
    /// the recovering knee can make room as the body turns over a foot.
    pub fn steps(
        &mut self,
        legs: [&Leg; 2],
        gait: &Gait,
        rest: V,
        scale: V,
        moving: f64,
    ) -> [Step; 2] {
        let mut pair = legs.map(|leg| leg.target(gait));
        let Some(origin) = self.origin else {
            return pair;
        };
        let mut shift = 0.;
        for (i, anchor) in self.feet.iter_mut().enumerate() {
            let other = pair[1 - i].swing;
            let step = &mut pair[i];
            if moving < 0.03 || step.swing >= 0.6 {
                *anchor = None;
                continue;
            }
            let sole = step.sole.with_y(0.);
            if step.swing == 0. {
                anchor.get_or_insert_with(|| origin + self.facing * (sole * scale));
            }
            let Some(at) = *anchor else { continue };
            let locked = self.facing.inverse() * (at - origin) / scale;
            let mut correction = (locked - sole).clamp_length_max(0.52);
            let weight = (1. - smooth(step.swing / 0.6)) * smooth(moving / 0.55);

            // Reserve space for the other boot. Carry both feet past
            // the centre line only while the other leg can swing clear.
            let side = legs[i].socket.x.signum();
            let clearance = (0.055 - side * sole.x).min(0.);
            let extra = (clearance - side * correction.x).max(0.);
            let room = smooth(other / 0.32) * smooth((1. - other) / 0.32);
            shift -= side * extra.min(0.15) * room * weight;
            correction.x += side * extra;
            let offset = correction * weight;
            step.sole += offset;
            // When a turn pulls the boot away from the recorded swing,
            // favour the solved leg until the two paths meet again.
            step.weight += (1. - step.weight) * smooth(offset.length() / 0.24);
        }
        // Finish the recovery step even when the distance clock stops.
        for (step, leg) in pair.iter_mut().zip(legs) {
            step.sole.x += shift;
            step.sole = leg.rest_ankle(rest).with_y(0.).lerp(step.sole, moving);
            step.pitch *= moving;
            step.weight = 1. - moving * (1. - step.weight);
        }
        pair
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locomotion::Motion;
    use crate::rig_fixture::player;

    fn neutral() -> Frame {
        Frame {
            hips: V::ZERO,
            q: [Q::IDENTITY; 22],
        }
    }

    #[test]
    fn acceleration_loads_the_legs_and_the_gaze_counterbalances_the_torso() {
        // Face +X. These are a start, a full stop and cuts in either direction.
        for (from, to, axis) in [
            (V::ZERO, V::X, V::Z),
            (V::X, V::ZERO, -V::Z),
            (V::X, -V::Z, V::X),
            (V::X, V::Z, -V::X),
        ] {
            for hz in [30, 60, 120] {
                let mut support = Support::default();
                let dt = 1. / f64::from(hz);
                support.advance(V::ZERO, 0., from * 5., dt, false);
                assert_eq!(support.balance(&mut neutral(), 1.), 0.);
                let step = |i: i32| to * (5. * dt * f64::from(i));
                for i in 1..=hz / 10 {
                    support.advance(step(i), 0., to * 5., dt, false);
                }
                let mut body = neutral();
                let load = support.balance(&mut body, 1.);
                let torso = body.q[0] * body.q[1];
                let gaze = torso * body.q[4];
                assert!(load > 0.85 && body.hips.y < -0.065);
                assert!(body.hips.dot(axis) > 0.03);
                assert!((torso * V::Y).dot(axis) > 0.16);
                assert!((gaze * V::Y).dot(V::Y) > 0.98);
                assert_eq!(support.balance(&mut neutral(), 0.), 0.);
                for i in hz / 10 + 1..=2 * hz {
                    support.advance(step(i), 0., to * 5., dt, false);
                }
                assert_eq!(support.balance(&mut neutral(), 1.), 0.);
            }
        }
    }

    #[test]
    fn a_loaded_sole_stays_in_world_space_through_a_turn_and_room_boundary() {
        for name in ["kael", "lyra"] {
            let (_, rest, legs) = player(name);
            let mut gait = Motion::default().gait(legs[0].length());
            let mut support = Support::default();
            let scale = V::new(1.08, 0.95, 1.11);
            let mut anchor = None;
            for frame in 0..7 {
                let t = f64::from(frame) / 6.;
                let at = V::new(19.92 + t * 0.48, 0., -0.01 * t);
                let heading = 0.21 * t;
                support.advance(at, heading, V::X, 0.02, false);
                gait.phase = 0.18 * t;
                let [step, _] = support.steps(legs.each_ref(), &gait, rest, scale, 1.);
                let sole = step.sole;
                let world = at + Q::from_rotation_y(heading + FRAC_PI_2) * (scale * sole);
                let drift = world - *anchor.get_or_insert(world);
                assert!(
                    drift.with_y(0.).length() < 1e-6,
                    "{name}, frame {frame}: {drift}"
                );
            }
            gait.phase = 0.92;
            let before = legs[0].target(&gait).sole;
            let [lifted, _] = support.steps(legs.each_ref(), &gait, rest, scale, 1.);
            assert_eq!(lifted.sole, before);
        }
    }

    #[test]
    fn the_swinging_knee_makes_room_for_a_quarter_turn_over_either_boot() {
        for name in ["kael", "lyra"] {
            let (_, rest, legs) = player(name);
            let mut gait = Motion {
                speed: 5.,
                ..Default::default()
            }
            .gait(legs[0].length());
            for (lead, sign) in [(0, -1.), (1, 1.)] {
                let mut support = Support::default();
                let mut anchor = None;
                let radius = 0.48;
                for i in 0..=12 {
                    let angle = FRAC_PI_2 * f64::from(i) / 12.;
                    let at = radius * V::new(angle.sin(), 0., sign * (angle.cos() - 1.));
                    let heading = sign * angle;
                    let velocity = V::new(heading.cos(), 0., -heading.sin()) * 5.;
                    support.advance(at, heading, velocity, radius * FRAC_PI_2 / 60., false);
                    gait.phase = lead as f64 * 0.5 + radius * angle / gait.stride;
                    let steps = support.steps(legs.each_ref(), &gait, rest, V::ONE, 1.);
                    let leg = &legs[lead];
                    let ankle = leg.ankle(&steps[lead], leg.rest_ankle(rest).y);
                    let fitted = leg.limit_reach(ankle, gait.pelvis(rest), Q::IDENTITY);
                    assert!(fitted.distance(ankle) < 1e-6);
                    let world = at + support.facing * steps[lead].sole;
                    let drift = world - *anchor.get_or_insert(world);
                    // As the free knee lifts, allow a tenth of a millimetre.
                    assert!(drift.length() < 0.0001, "{name} {heading}: {drift}");
                    assert!(steps[1].sole.x - steps[0].sole.x > 0.12);
                }
            }
        }
    }

    #[test]
    fn a_reversal_shortens_an_unreachable_step_along_the_floor() {
        for name in ["kael", "lyra"] {
            let (_, rest, legs) = player(name);
            let hips = rest - V::Y * 0.055;
            let rotation = Q::from_rotation_z(0.12);
            for leg in legs {
                let stance = leg.rest_ankle(rest);
                let socket = hips + rotation * leg.socket;
                let behind = stance - V::Z * 0.78;
                assert!(socket.distance(behind) > leg.length());
                let ankle = leg.limit_reach(behind, hips, rotation);
                assert_eq!(ankle.y, stance.y);
                assert!(ankle.z > behind.z && ankle.z < stance.z);
                assert!((socket.distance(ankle) - leg.length()).abs() < 0.002);
            }
        }
    }

    #[test]
    fn braking_finishes_a_swing_even_after_the_distance_clock_stops() {
        for name in ["kael", "lyra"] {
            let (_, rest, legs) = player(name);
            let mut support = Support::default();
            let motion = Motion {
                speed: 5.,
                phase: 0.58,
                ..Default::default()
            };
            let gait = motion.gait(legs[0].length());
            support.advance(V::ZERO, 0., V::X * 5., 0.05, false);
            for _ in 0..4 {
                support.advance(V::ZERO, 0., V::ZERO, 0.05, false);
            }
            let load = support.balance(&mut neutral(), 1.);
            assert!((0.1..0.8).contains(&load));
            assert_eq!(support.weight(load), 1.);
            let steps = support.steps(legs.each_ref(), &gait, rest, V::ONE, 0.);
            for (leg, step) in legs.iter().zip(steps) {
                let stance = leg.rest_ankle(rest);
                assert_eq!(leg.ankle(&step, stance.y), stance);
                assert_eq!((step.pitch, step.weight), (0., 1.));
            }
            assert_eq!(support.weight(0.), 0.);
        }
    }

    #[test]
    fn corrections_reset_support_and_reduced_motion_suppresses_the_lean() {
        let (_, rest, legs) = player("kael");
        let gait = Motion::default().gait(legs[0].length());
        let mut support = Support::default();
        for (origin, velocity, reduced) in [
            (V::ZERO, V::ZERO, false),
            (V::X, V::X * 5., false),
            (V::X, -V::Z * 5., true),
        ] {
            support.advance(origin, 0., velocity, 0.03, reduced);
            let initial = legs[0].target(&gait).sole;
            let [step, _] = support.steps(legs.each_ref(), &gait, rest, V::ONE, 1.);
            assert!(step.sole.distance(initial) < 1e-9);
            assert_eq!(support.balance(&mut neutral(), 1.), 0.);
        }
    }
}
