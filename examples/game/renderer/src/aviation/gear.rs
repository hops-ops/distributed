//! The simulation reports the bottom of the loaded tyres and the commanded
//! flight attitude. Fit the sprung mass to those tyres, independent of the
//! network filter. All distances in metres, all angles in radians.
use super::ramp;

pub const MAIN: [f64; 2] = [game_sim::mobpit::airfield::MAIN_AXLE as f64, 0.328];
pub const NOSE: [f64; 2] = [1.72, 0.259];
pub const TRACK: f64 = 1.139;
pub const MOUNT: f64 = 0.832;

#[derive(Default)]
pub struct Gear {
    in_air: bool,
    flare: f64,
    sink: f64,
    age: f64,
    load: f64,
    /// Normal suspension travel is shared. A failed nose strut
    /// compresses separately and the main axle twists at its mount.
    pub stroke: f64,
    pub nose: f64,
    pub axle_roll: f64,
}

pub struct Attitude {
    pub height: f64,
    pub pitch: f64,
    pub bank: f64,
}

impl Gear {
    /// Elapsed time since the last wheel spin-up. A value above one
    /// disables the brief puff emitted at the two main contact patches.
    pub fn elapsed(&self) -> f64 {
        if self.load > 0. {
            self.age
        } else {
            2.
        }
    }

    /// After a runway impact the nose oleo folds and the main axle
    /// rolls against the hull. Keep both hubs level and solve the nose
    /// travel from the strip, including during the first rebound.
    pub fn collapse(&mut self, bank: f64, seconds: f64) -> Attitude {
        let settle = ramp(0., 0.26, seconds);
        let bounce = (seconds * 18.).sin() * (-seconds * 5.1).exp();
        let bank = (bank * 0.48).clamp(-0.121, 0.121) * settle;
        let pitch = -0.044 - 0.034 * settle - 0.031 * bounce;
        let (s, c) = pitch.sin_cos();
        let normal = c * bank.cos();
        self.stroke = 0.062 + 0.083 * settle + 0.061 * bounce;
        let height = MAIN[1] - MAIN[0] * s - (MAIN[1] + self.stroke) * normal;
        self.nose = (NOSE[1] - height - NOSE[0] * s) / normal - NOSE[1];
        self.axle_roll = -bank;
        Attitude {
            height,
            pitch,
            bank,
        }
    }

    pub fn settle(
        &mut self,
        mut a: Attitude,
        in_air: bool,
        speed: f64,
        climb: f64,
        dt: f64,
    ) -> Attitude {
        let dt = dt.clamp(0., 0.1);
        self.age = (self.age + dt).min(2.);
        if self.in_air && !in_air {
            self.age = 0.;
            self.load = (self.sink * 0.032).min(0.149);
        }
        self.in_air = in_air;
        self.sink = (-climb).max(self.sink * (-dt * 6.).exp());

        // Round out over the last few metres, keeping the nose wheel
        // clear until the main gear has taken the load. Let it lower
        // gradually as the pilot releases the elevator during rollout.
        a.height = a.height.max(0.);
        if !in_air {
            // The pose filter may still be a few centimetres off the deck
            // when the room reports contact. Firm up the last bit of travel.
            a.height *= ramp(0.01, 0.13, a.height);
        }
        let close = 1. - ramp(0.22, 3.6, a.height);
        let landing = close * ramp(11., 21., speed) * ramp(0.2, 1.3, -climb);
        self.flare = landing.max(self.flare * (-dt * 4.2).exp());
        a.pitch += (0.073 * self.flare - a.pitch).max(0.) * close;
        a.bank *= ramp(0.1, 1.34, a.height);

        // Closed-form underdamped response to the measured sink rate.
        // This is frame-rate independent, including across a batched tick.
        let t = self.age;
        self.stroke = self.load * (-9. * t).exp() * (18. * t).sin();
        self.nose = self.stroke;
        self.axle_roll = 0.;
        let (s, c) = a.pitch.sin_cos();
        let (roll, level) = a.bank.sin_cos();
        let main = MAIN[1] * (1. - level * c) - MAIN[0] * s + TRACK * roll.abs() * c;
        let nose = NOSE[1] * (1. - level * c) - NOSE[0] * s;
        let overlap = main.max(nose);
        let rise = (overlap * (1. - ramp(0.06, 0.68, a.height))).max(overlap - a.height);
        a.height += rise.max(0.) - self.stroke * c * level;
        a
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_gear_keeps_three_wheels_on_the_runway_through_rebound() {
        for angle in [-0.39, 0., 0.23] {
            let mut gear = Gear::default();
            for frame in 0..150 {
                let a = gear.collapse(angle, f64::from(frame) / 120.);
                let (s, c) = a.pitch.sin_cos();
                let normal = a.bank.cos() * c;
                let main = a.height + MAIN[0] * s + (MAIN[1] + gear.stroke) * normal;
                let tilt = (a.bank + gear.axle_roll).sin() * TRACK * c;
                let nose = a.height + NOSE[0] * s + (NOSE[1] + gear.nose) * normal;
                assert!((nose - NOSE[1]).abs() < 1e-6);
                assert!((main + tilt - MAIN[1]).abs() < 1e-6);
                assert!((main - tilt - MAIN[1]).abs() < 1e-6);
                assert!((0.1..0.48).contains(&gear.nose));
                assert!((0.01..0.23).contains(&gear.stroke));
            }
        }
    }

    #[test]
    fn main_wheels_touch_first_and_neither_axle_sinks_into_the_strip() {
        for hz in [30, 60, 120] {
            let dt = 1. / f64::from(hz);
            let mut gear = Gear::default();
            let mut stroke = 0_f64;
            for i in -2 * hz..=2 * hz {
                let t = f64::from(i) * dt;
                let airborne = i < 0;
                let a = gear.settle(
                    Attitude {
                        height: (-2.93 * t).max(0.),
                        pitch: -0.074 * (-t.max(0.) * 5.5).exp(),
                        bank: 0.042,
                    },
                    airborne,
                    30.75,
                    if airborne { -2.93 } else { 0. },
                    dt,
                );
                stroke = stroke.max(gear.stroke);
                let (s, c) = a.pitch.sin_cos();
                let (r, b) = a.bank.sin_cos();
                let axle = |[x, y]: [f64; 2]| a.height + x * s + (y + gear.stroke) * b * c - y;
                let nose = axle(NOSE);
                let main = axle(MAIN) - TRACK * r.abs() * c;
                assert!(main > -1e-6 && nose > -1e-6, "{hz} {i} {main} {nose}");
                if i == 0 {
                    assert!(main.abs() < 1e-6 && nose > 0.09);
                    assert_eq!(gear.elapsed(), 0.);
                }
                if i == 2 * hz {
                    assert!(main.abs() < 0.001 && nose < 0.001);
                    assert!(gear.elapsed() > 1.);
                }
            }
            assert!((0.04..0.06).contains(&stroke), "{stroke}");
        }
    }
}
