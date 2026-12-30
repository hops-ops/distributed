//! The exterior handle, foot rail, inside pull and rudder pedals are real
//! points on the aircraft. Both Vesper rigs solve to them in metres. The
//! animation plays in reverse on departure, including the step to ground.
use super::{hinge, ramp, seat, v, Kind, V};

/// The selector springs back to RUN once the starter has caught. Use
/// replicated shaft speed so observers see the same sequence, including a
/// cancelled start. Both engines pass through this range before idle.
#[derive(Clone, Copy, Default)]
pub struct Ignition {
    pub reach: f64,
    pub angle: f64,
}

impl Ignition {
    pub fn at(pilot: game_sim::mobpit::airfield::Pilot) -> Self {
        use game_sim::mobpit::airfield::Phase;
        let speed = f64::from(pilot.rpm);
        let (reach, angle) = match pilot.phase {
            Phase::Boarding | Phase::Cold | Phase::Exiting => (1., 0.),
            Phase::Running if pilot.systems.cut => (0., 0.),
            Phase::Running => (
                1. - ramp(20., 56., speed),
                1.28 * ramp(0., 14., speed) - 0.49 * ramp(16., 26., speed),
            ),
            Phase::Stopping => (1. - ramp(18., 58., speed), 0.79 * ramp(0., 18., speed)),
            _ => (0., 0.),
        };
        Self { reach, angle }
    }

    pub fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            reach: self.reach + (other.reach - self.reach) * t,
            angle: self.angle + (other.angle - self.angle) * t,
        }
    }
}

fn arch(t: f64) -> f64 {
    4. * t * (1. - t)
}

pub fn jamb(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(-0.175, 1.684, 1.108),
        Kind::Plane => v(-0.566, 1.627, 0.719),
    }
}

#[derive(Clone, Copy)]
pub struct Climb {
    pub kind: Kind,
    pub t: f64,
    /// Actual position of the player when the room accepted their claim.
    pub from: V,
}

impl Climb {
    fn heli(self) -> bool {
        self.kind == Kind::Helicopter
    }
    fn waiting(self) -> V {
        if self.heli() {
            v(-0.305, 0., 1.665)
        } else {
            v(-0.434, 0., 1.61)
        }
    }
    fn step(self, side: f64) -> V {
        if self.heli() {
            v(0.37 - side * 0.144, 0.373, 1.261)
        } else {
            v(0.304 - side * 0.131, 0.497, 0.96)
        }
    }

    pub fn door(self) -> f64 {
        ramp(0.155, 0.371, self.t) * (1. - ramp(0.71, 0.929, self.t))
    }

    pub fn yaw(self) -> f64 {
        let mouth = 1.51 + 0.138 * arch(ramp(0.129, 0.39, self.t));
        mouth * (1. - ramp(0.445, 0.771, self.t))
    }

    pub fn duck(self) -> f64 {
        ramp(0.24, 0.40, self.t) * (1. - ramp(0.59, 0.82, self.t))
    }

    /// Follow the head over the tread and under the top seal. The
    /// pilot looks down at the latch, through the opening and back at
    /// the inside pull. The return trip follows this same curve.
    pub fn view(self) -> (V, f64, f64) {
        let t = self.t;
        let duck = self.duck();
        let yaw = self.yaw();
        let shoulder = 0.09 + 0.214 * duck;
        let head = self.hips(0.94)
            + v(
                shoulder * yaw.cos(),
                0.68 - 0.092 * duck,
                -shoulder * yaw.sin(),
            );
        let settle = ramp(0.61, 0.94, t);
        let latch = ramp(0., 0.146, t) * (1. - ramp(0.185, 0.36, t));
        let step = ramp(0.20, 0.39, t) * (1. - ramp(0.47, 0.73, t));
        let pull = ramp(0.608, 0.794, t) * (1. - ramp(0.835, 1., t));
        let look =
            yaw - if self.heli() { 0.447 } else { 0.189 } * latch - 0.305 * step - 0.666 * pull;
        let pitch = -0.203 - 0.355 * latch - 0.406 * step - 0.286 * pull;
        (head.lerp(super::eye(self.kind), settle), look, pitch)
    }

    pub fn hips(self, standing: f64) -> V {
        let t = self.t;
        let seat = seat(self.kind);
        let approach = self.from.lerp(self.waiting(), ramp(0., 0.167, t));
        let dip = 0.038 * arch(ramp(0., 0.19, t)) + 0.095 * arch(ramp(0.225, 0.447, t));
        let wait = approach + V::Y * (standing - dip);
        let forward = if self.heli() {
            v(0.207, standing - 0.091, 1.568)
        } else {
            v(0.019, standing - 0.084, 1.391)
        };
        let reach = wait.lerp(forward, ramp(0.274, 0.422, t));
        let step = if self.heli() {
            v(0.387, 1.094, 1.23)
        } else {
            v(0.178, 1.137, 0.935)
        };
        let lift = reach.lerp(step, ramp(0.397, 0.548, t));
        let sill = seat + v(0.047, 0.06, if self.heli() { 0.305 } else { 0.221 });
        let turn = lift.lerp(sill, ramp(0.517, 0.715, t));
        turn.lerp(seat, ramp(0.699, 0.894, t))
    }

    /// Sole centre. Lead with the left foot, then transfer the weight onto
    /// the tread before the other foot comes off the ground. Cross the
    /// high sill one foot at a time and rest both shoes on the pedals.
    pub fn sole(self, side: f64) -> (V, f64) {
        let lead = side > 0.;
        let t = self.t;
        let stride = if lead {
            ramp(0., 0.12, t)
        } else {
            ramp(0.096, 0.23, t)
        };
        let offset = v(-side * 0.118, 0., 0.);
        let wait = self.from.lerp(self.waiting(), stride) + offset + V::Y * (0.112 * arch(stride));
        let walk = ramp(0.244, 0.373, t);
        let plant = if self.heli() {
            v(0.371, 0., 1.607)
        } else {
            v(0.224, 0., 1.422)
        };
        let trail = if lead {
            wait
        } else {
            wait.lerp(plant, walk) + V::Y * (0.114 * arch(walk))
        };
        let rise = if lead {
            ramp(0.259, 0.409, t)
        } else {
            ramp(0.399, 0.55, t)
        };
        let high = trail.lerp(self.step(side), rise) + V::Y * (0.104 * arch(rise));
        let enter = if lead {
            ramp(0.522, 0.724, t)
        } else {
            ramp(0.628, 0.827, t)
        };
        let height = if self.heli() { 0.679 } else { 0.756 };
        let pedal = seat(self.kind).with_y(height) + v(0.582, 0., -side * 0.108);
        let mut sole = high.lerp(pedal, enter);
        sole.y += arch(enter) * if self.heli() { 0.202 } else { 0.164 };
        let angle = 0.21 * arch(rise) + 0.142 * arch(enter) - 0.212 * enter;
        (sole, angle)
    }

    /// A fixed handhold just aft of the door, and two latches attached
    /// to its moving leaf. Work in the same hinge space as the geometry.
    pub fn hand(self, side: f64, panel: V) -> V {
        let t = self.t;
        let seat = seat(self.kind);
        if side > 0. {
            let rail = if self.heli() {
                v(seat.x - 0.063, 2.129, 0.755)
            } else {
                v(seat.x - 0.063, 1.991, 0.506)
            };
            return jamb(self.kind)
                .lerp(rail, ramp(0.422, 0.574, t))
                .lerp(panel, ramp(0.584, 0.794, t));
        }
        let outer = if self.heli() {
            v(0.135, 1.151, 1.093)
        } else {
            v(-0.265, 1.174, 0.76)
        };
        let pin = hinge(self.kind);
        let inside = pin
            + if self.heli() {
                v(-0.39, -0.132, -0.024)
            } else {
                v(-0.39, -0.129, -0.043)
            };
        // Let go of the exterior handle as the trailing edge passes.
        // Guide the hand around the seal before taking the inner pull.
        // Interpolating directly between handles would cut through the leaf.
        let edge = outer - V::X * 0.235;
        let around = ramp(0.204, 0.337, t);
        let loose = edge
            + v(
                -0.056 - 0.081 * arch(around),
                0.045 * arch(around),
                0.057 - 0.262 * around,
            );
        let attached = outer
            .lerp(loose, ramp(0.168, 0.243, t))
            .lerp(inside, ramp(0.322, 0.548, t))
            - pin;
        let (s, c) = (1.22 * self.door()).sin_cos();
        let target = pin
            + v(
                c * attached.x + s * attached.z,
                attached.y,
                c * attached.z - s * attached.x,
            );
        target.lerp(panel, ramp(0.851, 0.997, t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pilot_holds_the_selector_through_start_and_returns_to_the_controls_by_idle() {
        use game_sim::mobpit::airfield::{Phase, Pilot};
        let ignition = |phase, rpm| {
            Ignition::at(Pilot {
                phase,
                rpm,
                ..Pilot::default()
            })
        };
        let cold = ignition(Phase::Cold, 0);
        let start = ignition(Phase::Running, 15);
        let idle = ignition(Phase::Running, 58);
        assert_eq!(cold.reach, 1.);
        assert_eq!(cold.angle, 0.);
        assert_eq!(start.reach, 1.);
        assert!(start.angle > idle.angle && idle.angle > 0.);
        assert_eq!(idle.reach, 0.);
        assert_eq!(ignition(Phase::Stopping, 18).reach, 1.);
        assert_eq!(ignition(Phase::Stopping, 0).angle, 0.);
        assert_eq!(cold.lerp(idle, 0.5).reach, 0.5);
    }
    #[test]
    fn the_pilot_turns_into_the_seat_after_reaching_around_the_door() {
        for (kind, rear) in [(Kind::Helicopter, -0.10), (Kind::Plane, -0.50)] {
            let mut path = Climb {
                kind,
                t: 0.,
                from: V::ZERO,
            };
            let pin = hinge(kind);
            let controls = seat(kind) + v(0.36, 0.2, 0.);
            assert!(path.yaw() > 1.49);
            let mut previous = path.hand(-1., controls);
            for i in 1..=100 {
                path.t = i as f64 / 100.;
                let hand = path.hand(-1., controls);
                assert!(hand.distance(previous) < 0.16);
                if (25..=29).contains(&i) {
                    // Undo the door swing. The knuckles clear the rear seal.
                    let (s, c) = (1.22 * path.door()).sin_cos();
                    let delta = hand - pin;
                    assert!(pin.x + c * delta.x - s * delta.z < rear - 0.05);
                }
                previous = hand;
            }
            assert!(path.yaw().abs() < 1e-5);
            for side in [-1., 1.] {
                assert!(path.hand(side, controls).distance(controls) < 1e-5);
            }
        }
    }

    #[test]
    fn the_eye_camera_crosses_the_open_door_before_sitting() {
        for kind in [Kind::Helicopter, Kind::Plane] {
            let [f, r] = kind.door();
            let mut path = Climb {
                kind,
                t: 0.,
                from: v(f.into(), 0., r.into()),
            };
            let mut prev = path.view();
            let mut crossings = 0;
            let side = hinge(kind).z;
            for step in 1..=100 {
                path.t = f64::from(step) / 100.;
                let next = path.view();
                assert!(prev.0.distance(next.0) < 0.12);
                assert!((prev.1 - next.1).abs() < 0.13);
                if prev.0.z > side && next.0.z <= side {
                    crossings += 1;
                    assert_eq!(path.door(), 1.);
                    assert!(next.0.y < 1.89 && next.0.y > 1.39);
                    assert!(next.0.x > jamb(kind).x + 0.1 && next.0.x < hinge(kind).x - 0.1);
                }
                prev = next;
            }
            assert_eq!(crossings, 1);
            assert!(prev.0.distance(super::super::eye(kind)) < 1e-8);
            assert!(prev.1.abs() < 1e-8 && (prev.2 + 0.203).abs() < 1e-8);
        }
    }

    #[test]
    fn both_steps_support_the_pilot_while_the_door_is_open() {
        for kind in [Kind::Helicopter, Kind::Plane] {
            let [f, r] = kind.door();
            let mut path = Climb {
                kind,
                t: 0.,
                from: v(f as f64, 0., r as f64),
            };
            assert_eq!(path.hips(0.94), path.from + V::Y * 0.94);
            assert!(path.yaw() > 1.5);
            let panel = seat(kind) + v(0.3, 0.4, 0.);
            assert!(path.hand(1., panel).distance(jamb(kind)) < 1e-5);
            for tick in 0..=100 {
                path.t = tick as f64 * 0.01;
                let (left, _) = path.sole(1.);
                let (right, _) = path.sole(-1.);
                assert!(left.y >= 0. && right.y >= 0.);
                if (42..=52).contains(&tick) {
                    assert!(left.distance(path.step(1.)) < 0.001);
                }
                if (56..=62).contains(&tick) {
                    assert!(right.distance(path.step(-1.)) < 0.001);
                }
                if (38..=70).contains(&tick) {
                    assert_eq!(path.door(), 1.);
                }
            }
            assert!(path.hips(0.94).distance(seat(kind)) < 1e-5);
            assert_eq!(path.door(), 0.);
            assert_eq!(path.yaw(), 0.);
            for side in [-1., 1.] {
                assert!(path.hand(side, panel).distance(panel) < 1e-5);
            }
        }
    }
}
