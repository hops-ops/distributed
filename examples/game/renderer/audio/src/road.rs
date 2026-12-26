//! Road sound for the two closest occupied vehicles. No recordings or
//! per-quantum allocations. Wheel travel sets ratchet and pavement pulses.
//! Engine firing rate follows a short automatic transmission with separate
//! shift thresholds on acceleration and deceleration.
use super::{bounded, layout::*};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Default)]
struct Channel {
    speed: f32,
    effort: f32,
    brake: f32,
    skid: f32,
    pan: f32,
    gain: f32,
    rain: f32,
}

impl Channel {
    const SILENT: Self = Self {
        speed: 0.,
        effort: 0.,
        brake: 0.,
        skid: 0.,
        pan: 0.,
        gain: 0.,
        rain: 0.,
    };

    fn step(&mut self, to: &Self, amount: f32) {
        let chase = |x: &mut f32, y: f32| *x += (y - *x) * amount;
        chase(&mut self.speed, to.speed);
        chase(&mut self.effort, to.effort);
        chase(&mut self.brake, to.brake);
        chase(&mut self.skid, to.skid);
        chase(&mut self.pan, to.pan);
        chase(&mut self.gain, to.gain);
        chase(&mut self.rain, to.rain);
    }
}

#[derive(Clone, Copy)]
struct Voice {
    id: u16,
    kind: u8,
    target: Channel,
    live: Channel,
    gear: u8,
    rev: f32,
    motor: f32,
    hiss: f32,
    air: f32,
    travel: f32,
    rubber: f32,
    random: u32,
}

impl Voice {
    const EMPTY: Self = Self {
        id: 0,
        kind: 0,
        target: Channel::SILENT,
        live: Channel::SILENT,
        gear: 0,
        rev: 0.,
        motor: 0.,
        hiss: 0.,
        air: 0.,
        travel: 0.,
        rubber: 0.,
        random: 1,
    };

    fn set(&mut self, id: u16, seed: u32, fields: &[f32; ROAD_WIDTH], rain: f32) {
        let kind = bounded(fields[1], 0., SKATES as f32) as u8;
        if id != self.id || kind != self.kind {
            *self = Self {
                id,
                kind,
                random: seed.wrapping_add(id as u32 * 7919) | 1,
                ..Self::EMPTY
            };
        }
        let distance = bounded(fields[6], 0., 100.);
        self.target = Channel {
            speed: if fields[2].is_finite() {
                fields[2].clamp(-16., 16.)
            } else {
                0.
            },
            effort: bounded(fields[3], 0., 1.),
            brake: bounded(fields[4], 0., 1.),
            skid: bounded(fields[5], 0., 1.),
            gain: 1. / (1. + 0.13 * distance + 0.009 * distance * distance),
            pan: bounded(fields[7], -1., 1.),
            rain,
        };
        // Wheel speed in m/s. Avoid shifting back and forth at the
        // crossover between two ratios while under partial throttle.
        let speed = self.target.speed;
        let scale = if kind == TRUCK { 0.72 } else { 1. };
        self.gear = match self.gear {
            _ if speed < 0. => 0,
            0 if speed > 5.74 * scale => 1,
            1 if speed > 10.51 * scale => 2,
            1 if speed < 4.52 * scale => 0,
            2 if speed < 8.96 * scale => 1,
            i => i,
        };
    }

    fn sample(&mut self, dt: f32) -> f32 {
        self.live.step(&self.target, dt * 46.);
        let c = self.live;
        let v = c.speed.abs();
        // Split tyre rumble from the high-frequency air and tread noise.
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        let noise = self.random as i32 as f32 / 2147483648.;
        self.hiss += (noise - self.hiss) * (dt * 9330.).min(0.86);
        self.air += (self.hiss - self.air) * dt * 1059.;
        let rough = self.hiss - self.air;
        let rolling = (v * 0.117).min(1.);
        self.travel = (self.travel + v * dt) % 16.;
        let wind = rolling * rolling * (0.043 * self.air + 0.007 * noise);
        let tread = (0.15 * self.air + (0.018 + 0.035 * c.rain) * rough) * rolling;
        let s = match self.kind {
            CAR | TRUCK | MOTORCYCLE | MOPED => {
                let (idle, ratio, weight, edge) = match self.kind {
                    CAR => (29., 13.1, 0.87, 0.27),
                    TRUCK => (36., 13.42, 1.17, 0.41),
                    MOTORCYCLE => (26., 15.75, 0.93, 0.54),
                    _ => (19., 7.21, 0.73, 0.71),
                };
                let gearing = if self.kind == MOPED {
                    1.
                } else {
                    [1., 0.63, 0.425][self.gear as usize]
                };
                let desired = idle + ratio * gearing * v + c.effort * (6. + 11. * (1. - rolling));
                self.rev += (desired - self.rev) * dt * if desired > self.rev { 18. } else { 10. };
                self.motor = (self.motor + dt * self.rev * (1. + 0.048 * self.air)) % 2.;
                let phase = self.motor * TAU;
                let uneven = (phase * 0.5).sin();
                let cycle = phase.sin()
                    + edge * (phase * 2. + 0.23 * uneven).sin()
                    + 0.17 * (phase * 3. + 0.18).sin()
                    + 0.11 * uneven;
                let load = 0.046 + 0.038 * c.effort + 0.025 * rolling;
                let growl = weight
                    * load
                    * (cycle * (0.94 + 0.21 * uneven) + self.air * (1.12 + 1.6 * c.effort));
                self.rubber = (self.rubber + dt * (512. + v * 25. + 96. * rough)).fract();
                let scrape = c.skid * rolling * (0.045 * (self.rubber * TAU).sin() + 0.108 * rough);
                growl + tread + wind + scrape
            }
            BICYCLE => {
                let ratchet = (self.travel * 11.).fract();
                let tick = (-ratchet * 28.).exp() * rough * rolling;
                wind + tread * 0.54
                    + tick * (0.16 - 0.10 * c.effort)
                    + rough * 0.01 * c.brake * rolling
            }
            BOARD | SKATES => {
                // At a paving joint the two axles arrive separately.
                // Inline wheels transfer weight between left and right.
                let spacing = if self.kind == BOARD { 0.49 } else { 0.19 };
                let bump = |offset: f32| (-49. * (self.travel + offset).fract()).exp();
                let seam = bump(0.) + bump(spacing);
                let stride = if self.kind == BOARD {
                    1.
                } else {
                    0.68 + 0.28 * c.effort * (self.travel * TAU * 0.625).sin()
                };
                wind + (tread
                    + rolling * (0.085 * rough + 0.39 * seam * self.air + 0.11 * rough * c.brake))
                    * stride
            }
            _ => 0.,
        };
        s * c.gain
    }
}

pub(super) struct Mixer {
    voices: [Voice; ROAD_SLOTS],
    dt: f32,
    seed: u32,
}

impl Mixer {
    pub const fn empty() -> Self {
        Self {
            voices: [Voice::EMPTY; ROAD_SLOTS],
            dt: 0.,
            seed: 0,
        }
    }
    pub fn new(rate: u32, seed: u32) -> Self {
        Self {
            dt: 1. / rate.clamp(8000, 192000) as f32,
            seed,
            ..Self::empty()
        }
    }

    pub fn update(&mut self, frame: &[f32; FRAME_LEN]) {
        let rain = bounded(frame[0], 0., 1.);
        let rows = frame[ROAD_START..].as_chunks::<ROAD_WIDTH>().0;
        let id = |v: f32| bounded(v, 0., 250.) as u16;
        // If two drivers pass each other, keep each motor's phase.
        for voice in &mut self.voices {
            voice.target.gain = 0.;
        }
        for row in rows {
            let key = id(row[0]);
            if key == 0 {
                continue;
            }
            let Some(slot) = self.voices.iter().position(|v| v.id == key).or_else(|| {
                self.voices.iter().position(|v| {
                    v.id == 0 || (v.target.gain == 0. && !rows.iter().any(|r| id(r[0]) == v.id))
                })
            }) else {
                continue;
            };
            self.voices[slot].set(key, self.seed, row, rain);
        }
    }

    pub fn mix(&mut self, left: &mut [f32], right: &mut [f32]) {
        for voice in &mut self.voices {
            if voice.target.gain == 0. && voice.live.gain < 0.00001 {
                *voice = Voice::EMPTY;
                continue;
            }
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let value = voice.sample(self.dt);
                let pan = voice.live.pan * 0.79;
                *l = (*l + value * (1. - pan)).clamp(-0.96, 0.96);
                *r = (*r + value * (1. + pan)).clamp(-0.96, 0.96);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drive(id: u8, kind: u8, speed: f32, pan: f32) -> [f32; ROAD_WIDTH] {
        [id as f32, kind as f32, speed, 1., 0., 0., 0., pan]
    }

    fn mix(m: &mut Mixer, quantum: usize) -> (Vec<f32>, Vec<f32>) {
        let mut left = vec![0.; 8192];
        let mut right = left.clone();
        for (a, b) in left.chunks_mut(quantum).zip(right.chunks_mut(quantum)) {
            m.mix(a, b);
        }
        (left, right)
    }

    #[test]
    fn each_ride_is_spatial_continuous_across_quanta_and_fades_when_parked() {
        let mut heard = std::collections::HashSet::new();
        for code in [CAR, TRUCK, MOTORCYCLE, MOPED, BICYCLE, BOARD, SKATES] {
            let mut frame = [0.; FRAME_LEN];
            let mut mixer = Mixer::new(48_000, 24);
            let mut whole = Mixer::new(48_000, 24);
            frame[ROAD_START..][..ROAD_WIDTH].copy_from_slice(&drive(121, code, 6.2, 0.72));
            mixer.update(&frame);
            whole.update(&frame);
            let (left, right) = mix(&mut mixer, 128);
            let (l, r) = mix(&mut whole, 8192);
            assert_eq!(right, r);
            assert_eq!(left, l);
            let power = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
            assert!(
                power(&right) > 2. * power(&left) && power(&left) > 0.001,
                "{code}"
            );
            assert!(heard.insert(right[6039].to_bits()));
            assert!(right.iter().all(|x| x.is_finite() && x.abs() <= 0.96));
            mixer.update(&[0.; FRAME_LEN]);
            mix(&mut mixer, 128);
            let (quiet, _) = mix(&mut mixer, 128);
            assert!(quiet[4096..].iter().all(|x| *x == 0.));
        }
    }

    #[test]
    fn two_motors_keep_their_phase_when_the_order_of_the_nearest_drivers_flips() {
        let mut f = [0.; FRAME_LEN];
        let mut a = Mixer::new(44100, 14);
        let mut b = Mixer::new(44100, 14);
        f[ROAD_START..]
            .as_chunks_mut::<ROAD_WIDTH>()
            .0
            .copy_from_slice(&[drive(121, CAR, 9., 1.), drive(122, TRUCK, 4., -0.8)]);
        for m in [&mut a, &mut b] {
            m.update(&f);
            mix(m, 128);
        }
        a.update(&f);
        f[ROAD_START..].as_chunks_mut::<ROAD_WIDTH>().0.swap(0, 1);
        b.update(&f);
        assert_eq!(mix(&mut a, 128), mix(&mut b, 128));
    }
}
