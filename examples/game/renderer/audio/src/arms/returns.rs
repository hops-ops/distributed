//! The first reflection arrives from the nearest wall on each side and
//! from the roof. The listener probes the collision mesh a few times a
//! second. Crossfade the sends when a probe changes, leaving reflections
//! already on their way in the ring until they reach the listener.
use super::{Stereo, TAU};

const REACH: f32 = 24.;
const SPEED: f32 = 343.;

#[derive(Default, Clone, Copy, PartialEq)]
struct Path {
    wait: usize,
    gain: f32,
}

impl Path {
    fn new(rate: f32, metres: f32) -> Self {
        if !(0.0..=REACH).contains(&metres) || metres == 0. {
            return Self::default();
        }
        let d = metres.max(0.3);
        Self {
            wait: (rate * (2. * d / SPEED)).round() as usize,
            gain: 0.32 / (1. + 0.25 * d),
        }
    }
}

pub(super) struct Returns {
    rate: f32,
    at: usize,
    ring: Vec<Stereo>,
    last: [Path; 3],
    paths: [Path; 3],
    blend: f32,
    step: f32,
    low: f32,
    damping: f32,
}

impl Returns {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            at: 0,
            ring: vec![[0.; 2]; (rate * 2. * REACH / SPEED).ceil() as usize + 1],
            last: [Path::default(); 3],
            paths: [Path::default(); 3],
            blend: 1.,
            step: 1. / (rate * 0.022),
            low: 0.,
            damping: 1. - (-TAU * 4600. / rate).exp(),
        }
    }

    pub fn probe(&mut self, distances: [f32; 3], idle: bool) {
        let next = distances.map(|m| Path::new(self.rate, m));
        if self.paths != next {
            self.last = self.paths;
            self.paths = next;
            self.blend = if idle { 1. } else { 0. };
        }
    }

    fn send(&mut self, paths: [Path; 3], signal: f32) {
        // Crossfeed keeps a hard side wall audible in the opposite ear.
        // The overhead return is quieter and centred above the player.
        let gains = [[1., 0.32], [0.32, 1.], [0.62, 0.62]];
        for (path, [l, r]) in paths.into_iter().zip(gains) {
            if path.wait == 0 {
                continue;
            }
            let mut i = self.at + path.wait;
            if i >= self.ring.len() {
                i -= self.ring.len();
            }
            let x = signal * path.gain;
            self.ring[i][0] += x * l;
            self.ring[i][1] += x * r;
        }
    }

    pub fn step(&mut self, pair: Stereo) -> Stereo {
        self.low += self.damping * (0.5 * (pair[0] + pair[1]) - self.low);
        if self.blend < 1. {
            self.send(self.last, self.low * (1. - self.blend));
            self.blend = (self.blend + self.step).min(1.);
        }
        self.send(self.paths, self.low * self.blend);
        let out = std::mem::take(&mut self.ring[self.at]);
        self.at += 1;
        if self.at == self.ring.len() {
            self.at = 0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moving_listener_hears_existing_returns_at_their_original_delay() {
        for rate in [8000., 44100., 48000., 96000., 192000.] {
            let mut r = Returns::new(rate);
            r.probe([3.43, 17.15, f32::INFINITY], true);
            let silence = [0.; 2];
            for _ in 0..(0.03 * rate) as usize {
                assert_eq!(r.step(silence), silence);
            }
            assert_eq!(r.step([1., 1.]), silence);
            // Walk into the open immediately after the impulse.
            r.probe([0., f32::NAN, -5.], false);
            let left = (rate * 0.02).round() as usize;
            let right = (rate * 0.10).round() as usize;
            for n in 1..=right {
                let [l, r] = r.step(silence);
                if n < left {
                    assert_eq!([l, r], silence);
                }
                if n == left {
                    assert!(l > 0. && l > r * 3.);
                }
                if n == right {
                    assert!(r > 0. && r > l * 3.);
                }
            }
            for _ in 0..(rate * 0.2) as usize {
                r.step(silence);
            }
            assert_eq!(r.step([1., 1.]), silence);
            for _ in 0..(rate * 0.2) as usize {
                assert_eq!(r.step(silence), silence);
            }
        }
    }
}
