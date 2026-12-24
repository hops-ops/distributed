//! Short water foley takes, edited from an original Sound recording. Each
//! contact mixes the displaced body of water with a different wash of spray.
//! The audio guest owns the samples. There is no decoding or I/O at play time.
use super::{finite, mix, Rng};

const VOICES: usize = 8;
const RATE: u32 = 24000;
const HEADER: usize = 44; // canonical, mono PCM16 WAVE, verified below
type Take = &'static [u8];
const SPRAY: [Take; 3] = [
    include_bytes!("water/rill-a.wav"),
    include_bytes!("water/rill-b.wav"),
    include_bytes!("water/rill-c.wav"),
];
const WADE: [Take; 3] = [
    include_bytes!("water/wade-a.wav"),
    include_bytes!("water/wade-b.wav"),
    include_bytes!("water/wade-c.wav"),
];
const PULL: Take = include_bytes!("water/pull.wav");
const PLUNGE: Take = include_bytes!("water/plunge.wav");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterContact {
    Step,
    Stroke,
    Landing,
}

pub(super) struct WaterMixer {
    rate: f64,
    rng: Rng,
    last: [Option<usize>; 2],
    voices: [Option<Splash>; VOICES],
}

impl WaterMixer {
    pub(super) fn new(rate: u32, seed: u32) -> Self {
        Self {
            rate: f64::from(rate),
            rng: Rng::named(seed, "water contacts"),
            last: [None; 2],
            voices: std::array::from_fn(|_| None),
        }
    }

    pub(super) fn splash(
        &mut self,
        action: WaterContact,
        strength: f32,
        depth_m: f32,
        speed_m_s: f32,
        pan: f32,
    ) {
        let strength = f64::from(finite(strength, 0., 2.4));
        let depth = f64::from(finite(depth_m, 0., 0.72)) / 0.72;
        if strength == 0. || depth == 0. {
            return;
        }
        // Let the wash die out even in a burst of overlapping events.
        let Some(slot) = self.voices.iter_mut().find(|slot| slot.is_none()) else {
            return;
        };
        let speed = f64::from(finite(speed_m_s, 0., 7.)) / 7.;
        let pan = f64::from(finite(pan, -1., 1.));
        let gain = 0.57 * strength.powf(0.8) * (depth / 0.22).min(1.).sqrt();
        let rng = &mut self.rng;
        let spray = alternate(&SPRAY, &mut self.last[0], rng);
        let wade = alternate(&WADE, &mut self.last[1], rng);
        // Deeper strides push more water and leave a longer, darker tail.
        // A faster step lifts a little more spray as the foot comes out.
        let pitch = 1.03 + speed * 0.12 - depth * 0.19 + rng.noise() * 0.065;
        let lag = 0.014 + rng.next() * 0.054;
        let layers = match action {
            WaterContact::Step => [
                Layer::new(wade, self.rate, pitch, 0., 0.47 + 0.48 * depth.sqrt()),
                Layer::new(
                    spray,
                    self.rate,
                    pitch + rng.noise() * 0.07,
                    lag,
                    (0.55 + speed * 0.27) * (1. - 0.75 * depth),
                ),
            ],
            WaterContact::Stroke => [
                Layer::new(wade, self.rate, pitch * 0.81, 0., 0.69),
                Layer::new(PULL, self.rate, pitch * 0.92, lag * 2., 0.66),
            ],
            WaterContact::Landing => [
                Layer::new(PLUNGE, self.rate, pitch, 0., 0.87),
                Layer::new(spray, self.rate, pitch * 0.93, lag, 0.49),
            ],
        };
        *slot = Some(Splash {
            layers,
            gain: [
                gain * (1. - pan * 0.88).sqrt(),
                gain * (1. + pan * 0.88).sqrt(),
            ],
        });
    }

    pub(super) fn mix_into(&mut self, sample: &mut [f64; 2]) {
        for slot in &mut self.voices {
            if let Some(voice) = slot {
                let level = voice.layers[0].next() + voice.layers[1].next();
                for (channel, gain) in sample.iter_mut().zip(voice.gain) {
                    *channel += level * gain;
                }
                if voice.layers.iter().all(Layer::done) {
                    *slot = None;
                }
            }
        }
    }
}

fn alternate(bank: &[Take], last: &mut Option<usize>, rng: &mut Rng) -> Take {
    // Draw once from the remaining takes. No retries on the audio thread.
    let count = bank.len() - usize::from(last.is_some());
    let choice = (rng.next() * count as f64) as usize;
    let index = choice + usize::from(last.is_some_and(|i| choice >= i));
    *last = Some(index);
    bank[index]
}

struct Splash {
    layers: [Layer; 2],
    gain: [f64; 2],
}

struct Layer {
    pcm: &'static [[u8; 2]],
    cursor: f64,
    step: f64,
    gain: f64,
}
impl Layer {
    fn new(take: Take, rate: f64, pitch: f64, delay: f64, gain: f64) -> Self {
        let hz = f64::from(RATE) * pitch;
        Self {
            pcm: take[HEADER..].as_chunks::<2>().0,
            cursor: -delay * hz,
            step: hz / rate,
            gain: gain / 32768.,
        }
    }

    fn done(&self) -> bool {
        self.cursor >= (self.pcm.len() - 1) as f64
    }

    fn next(&mut self) -> f64 {
        let cursor = self.cursor;
        self.cursor += self.step;
        if cursor < 0. {
            return 0.;
        }
        let i = cursor as usize;
        let Some(pair) = self.pcm.get(i..i + 2) else {
            return 0.;
        };
        let a = f64::from(i16::from_le_bytes(pair[0]));
        let b = f64::from(i16::from_le_bytes(pair[1]));
        mix(a, b, cursor - i as f64) * self.gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Soundscape;

    fn contact(rate: u32, input: [f32; 4]) -> Vec<f32> {
        let mut sound = Soundscape::new(rate, 73);
        sound.splash(input[0], input[1], input[2], input[3]);
        let mut pcm = vec![0.; rate as usize * 2];
        sound.render_interleaved(&mut pcm);
        pcm
    }

    fn energy(samples: &[f32]) -> f64 {
        samples.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / samples.len() as f64
    }

    #[test]
    fn water_bank_uses_canonical_mono_pcm_with_tapered_endpoints() {
        assert_eq!(HEADER, 44);
        assert_eq!(RATE, 24000);
        for take in SPRAY.into_iter().chain(WADE).chain([PULL, PLUNGE]) {
            let read_u16 = |i| u16::from_le_bytes(take[i..i + 2].try_into().unwrap());
            let read_u32 = |i| u32::from_le_bytes(take[i..i + 4].try_into().unwrap());
            assert_eq!(&take[..4], b"RIFF");
            assert_eq!(read_u32(4) as usize + 8, take.len());
            assert_eq!(&take[8..16], b"WAVEfmt ");
            assert_eq!(read_u32(16), 16);
            assert_eq!(read_u16(20), 1);
            assert_eq!(read_u16(22), 1);
            assert_eq!(read_u32(24), RATE);
            assert_eq!(read_u32(28), RATE * 2);
            assert_eq!(read_u16(32), 2);
            assert_eq!(read_u16(34), 16);
            assert_eq!(&take[36..40], b"data");
            assert_eq!(read_u32(40) as usize, take.len() - HEADER);

            let (samples, remainder) = take[HEADER..].as_chunks::<2>();
            assert!(remainder.is_empty());
            assert_eq!(samples.first(), Some(&[0, 0]));
            assert_eq!(samples.last(), Some(&[0, 0]));
            let power = |window: &[[u8; 2]]| {
                window
                    .iter()
                    .map(|&v| f64::from(i16::from_le_bytes(v)).powi(2))
                    .sum::<f64>()
                    / window.len() as f64
            };
            let full = power(samples);
            assert!(full > 1.);
            let edge = RATE as usize / 250;
            assert!(power(&samples[..edge]) < full * 0.01);
            assert!(power(&samples[samples.len() - edge..]) < full * 0.01);
        }
    }

    #[test]
    fn successive_steps_choose_different_spray_and_wade_takes() {
        let mut mixer = WaterMixer::new(RATE, 73);
        let mut seen = [[false; 3]; 2];
        for _ in 0..32 {
            let previous = mixer.last;
            mixer.splash(WaterContact::Step, 1., 0.4, 3., 0.);
            let voice = mixer.voices[0].take().unwrap();
            for (component, (bank, layer)) in [&SPRAY, &WADE]
                .into_iter()
                .zip(voice.layers.iter().rev())
                .enumerate()
            {
                let choice = bank
                    .iter()
                    .position(|take| take[HEADER..].as_chunks::<2>().0 == layer.pcm)
                    .unwrap();
                assert_ne!(previous[component], Some(choice));
                assert_eq!(mixer.last[component], Some(choice));
                seen[component][choice] = true;
            }
        }
        assert!(seen.into_iter().flatten().all(|heard| heard));
    }

    #[test]
    fn delayed_spray_stays_silent_through_its_hold_off() {
        let delay_frames = RATE / 40;
        let mut layer = Layer::new(SPRAY[0], f64::from(RATE), 1., 0.025, 1.);
        for _ in 0..delay_frames {
            assert_eq!(layer.next(), 0.);
            assert!(!layer.done());
        }
        assert!((0..RATE / 12).any(|_| layer.next().abs() > 0.001));
    }

    #[test]
    fn water_contacts_are_deterministic_silent_when_dry_and_bounded() {
        for rate in [8000, 24000, 48000, 192000] {
            let pcm = contact(rate, [1., 0.4, 3., 0.]);
            assert_eq!(pcm, contact(rate, [1., 0.4, 3., 0.]));
            assert_eq!(pcm[0], 0.);
            assert_eq!(pcm[1], 0.);
            assert!(pcm.iter().all(|v| v.is_finite() && v.abs() < 0.96));
            assert!(energy(&pcm) > 0.00001);
            assert!(pcm[rate as usize * 12 / 10..].iter().all(|&v| v == 0.));
        }
        for input in [[0., 0.4, 2., 0.], [1., 0., 2., 0.], [f32::NAN, 1., 1., 1.]] {
            assert!(contact(24000, input).iter().all(|&v| v == 0.));
        }
    }

    #[test]
    fn water_contact_controls_change_energy_spectrum_and_stereo() {
        let quiet = contact(48000, [0.35, 0.3, 1., 0.]);
        let loud = contact(48000, [1.6, 0.3, 1., 0.]);
        assert!(energy(&loud) > 5. * energy(&quiet));
        let shallow = contact(48000, [1., 0.06, 2., 0.]);
        let deep = contact(48000, [1., 0.68, 2., 0.]);
        assert!(energy(&deep[24000..48000]) > 3. * energy(&shallow[24000..48000]));
        let fast = contact(48000, [1., 0.3, 7., 0.]);
        let slow = contact(48000, [1., 0.3, 0., 0.]);
        let brightness = |pcm: &[f32]| {
            let difference: Vec<_> = pcm.windows(4).step_by(2).map(|p| p[2] - p[0]).collect();
            energy(&difference) / energy(pcm)
        };
        assert!(brightness(&fast) > brightness(&slow));
        assert!(brightness(&shallow) > brightness(&deep));
        let panned = contact(48000, [1., 0.3, 2., -0.9]);
        let channel_energy = |channel| {
            panned
                .iter()
                .skip(channel)
                .step_by(2)
                .map(|&v| f64::from(v).powi(2))
                .sum::<f64>()
        };
        assert!(channel_energy(0) > 4. * channel_energy(1));
    }

    #[test]
    fn water_contacts_overlap_and_retire_without_allocating_voices() {
        let mut mixer = WaterMixer::new(RATE, 34);
        let mut admitted = WaterMixer::new(RATE, 34);
        let actions = [
            WaterContact::Step,
            WaterContact::Stroke,
            WaterContact::Landing,
        ];
        for action in actions.into_iter().cycle().take(VOICES) {
            mixer.splash(action, 1., 0.4, 3., 0.);
            admitted.splash(action, 1., 0.4, 3., 0.);
        }
        for _ in 0..20 {
            mixer.splash(WaterContact::Step, 2.4, 0.72, 7., 0.);
        }
        assert_eq!(mixer.voices.iter().flatten().count(), VOICES);
        let mut audible = false;
        for _ in 0..2 * RATE {
            let mut sample = [0.; 2];
            let mut expected = [0.; 2];
            mixer.mix_into(&mut sample);
            admitted.mix_into(&mut expected);
            assert_eq!(sample, expected);
            assert!(sample.iter().all(|v| v.is_finite()));
            audible |= sample[0].abs() > 0.001;
        }
        assert!(audible);
        assert!(mixer.voices.iter().all(Option::is_none));
        let mut silence = [0.; 2];
        mixer.mix_into(&mut silence);
        assert_eq!(silence, [0.; 2]);
        mixer.splash(WaterContact::Step, 1., 0.3, 2., 0.);
        assert_eq!(mixer.voices.iter().flatten().count(), 1);
    }
}
