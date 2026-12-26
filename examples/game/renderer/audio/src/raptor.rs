//! Short owner cues. Air over the feathers is band-limited noise. A
//! whistle with a rough upper partial or a breathy double hoot accompanies
//! a summon or special. Routine attacks use only the quieter rush of air.
use std::f32::consts::TAU;

pub struct Voice {
    dt: f32,
    seed: u32,
    age: f32,
    phase: f32,
    low: f32,
    high: f32,
    owl: bool,
    action: u32,
}

impl Voice {
    pub const fn new(rate: u32) -> Self {
        Self {
            dt: 1. / rate as f32,
            seed: 0x751cfa4b,
            age: 1.,
            phase: 0.,
            low: 0.,
            high: 0.,
            owl: false,
            action: 0,
        }
    }

    pub fn cue(&mut self, kind: u32, action: u32) {
        if !(1..=2).contains(&kind) || action > 3 {
            return;
        }
        self.owl = kind == 2;
        self.action = action;
        self.age = 0.;
    }

    pub fn mix(&mut self, left: &mut [f32], right: &mut [f32]) {
        let special = self.action >= 2;
        for (l, r) in left.iter_mut().zip(right) {
            let t = self.age;
            if t >= 0.9 {
                break;
            }
            self.age += self.dt;
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = self.seed as i32 as f32 / i32::MAX as f32;
            self.high += (noise - self.high) * (10500. * self.dt).min(1.);
            self.low += (self.high - self.low) * (1550. * self.dt);
            let air = self.high - self.low;
            let pulse = |centre: f32, radius: f32| {
                let x = ((t - centre) / radius).clamp(-1., 1.);
                (1. - x * x).powi(2)
            };
            let wing = if self.action == 0 {
                pulse(0.11, 0.105) + 0.67 * pulse(0.34, 0.11)
            } else {
                pulse(0.41, 0.24) + 0.42 * pulse(0.67, 0.13)
            };
            let call = if self.action == 1 {
                0.
            } else if self.owl {
                let breath = pulse(0.145, 0.14) + 0.78 * pulse(0.56, 0.315);
                self.phase += self.dt * TAU * (323. + 68. * breath - 61. * t + 22. * air);
                breath * (self.phase.sin() + 0.15 * (2. * self.phase).sin() + 0.16 * air)
            } else {
                let flutter = (TAU * 39. * t).sin();
                let hz = 1820. - 920. * t - 450. * pulse(0., 0.15) + 32. * flutter;
                self.phase += self.dt * TAU * (hz + 360. * air);
                let rasp = (2.04 * self.phase).sin() * 0.29 + air * 0.46;
                let contour = (t * 14.).min(1.) * (1. - t / 0.9).powi(2);
                contour * (0.81 + 0.17 * flutter) * (self.phase.sin() + rasp)
            };
            let rush = if self.owl { 0.034 } else { 0.059 };
            let v = (rush * wing * air + 0.046 * call) * if special { 1.23 } else { 1. };
            *l = (*l + v * 0.89).clamp(-0.96, 0.96);
            *r = (*r + v).clamp(-0.96, 0.96);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_end_in_silence_without_exceeding_mix_headroom() {
        for rate in [8000, 44100, 48000] {
            for (bird, action) in [(1, 0), (2, 0), (1, 1), (2, 1), (1, 2), (2, 3)] {
                let mut voice = Voice::new(rate);
                let mut left = vec![0.; rate as usize];
                let mut right = left.clone();
                voice.cue(bird, action);
                voice.mix(&mut left, &mut right);
                for side in [left, right] {
                    assert!(side.iter().all(|v| v.abs() < 0.25));
                    assert!(side.iter().any(|v| v.abs() > 0.003));
                    assert!(side[rate as usize * 95 / 100..].iter().all(|v| *v == 0.));
                }
            }
        }
    }
}
