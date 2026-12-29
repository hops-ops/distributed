//! Local, quiet answers to contact. Independent of the attack voice so
//! a cast can begin in the same audio block as a cancelled greeting.
const BANK: &[u8] = include_bytes!("../../clips/greetings.wav");
// Mono 16 kHz. Sample boundaries for hawk, owl, dog, cat and goat.
const AT: [usize; 6] = [0, 7040, 17920, 33920, 71040, 83840];
const GAIN: [f32; 5] = [0.027, 0.046, 0.048, 0.054, 0.038];

pub(super) struct Reply {
    clip: &'static [u8],
    position: f64,
    speed: f64,
    gain: f32,
    release: f32,
    surroundings: f32,
}

impl Reply {
    pub const fn new() -> Self {
        Self {
            clip: &[],
            position: 0.,
            speed: 1.,
            gain: 0.,
            release: 0.,
            surroundings: 0.,
        }
    }

    pub fn greet(&mut self, kind: u32) {
        if kind == 0 {
            self.release = self.release.min(0.024);
            return;
        }
        let i = kind as usize - 1;
        let Some(&gain) = GAIN.get(i) else { return };
        self.clip = &BANK[44 + 2 * AT[i]..44 + 2 * AT[i + 1]];
        self.gain = gain;
        self.surroundings = 0.;
        self.position = 0.;
        // Small pitch differences keep two successive responses distinct.
        self.speed = if self.speed >= 1. { 0.982 } else { 1.013 };
        self.release = f32::INFINITY;
    }

    pub fn mix(&mut self, dt: f32, left: &mut [f32], right: &mut [f32]) {
        if self.clip.is_empty() {
            return;
        }
        let step = 16_000. * self.speed * f64::from(dt);
        for (l, r) in left.iter_mut().zip(right) {
            if self.position >= (self.clip.len() / 2) as f64 || self.release <= 0. {
                self.clip = &[];
                return;
            }
            let fade = (self.release / 0.024).min(1.);
            // In a forest clearing even nearby water can mask a purr.
            // Follow the background only while replying. Let the ear
            // settle quickly and ease back after a louder wash.
            let delta = 0.5 * (l.abs() + r.abs()) - self.surroundings;
            self.surroundings += delta * dt * if delta > 0. { 34. } else { 4. };
            let presence = 1. + (40. * self.surroundings).min(2.27);
            let v =
                super::interpolate(self.clip, self.position as f32) * self.gain * fade * presence;
            *l = (*l + 0.95 * v).clamp(-0.96, 0.96);
            *r = (*r + v).clamp(-0.96, 0.96);
            self.position += step;
            self.release -= dt;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loud_background_lifts_the_voice_within_limits_regardless_of_block_size() {
        let render = |level: f32, block: usize| {
            let mut v = Reply::new();
            v.greet(4);
            let mut l = vec![level; 64000];
            let mut r = l.clone();
            for (x, y) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                v.mix(1. / 24000., x, y);
            }
            r
        };
        let quiet = render(0., 128);
        let loud = render(0.34, 128);
        assert_eq!(loud, render(0.34, 333));
        let peak = |samples: &[f32], level: f32| {
            samples.iter().map(|s| (s - level).abs()).fold(0., f32::max)
        };
        assert!((2.9..3.3).contains(&(peak(&loud, 0.34) / peak(&quiet, 0.))));
        assert!(peak(&loud, 0.34) < 0.16);
    }

    #[test]
    fn each_greeting_plays_once_and_fades_out_when_interrupted() {
        assert_eq!(&BANK[20..24], &[1, 0, 1, 0]);
        assert_eq!(&BANK[24..28], &16000u32.to_le_bytes());
        assert_eq!(&BANK[34..40], &[16, 0, b'd', b'a', b't', b'a']);
        assert_eq!(BANK.len(), 44 + AT[5] * 2);
        for rate in [8000, 44100, 48000, 96000] {
            let dt = 1. / rate as f32;
            for kind in 1..=5 {
                let mut v = Reply::new();
                v.greet(kind);
                let mut left = vec![0.; 3 * rate];
                let mut right = left.clone();
                v.mix(dt, &mut left, &mut right);
                assert!(v.clip.is_empty());
                assert_eq!(right[0], 0.);
                assert!(left.iter().all(|v| v.abs() < 0.06));
                assert!(right.iter().any(|v| v.abs() > 0.009));
                assert!(right[rate * 5 / 2..].iter().all(|v| *v == 0.));
                let peak = right.iter().position(|v| v.abs() > 0.009).unwrap();
                let mut cut = Reply::new();
                cut.greet(kind);
                left.fill(0.);
                // Vary block lengths on either side of the interruption.
                let mut out = vec![0.; peak + rate / 20];
                cut.mix(dt, &mut left, &mut out[..peak]);
                cut.greet(0);
                for (l, r) in left[peak..]
                    .chunks_mut(128)
                    .zip(out[peak..].chunks_mut(128))
                {
                    cut.mix(dt, l, r);
                }
                assert_eq!(out[..=peak], right[..=peak]);
                assert!(out[peak + rate / 40..].iter().all(|v| *v == 0.));
                assert!(cut.clip.is_empty());
                cut.greet(u32::MAX);
                assert!(cut.clip.is_empty());
            }
        }
    }
}
