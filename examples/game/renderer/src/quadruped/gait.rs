//! A phase is one stride. During stance the foot retreats at ground
//! speed. During swing it recovers along an arc. Solve the elbow or stifle
//! on the appropriate side of the shoulder-to-wrist line on each frame.
use super::mesh::ease;
use super::*;
use game_sim::mobpit::companion::{CHARGE, FLIGHT, GUARD, POUNCE, STRIKE};
use std::f32::consts::{PI, TAU};

type Point = [f32; 2];
type Leg = [Point; 4];

pub(crate) struct Stride {
    pub dt: f32,
    pub speed: f32,
    pub level: u16,
    pub state: u8,
    pub guarding: bool,
    pub swimming: bool,
    pub reduced: bool,
    /// Ground at each planted pad, relative to the centre in model units.
    pub ground: [f32; 4],
}

pub(crate) struct Motion {
    breed: Breed,
    phase: f32,
    age: f32,
    speed: f32,
    rest: f32,
    sit: f32,
    water: f32,
    clock: f32,
    last: u8,
}

fn len([x, y]: Point, b: Point) -> f32 {
    (x - b[0]).hypot(y - b[1])
}

fn knee([x, y]: Point, end: Point, a: f32, b: f32, hind: bool) -> Point {
    let (dx, dy) = (end[0] - x, end[1] - y);
    let d = dx.hypot(dy).max(0.0001);
    let t = ((a * a - b * b + d * d) / (2. * d)).clamp(0., a);
    let h = (a * a - t * t).max(0.).sqrt() * if hind { 1. } else { -1. };
    [x + (dx * t - dy * h) / d, y + (dy * t + dx * h) / d]
}

fn pad(phase: f32, length: f32, stance: f32, height: f32) -> Point {
    let reach = length * stance * 0.5;
    if phase < stance {
        return [reach - phase * length, 0.];
    }
    let u = (phase - stance) / (1. - stance);
    let lift = (u * PI).sin().max(0.);
    let advance = u * u * (3. - 2. * u);
    [reach * (2. * advance - 1.), height * lift.powf(1.24)]
}

fn write_leg(slots: &mut [[f32; 4]], [a, b, c, d]: Leg) {
    slots[0] = [a[0], a[1], b[0], b[1]];
    slots[1] = [c[0], c[1], d[0], d[1]];
}

impl Motion {
    pub fn new(breed: Breed, seed: u8) -> Self {
        Self {
            breed,
            phase: 0.,
            age: f32::from(seed) * 0.113,
            speed: 0.,
            rest: 0.,
            sit: 0.,
            water: 0.,
            clock: 0.,
            last: 0,
        }
    }

    pub fn sample(&mut self, input: Stride) -> [[f32; 4]; 16] {
        let mut pose = [[0.; 4]; 16];
        let dt = input.dt.clamp(0., 0.12);
        self.age = (self.age + dt) % 4096.;
        let action = input.state >> 5;
        let striking = matches!(action, STRIKE | POUNCE | CHARGE);
        let species = self.breed.0;
        let cat = species == CAT;
        let dog = species == DOG;
        let goat = species == GOAT;
        self.rest = if input.speed > 0.11 || input.swimming || action != 0 || input.guarding {
            0.
        } else {
            self.rest + dt
        };
        let relax = if input.reduced { 0. } else { 1. };
        let resting = self.rest > if cat { 2.6 } else { 3.9 };
        let settle = resting && self.rest % 17. < if goat { 9. } else { 13. };
        self.sit = (self.sit + dt * if settle { 1.3 } else { -5.9 }).clamp(0., 1.);
        self.water += (f32::from(input.swimming) - self.water) * (1. - (-dt * 10.).exp());
        let sit = ease(0., 1., self.sit) * relax;
        let idle = self.age;
        // Keep the beat continuous between the 30 Hz authority samples.
        let stamp = f32::from(input.state & 31);
        self.clock = if self.last != input.state {
            stamp
        } else {
            (self.clock - dt * 30.).max(stamp - 1.)
        };
        self.last = input.state;
        let t = 1. - (self.clock / f32::from(FLIGHT)).clamp(0., 1.);
        let impact = if striking {
            ease(0.21, 0.48, t) * ease(0.7, 0.52, t)
        } else {
            0.
        };
        let leap = if action == POUNCE {
            ((t / 0.55).min(1.) * PI).sin().max(0.)
        } else {
            0.
        };
        let brace = if action == CHARGE {
            ease(0., 0.15, t) * ease(0.68, 0.44, t)
        } else {
            0.
        };
        let bark = if action == GUARD {
            ease(0., 0.25, t) * ease(0.93, 0.4, t)
        } else {
            0.
        };
        self.speed += (input.speed / self.breed.scale() - self.speed) * (1. - (-14. * dt).exp());
        let running = ease(1.9, 5.1, self.speed);
        let moving = ease(0.04, 0.85, self.speed).max(self.water);
        let length = 0.78 + 0.46 * ease(0.1, 2.2, self.speed) + 0.48 * running;
        let rate = (self.speed / length).min(if cat { 5.2 } else { 4.6 });
        self.phase = (self.phase + dt * (rate + (1.95 - rate) * self.water)).fract();
        let wave = self.phase * TAU;
        let breath = (idle * if cat { 3.7 } else { 2.91 }).sin() * relax;
        let bounce = -0.023 * (2. * wave - 0.28).sin() + 0.035 * running * (wave - 0.4).sin();
        let lift = moving * bounce * (1. - self.water) + 0.85 * leap;
        let windup = if striking { ease(0.22, 0., t) } else { 0. };
        let lower = if goat { 0. } else { sit };
        let graze = if goat {
            sit * (0.75 + 0.25 * (idle * 1.78).sin())
        } else {
            0.
        };
        let mut front =
            lift + 0.006 * breath + 0.01 * lower - 0.048 * windup - 0.065 * brace - 0.054 * graze;
        let mut rear = lift - (if cat { 0.228 } else { 0.306 }) * lower - 0.021 * windup;
        front += (input.ground[0] + input.ground[1]) * 0.39;
        rear += (input.ground[2] + input.ground[3]) * 0.39;
        let wag = if dog {
            (0.32 + 0.22 * lower + 0.17 * bark) * (idle * 8.31).sin()
        } else if cat {
            0.31 * (idle * 2.4).sin() + 0.12 * (idle * 5.23).cos() + 0.64 * lower
        } else {
            0.43 * (idle * 10.1).sin() * ease(0.17, 0.74, (idle * 1.19).cos())
        };
        let glance = ((idle * 1.7).sin() + 0.53 * (idle * 3.07).sin()).tanh();
        let look = (1. - moving * 0.77) * f32::from(!striking) * glance * relax;
        let blink = (1. - ((idle % if cat { 4.18 } else { 3.53 }) - 0.16).abs() / 0.114).max(0.);
        let neck = 0.034 * breath + 0.16 * lower - 0.82 * graze - 0.58 * brace - 0.21 * impact
            + 0.13 * bark
            + 0.17 * self.water;
        let pitch = 0.092 * look - 0.46 * graze - 0.49 * brace + 0.20 * impact + 0.12 * bark
            - 0.16 * moving;
        let tail = if cat {
            0.71 * running + 1.09 * lower
        } else {
            -0.41 * running - 0.15 - 0.06 * breath
        };
        let jaw = if dog {
            0.074 + 0.035 * breath + 0.21 * bark + 0.16 * impact + 0.08 * running
        } else {
            0.06 * graze + 0.14 * impact
        };
        let spark = match action {
            POUNCE => leap,
            CHARGE => brace,
            _ => bark,
        };
        pose[0] = [f32::from(species), f32::from(input.level), idle, spark];
        pose[1] = [front, rear, breath * 0.014, lower];
        pose[2] = [neck, pitch, 0.55 * look, blink];
        pose[3] = [wag * relax, tail, jaw, f32::from(input.guarding)];

        for hind in [false, true] {
            let rest = self.breed.leg(hind);
            let [hip, elbow, hock, toe] = rest;
            let base = if hind { 2 } else { 0 };
            write_leg(&mut pose[12 + base..], rest);
            for side in 0..2 {
                let i = base + side;
                // Four evenly spaced beats at a walk, diagonal pairs at
                // a trot, then a paired hind-leg push for the gallop.
                let walk = if hind { 0.72 } else { 0. } + side as f32 * 0.5;
                let trot = if hind { 0.5 } else { 0. } + side as f32 * 0.5;
                let gallop = if hind { 0.51 } else { 0. } + side as f32 * 0.153;
                let offset =
                    trot + (walk - trot) * ease(2., 0.55, self.speed) + (gallop - trot) * running;
                let phase = (self.phase + offset).fract();
                let [along, up] = pad(
                    phase,
                    length,
                    0.59 - 0.257 * running,
                    0.091 + 0.098 * running,
                );
                let (s, c) = (phase * TAU).sin_cos();
                let advance = moving * ((1. - self.water) * along + 0.16 * self.water * c);
                let shift = if hind {
                    0.284 * lower - 0.22 * leap
                } else {
                    0.011 * lower + 0.21 * leap
                };
                let floor = input.ground[i];
                let pad = [
                    toe[0] + advance + shift,
                    toe[1]
                        + floor
                        + moving * (up * (1. - self.water) + (0.15 + 0.071 * s) * self.water)
                        + leap * 0.95,
                ];
                let mut wrist = [
                    pad[0] + (hock[0] - toe[0]) - 0.21 * up * moving,
                    pad[1] + (hock[1] - toe[1]) + 0.19 * up * moving,
                ];
                if hind {
                    wrist[0] -= 0.207 * lower;
                    wrist[1] -= (if cat { 0.078 } else { 0.101 }) * lower;
                }
                let rise = if hind { rear } else { front };
                // The pelvis comes forward under the ribcage on sitting.
                // Match the shortened spine in the vertex shader.
                let tuck = if hind { 0.107 } else { -0.055 };
                let mut origin = [hip[0] + 0.24 * advance + tuck * lower, hip[1] + rise];
                let a = len(hip, elbow);
                let b = len(elbow, hock);
                // The scapula glides over the ribs to finish a long reach.
                let excess = (len(origin, wrist) - a - b + 0.004).max(0.);
                origin[1] -= excess.min(0.087);
                let hinge = knee(origin, wrist, a, b, hind);
                write_leg(&mut pose[4 + i * 2..], [origin, hinge, wrist, pad]);
            }
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_stance_cancels_forward_translation_and_swings_clear() {
        for (length, stance) in [(0.79, 0.59), (1.3, 0.45), (1.72, 0.333)] {
            let start = pad(0., length, stance, 0.19);
            for i in 1..100 {
                let phase = i as f32 / 100.;
                let foot = pad(phase, length, stance, 0.19);
                if phase <= stance {
                    assert!((phase * length + foot[0] - start[0]).abs() < 1e-5);
                    assert!(foot[1] < 1e-5);
                } else {
                    assert!(foot[1] > 0.);
                }
            }
        }
    }

    #[test]
    fn full_strides_rest_and_swimming_keep_all_four_pads_above_support() {
        for kind in [DOG, CAT, GOAT] {
            let mut m = Motion::new(Breed(kind), 1);
            for (speed, water, action) in [
                (0., false, 0),
                (1.2, false, 0),
                (4.7, false, 0),
                (1.4, true, 0),
                (16., false, CHARGE),
                (7.2, false, POUNCE),
                (0., false, GUARD),
            ] {
                for frame in 0..240 {
                    let ground = [0.011, 0.024, -0.024, -0.04];
                    let state = if action == 0 {
                        0
                    } else {
                        (action << 5) | (FLIGHT - frame % FLIGHT)
                    };
                    let pose = m.sample(Stride {
                        dt: 1. / 30.,
                        speed,
                        level: 2,
                        state,
                        guarding: action == GUARD,
                        swimming: water,
                        reduced: false,
                        ground,
                    });
                    assert!(pose.iter().flatten().all(|v| v.is_finite()));
                    for (i, h) in ground.into_iter().enumerate() {
                        let rest = m.breed.leg(i >= 2)[3][1];
                        assert!(pose[5 + i * 2][3] + 1e-5 >= h + rest);
                    }
                }
            }
        }
    }
}
