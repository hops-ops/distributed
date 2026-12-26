//! Continuous, seeded water pressure and aeration. No samples, allocations,
//! oscillators requiring per-sample transcendental work, or device state.
use super::{finite, mix, pole, Resonator, Rng};

#[derive(Clone, Copy, Debug, Default)]
pub struct WaterfallAudio {
    /// Flowing water after the solid curtain fraction is accounted for.
    pub strength: f32,
    pub distance: f32,
    pub pan: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WaterAudio {
    pub falls: [WaterfallAudio; 2],
    /// Audible breaking-wave energy near the listener.
    pub surf: f32,
    pub surf_pan: f32,
    /// Hull-driven wash from moving boats.
    pub skiff: f32,
    pub skiff_pan: f32,
    /// Listener immersion and relative motion, from zero to one.
    pub immersion: f32,
    pub motion: f32,
}

pub(super) struct Ambience {
    voices: [Voice; 4],
    underwater: Voice,
    immersion: f64,
    target_immersion: f64,
    immersion_follow: f64,
    cutoff: f64,
    low: [[f64; 2]; 2],
}

impl Ambience {
    pub fn new(rate: u32, seed: u32) -> Self {
        let rate = f64::from(rate);
        Self {
            voices: [
                Voice::new(
                    rate,
                    seed,
                    "waterfall 0",
                    [105., 720., 3700.],
                    [0.66, 0.47, 0.54],
                ),
                Voice::new(
                    rate,
                    seed,
                    "waterfall 1",
                    [118., 810., 3950.],
                    [0.62, 0.52, 0.49],
                ),
                Voice::new(
                    rate,
                    seed,
                    "breaking surf",
                    [74., 460., 2170.],
                    [0.86, 0.56, 0.34],
                ),
                Voice::new(
                    rate,
                    seed,
                    "skiff wake",
                    [190., 1140., 5300.],
                    [0.40, 0.63, 0.67],
                ),
            ],
            underwater: Voice::new(
                rate,
                seed,
                "underwater bubbles",
                [72., 340., 850.],
                [0.60, 0.45, 0.05],
            ),
            immersion: 0.,
            target_immersion: 0.,
            immersion_follow: follow(rate, 0.14),
            cutoff: pole(520., rate),
            low: [[0.; 2]; 2],
        }
    }

    pub fn update(&mut self, state: WaterAudio) {
        for (voice, fall) in self.voices[..2].iter_mut().zip(state.falls) {
            let distance = f64::from(finite(fall.distance, 0., 1000.));
            let gain =
                f64::from(finite(fall.strength, 0., 1.)) / (1. + (distance / 7.).powi(2)).sqrt();
            voice.target(0.47 * gain, fall.pan, 1. / (1. + distance / 14.));
        }
        self.voices[2].target(
            f64::from(finite(state.surf, 0., 1.)) * 0.39,
            state.surf_pan,
            0.86,
        );
        self.voices[3].target(
            f64::from(finite(state.skiff, 0., 1.)) * 0.24,
            state.skiff_pan,
            0.92,
        );
        self.target_immersion = f64::from(finite(state.immersion, 0., 1.));
        let motion = f64::from(finite(state.motion, 0., 1.));
        self.underwater.target(
            0.17 * self.target_immersion * (0.18 + motion * 0.82),
            0.,
            0.5,
        );
    }

    pub fn mix_into(&mut self, sample: &mut [f64; 2]) {
        for voice in &mut self.voices {
            let v = voice.next();
            sample[0] += v[0];
            sample[1] += v[1];
        }
        // Preserve the existing dry mix bit-for-bit and avoid filter work
        // while the listener is above water. Fade instead of switching.
        self.immersion = mix(self.immersion, self.target_immersion, self.immersion_follow);
        if self.immersion < 0.00001 && self.target_immersion == 0. {
            self.immersion = 0.;
            self.low = [[0.; 2]; 2];
        } else {
            for (i, channel) in sample.iter_mut().enumerate() {
                self.low[0][i] += self.cutoff * (*channel - self.low[0][i]);
                self.low[1][i] += self.cutoff * (self.low[0][i] - self.low[1][i]);
                *channel = mix(*channel, self.low[1][i] * 0.38, self.immersion);
            }
        }
        let bubbles = self.underwater.next();
        sample[0] += bubbles[0];
        sample[1] += bubbles[1];
    }
}

fn follow(rate: f64, seconds: f64) -> f64 {
    1. - (-1. / (rate * seconds)).exp()
}

struct Voice {
    rng: Rng,
    poles: [f64; 3],
    filter: [f64; 3],
    bands: [f64; 3],
    swell: f64,
    swell_pole: f64,
    bubble: Resonator,
    bubble_chance: f64,
    gain: f64,
    target_gain: f64,
    pan: [f64; 2],
    target_pan: [f64; 2],
    brightness: f64,
    target_brightness: f64,
    smoothing: f64,
}

impl Voice {
    fn new(rate: f64, seed: u32, name: &str, hz: [f64; 3], bands: [f64; 3]) -> Self {
        Self {
            rng: Rng::named(seed, name),
            poles: hz.map(|frequency| pole(frequency, rate)),
            filter: [0.; 3],
            bands,
            swell: 0.,
            swell_pole: pole(3., rate),
            bubble: Resonator::new(hz[1] * 0.72, hz[1] * 0.20, rate),
            bubble_chance: 52. / rate,
            gain: 0.,
            target_gain: 0.,
            pan: [1.; 2],
            target_pan: [1.; 2],
            brightness: 1.,
            target_brightness: 1.,
            smoothing: follow(rate, 0.10),
        }
    }

    fn target(&mut self, gain: f64, pan: f32, brightness: f64) {
        let pan = f64::from(finite(pan, -1., 1.)) * 0.92;
        self.target_gain = gain;
        self.target_pan = [(1. - pan).sqrt(), (1. + pan).sqrt()];
        self.target_brightness = brightness;
    }

    fn next(&mut self) -> [f64; 2] {
        if self.target_gain == 0. && self.gain < 0.00001 {
            self.gain = 0.;
            return [0.; 2];
        }
        self.gain = mix(self.gain, self.target_gain, self.smoothing);
        self.brightness = mix(self.brightness, self.target_brightness, self.smoothing);
        for (p, target) in self.pan.iter_mut().zip(self.target_pan) {
            *p = mix(*p, target, self.smoothing);
        }
        let noise = self.rng.noise();
        for (filter, coefficient) in self.filter.iter_mut().zip(self.poles) {
            *filter += coefficient * (noise - *filter);
        }
        self.swell += self.swell_pole * (noise - self.swell);
        let impulse = if self.rng.next() < self.bubble_chance {
            noise
        } else {
            0.
        };
        let bubble = self.bubble.next(impulse);
        let common = self.filter[0] * self.bands[0] * 1.8
            + (self.filter[1] - self.filter[0]) * self.bands[1]
            + (self.filter[2] - self.filter[1]) * self.bands[2] * self.brightness
            + bubble * 1.6;
        let energy = self.gain * (0.82 + (self.swell * 4.).clamp(-0.28, 0.28));
        let stereo = self.rng.noise() * self.gain * self.brightness * 0.035 * self.bands[2];
        [
            (common * energy + stereo) * self.pan[0],
            (common * energy - stereo) * self.pan[1],
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{Soundscape, WeatherAudio};

    fn mix_at(rate: u32, state: WaterAudio, weather: bool) -> Vec<f32> {
        let mut sound = Soundscape::new(rate, 47);
        if weather {
            sound.set_weather(WeatherAudio {
                rain: 0.8,
                wind: 0.7,
                storm: 0.55,
                ..Default::default()
            });
        }
        sound.set_water(state);
        let mut out = vec![0.; rate as usize * 2];
        sound.render_interleaved(&mut out);
        out
    }
    fn rms(pcm: &[f32]) -> f64 {
        (pcm.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / pcm.len() as f64).sqrt()
    }
    fn brightness(pcm: &[f32]) -> f64 {
        let diff: Vec<_> = pcm.windows(4).step_by(2).map(|x| x[2] - x[0]).collect();
        rms(&diff) / rms(pcm)
    }

    #[test]
    fn silence_determinism_headroom_and_distance() {
        for rate in [8000, 44100, 48000, 96000, 192000] {
            assert!(mix_at(rate, WaterAudio::default(), false)
                .iter()
                .all(|&v| v == 0.));
            let fall = WaterfallAudio {
                strength: 1.,
                distance: 1.,
                pan: -0.8,
            };
            let state = WaterAudio {
                falls: [fall, fall],
                surf: 1.,
                skiff: 1.,
                ..Default::default()
            };
            let pcm = mix_at(rate, state, true);
            assert_eq!(pcm, mix_at(rate, state, true));
            assert!(pcm.iter().all(|v| v.is_finite() && v.abs() < 0.96));
            let near = mix_at(
                rate,
                WaterAudio {
                    falls: [fall, WaterfallAudio::default()],
                    ..Default::default()
                },
                false,
            );
            let far = mix_at(
                rate,
                WaterAudio {
                    falls: [
                        WaterfallAudio {
                            distance: 50.,
                            ..fall
                        },
                        WaterfallAudio::default(),
                    ],
                    ..Default::default()
                },
                false,
            );
            assert!(rms(&near) > 3. * rms(&far));
            let left: Vec<_> = near.iter().copied().step_by(2).collect();
            let right: Vec<_> = near.iter().copied().skip(1).step_by(2).collect();
            assert!(rms(&left) > 2. * rms(&right));
        }
    }

    #[test]
    fn flowing_sources_follow_strength_and_blocks_without_phase_discontinuities() {
        let rate = 24000;
        let fall = WaterfallAudio {
            strength: 1.,
            distance: 2.,
            pan: 0.6,
        };
        let full = mix_at(
            rate,
            WaterAudio {
                falls: [fall, WaterfallAudio::default()],
                ..Default::default()
            },
            false,
        );
        let frozen = mix_at(
            rate,
            WaterAudio {
                falls: [
                    WaterfallAudio {
                        strength: 0.04,
                        ..fall
                    },
                    WaterfallAudio::default(),
                ],
                ..Default::default()
            },
            false,
        );
        assert!(rms(&full) > 20. * rms(&frozen));
        let surf = mix_at(
            rate,
            WaterAudio {
                surf: 1.,
                surf_pan: 0.7,
                ..Default::default()
            },
            false,
        );
        let skiff = mix_at(
            rate,
            WaterAudio {
                skiff: 1.,
                skiff_pan: -0.7,
                ..Default::default()
            },
            false,
        );
        assert!(rms(&surf) > 0.005 && rms(&skiff) > 0.005);
        assert_ne!(surf, skiff);
        let controls = WaterAudio {
            falls: [fall, WaterfallAudio::default()],
            surf: 0.6,
            skiff: 0.4,
            immersion: 0.6,
            motion: 0.7,
            ..Default::default()
        };
        let mut a = Soundscape::new(rate, 19);
        let mut b = Soundscape::new(rate, 19);
        a.set_water(controls);
        b.set_water(controls);
        let mut whole = vec![0.; 2048];
        let mut divided = vec![0.; 2048];
        a.render_interleaved(&mut whole);
        for block in divided.chunks_mut(128) {
            b.set_water(controls);
            b.render_interleaved(block);
        }
        assert_eq!(whole, divided);
    }

    #[test]
    fn submerged_environment_loses_treble_and_recovers_smoothly() {
        let state = WaterAudio {
            surf: 0.8,
            skiff: 0.7,
            ..Default::default()
        };
        let dry = mix_at(48000, state, true);
        let wet = mix_at(
            48000,
            WaterAudio {
                immersion: 1.,
                motion: 0.1,
                ..state
            },
            true,
        );
        // Ignore initial transition. The underwater transfer removes
        // energy and high frequencies while leaving audible low bubbles.
        assert!(rms(&wet[48000..]) < rms(&dry[48000..]) * 0.65);
        assert!(brightness(&wet[48000..]) < brightness(&dry[48000..]) * 0.55);
        assert!(rms(&wet[48000..]) > 0.001);
        let mut mix = Soundscape::new(24000, 1);
        mix.set_water(WaterAudio {
            immersion: 1.,
            surf: 1.,
            ..Default::default()
        });
        let mut block = vec![0.; 48000];
        mix.render_interleaved(&mut block);
        mix.set_water(WaterAudio::default());
        mix.render_interleaved(&mut block);
        assert!(block.iter().all(|v| v.is_finite()));
        mix.render_interleaved(&mut block);
        assert!(rms(&block[24000..]) < 0.00001);
    }
}
