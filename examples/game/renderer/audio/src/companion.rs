//! Short owner cues. Raptors use an air rush and a synthesized call.
//! The ground companions have dry mono calls and quieter contact sounds.
//! Everything is mixed on the worklet thread without file or network I/O.
use std::f32::consts::TAU;

mod reply;

pub struct Voice {
    reply: reply::Reply,
    dt: f32,
    seed: u32,
    age: f32,
    phase: f32,
    low: f32,
    high: f32,
    kind: u32,
    action: u32,
}

impl Voice {
    pub const fn new(rate: u32) -> Self {
        Self {
            reply: reply::Reply::new(),
            dt: 1. / rate as f32,
            seed: 0x751cfa4b,
            age: 2.,
            phase: 0.,
            low: 0.,
            high: 0.,
            kind: 0,
            action: 0,
        }
    }

    pub fn greet(&mut self, kind: u32) {
        self.reply.greet(kind);
    }

    pub fn cue(&mut self, kind: u32, action: u32) {
        if !(1..=5).contains(&kind) || !(action <= 1 || action == kind + 1) {
            return;
        }
        self.greet(0);
        self.kind = kind;
        self.action = action;
        self.age = 0.;
    }

    pub fn mix(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.reply.mix(self.dt, left, right);
        let special = self.action >= 2;
        let sample = match (self.kind, self.action) {
            (3, 0) => Some((BARK, 0.14, 1.)),
            (3, 4) => Some((GUARD, 0.16, 0.93)),
            (4, 0) => Some((MEOW, 0.126, 1.)),
            (5, 0) => Some((BLEAT, 0.104, 1.)),
            _ => None,
        };
        for (l, r) in left.iter_mut().zip(right) {
            let t = self.age;
            if t >= if self.kind >= 3 { 1.25 } else { 0.9 } {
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
            if self.kind >= 3 {
                let call = sample.map_or(0., |(source, gain, speed)| {
                    pcm(&source[44..], t * speed) * gain
                });
                let effect = match (self.kind, self.action) {
                    // Hooves follow the actual stride. The charge adds
                    // air rushing past the horns and the low impact.
                    (5, 6) => {
                        let rush = 0.57 * air + 0.43 * self.low;
                        let blow = (t * TAU * (135. - 60. * t)).sin() + self.low * 0.61;
                        0.045 * pulse(0.327, 0.223) * rush + pulse(0.51, 0.093) * 0.091 * blow
                    }
                    (4, 5) => 0.064 * (pulse(0.3, 0.22) + pulse(0.524, 0.062)) * air,
                    (_, 1) => 0.037 * (pulse(0.441, 0.113) * air + pulse(0.506, 0.061) * self.low),
                    _ => 0.,
                };
                *l = (*l + (call + effect) * 0.91).clamp(-0.96, 0.96);
                *r = (*r + call + effect).clamp(-0.96, 0.96);
                continue;
            }
            let wing = if self.action == 0 {
                pulse(0.11, 0.105) + 0.67 * pulse(0.34, 0.11)
            } else {
                pulse(0.41, 0.24) + 0.42 * pulse(0.67, 0.13)
            };
            let call = if self.action == 1 {
                0.
            } else if self.kind == 2 {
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
            let rush = if self.kind == 2 { 0.034 } else { 0.059 };
            let v = (rush * wing * air + 0.046 * call) * if special { 1.23 } else { 1. };
            *l = (*l + v * 0.89).clamp(-0.96, 0.96);
            *r = (*r + v).clamp(-0.96, 0.96);
        }
    }
}

const BARK: &[u8] = include_bytes!("../clips/bark.wav");
const GUARD: &[u8] = include_bytes!("../clips/guard.wav");
const MEOW: &[u8] = include_bytes!("../clips/meow.wav");
const BLEAT: &[u8] = include_bytes!("../clips/bleat.wav");

// Canonical mono 24 kHz, signed 16-bit PCM. Validate the fixed WAVE header
// in the asset test and interpolate at the actual AudioContext rate.
pub(super) fn pcm(source: &[u8], t: f32) -> f32 {
    interpolate(source, 24000. * t)
}

fn interpolate(source: &[u8], pos: f32) -> f32 {
    let start = (pos as usize) * 2;
    let Some(pair) = source.get(start..start + 4) else {
        return 0.;
    };
    let a = f32::from(i16::from_le_bytes([pair[0], pair[1]]));
    let b = f32::from(i16::from_le_bytes([pair[2], pair[3]]));
    (a + pos.fract() * (b - a)) / 32768.
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_canonical_mono_clips_with_silent_edges() {
        for clip in [BARK, GUARD, MEOW, BLEAT] {
            assert_eq!(&clip[8..16], b"WAVEfmt ");
            assert_eq!(&clip[20..24], &[1, 0, 1, 0]);
            assert_eq!(&clip[24..28], &24000u32.to_le_bytes());
            assert_eq!(&clip[34..40], &[16, 0, b'd', b'a', b't', b'a']);
            assert_eq!(
                clip.len() - 44,
                u32::from_le_bytes(clip[40..44].try_into().unwrap()) as usize
            );
            assert_eq!(&clip[44..46], &[0; 2]);
            assert_eq!(&clip[clip.len() - 2..], &[0; 2]);
        }
    }

    #[test]
    fn cues_end_in_silence_without_exceeding_mix_headroom() {
        for rate in [8000, 44100, 48000] {
            for (kind, action) in (1..=5).flat_map(|k| [(k, 0), (k, 1), (k, k + 1)]) {
                let mut voice = Voice::new(rate);
                let mut left = vec![0.; rate as usize * 2];
                let mut right = left.clone();
                voice.cue(kind, action);
                voice.mix(&mut left, &mut right);
                for side in [left, right] {
                    assert!(side.iter().all(|v| v.abs() < 0.25));
                    assert!(side.iter().any(|v| v.abs() > 0.003));
                    assert!(side[rate as usize * 13 / 10..].iter().all(|v| *v == 0.));
                }
            }
        }
    }
}
