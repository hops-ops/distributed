//! The workshop's authored steel hammer impacts. Bake the existing cue's
//! resonances at the compact 24 kHz clock before the first hammer strike;
//! playback uses fixed slots, interpolated samples and listener gains.
use super::{cues, finite, mix, FireCue, FireProfile, FireSource};
use crate::combustion::{STRIKES, STRIKE_PERIOD};

/// Spatial workshop observation. The cycle clock is a stage-start time
/// modulo 65536 seconds; small network and interpolation corrections do
/// not denote a different cycle.
#[derive(Clone, Copy, Debug, Default)]
pub struct ForgeAudio {
    pub id: u32,
    pub stage: u8,
    pub elapsed: f32,
    pub cycle: f32,
    pub heat: f32,
    pub liquid: f32,
    pub distance: f32,
    pub pan: f32,
}

fn ease(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl ForgeAudio {
    /// Use the existing combustion profiles and the same active intervals
    /// as the visible crucible, hammer, weld and rocket. Cooling or waiting
    /// after a completed operation leaves no persistent workshop voice.
    pub fn source(self, wind: f32) -> Option<FireSource> {
        if self.id == 0 || self.distance >= 55. {
            return None;
        }
        let t = finite(self.elapsed, 0., 80.);
        let heat = finite(self.heat, 0., 1.);
        let liquid = finite(self.liquid, 0., 1.);
        let (profile, intensity, drive, level) = match self.stage {
            1 => (
                FireProfile::Smelt,
                0.48 + 0.52 * heat,
                0.68 + 0.4 * liquid,
                0.29,
            ),
            2 => (
                FireProfile::Pour,
                0.58 + 0.42 * liquid,
                0.9,
                0.36 * ease(0.1, 0.8, t) * (1. - ease(2.75, 3.30, t)),
            ),
            3 => (
                FireProfile::Forge,
                0.38 + 0.4 * heat,
                0.65,
                0.095 * (1. - ease(STRIKE_PERIOD as f32 - 0.35, STRIKE_PERIOD as f32, t)),
            ),
            4 => (
                FireProfile::Arc,
                0.9,
                0.95,
                0.36 * ease(0., 0.15, t) * (1. - ease(4.15, 4.5, t)),
            ),
            5 => (
                FireProfile::Methalox,
                0.96,
                1.2,
                0.55 * ease(0., 0.35, t) * (1. - ease(6.8, 8., t)),
            ),
            _ => return None,
        };
        if level <= 0.0001 {
            return None;
        }
        let distance = finite(self.distance, 0., 1000.);
        Some(FireSource {
            id: self.id,
            profile,
            intensity,
            wind: finite(wind, 0., 1.),
            drive,
            distance,
            pan: finite(self.pan, -1., 1.),
            gain: level / (1. + (distance / 7.).powi(2)).sqrt(),
        })
    }
}

const VOICES: usize = 4;

pub(super) struct Hammers {
    seed: u32,
    rate: u32,
    clock_ratio: f64,
    bank: [Option<[Vec<f32>; 2]>; STRIKES.len()],
    voices: [Option<Hit>; VOICES],
}

#[derive(Clone, Copy)]
struct Hit {
    index: usize,
    cursor: f64,
    gain: [f64; 2],
}

impl Hammers {
    pub fn new(rate: u32, seed: u32) -> Self {
        let live = rate.min(24000);
        Self {
            seed,
            rate: live,
            clock_ratio: f64::from(live) / f64::from(rate),
            bank: std::array::from_fn(|_| None),
            voices: [None; VOICES],
        }
    }

    fn bake(&mut self, index: usize) {
        if self.bank[index].is_none() {
            self.bank[index] = Some(cues::burst(
                FireProfile::Forge,
                self.seed ^ (index as u32).wrapping_mul(0x9e3779b9),
                self.rate,
                STRIKES[index][1] as f32,
                0.,
                0.,
                FireCue::Impact,
            ));
        }
    }

    /// Prepare at most one authored strike per control packet. Smelting
    /// and pouring provide ample lead time, and an observer joining during
    /// forging can prepare a still-missing strike immediately.
    pub fn prepare(&mut self) {
        if let Some(index) = self.bank.iter().position(Option::is_none) {
            self.bake(index);
        }
    }

    pub fn play(&mut self, index: usize, distance: f32, pan: f32) {
        if index >= STRIKES.len() || self.voices.iter().all(Option::is_some) {
            return;
        }
        self.bake(index);
        let distance = f64::from(finite(distance, 0., 1000.));
        let pan = f64::from(finite(pan, -1., 1.));
        let gain = 0.66 / (1. + (distance / 7.).powi(2)).sqrt();
        if let Some(slot) = self.voices.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(Hit {
                index,
                cursor: 0.,
                gain: [gain * (1. - pan).sqrt(), gain * (1. + pan).sqrt()],
            });
        }
    }

    pub fn mix_into(&mut self, sample: &mut [f64; 2]) {
        for slot in &mut self.voices {
            let Some(hit) = slot.as_mut() else { continue };
            let Some(pcm) = &self.bank[hit.index] else {
                *slot = None;
                continue;
            };
            let i = hit.cursor as usize;
            if i + 1 >= pcm[0].len() {
                *slot = None;
                continue;
            }
            let frac = hit.cursor.fract();
            for channel in 0..2 {
                sample[channel] += mix(
                    f64::from(pcm[channel][i]),
                    f64::from(pcm[channel][i + 1]),
                    frac,
                ) * hit.gain[channel];
            }
            hit.cursor += self.clock_ratio;
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::sound::Soundscape;

    #[test]
    fn authored_hammer_cache_is_silent_until_triggered_and_spatially_bounded() {
        for rate in [8000, 48000, 96000, 192000] {
            let mut mix = Soundscape::new(rate, 11);
            mix.prepare_hammer();
            let mut out = vec![0.; rate as usize * 2];
            mix.render_interleaved(&mut out);
            assert!(out.iter().all(|&v| v == 0.));
            mix.hammer(0, 2., -0.85);
            mix.render_interleaved(&mut out);
            let power = |channel| {
                out.iter()
                    .skip(channel)
                    .step_by(2)
                    .map(|&v| v * v)
                    .sum::<f32>()
            };
            assert!(power(0) > 3. * power(1));
            assert!(out.iter().all(|v| v.is_finite() && v.abs() < 0.96));
            assert!(out[(rate as usize * 16 / 10)..].iter().all(|&v| v == 0.));
            let mut same = Soundscape::new(rate, 11);
            same.hammer(0, 2., -0.85);
            let mut other = vec![0.; out.len()];
            for part in other.chunks_mut(128) {
                same.render_interleaved(part);
            }
            assert_eq!(out, other);
        }
    }
}
