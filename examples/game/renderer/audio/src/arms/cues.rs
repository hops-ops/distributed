//! Meridian's procedural crack, body, thump and action timings, expanded
//! with cartridge-specific resonances, early reflections, a falling case
//! and quieter handling layers. Arguments are seconds, Hz and linear gain.
use super::{
    filter, random, Mixer,
    Timbre::{self, *},
    Voice,
};
use crate::action;

mod paws;
mod street;

pub(super) struct Paint<'a> {
    pub mix: &'a mut Mixer,
    pub level: f32,
    pub mechanism: f32,
    pub pan: f32,
    pub lag: usize,
    pub shadow_cut: f32,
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
        // The mix was tuned at 48 kHz. At twice that rate the same
        // bandwidth admits half the white-noise power. Compensate the
        // bounded bands without changing voice priorities or oscillators.
        let gain = match shape {
            Low | Band => peak * (sr / 48_000.).sqrt(),
            _ => peak,
        };
        let per = |secs: f32| (secs * sr).round() as usize;
        let pitch = self.pitch * (1. + random(&mut self.mix.seed) * 0.012);
        let frequency = (hz * pitch).min(sr * 0.43);
        let (step, sweep) = match shape {
            Pcm(_) => (pitch / sr, 1.),
            Sine(to) => {
                let end = (to * pitch).min(sr * 0.43);
                (
                    frequency * 2. / sr,
                    (end / frequency).powf(1. / (decay * sr)),
                )
            }
            Hiss(to) => {
                let end = 1. - (-std::f32::consts::TAU * to / sr).exp();
                // The start follows occlusion. A release never brightens a muffled cue.
                (
                    0.,
                    (end / self.cutoff)
                        .min(1.)
                        .powf(1. / ((attack + hold + decay) * sr)),
                )
            }
            _ => (0., 1.),
        };
        // Starting a noise stream directly from the pitch generator would
        // replay the previous layer's noise just a few samples later.
        let noise = self.mix.seed.rotate_left(13).wrapping_mul(0x9e37_79b9);
        // Clip envelopes are baked in. Finish on their last frame
        // at the actual sample rate and the pitch chosen for this step.
        let (clip, hold, decay) = match shape {
            Pcm(bytes) => (bytes, bytes.len() as f32 / (48_000. * pitch), 0.),
            _ => (&[][..], hold, decay),
        };
        self.mix.add(Voice {
            wait: per(self.delay + t),
            clip,
            remaining: per(attack + hold + decay),
            noise,
            filter: filter(shape, frequency, q, sr),
            state: [0.; 2],
            phase: 0.,
            step,
            sweep,
            gain,
            attack: 0.,
            rise: 1. / (attack * sr).max(1.),
            sustain: per(attack + hold),
            decay: if decay > 0. {
                (-6.9 / (decay * sr)).exp()
            } else {
                0.
            },
            cutoff: self.cutoff,
            low: 0.,
            lr: [((1. - pan) * 0.5).sqrt(), ((1. + pan) * 0.5).sqrt()],
            send: send * (0.075 + 0.175 * self.room),
            dry: self.dry,
            priority: peak * (if self.dry { 5. } else { 1. }),
            far_ear: usize::from(self.pan < 0.),
            lag: self.lag,
            shadow: 0.,
            shadow_cut: self.shadow_cut,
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

    fn report(&mut self, kind: u32) {
        let slot = kind & 255;
        let muzzle = (kind >> 8) & 3;
        let (crack, body, cutoff, thump, boom, gain) = match slot {
            2 => (0.05, 0.16, 1500., 95., 0.55, 0.80),
            3 => (0.09, 0.32, 1100., 62., 0.95, 1.),
            4 => (0.04, 0.14, 1300., 80., 0.60, 0.75),
            5 => (0.07, 0.36, 800., 52., 1.1, 1.),
            8 => return self.lance(((kind >> 10) & 15) as f32 / 15.),
            9 => return self.rocket(),
            _ => return,
        };
        let muted = muzzle == 1;
        let held = self.level;
        self.level *= gain
            * (1. + self.drift(0.06))
            * match muzzle {
                1 => 0.3,
                2 => 1.4,
                _ => 1.,
            };
        self.mix.send = self.mix.send.max(0.44 * self.level.min(1.));
        self.voice(
            0.,
            Hiss(230.),
            2400.,
            0.7,
            if muted { 0.20 } else { 0.80 },
            0.0002,
            0.,
            crack,
            0.,
            0.54,
        );
        self.thud(0.001, if muted { 590. } else { cutoff }, 1.75, body);
        self.knock(
            0.002,
            if muted { 910. } else { 1760. },
            1.25,
            0.72,
            crack * 1.15,
        );
        self.tone(
            0.001,
            thump * 1.84,
            thump * 0.28,
            boom * 0.58,
            0.155 + boom * 0.11,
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
        // A short pressure front, then the air rushing out of the barrel.
        // Separate the pistol slide's quick slap from the carbine's dry,
        // double-edged crack and the longer wash of the two long guns.
        if muted {
            self.voice(0.004, Low, 620., 1., 1.1, 0.005, 0.011, 0.13, -0.13, 0.4);
            self.knock(0.016, 890., 4.8, 0.47, 0.12);
        } else {
            let (bite, follow, width, length) = match slot {
                2 => (2760., 0.012, 0.26, 0.17),
                3 => (3650., 0.019, 0.62, 0.43),
                4 => (4480., 0.006, 0.43, 0.205),
                _ => (1910., 0.027, 0.71, 0.46),
            };
            let late = follow * (1. + self.drift(0.11));
            self.voice(0., Band, bite, 0.62, 1.04, 0.0001, 0.0017, 0.038, 0., 0.85);
            self.voice(
                late,
                Band,
                bite * 0.57,
                0.74,
                0.53,
                0.0007,
                0.001,
                0.087,
                0.10,
                0.93,
            );
            for side in [-width, width] {
                let start = 0.008 + self.drift(0.004);
                self.voice(
                    start,
                    Low,
                    cutoff * 0.89,
                    0.68,
                    1.36,
                    0.005,
                    0.006,
                    length,
                    side,
                    0.95,
                );
            }
            // Distant, diffuse returns outlive the close slap. Keeping them
            // dark leaves the next trigger, the action and nearby steps clear.
            let tail = length + 0.28 + (1. - self.room) * 0.25;
            for side in [-0.76, 0.64] {
                let t = (0.095 + self.drift(0.039)) * (1. - 0.57 * self.room);
                let hz = if side < 0. { 470. } else { 720. };
                self.voice(t, Band, hz, 0.68, 0.56 * boom, 0.011, 0., tail, side, 0.9);
            }
        }
        if slot == 3 && !muted {
            let t = 0.146 + self.drift(0.022);
            self.voice(t, Band, 1470., 0.68, 0.47, 0.001, 0.002, 0.18, -0.57, 0.91);
            self.voice(
                t + 0.007,
                Low,
                650.,
                0.84,
                0.91,
                0.004,
                0.008,
                0.34,
                -0.23,
                0.96,
            );
        }
        if slot == 5 {
            self.voice(0.010, High, 1700., 0.8, 0.38, 0.0008, 0., 0.074, -0.16, 0.7);
            self.thud(0.022, 520., 2.18, 0.33);
            self.voice(0.019, Low, 235., 1.36, 2.65, 0.012, 0.022, 0.51, -0.16, 1.);
            self.voice(0.031, Sine(34.), 86., 1., 0.38, 0.009, 0., 0.39, 0., 0.57);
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
        self.level = held * self.mechanism;
        if slot == 2 {
            self.knock(0.053, 1710., 2.8, 0.48, 0.07);
            self.click(0.065, 2750., 0.18);
        } else if slot == 4 {
            self.knock(0.045, 940., 4.5, 0.48, 0.073);
        }
        let stroke = action::manual(slot as u8);
        if let Some(stroke) = stroke {
            let [pull, back, push, home] = stroke.travel;
            let pitch = if slot == 3 { 1.21 } else { 0.84 };
            for (start, end, ratio) in [(pull, back, pitch), (push, home, pitch * 1.22)] {
                let length = end - start;
                self.voice(
                    start,
                    Band,
                    1670. * ratio,
                    1.47,
                    0.24,
                    length * 0.25,
                    length * 0.44,
                    length * 0.4,
                    -0.1,
                    0.27,
                );
                self.slide(end - 0.072, ratio, 0.28);
            }
            self.knock(stroke.eject, 3050., 3.4, 0.17, 0.052);
            self.knock(back, 1060. * pitch, 2.4, 0.44, 0.12);
            self.click(back, 2400. * pitch, 0.29);
            self.thud(home, 950. * pitch, 0.66, 0.13);
            self.click(home, 2450. * pitch, 0.29);
            if slot == 3 {
                self.click(action::BOLT_LIFT[0], 2400., 0.16);
                let lock = action::BOLT_LIFT[3];
                self.knock(lock - 0.023, 1110., 3., 0.32, 0.103);
                self.click(lock, 3270., 0.32);
                self.tone(lock, 580., 380., 0.074, 0.067);
            } else {
                self.tone(home, 318., 207., 0.15, 0.099);
            }
        } else {
            self.click(0.032, if slot == 2 { 4300. } else { 3420. }, 0.12);
        }
        let landing = stroke.map_or(0., |s| s.eject) + 0.62 + self.drift(0.051);
        self.case(landing, slot == 5, (kind >> 14) & 7);
    }

    fn case(&mut self, t: f32, hull: bool, floor: u32) {
        // Wide plastic hulls tumble. Metal cases skip across hard ground.
        let side = 0.56 + self.drift(0.12);
        let brass = if hull { 1800. } else { 4930. } + self.drift(390.);
        let gap = if hull { 0.073 } else { 0.096 } + self.drift(0.016);
        match floor {
            1 => self.voice(t, Sine(847.), 855., 1., 0.04, 0.0006, 0., 0.24, side, 0.6),
            2 => self.voice(t, Band, 530., 2.6, 0.22, 0.0006, 0., 0.14, side, 0.32),
            3 => {
                self.voice(t, Band, 910., 1.15, 0.105, 0.001, 0., 0.109, side, 0.12);
                self.voice(
                    t + 0.007,
                    Band,
                    3190.,
                    1.6,
                    0.046,
                    0.005,
                    0.,
                    0.12,
                    side,
                    0.08,
                );
                return;
            }
            4 => {
                self.voice(
                    t,
                    Hiss(280.),
                    2280.,
                    0.69,
                    0.092,
                    0.003,
                    0.,
                    0.185,
                    side,
                    0.3,
                );
                self.voice(
                    t + 0.009,
                    Sine(1370.),
                    630.,
                    1.,
                    0.039,
                    0.003,
                    0.,
                    0.059,
                    side,
                    0.18,
                );
                return;
            }
            _ => {}
        }
        for (dt, amp, pan) in [
            (0., 0.056, side),
            (gap, 0.031, side + 0.12),
            (gap * 1.56, 0.018, side + 0.18),
        ] {
            self.voice(
                t + dt,
                Sine(brass * 0.97),
                brass,
                1.,
                amp * if hull || floor == 2 { 0.48 } else { 1. },
                0.0004,
                0.,
                0.105,
                pan,
                0.8,
            );
            self.voice(
                t + dt,
                Band,
                if hull { 890. } else { 2400. },
                if hull { 2. } else { 5. },
                amp * 2.4,
                0.0004,
                0.,
                0.032,
                pan,
                0.5,
            );
        }
    }

    fn slide(&mut self, t: f32, pitch: f32, amp: f32) {
        self.voice(
            t,
            Band,
            1620. * pitch,
            1.35,
            amp,
            0.008,
            0.013,
            0.069,
            -0.15,
            0.38,
        );
        self.voice(
            t + 0.009,
            Band,
            3670. * pitch,
            2.3,
            amp * 0.65,
            0.013,
            0.012,
            0.062,
            0.19,
            0.42,
        );
        self.knock(t + 0.023, 850. * pitch, 3., amp * 0.85, 0.061);
    }

    /// The charge that throws it out of the tube, then the motor on its way.
    fn rocket(&mut self) {
        self.mix.send = self.mix.send.max(0.44 * self.level.min(1.));
        self.voice(
            0.,
            Hiss(260.),
            2100.,
            0.7,
            0.78,
            0.0003,
            0.003,
            0.11,
            0.,
            0.7,
        );
        self.thud(0.001, 820., 1.9, 0.27);
        self.knock(0.003, 1240., 1.1, 0.62, 0.09);
        self.tone(0.002, 122., 31., 0.62, 0.34);
        self.voice(0.005, Low, 215., 1.2, 2.1, 0.009, 0.015, 0.40, 0., 0.9);
        for side in [-0.6, 0.6] {
            let hz = 1500. + 260. * side + self.drift(70.);
            self.voice(
                0.045,
                Band,
                hz * 1.5,
                0.5,
                0.4,
                0.03,
                0.09,
                0.58,
                side,
                0.85,
            );
            self.voice(
                0.06,
                Band,
                hz * 0.43,
                0.8,
                0.72,
                0.045,
                0.11,
                0.66,
                side,
                0.95,
            );
        }
        self.click(0.021, 2100., 0.1);
    }

    fn lance(&mut self, heat: f32) {
        // The capacitor snaps, then the field collapses. The coils
        // break up more audibly as the cell approaches its vent.
        self.mix.send = self.mix.send.max(0.36 * self.level.min(1.));
        self.voice(
            0.,
            Hiss(240.),
            3900.,
            0.75,
            0.71,
            0.0003,
            0.002,
            0.060,
            0.,
            0.85,
        );
        self.knock(0.001, 1780., 0.85, 0.63, 0.105);
        self.tone(0., 2310. + 220. * heat, 370., 0.35, 0.176);
        // Opposite detunings leave a shivering edge after the impulse.
        // Open the interval with heat while the bass stays put.
        let split = 9. + 36. * heat;
        for side in [-1., 1.] {
            self.voice(
                0.013,
                Sine(420.),
                1420. + side * split,
                1.,
                0.14,
                0.006,
                0.009,
                0.265,
                0.56 * side,
                0.86,
            );
        }
        self.tone(0.002, 4750., 1420., 0.14, 0.09);
        self.tone(0.005, 154., 44., 0.57, 0.29);
        self.voice(0.009, Low, 460., 1.1, 1.45, 0.007, 0.007, 0.30, 0., 0.8);
        for i in 0..5 {
            let side = self.drift(0.7);
            let at = 0.018 + 0.014 * i as f32 + self.drift(0.005);
            let hz = 4120. + self.drift(1620.);
            self.voice(
                at,
                Band,
                hz,
                1.4,
                (0.31 - i as f32 * 0.047) * (0.8 + heat),
                0.0002,
                0.,
                0.031,
                side,
                0.88,
            );
        }
        for side in [-0.58, 0.58] {
            self.voice(
                0.019,
                Sine(220.),
                735. + side * 23.,
                1.,
                0.076,
                0.006,
                0.,
                0.49,
                side,
                0.92,
            );
        }
        for side in [-0.75, 0.75] {
            self.voice(
                0.048,
                Band,
                510. + 120. * side,
                1.2,
                0.66,
                0.018,
                0.,
                0.74,
                side,
                0.97,
            );
            self.voice(
                0.075,
                Band,
                2320. + 630. * side,
                0.73,
                0.09 + 0.13 * heat,
                0.022,
                0.,
                0.47,
                side,
                0.79,
            );
        }
        self.thud(0.003, 700., 0.82, 0.178);
    }

    fn impact(&mut self, material: u32) {
        match material {
            1 => {
                self.knock(0., 3300., 1.8, 0.39, 0.03);
                self.tone(0.003, 740., 714., 0.075, 0.39);
                self.tone(0., 2350., 2290., 0.16, 0.34);
                self.tone(0.001, 3710., 3650., 0.084, 0.22);
                self.tone(0.002, 5900., 5800., 0.036, 0.12);
            }
            2 => {
                self.tone(0., 380., 240., 0.23, 0.08);
                self.knock(0., 900., 3., 0.77, 0.085);
                self.knock(0.009, 2200., 2.5, 0.35, 0.041);
                self.scatter(1380., 0.15, 0.021);
            }
            3 => {
                self.thud(0., 320., 1.12, 0.14);
                self.tone(0., 105., 50., 0.27, 0.12);
                self.knock(0.019, 1200., 0.9, 0.22, 0.18);
                self.scatter(740., 0.17, 0.043);
            }
            4 => {
                self.voice(0., Hiss(140.), 2600., 0.5, 0.26, 0.008, 0., 0.26, 0., 0.6);
                self.tone(0.01, 300., 900., 0.11, 0.08);
                self.knock(0.031, 1500., 1.2, 0.3, 0.27);
                for i in 0..3 {
                    let at = 0.051 + 0.045 * i as f32 + self.drift(0.019);
                    let hz = 590. + self.drift(220.);
                    self.tone(at, hz, hz * 1.88, 0.047, 0.062);
                }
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
                self.scatter(2990., 0.16, 0.052);
            }
        }
    }

    /// A few fragments fan out after contact, then settle. Their spacing
    /// and spectrum vary with the material independently of the first hit.
    fn scatter(&mut self, hz: f32, level: f32, gap: f32) {
        for i in 1..=3 {
            let time = (i as f32 + self.drift(0.41)) * gap;
            let centre = hz * (1. + self.drift(0.46));
            let pan = self.drift(0.56);
            self.voice(
                time,
                Band,
                centre,
                2.3,
                level / i as f32,
                0.0006,
                0.,
                0.063,
                pan,
                0.43,
            );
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
            5 | 6 => {
                // Warden. The ankle stops against its pin after the sole
                // lands. A short actuator sweep releases it under load.
                let ratio = if kind == 5 { 1. } else { 0.917 };
                self.knock(0.014 + heel, 1040. * ratio, 4.4, 0.20, 0.095);
                self.tone(0.018, 425. * ratio, 348. * ratio, 0.073, 0.11);
                self.click(0.041 + heel, 3070. * ratio, 0.047);
                self.voice(
                    0.057,
                    Sine(394. * ratio),
                    246. * ratio,
                    1.,
                    0.024,
                    0.024,
                    0.,
                    0.077,
                    0.,
                    0.08,
                );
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
        self.voice(0., Hiss(325.), 1700., 0.7, 0.88, 0.001, 0., 0.106, 0., 0.85);
        self.thud(0.004, 770., 2.15, 0.93);
        self.tone(0.004, 120., 28., 0.75, 1.03);
        self.voice(
            0.012, Band, 1040., 0.92, 1.11, 0.006, 0.023, 0.33, -0.14, 0.93,
        );
        self.scatter(860., 0.52, 0.102);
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
            1 => self.report(kind),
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
                self.slide(0.021, 0.86, 0.22);
                self.thud(0.086, 560., 0.4, 0.13);
                self.knock(0.05, 900., 3., 0.32, 0.1);
            }
            6 => {
                self.slide(0., 0.94, 0.29);
                self.thud(0.05, 440., 0.74, 0.16);
                self.click(0., 1900., 0.29);
                self.click(0.06, 3400., 0.22);
            }
            7 => {
                self.slide(0., 0.81, 0.16);
                self.knock(0., 1200., 3., 0.38, 0.078);
                self.click(0.05, 2400., 0.16);
            }
            8 => {
                self.slide(0.013, 1.16, 0.25);
                self.click(0., 2600., 0.25);
                self.knock(0.025, 810., 2., 0.31, 0.09);
                self.click(0.09, 3900., 0.28);
            }
            9 => {
                self.voice(0., Hiss(160.), 3200., 0.65, 0.18, 0.03, 0., 1.36, 0., 0.6);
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
                self.voice(0., Hiss(180.), 1840., 0.7, 0.17, 0.003, 0., 0.086, 0., 0.42);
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
            35..=41 => self.street(id, kind),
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
