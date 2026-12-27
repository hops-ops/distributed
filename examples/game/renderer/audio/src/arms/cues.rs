//! Meridian's procedural crack, body, thump and action timings, expanded
//! with cartridge-specific resonances, early reflections, a falling case
//! and quieter handling layers. Arguments are seconds, Hz and linear gain.
use super::{
    filter, random, Mixer,
    Timbre::{self, *},
    Voice,
};

pub(super) struct Paint<'a> {
    pub mix: &'a mut Mixer,
    pub level: f32,
    pub pan: f32,
    pub angle: f32,
    pub pitch: f32,
    pub room: f32,
    pub delay: f32,
    pub cutoff: f32,
    pub dry: bool,
}

impl Paint<'_> {
    #[allow(clippy::too_many_arguments)]
    fn voice(
        &mut self,
        t: f32,
        shape: Timbre,
        hz: f32,
        q: f32,
        amp: f32,
        attack: f32,
        hold: f32,
        decay: f32,
        side: f32,
        send: f32,
    ) {
        let pan = (self.pan + side * (1. - self.pan.abs())).clamp(-1., 1.);
        let sr = self.mix.rate;
        let peak = amp * self.level;
        let per = |secs: f32| (secs * sr).round() as usize;
        let pitch = self.pitch * (1. + random(&mut self.mix.seed) * 0.012);
        let frequency = (hz * pitch).min(sr * 0.43);
        let (step, sweep) = if let Sine(to) = shape {
            (
                frequency * 2. / sr,
                ((to * pitch).min(sr * 0.43) / frequency).powf(1. / (decay * sr)),
            )
        } else {
            (0., 1.)
        };
        let noise = self.mix.seed;
        self.mix.add(Voice {
            wait: per(self.delay + t),
            remaining: per(attack + hold + decay),
            noise,
            filter: filter(shape, frequency, q, sr),
            state: [0.; 2],
            phase: 0.,
            step,
            sweep,
            gain: peak,
            attack: 0.,
            rise: 1. / (attack * sr).max(1.),
            sustain: per(attack + hold),
            decay: (-6.9 / (decay * sr)).exp(),
            cutoff: self.cutoff,
            low: 0.,
            lr: [((1. - pan) * 0.5).sqrt(), ((1. + pan) * 0.5).sqrt()],
            send: send * (0.075 + 0.175 * self.room),
            dry: self.dry,
            priority: peak * (if self.dry { 5. } else { 1. }),
            far_ear: usize::from(self.angle < 0.),
            lag: per(0.00060 * self.angle.abs()),
            shadow: 0.,
            shadow_cut: 1.
                - (-std::f32::consts::TAU * 16500. / ((1. + 5. * self.angle.abs()) * sr)).exp(),
        });
    }

    fn tone(&mut self, t: f32, hz: f32, end: f32, g: f32, len: f32) {
        self.voice(t, Sine(end), hz, 1., g, 0.0015, 0., len, 0., 0.45);
    }
    fn knock(&mut self, t: f32, hz: f32, q: f32, g: f32, len: f32) {
        self.voice(t, Band, hz, q, g, 0.0006, 0., len, 0., 0.5);
    }
    fn thud(&mut self, t: f32, hz: f32, g: f32, len: f32) {
        self.voice(t, Low, hz, 0.85, g, 0.002, 0., len, 0., 0.84);
    }
    fn click(&mut self, t: f32, hz: f32, g: f32) {
        self.knock(t, hz, 4.5, g * 1.8, 0.035);
        self.tone(t, hz * 0.46, hz * 0.42, g * 0.29, 0.047);
        self.thud(t + 0.002, 1200., g * 0.7, 0.033);
    }
    fn drift(&mut self, range: f32) -> f32 {
        random(&mut self.mix.seed) * range
    }

    fn report(&mut self, slot: u32, muzzle: u32) {
        let (crack, body, cutoff, thump, boom, gain) = match slot {
            2 => (0.05, 0.16, 1500., 95., 0.55, 0.80),
            3 => (0.09, 0.32, 1100., 62., 0.95, 1.),
            4 => (0.04, 0.14, 1300., 80., 0.60, 0.75),
            5 => (0.07, 0.36, 800., 52., 1.1, 1.),
            8 => return self.lance(),
            _ => return,
        };
        let muted = muzzle == 1;
        let held = self.level;
        self.level *= gain
            * match muzzle {
                1 => 0.3,
                2 => 1.4,
                _ => 1.,
            };
        self.mix.send = self.mix.send.max(0.44 * self.level.min(1.));
        self.voice(
            0.,
            High,
            2400.,
            0.7,
            if muted { 0.20 } else { 0.80 },
            0.0002,
            0.,
            crack,
            0.,
            0.54,
        );
        self.thud(0.001, cutoff, 1.86, body);
        self.knock(
            0.002,
            if muted { 910. } else { 1760. },
            1.25,
            0.72,
            crack * 1.15,
        );
        self.tone(
            0.001,
            thump * 2.2,
            thump * 0.5,
            boom * 0.75,
            0.16 + boom * 0.12,
        );
        self.voice(
            0.006,
            Low,
            thump * 4.,
            1.2,
            1.75,
            0.008,
            0.,
            body * 1.25,
            0.09,
            0.9,
        );
        self.knock(0.009, cutoff * 0.41, 2.1, 0.78, body * 0.8);
        if slot == 5 {
            self.voice(0.010, High, 1700., 0.8, 0.38, 0.0008, 0., 0.074, -0.16, 0.7);
            self.thud(0.022, 520., 1.95, 0.26);
        }
        // Reflections from the near wall or open terrain. The early
        // arrivals are close together indoors. Outdoors the tail spreads.
        for (i, pan) in [-0.67, 0.82, -0.37, 0.51].into_iter().enumerate() {
            let t = [0.042, 0.081, 0.119, 0.172][i] * (1. - 0.73 * self.room) + self.drift(0.003);
            let g = (0.54 + 0.22 * self.room) / (i + 1) as f32;
            self.voice(
                t,
                Low,
                1650. - 260. * i as f32,
                0.9,
                g,
                0.002,
                0.,
                body * 1.95,
                pan,
                1.,
            );
            self.voice(
                t + 0.005,
                Band,
                380.,
                1.7,
                g * 0.8,
                0.006,
                0.,
                body * 2.26,
                -pan,
                0.8,
            );
        }
        self.level = held;
        self.click(
            if slot == 3 { 0.07 } else { 0.032 },
            if slot == 2 { 4300. } else { 3420. },
            0.12,
        );
        if slot == 3 || slot == 5 {
            let t = if slot == 5 { 0.19 } else { 0.29 };
            self.knock(t, 1400., 2.4, 0.35, 0.12);
            self.click(t + 0.028, 2200., 0.20);
            self.thud(t + 0.148, 950., 0.4, 0.08);
            self.click(t + 0.17, 2900., 0.23);
        }
        let t = if slot == 5 {
            0.8
        } else if slot == 3 {
            0.92
        } else {
            0.54
        } + self.drift(0.08);
        let brass = if slot == 5 { 1800. } else { 4930. } + self.drift(490.);
        for (dt, amp, pan) in [(0., 0.056, 0.6), (0.089, 0.031, 0.71), (0.146, 0.018, 0.74)] {
            self.voice(
                t + dt,
                Sine(brass * 0.97),
                brass,
                1.,
                amp,
                0.0004,
                0.,
                0.105,
                pan,
                0.8,
            );
            self.voice(
                t + dt,
                Band,
                2400.,
                5.,
                amp * 2.4,
                0.0004,
                0.,
                0.032,
                pan,
                0.5,
            );
        }
    }

    fn lance(&mut self) {
        self.mix.send = 0.28;
        self.voice(0., High, 5200., 0.8, 0.52, 0.0004, 0., 0.053, 0., 0.75);
        self.tone(0., 2400., 520., 0.34, 0.18);
        self.tone(0.002, 5200., 1800., 0.13, 0.094);
        self.tone(0.014, 180., 70., 0.53, 0.22);
        for side in [-0.58, 0.58] {
            self.voice(
                0.019,
                Sine(370.),
                1260. + side * 21.,
                1.,
                0.09,
                0.006,
                0.,
                0.37,
                side,
                0.92,
            );
        }
        self.thud(0.003, 720., 0.93, 0.17);
    }

    fn impact(&mut self, material: u32) {
        match material {
            1 => {
                self.knock(0., 3300., 1.8, 0.39, 0.03);
                self.tone(0., 2350., 2290., 0.16, 0.34);
                self.tone(0.001, 3710., 3650., 0.084, 0.22);
                self.tone(0.002, 5900., 5800., 0.036, 0.12);
            }
            2 => {
                self.tone(0., 380., 240., 0.23, 0.08);
                self.knock(0., 900., 3., 0.77, 0.085);
                self.knock(0.009, 2200., 2.5, 0.35, 0.041);
            }
            3 => {
                self.thud(0., 320., 1.12, 0.14);
                self.tone(0., 105., 50., 0.27, 0.12);
                self.knock(0.019, 1200., 0.9, 0.22, 0.18);
            }
            4 => {
                self.voice(0., High, 2600., 0.5, 0.21, 0.008, 0., 0.26, 0., 0.6);
                self.tone(0.01, 300., 900., 0.11, 0.08);
                self.knock(0.031, 1500., 1.2, 0.3, 0.27);
            }
            5 => {
                self.thud(0., 670., 0.96, 0.115);
                self.tone(0.002, 190., 70., 0.29, 0.087);
                self.knock(0.009, 1660., 1.4, 0.24, 0.065);
            }
            _ => {
                self.knock(0., 2800., 1.2, 0.53, 0.048);
                self.thud(0.002, 700., 0.6, 0.103);
                self.voice(0.004, High, 5100., 0.7, 0.13, 0.0005, 0., 0.029, 0.03, 0.45);
                self.knock(0.026, 4210., 3., 0.15, 0.045);
            }
        }
    }

    /// A suspended plate. The modes are deliberately inharmonic, the
    /// smaller head plate rings higher, and a falling target hits its stop.
    fn plate(&mut self, kind: u32) {
        let size = if kind & 1 != 0 { 1.42 } else { 1. };
        self.knock(0., 3150., 1.9, 0.53, 0.042);
        self.thud(0.003, 535., 0.74, 0.084);
        for (t, hz, level, seconds, side) in [
            (0., 633., 0.16, 0.74, 0.03),
            (0.0006, 957., 0.085, 0.66, -0.04),
            (0.0012, 1597., 0.135, 0.95, 0.),
            (0.0021, 2548., 0.072, 0.38, 0.08),
            (0.0005, 3763., 0.04, 0.21, -0.06),
        ] {
            self.voice(
                t,
                Sine(hz * size * 0.996),
                hz * size,
                1.,
                level,
                0.0008,
                0.,
                seconds,
                side,
                0.87,
            );
        }
        if kind & 2 != 0 {
            self.knock(0.11, 811., 4., 0.32, 0.14);
            self.thud(0.24, 420., 1.25, 0.21);
            self.click(0.245, 2100., 0.16);
            self.tone(0.246, 345., 335., 0.065, 0.34);
        }
    }

    fn step(&mut self, kind: u32) {
        let heel = self.drift(0.003);
        self.thud(0., 490., 0.46, 0.082);
        self.knock(
            0.012 + heel,
            if kind == 3 { 1160. } else { 2500. },
            1.,
            0.096,
            0.111,
        );
        self.tone(0.004, 135., 65., 0.067, 0.082);
        // Change the toe scuff independently of the heel. Alternating
        // pan and pitch alone sound conspicuously regular at a steady run.
        match kind {
            1 => {
                self.knock(0.011, 1200., 4., 0.28, 0.12);
                self.tone(0.012, 581., 576., 0.043, 0.205);
                self.tone(0.024, 232., 228., 0.047, 0.27);
            }
            2 => {
                self.knock(0.011, 650., 4., 0.28, 0.12);
                self.knock(0.041, 333., 5., 0.18, 0.19);
            }
            3 => {
                for i in 0..4 {
                    let t = 0.018 + 0.018 * i as f32 + self.drift(0.009);
                    let hz = 2100. + self.drift(1100.);
                    self.knock(t, hz, 1.2, 0.038, 0.067);
                }
            }
            4 => {
                self.voice(0.011, High, 2150., 0.7, 0.067, 0.009, 0., 0.21, 0., 0.36);
                self.tone(0.077, 390., 890., 0.042, 0.08);
            }
            _ => self.knock(0.043 + heel, 2710., 1.2, 0.09, 0.068),
        }
        self.voice(
            0.062 + heel,
            Band,
            1240.,
            0.72,
            0.061,
            0.016,
            0.,
            0.092,
            0.,
            0.24,
        );
    }

    fn blast(&mut self) {
        self.mix.send = 0.62;
        self.voice(0., High, 1700., 0.7, 0.88, 0.001, 0., 0.106, 0., 0.85);
        self.thud(0.004, 770., 2.15, 0.93);
        self.tone(0.004, 120., 28., 0.91, 1.08);
        for side in [-0.83, 0.83] {
            self.voice(0.074, Low, 310., 0.77, 1.84, 0.07, 0.025, 1.79, side, 1.);
        }
        for i in 0..8 {
            let side = self.drift(0.82);
            let t = 0.135 + 0.066 * i as f32 + self.drift(0.03);
            self.voice(
                t,
                Band,
                3460. + side * 1700.,
                3.,
                0.21,
                0.001,
                0.,
                0.066,
                side,
                0.48,
            );
        }
    }

    pub fn play(&mut self, id: u32, kind: u32) {
        match id {
            1 => self.report(kind & 255, kind >> 8),
            2 => self.click(0., 2600., 0.22),
            3 => {
                self.knock(0., 700., 1.4, 0.28, 0.17);
                self.click(0.08, 3000., 0.11);
            }
            4 => {
                self.thud(0., 580., 0.26, 0.15);
                self.knock(0.01, 3000., 1., 0.08, 0.17);
            }
            5 => {
                self.click(0., 2200., 0.22);
                self.knock(0.05, 900., 3., 0.32, 0.1);
            }
            6 => {
                self.thud(0., 440., 0.43, 0.13);
                self.click(0., 1900., 0.29);
                self.click(0.06, 3400., 0.22);
            }
            7 => {
                self.knock(0., 1200., 3., 0.38, 0.078);
                self.click(0.05, 2400., 0.16);
            }
            8 => {
                self.click(0., 2600., 0.25);
                self.knock(0.025, 810., 2., 0.31, 0.09);
                self.click(0.09, 3900., 0.28);
            }
            9 => {
                self.voice(0., High, 3200., 0.65, 0.21, 0.03, 0., 1.36, 0., 0.6);
                self.voice(0.016, Band, 900., 1.4, 0.34, 0.05, 0., 1.10, 0.15, 0.3);
                self.click(0., 2400., 0.2);
            }
            10 => {
                self.tone(0., 660., 990., 0.105, 0.10);
                self.click(0.09, 3600., 0.12);
            }
            11 => self.click(0., 1700., 0.14),
            12 => self.voice(0., Low, 820., 0.81, 0.47, 0.028, 0., 0.23, -0.15, 0.4),
            13 => self.impact(kind),
            14 => self.step(kind),
            15 => {
                self.tone(0., 110., 42., 0.38, 0.21);
                self.thud(0., 510., 1., 0.20);
                self.knock(0.03, 1800., 1., 0.13, 0.13);
            }
            16 => {
                self.voice(0., Low, 790., 0.9, 0.61, 0.047, 0.034, 0.53, 0., 0.31);
                self.voice(
                    0.038, Band, 1990., 1.1, 0.12, 0.048, 0.094, 0.49, -0.32, 0.42,
                );
                for i in 0..7 {
                    let t = 0.062 + 0.043 * i as f32 + self.drift(0.021);
                    let hz = 2630. + self.drift(1250.);
                    self.knock(t, hz, 2., 0.088 - i as f32 * 0.009, 0.061);
                }
            }
            17 => {
                self.click(0., 3800., 0.2);
                self.knock(0.048, 2400., 3., 0.18, 0.088);
            }
            18 => {
                self.thud(0., 660., 0.36, 0.12);
                self.knock(0.032, 1600., 1.2, 0.24, 0.16);
            }
            19 => {
                self.tone(0., 2770., 2310., 0.085, 0.071);
                self.knock(0., 900., 2., 0.3, 0.056);
            }
            20 => self.blast(),
            21 => self.voice(0., High, 2400., 0.7, 0.13, 0.063, 1.04, 0.86, 0., 0.41),
            22 => {
                self.tone(0., 3420., 1550., 0.106, 0.22);
                self.knock(0., 3800., 3., 0.25, 0.03);
            }
            23 => {
                self.voice(0., High, 3100., 0.71, 0.39, 0.001, 0., 0.032, 0., 0.34);
                self.knock(0., 3400., 4., 0.51, 0.046);
                self.knock(0.012, 1450., 3., 0.35, 0.095);
            }
            24 => {
                self.tone(0., 130., 62., 0.26, 0.15);
                self.thud(0., 560., 0.62, 0.15);
            }
            25 => {
                self.tone(0., 1900., 1500., 0.136, 0.048);
                self.knock(0., 4200., 4., 0.22, 0.022);
            }
            26 => {
                self.tone(0., 2700., 2100., 0.16, 0.06);
                self.tone(0.024, 3600., 3300., 0.093, 0.096);
                self.knock(0., 5200., 5., 0.24, 0.024);
            }
            27 => {
                self.tone(0., 1250., 1200., 0.14, 0.074);
                self.tone(0.053, 1890., 1870., 0.144, 0.16);
                self.thud(0., 510., 0.46, 0.105);
            }
            28 => {
                self.tone(0., 62., 44., 0.36, 0.115);
                self.thud(0., 180., 0.66, 0.083);
                self.tone(0.17, 56., 40., 0.24, 0.12);
            }
            29 => {
                self.knock(0., 1550., 1.2, 0.43, 0.08);
                self.tone(0., 130., 62., 0.39, 0.16);
                self.thud(0., 540., 0.94, 0.196);
            }
            30 => {
                self.tone(0., 92., 44., 0.43, 0.39);
                self.thud(0., 380., 0.6, 0.24);
                self.tone(0.024, 2400., 1960., 0.105, 0.16);
            }
            31 => {
                // An off-axis double chirp warns of the Warden's reload.
                if kind == 1 {
                    self.tone(0., 1680., 930., 0.27, 0.14);
                    self.tone(0.088, 1430., 760., 0.21, 0.15);
                } else {
                    self.tone(0., 1320., 1810., 0.18, 0.115);
                }
                self.knock(0.025, 3100., 3., 0.17, 0.06);
            }
            32 => self.plate(kind),
            33 => {
                // Stock to shoulder and the glove taking up the weight.
                self.voice(0., Band, 1150., 0.65, 0.088, 0.019, 0., 0.19, -0.12, 0.08);
                if kind != 0 {
                    self.thud(0.072, 375., 0.26, 0.106);
                    self.click(0.084, 2350., 0.045);
                }
            }
            34 => {
                // Inhale, quiet release, or the longer recovery from an
                // exhausted breath hold. Keep these close to the listener.
                let (attack, len, amp, formant) = match kind {
                    1 => (0.061, 0.27, 0.098, 1560.),
                    2 => (0.059, 1.13, 0.16, 730.),
                    _ => (0.042, 0.52, 0.082, 860.),
                };
                self.voice(0., Band, formant, 1.6, amp, attack, 0.02, len, 0., 0.045);
                self.voice(
                    0.022,
                    Band,
                    formant * 2.34,
                    1.2,
                    amp * 0.42,
                    attack,
                    0.,
                    len,
                    -0.16,
                    0.06,
                );
                if kind == 2 {
                    self.voice(0.58, Band, 1350., 1.6, 0.107, 0.107, 0., 0.42, 0.08, 0.075);
                }
            }
            _ => {}
        }
    }
}
