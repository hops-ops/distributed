//! The exterior handle, foot rail, inside pull and rudder pedals are real
//! points on the aircraft. Both Vesper rigs solve to them in metres. The
//! animation plays in reverse on departure, including the step to ground.
use super::{hinge, ramp, seat, v, Kind, V};

mod reach;
#[cfg(target_arch = "wasm32")]
pub use reach::{Arm, Posture};

pub const SWING: f64 = 1.22;

/// All of these are grip centres, in closed-door space. The door hardware,
/// hands and camera are built from the same anchors on either airframe.
pub(super) fn outside(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(0.135, 1.145, 1.108),
        Kind::Plane => v(-0.265, 1.147, 0.763),
    }
}
pub(super) fn inside(kind: Kind) -> V {
    hinge(kind) + v(-0.241, -0.086, -0.186)
}

pub(super) fn overhead(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(-0.117, 1.832, 0.973),
        Kind::Plane => v(-0.496, 1.725, 0.674),
    }
}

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
        Kind::Helicopter => v(-0.175, 1.663, 1.126),
        Kind::Plane => v(-0.552, 1.561, 0.773),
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
            v(-0.281, 0., 1.53)
        } else {
            v(-0.487, 0., 1.237)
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
        // Look over the right shoulder of the reach while the left arm
        // rises along the jamb. Clear the forearm before leaning inside.
        let lean = ramp(0.034, 0.168, t) * (1. - ramp(0.281, 0.443, t));
        let lean = lean * if self.heli() { 0.216 } else { 0.118 };
        let head = self.hips(0.94)
            + v(
                shoulder * yaw.cos() + lean,
                0.68 - 0.092 * duck,
                -shoulder * yaw.sin(),
            );
        let settle = ramp(0.61, 0.94, t);
        let latch = ramp(0., 0.146, t) * (1. - ramp(0.185, 0.36, t));
        let step = ramp(0.20, 0.39, t) * (1. - ramp(0.47, 0.73, t));
        let pull = ramp(0.608, 0.794, t) * (1. - ramp(0.835, 1., t));
        let look = yaw + lean * 1.13
            - if self.heli() { 0.447 } else { 0.189 } * latch
            - 0.305 * step
            - 0.666 * pull;
        let pitch = -0.203 - 0.355 * latch - 0.406 * step - 0.286 * pull;
        (head.lerp(super::eye(self.kind), settle), look, pitch)
    }

    pub fn hips(self, standing: f64) -> V {
        let t = self.t;
        let seat = seat(self.kind);
        let approach = self.from.lerp(self.waiting(), ramp(0., 0.167, t));
        let dip = 0.064 * arch(ramp(0., 0.19, t))
            + 0.042 * arch(ramp(0.10, 0.245, t))
            + 0.099 * arch(ramp(0.225, 0.447, t));
        // Load the foot that stays planted before lifting the other boot.
        let sway = 0.046 * arch(ramp(0.205, 0.354, t)) - 0.058 * arch(ramp(0.355, 0.54, t));
        let wait = approach + v(sway, standing - dip, 0.);
        let forward = if self.heli() {
            v(0.182, standing - 0.078, 1.51)
        } else {
            v(-0.176, standing - 0.066, 1.279)
        };
        let reach = wait.lerp(forward + V::X * sway, ramp(0.274, 0.422, t));
        let step = if self.heli() {
            v(0.368, 1.094, 1.245)
        } else {
            v(0.09, 1.137, 0.94)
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
        let first = ramp(0., 0.076, t);
        let second = ramp(0.071, 0.148, t);
        let third = ramp(0.144, 0.221, t);
        let stride = if lead {
            0.61 * first + 0.39 * third
        } else {
            second
        };
        let lift = if lead {
            arch(first) + arch(third)
        } else {
            arch(second)
        };
        let offset = v(-side * 0.112, 0.094 * lift, 0.025 * lift);
        let wait = self.from.lerp(self.waiting(), stride) + offset;
        let walk = ramp(0.244, 0.373, t);
        let plant = if self.heli() {
            v(0.314, 0., 1.543)
        } else {
            v(0.144, 0., 1.287)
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
        let pedal = super::cabin::pedal(self.kind, side) - v(0.153, 0.103, 0.);
        let mut sole = high.lerp(pedal, enter);
        sole.y += arch(enter) * if self.heli() { 0.202 } else { 0.164 };
        let angle = 0.21 * arch(rise) + 0.174 * arch(enter) - 0.36 * enter;
        (sole, angle)
    }

    /// Independent right and left finger closure. The latch is already
    /// held while the other hand is on its way up to the grab rail.
    pub fn fingers(self, ignition: Ignition) -> [f64; 2] {
        let t = self.t;
        let latch = ramp(0.119, 0.16, t) * (1. - ramp(0.181, 0.257, t));
        let pull = ramp(0.438, 0.522, t) * (1. - ramp(0.871, 0.939, t));
        let rail = ramp(0.202, 0.261, t) * (1. - ramp(0.517, 0.617, t));
        let release = arch(ignition.reach);
        [
            latch + pull + ramp(0.943, 0.998, t),
            rail + ramp(0.683, 0.806, t) * (1. - 0.78 * release),
        ]
    }

    /// A fixed handhold just aft of the door, and two latches attached
    /// to its moving leaf. Work in the same hinge space as the geometry.
    pub fn hand(self, side: f64, panel: V) -> V {
        let t = self.t;
        if side > 0. {
            let rise = ramp(0.377, 0.509, t);
            // Lift on the outside of the rear window, then reach in.
            // Blending a hanging arm directly to the rail sends the
            // fingertips through the cabin halfway up the swing.
            let lift = ramp(0.103, 0.256, t);
            let start = self.waiting() + v(-0.226, 0.947, -0.119);
            let approach = start.lerp(jamb(self.kind), lift) + v(-0.059, 0.101, 0.114) * arch(lift);
            let hold = approach.lerp(overhead(self.kind), rise);
            let let_go = ramp(0.517, 0.711, t);
            // Pass on the door side of the seat bolster and headrest.
            let clear = seat(self.kind) + v(0.187, 0.366, 0.072);
            let arc = v(0.098, 0., 0.087) * arch(let_go);
            return (hold.lerp(clear, let_go) + arc).lerp(panel, ramp(0.655, 0.815, t));
        }
        let outer = outside(self.kind);
        let pin = hinge(self.kind);
        let (s, c) = (SWING * self.door()).sin_cos();
        let swing = |p: V| {
            let q = p - pin;
            pin + v(c * q.x + s * q.z, q.y, c * q.z - s * q.x)
        };
        // Release the latch, then guide the seal past the right shoulder.
        // The door coasts the last part of the way to its open detent.
        let around = ramp(0.204, 0.322, t);
        let loose = outer
            + v(
                -0.297 - 0.067 * arch(around),
                0.044 * arch(around),
                0.038 - 0.228 * around,
            );
        let catch = swing(outer.lerp(loose, ramp(0.172, 0.242, t)));
        let palm = if self.heli() {
            v(0.676, 1.31, 1.487)
        } else {
            v(0.323, 1.329, 1.203)
        };
        let pull = swing(inside(self.kind));
        let close = ramp(0.874, 0.998, t);
        catch
            .lerp(palm, ramp(0.287, 0.394, t))
            .lerp(pull, ramp(0.385, 0.523, t))
            .lerp(panel, close)
            + v(-0.065, 0.067, 0.) * arch(close)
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
    fn the_left_hand_stays_outside_the_rear_window_until_it_grips_the_rail() {
        for kind in [Kind::Helicopter, Kind::Plane] {
            let mut path = Climb {
                kind,
                t: 0.,
                from: V::ZERO,
            };
            for tick in 0..=26 {
                path.t = tick as f64 * 0.01;
                let hand = path.hand(1., V::ZERO);
                let widest =
                    super::super::fuselage::skin_point(kind, hand.x, std::f64::consts::FRAC_PI_2);
                assert!(hand.z > widest.z + 0.054, "{kind:?} at {tick}%");
            }
            for (t, grip) in [
                (0.17, [1., 0.]),
                (0.265, [0., 1.]),
                (0.64, [1., 0.]),
                (1., [1., 1.]),
            ] {
                path.t = t;
                assert_eq!(path.fingers(Ignition::default()), grip);
            }
        }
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
                    let (s, c) = (SWING * path.door()).sin_cos();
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
    fn the_pilot_and_boot_clear_the_plane_main_wheel() {
        use super::super::gear::{MAIN, TRACK};
        let kind = Kind::Plane;
        let [x, z] = kind.door();
        let mut path = Climb {
            kind,
            t: 0.,
            from: v(x.into(), 0., z.into()),
        };
        for i in 0..=100 {
            path.t = f64::from(i) / 100.;
            let centre = path.hips(0.93);
            let clearance = (centre.x - MAIN[0]).hypot(centre.z - TRACK);
            assert!(clearance > 0.62, "hit the main axle at {i}%");
            for s in [1., -1.] {
                let (foot, _) = path.sole(s);
                assert!(
                    foot.x > MAIN[0] + MAIN[1] + 0.075,
                    "boot crossed the tyre at {i}%"
                );
            }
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
            assert!(path.hand(1., panel).y < jamb(kind).y - 0.5);
            for tick in 0..=100 {
                path.t = tick as f64 * 0.01;
                let (left, _) = path.sole(1.);
                let (right, _) = path.sole(-1.);
                assert!(left.y >= 0. && right.y >= 0.);
                if (26..=37).contains(&tick) {
                    assert!(path.hand(1., panel).distance(jamb(kind)) < 1e-5);
                }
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
