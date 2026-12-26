//! Short, positionable collision sounds. Each contact excites a low
//! chassis mode plus the resonances and secondary impacts of what it hit.
//! Finish the decay locally even if the source has left the audible rooms.
use super::{attenuation, bounded, layout::*, noise};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct Hit {
    material: u8,
    age: f32,
    gain: f32,
    pan: f32,
    force: f32,
    pitch: f32,
    seed: u32,
    bass: f32,
    body: f32,
    grain: f32,
    pieces: f32,
}

impl Hit {
    const OFF: Self = Self {
        material: 0,
        age: 0.,
        gain: 0.,
        pan: 0.,
        force: 0.,
        pitch: 1.,
        seed: 0,
        bass: 0.,
        body: 0.,
        grain: 0.,
        pieces: 0.,
    };

    fn sample(&mut self, dt: f32) -> f32 {
        let t = self.age;
        self.age += dt;
        let force = self.force;
        let white = noise(&mut self.seed);
        self.grain += (white - self.grain) * (dt * 11400.).min(0.91);
        self.body += (self.grain - self.body) * dt * 1570.;
        let rasp = self.grain - self.body;
        let tick = (-103. * t).exp();
        let punch = (-17. * t).exp();
        self.bass += dt * (55. + 42. * punch + 92. * tick) * self.pitch;
        let thump = punch * (0.48 * (self.bass * TAU).sin() + 1.6 * self.body);
        // Secondary, irregular taps as glass, grit and fragments fall.
        self.pieces *= 1. - dt * 162.;
        if white > 1. - dt * 116. && t > 0.043 {
            self.pieces = noise(&mut self.seed).abs();
        }
        let chips = self.pieces * (-4.9 * t).exp();
        let phase = t * TAU * self.pitch;
        let ring = |hz: f32| (phase * hz).sin();
        // The hinge creaks up in pitch for part of its travel. Closing
        // lands the wood first and seats the latch a few milliseconds later.
        if self.material == HANDLE {
            // Spring and metal pawl unwind, then the door seal releases.
            let release = (t - 0.054).max(0.);
            let lock = (0.89 * rasp + 0.24 * ring(1390.)) * tick;
            let seal = (0.62 * self.body + 0.154 * ring(261.))
                * (release * 880.).min(1.)
                * (-31. * release).exp();
            return self.gain * (t * 1750.).min(1.) * (lock + seal);
        }
        if self.material == SLAM {
            // An air pulse in the closed cabin, flexing sheet metal and
            // a second, short metal strike when the latch catches.
            let catch = (t - 0.023).max(0.);
            let shell = 0.23 * ring(157.) + 0.135 * ring(311.) + 0.4 * self.body;
            let click = (rasp * 0.81 + 0.148 * ring(1178.))
                * (catch * 1380.).min(1.)
                * (-89. * catch).exp();
            return self.gain
                * (t * 700.).min(1.)
                * (0.92 * thump + shell * (-19. * t).exp() + click);
        }
        if self.material == HINGE {
            let slide = (phase * (204. + 113. * t) + 0.56 * ring(12.)).sin();
            let wood = 0.32 * ring(186.) * tick + 0.35 * self.body * punch;
            let rub = 0.051 * slide + 0.036 * ring(631.) + 0.16 * rasp;
            return self.gain * (t * 1100.).min(1.) * (wood + rub * (1. - tick) * (-9.1 * t).exp());
        }
        if self.material == LATCH {
            let bolt = (t - 0.042).max(0.);
            let click =
                (bolt * 3600.).min(1.) * (-74. * bolt).exp() * (0.18 * ring(1328.) + 0.66 * rasp);
            return self.gain
                * (t * 1210.).min(1.)
                * (0.42 * thump + click + 0.29 * ring(171.) * (-34. * t).exp());
        }
        let (decay, tone) = match self.material {
            BODY => (29., 0.15 * ring(133.) + 1.4 * self.body + 0.25 * rasp),
            WOOD => {
                let snap = (-105. * (t - 0.056).abs()).exp();
                (
                    13.,
                    (0.6 + snap * 4.) * (0.72 * rasp + 0.17 * ring(287.) + 0.12 * ring(691.)),
                )
            }
            WALL => (11., 1.37 * self.grain + self.body + 0.12 * ring(165.)),
            PANEL => (
                9.,
                0.18 * ring(181.)
                    + 0.11 * ring(319.)
                    + 0.053 * ring(723.)
                    + (0.84 + 0.36 * ring(44.)) * rasp,
            ),
            POST | PIPE => (
                6.,
                0.094 * ring(344.) + 0.088 * ring(732.) + 0.061 * ring(1181.) + 0.54 * rasp,
            ),
            _ => return 0.,
        };
        let tail = match self.material {
            PANEL | POST if force > 0.5 => {
                chips * (1.8 * rasp + 0.28 * ring(2432.) + 0.21 * ring(3187.))
            }
            PIPE => (1. - punch) * (-1.6 * t).exp() * (0.43 * rasp + 0.24 * self.body),
            WALL | WOOD => chips * (self.grain + 1.3 * self.body),
            _ => 0.,
        };
        let envelope = (t * 1900.).min(1.) * ((1.65 - t) * 12.).clamp(0., 1.);
        let attack = tick * (0.26 + force) * rasp;
        self.gain * envelope * (thump + attack + tone * (-decay * t).exp() + force * tail)
    }
}

pub(super) struct Impacts {
    hits: [Hit; 6],
    recent: [u32; 32],
    cursor: usize,
}

impl Impacts {
    pub const fn new() -> Self {
        Self {
            hits: [Hit::OFF; 6],
            recent: [0; 32],
            cursor: 0,
        }
    }

    pub fn update(&mut self, packet: &[f32], seed: u32) {
        for &[id, code, speed, distance, pan] in packet.as_chunks::<IMPACT_WIDTH>().0 {
            let id = bounded(id, 0., 16_777_215.) as u32;
            let material = bounded(code, 0., SLAM as f32) as u8;
            if id == 0 || material == 0 || self.recent.contains(&id) {
                continue;
            }
            self.recent[self.cursor] = id;
            self.cursor = (self.cursor + 1) % self.recent.len();
            let distance = bounded(distance, 0., 64.);
            let force = (bounded(speed, 0., 24.) * 0.083).min(1.);
            let gain = attenuation(distance) * (0.104 + 0.63 * force);
            // Preserve a loud attack when another contact arrives in the
            // same packet, even with six simultaneous decays.
            let level = |h: &Hit| h.gain / (1. + 12. * h.age);
            let slot = self
                .hits
                .iter_mut()
                .min_by(|a, b| level(a).total_cmp(&level(b)))
                .unwrap();
            if level(slot) > gain {
                continue;
            }
            let mut random = seed.wrapping_add(id.wrapping_mul(0x9e3779b9)) | 1;
            *slot = Hit {
                material,
                gain,
                force,
                pan: bounded(pan, -1., 1.) * 0.74,
                pitch: 1. + 0.12 * noise(&mut random) - 0.13 * force,
                seed: random,
                ..Hit::OFF
            };
        }
    }

    pub fn mix(&mut self, left: &mut [f32], right: &mut [f32], dt: f32) {
        for hit in &mut self.hits {
            if hit.gain <= 0. {
                continue;
            }
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let sample = hit.sample(dt);
                *l = (*l + sample * (1. - hit.pan)).clamp(-0.96, 0.96);
                *r = (*r + sample * (1. + hit.pan)).clamp(-0.96, 0.96);
                if hit.age >= if hit.material == PIPE { 1.65 } else { 1. } {
                    *hit = Hit::OFF;
                    break;
                }
            }
        }
    }
}
