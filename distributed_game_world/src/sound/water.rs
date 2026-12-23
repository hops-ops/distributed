//! A water contact combines displacement of the surface, fine spray and
//! entrained air bubbles. Each contact has its own envelope and noise stream,
//! so a trail of steps overlaps naturally without playing repeated samples.
use super::{finite, mix, pole, Resonator, Rng};

const VOICES: usize = 8;

pub(super) struct WaterMixer {
    rate: f64,
    rng: Rng,
    voices: [Option<Splash>; VOICES],
}
impl WaterMixer {
    pub(super) fn new(rate: u32, seed: u32) -> Self {
        Self {
            rate: f64::from(rate),
            rng: Rng::named(seed, "water contacts"),
            voices: std::array::from_fn(|_| None),
        }
    }
    pub(super) fn splash(&mut self, strength: f32, depth_m: f32, speed_m_s: f32, pan: f32) {
        let strength = f64::from(finite(strength, 0., 2.4));
        let depth = f64::from(finite(depth_m, 0., 0.72)) / 0.72;
        let speed = f64::from(finite(speed_m_s, 0., 7.)) / 7.;
        if strength == 0. || depth == 0. {
            return;
        }
        // Preserve existing decays when saturated instead of abruptly
        // truncating a voice. Eight overlaps cover normal running cadence.
        if let Some(slot) = self.voices.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(Splash::new(
                self.rate,
                &mut self.rng,
                strength,
                depth,
                speed,
                f64::from(finite(pan, -1., 1.)),
            ));
        }
    }
    pub(super) fn mix_into(&mut self, sample: &mut [f64; 2]) {
        for slot in &mut self.voices {
            if let Some(voice) = slot {
                for (channel, water) in sample.iter_mut().zip(voice.next()) {
                    *channel += water;
                }
                if voice.remaining == 0 {
                    *slot = None;
                }
            }
        }
    }
}

struct Splash {
    rng: Rng,
    remaining: u32,
    fade_samples: f64,
    attack: f64,
    attack_pole: f64,
    impact: f64,
    wash: f64,
    spray: f64,
    impact_decay: f64,
    wash_decay: f64,
    spray_decay: f64,
    low: f64,
    mid: f64,
    high: f64,
    low_pole: f64,
    mid_pole: f64,
    high_pole: f64,
    bubbles: [Resonator; 3],
    bubble_probability: f64,
    pan: [f64; 2],
}
impl Splash {
    fn new(rate: f64, rng: &mut Rng, strength: f64, depth: f64, speed: f64, pan: f64) -> Self {
        let mut rng = Rng::new((rng.next() * 4294967296.) as u32);
        let pitch = 0.86 + 0.28 * rng.next();
        let energy = 0.75 * strength.powf(0.8) * depth.min(0.14).sqrt() / 0.14_f64.sqrt();
        let duration = 0.24 + depth * 0.27 + speed * 0.08;
        let decay = |seconds: f64| (-1. / (seconds * rate)).exp();
        Self {
            rng,
            remaining: (duration * rate) as u32,
            fade_samples: 0.018 * rate,
            attack: 0.,
            attack_pole: 1. - decay(0.0035),
            impact: energy * (0.47 + depth * 0.4),
            wash: energy * (0.31 + depth * 0.36),
            spray: energy * (0.42 + speed * 0.55) * (1. - depth * 0.48),
            impact_decay: decay(0.025 + depth * 0.025),
            wash_decay: decay(0.075 + depth * 0.048),
            spray_decay: decay(0.036 + speed * 0.04),
            low: 0.,
            mid: 0.,
            high: 0.,
            low_pole: pole(mix(430., 180., depth), rate),
            mid_pole: pole(mix(3100., 1250., depth) * pitch, rate),
            high_pole: pole(mix(5400., 8400., speed), rate),
            bubbles: [
                Resonator::new(pitch * mix(960., 405., depth), 93., rate),
                Resonator::new(pitch * mix(1580., 720., depth), 135., rate),
                Resonator::new(pitch * mix(2380., 1140., depth), 210., rate),
            ],
            bubble_probability: (75. + 65. * depth + 42. * speed) / rate,
            pan: [(1. - pan * 0.88).sqrt(), (1. + pan * 0.88).sqrt()],
        }
    }

    fn next(&mut self) -> [f64; 2] {
        let noise = self.rng.noise();
        self.low += self.low_pole * (noise - self.low);
        self.mid += self.mid_pole * (noise - self.mid);
        self.high += self.high_pole * (noise - self.high);
        // Sparse impulses excite short, hollow bubble resonances. Different
        // pitches and isolated stereo droplets keep the wash from sounding
        // like continuous broadband hiss.
        let impulse = if self.rng.next() < self.bubble_probability {
            self.rng.noise()
        } else {
            0.
        };
        let bubble = self.bubbles[0].next(impulse)
            + self.bubbles[1].next(-0.7 * impulse)
            + self.bubbles[2].next(0.45 * impulse);
        let spray = self.high - self.mid;
        let body = self.low * self.impact * 2.4
            + (self.mid - self.low) * self.wash * 0.88
            + bubble * self.wash * 7.0;
        let spread = self.rng.noise() * self.spray * 0.09;
        let common = body + spray * self.spray * 0.7;
        // The two envelopes guarantee a zero start and a quiet, tapered end.
        let envelope = self.attack * (f64::from(self.remaining - 1) / self.fade_samples).min(1.);
        self.attack += self.attack_pole * (1. - self.attack);
        self.impact *= self.impact_decay;
        self.wash *= self.wash_decay;
        self.spray *= self.spray_decay;
        self.remaining -= 1;
        [
            (common + spread) * self.pan[0] * envelope,
            (common - spread) * self.pan[1] * envelope,
        ]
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
        let mut mixer = WaterMixer::new(24000, 34);
        for _ in 0..20 {
            mixer.splash(2.4, 0.72, 7., 0.);
        }
        assert_eq!(mixer.voices.iter().flatten().count(), VOICES);
        for _ in 0..24000 {
            let mut sample = [0.; 2];
            mixer.mix_into(&mut sample);
            assert!(sample.iter().all(|v| v.is_finite()));
        }
        assert!(mixer.voices.iter().all(Option::is_none));
        mixer.splash(1., 0.3, 2., 0.);
        assert_eq!(mixer.voices.iter().flatten().count(), 1);
    }
}
