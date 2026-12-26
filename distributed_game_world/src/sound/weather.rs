//! AllWeatherJS continuous stereo weather bed and delayed thunder synthesis.
use super::{limit, mix, Rng, TAU};
const CONTROL: usize = 64;
fn partial(hz: f64, rate: f64) -> f64 {
    1. - (-TAU * hz / rate).exp()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WeatherAudio {
    pub rain: f32,
    pub wind: f32,
    pub storm: f32,
    pub snow: f32,
    pub shelter: f32,
    pub drips: Option<f32>,
    pub gutter: Option<f32>,
    pub season: u8,
    pub gust: f32,
    pub wind_pan: f32,
}
impl WeatherAudio {
    fn bounded(self) -> Self {
        let f = |x| super::finite(x, 0., 1.);
        Self {
            rain: f(self.rain),
            wind: f(self.wind),
            storm: f(self.storm),
            snow: f(self.snow),
            shelter: f(self.shelter),
            drips: self.drips.map(f),
            gutter: self.gutter.map(f),
            season: self.season.min(3),
            gust: f(self.gust),
            wind_pan: super::finite(self.wind_pan, -1., 1.),
        }
    }
}

struct Drift {
    u: f64,
    start: f64,
    end: f64,
    speed: f64,
    seconds: f64,
}
impl Drift {
    fn new(rng: &mut Rng, seconds: f64) -> Self {
        Self {
            u: 1.,
            start: 0.,
            end: rng.next(),
            speed: 0.,
            seconds,
        }
    }
    fn next(&mut self, rng: &mut Rng, rate: f64) -> f64 {
        if self.u >= 1. {
            self.start = self.end;
            self.end = rng.next();
            self.speed = CONTROL as f64 / (rate * self.seconds * (0.45 + rng.next()));
            self.u -= 1.;
        }
        self.u += self.speed;
        mix(self.start, self.end, self.u * self.u * (3. - 2. * self.u))
    }
}

struct Texture {
    rng: Rng,
    alpha: [f64; 5],
    state: [f64; 5],
    r: f64,
    detune: f64,
    tone: f64,
    exciter: f64,
    y: f64,
    z: f64,
    rate: f64,
}
impl Texture {
    fn new(rate: f64, seed: u32, detune: f64) -> Self {
        Self {
            rng: Rng::new(seed),
            alpha: [6850., 2380., 680., 187., 39.].map(|hz| partial(hz, rate)),
            state: [0.; 5],
            r: (-TAU * 45. / rate).exp(),
            detune,
            tone: 0.,
            exciter: 0.,
            y: 0.,
            z: 0.,
            rate,
        }
    }
    fn tune(&mut self, hz: f64) {
        let w = TAU * hz * self.detune / self.rate;
        self.tone = 2. * self.r * w.cos();
        self.exciter = (1. - self.r) * w.sin();
    }
    fn next(&mut self, levels: [f64; 5]) -> f64 {
        let x = self.rng.noise();
        let mut q = x;
        for (s, a) in self.state.iter_mut().zip(self.alpha) {
            *s += a * (q - *s);
            q = *s;
        }
        let ring = self.tone * self.y - self.r * self.r * self.z + self.exciter * x;
        self.z = self.y;
        self.y = ring;
        let [spray, rustle, roof, wind, dc] = self.state;
        (spray - rustle) * levels[0]
            + (rustle - roof) * levels[1]
            + (roof - wind) * levels[2]
            + (wind - dc) * levels[3]
            + ring * levels[4]
    }
}
#[derive(Clone, Copy)]
enum DropKind {
    Eaves,
    Pipe,
    Roof,
    Leaf,
    Rain,
}
#[derive(Default)]
struct Drop {
    frames: usize,
    y: f64,
    z: f64,
    step: f64,
    target: f64,
    damping: f64,
    grit: f64,
    loss: f64,
    splash: bool,
    lag: i64,
    bump: f64,
    last: f64,
    coefficient: f64,
    loss2: f64,
    left: f64,
    right: f64,
}
struct Drops {
    pool: Vec<Drop>,
    rng: Rng,
    rate: f64,
    bend: f64,
}
impl Drops {
    fn new(rate: f64, seed: u32) -> Self {
        Self {
            pool: Vec::with_capacity(20),
            rng: Rng::new(seed),
            rate,
            bend: partial(19., rate),
        }
    }
    fn tap(&mut self, kind: DropKind, amount: f64) {
        if self.pool.len() == 20 {
            return;
        }
        let size = self.rng.next();
        let depth = self.rng.next();
        let mut pan = self.rng.noise();
        let (hz, decay, sweep, grit, level) = match kind {
            DropKind::Eaves => (
                533. + 1530. * size,
                0.006 + 0.009 * depth,
                0.13 + 0.22 * size,
                0.92,
                0.168,
            ),
            DropKind::Pipe => {
                pan = 0.49 + 0.19 * pan;
                (
                    278. + 911. * size,
                    0.005 + 0.007 * depth,
                    0.064 + 0.092 * size,
                    1.09,
                    0.078,
                )
            }
            DropKind::Roof => (
                210. + 640. * size,
                0.004 + 0.009 * depth,
                0.032,
                1.24,
                0.073,
            ),
            DropKind::Leaf => (1500., 0.006 + 0.009 * depth, 0., 1., 0.046),
            DropKind::Rain => (
                710. + 2340. * size,
                0.0018 + 0.004 * depth,
                0.16,
                1.24,
                0.084,
            ),
        };
        let angle = TAU * (hz / self.rate).min(0.29);
        let r = (-1. / (decay * self.rate)).exp();
        let gain = level * amount * (0.28 + 0.72 * depth * depth);
        let mut v = Drop {
            frames: (6. * decay * self.rate).ceil() as usize,
            y: if matches!(kind, DropKind::Leaf) {
                0.
            } else {
                angle.sin()
                    * if matches!(kind, DropKind::Eaves) {
                        0.61
                    } else {
                        1.
                    }
            },
            step: 2. * r * angle.cos(),
            target: 2. * r * (angle * (1. + sweep)).cos(),
            damping: r * r,
            grit,
            loss: if matches!(kind, DropKind::Leaf) {
                r
            } else {
                (-1. / (self.rate * 0.0024)).exp()
            },
            splash: matches!(kind, DropKind::Eaves),
            left: gain * (1. - pan).sqrt(),
            right: gain * (1. + pan).sqrt(),
            ..Drop::default()
        };
        if v.splash {
            let pitch = TAU * (204. + 468. * depth) / self.rate;
            let sustain = (-1. / (self.rate * 0.008)).exp();
            v.lag = ((0.007 + 0.017 * size) * self.rate).round() as i64;
            v.bump = pitch.sin() * 0.52;
            v.coefficient = 2. * sustain * pitch.cos();
            v.loss2 = sustain * sustain;
        }
        self.pool.push(v);
    }
    fn add(&mut self, sample: &mut [f64; 2]) {
        for j in (0..self.pool.len()).rev() {
            let v = &mut self.pool[j];
            let mut x = v.y + v.grit * self.rng.noise();
            if v.splash {
                v.lag -= 1;
                if v.lag == 0 {
                    v.grit += 0.25;
                }
                x += v.bump;
                let bump = v.coefficient * v.bump - v.loss2 * v.last;
                v.last = v.bump;
                v.bump = bump;
            }
            v.grit *= v.loss;
            let y = v.step * v.y - v.damping * v.z;
            v.z = v.y;
            v.y = y;
            v.step += self.bend * (v.target - v.step);
            sample[0] += x * v.left;
            sample[1] += x * v.right;
            v.frames -= 1;
            if v.frames == 0 {
                self.pool.swap_remove(j);
            }
        }
    }
}

const REFLECTIONS: [f64; 8] = [0.17, 0.29, 0.46, 0.70, 1.01, 1.42, 1.96, 2.62];
const GAINS: [f64; 8] = [0.34, 0.27, 0.22, 0.17, 0.13, 0.095, 0.068, 0.046];
const SIDES: [f64; 8] = [0.27, -0.23, 0.20, -0.17, 0.14, -0.12, 0.09, -0.07];
struct Thunder {
    rng: Rng,
    start: u64,
    end: u64,
    rate: f64,
    crack_rate: f64,
    crack: Vec<f32>,
    body: Vec<f32>,
    duck: Vec<f32>,
    echo: Vec<f32>,
    delay: [usize; 8],
    pan: [[f64; 2]; 8],
    cuts: [f64; 8],
    echo_state: [f32; 8],
    alpha: [f64; 8],
    filter: [f64; 8],
    distance_gain: f64,
    level: f64,
    crack_air: f64,
    body_air: f64,
    direct_pan: [f64; 2],
    inside: Option<f64>,
    shelter_alpha: f64,
}
impl Thunder {
    fn new(start: u64, distance: f64, pan: f64, strength: f64, rate: f64, seed: u32) -> Self {
        let mut rng = Rng::new(seed);
        let metres = distance.max(0.);
        let air = 1. / (1. + metres / 430.);
        let distance_gain = strength / 1_f64.hypot(metres / 1660.);
        let level = 0.36 * (rate / 48000.).sqrt() * distance_gain;
        let crack_rate = rate.min(8000.);
        let mut crack = vec![0.; (0.23 * crack_rate).ceil() as usize + 1];
        for (i, c) in crack.iter_mut().enumerate().skip(1) {
            let t = i as f64 / crack_rate;
            *c = ((1. - (-t / 0.0008).exp()) * (-t / 0.052).exp()) as f32;
        }
        for _ in 0..30 {
            let centre = ((0.003 + 0.16 * rng.next().powf(1.18)) * crack_rate).round() as usize;
            let decay = (0.002 + 0.009 * rng.next()) * crack_rate;
            let mut tail = 0.07 + 0.24 * rng.next();
            let end = crack.len().min(centre + (5.5 * decay).ceil() as usize);
            let loss = (-1. / decay).exp();
            for c in &mut crack[centre..end] {
                *c += tail as f32;
                tail *= loss;
            }
        }
        let body_decay = 1.14 + 1.69 * (1. - air);
        let claps = [
            [0., 1., 0.14],
            [0.105 + rng.next() * 0.17, 0.78, 0.23],
            [0.42 + rng.next() * 0.25, 0.6, 0.28],
            [1. + rng.next() * 0.49, 0.64, 0.37],
            [1.95 + rng.next() * 0.54, 0.48, 0.47],
        ];
        let body = (0..=(4.3_f64 * 256.).ceil() as usize)
            .map(|i| {
                let t = i as f64 / 256. - 0.025;
                if t <= 0. {
                    return 0.;
                }
                let tail = if t > 3.9 {
                    ((4.3 - t) / 0.4).max(0.)
                } else {
                    1.
                };
                let mut rumble = 0.41 * (-t / body_decay).exp();
                for [time, gain, decay] in claps {
                    let age = t - time;
                    if age >= 0. {
                        rumble += gain
                            * (1. - (-age / (0.009 + time * 0.1)).exp())
                            * (-age / decay).exp();
                    }
                }
                ((1. - (-t / 0.016).exp()) * rumble * tail) as f32
            })
            .collect();
        let duck = (0..=4 * 256)
            .map(|i| {
                let t = i as f64 / 256.;
                ((1. - (-t / 0.006).exp())
                    * (0.53 * (-t / 0.26).exp() + 0.57 * (-(t - 0.035).max(0.) / 1.06).exp()))
                    as f32
            })
            .collect();
        let delay_scale = 0.82 + 0.58 * (1. - air);
        let delay = REFLECTIONS.map(|s| (s * delay_scale * rate).round() as usize);
        let pan_gains = |v: f64| [(1. - 0.88 * v).sqrt(), (1. + 0.88 * v).sqrt()];
        let pans = SIDES.map(|v| pan_gains((pan * 0.72 + v).clamp(-1., 1.)));
        let mut hz = 460. + 1950. * air;
        let cuts = std::array::from_fn(|_| {
            let a = partial(hz, rate);
            hz *= 0.81;
            a
        });
        let alpha = [
            82.,
            31.,
            220. + 160. * air,
            1800_f64.min(rate * 0.34),
            6200_f64.min(rate * 0.43),
            3900_f64.min(rate * 0.32),
            8.,
            0.,
        ]
        .map(|hz| partial(hz, rate));
        Self {
            rng,
            start,
            end: start + (8. * rate) as u64,
            rate,
            crack_rate,
            crack,
            body,
            duck,
            echo: vec![0.; (3.75 * rate).ceil() as usize],
            delay,
            pan: pans,
            cuts,
            echo_state: [0.; 8],
            alpha,
            filter: [0.; 8],
            distance_gain,
            level,
            crack_air: air.powf(0.78),
            body_air: air.powf(0.32),
            direct_pan: pan_gains(pan),
            inside: None,
            shelter_alpha: 1. - (-1. / (rate * 0.16)).exp(),
        }
    }
    fn envelope(&self, values: &[f32], sample: u64, hz: f64) -> f64 {
        let p = sample as f64 * hz / self.rate;
        let i = p.floor() as usize;
        if i + 1 >= values.len() {
            0.
        } else {
            mix(values[i] as f64, values[i + 1] as f64, p - i as f64)
        }
    }
    fn duck(&self, frame: u64) -> f64 {
        if frame < self.start {
            0.
        } else {
            self.envelope(&self.duck, frame - self.start, 256.) * self.distance_gain
        }
    }
    fn next(&mut self, frame: u64, shelter: f64) -> [f64; 2] {
        if frame < self.start || frame >= self.end {
            return [0.; 2];
        }
        let sample = frame - self.start;
        let inside = self.inside.get_or_insert(shelter);
        *inside = mix(*inside, shelter, self.shelter_alpha);
        let inside = *inside;
        let n = self.rng.noise();
        let [mut low, mut deep, mut mid, mut chest, mut presence, mut high, mut feed, mut dc] =
            self.filter;
        low += self.alpha[0] * (n - low);
        deep += self.alpha[1] * (low - deep);
        mid += self.alpha[2] * (n - mid);
        chest += self.alpha[2] * (mid - chest);
        presence += self.alpha[3] * (n - presence);
        high += self.alpha[4] * (n - high);
        let crack_env = if (sample as f64) < 0.23 * self.rate {
            self.envelope(&self.crack, sample, self.crack_rate)
        } else {
            0.
        };
        let body_env = self.envelope(&self.body, sample, 256.);
        let crackle = crack_env
            * (0.56 * self.crack_air * (high - presence)
                + 0.87 * self.body_air * (presence - mid)
                + 0.25 * (mid - low))
            * (1. - 0.68 * inside);
        let pressure = body_env
            * (7.8 * (low - deep) + 3.2 * (chest - low) + 0.37 * self.body_air * (mid - chest))
            * (1. - 0.22 * inside);
        let direct = self.level * (4.38 * crackle + 2.23 * pressure);
        dc += self.alpha[6] * (direct - dc);
        let audible = direct - dc;
        feed += self.alpha[5] * (audible - feed);
        let len = self.echo.len();
        self.echo[sample as usize % len] = feed as f32;
        let mut result = self.direct_pan.map(|p| audible * p);
        for (j, &gain) in GAINS.iter().enumerate() {
            let delay = self.delay[j];
            if sample < delay as u64 {
                continue;
            }
            let delayed = self.echo[(sample as usize - delay) % len] as f64;
            let value = self.echo_state[j] as f64;
            self.echo_state[j] = (value + self.cuts[j] * (delayed - value)) as f32;
            let reflected = f64::from(self.echo_state[j]) * gain;
            for (v, p) in result.iter_mut().zip(self.pan[j]) {
                *v += reflected * p;
            }
        }
        self.filter = [low, deep, mid, chest, presence, high, feed, dc];
        result
    }
}

/// A deterministic, continuously running weather stereo mixer. Thunder
/// events use the same sample clock as the diffuse bed.
pub struct WeatherMixer {
    rate: f64,
    rng: Rng,
    bolts: Rng,
    eddy: Drift,
    flicker: Drift,
    texture: [Texture; 2],
    drops: Drops,
    wash_rng: Rng,
    wash: [f64; 2],
    wash_alpha: [f64; 2],
    thunder: Vec<Thunder>,
    target: WeatherAudio,
    head: u64,
    remain: usize,
    wet: f64,
    wind: f64,
    storm: f64,
    snow: f64,
    shelter: f64,
    drips: f64,
    gutter: f64,
    canopy: f64,
    dry: f64,
    bare: f64,
    front: f64,
    wind_pan: f64,
    gust: f64,
    strength: f64,
    levels: [f64; 5],
    hazard: [f64; 4],
    wait: [f64; 4],
}
impl WeatherMixer {
    pub fn new(rate: u32, seed: u32, state: WeatherAudio) -> Self {
        let rate = f64::from(rate.clamp(8000, 192000));
        let mut rng = Rng::new(seed ^ 0x338f4711);
        let eddy = Drift::new(&mut rng, 2.71);
        let flicker = Drift::new(&mut rng, 0.27);
        let wait = std::array::from_fn(|_| rng.next());
        Self {
            rate,
            rng,
            bolts: Rng::new(seed ^ 0x1ea866b1),
            eddy,
            flicker,
            texture: [
                Texture::new(rate, seed ^ 0x4248f72f, 0.966),
                Texture::new(rate, seed ^ 0xa2c021aa, 1.037),
            ],
            drops: Drops::new(rate, seed ^ 0x432fec31),
            wash_rng: Rng::new(seed ^ 0x6a09e667),
            wash: [0.; 2],
            wash_alpha: [partial(360., rate), partial(1320., rate)],
            thunder: Vec::with_capacity(8),
            target: state.bounded(),
            head: 0,
            remain: 0,
            wet: 0.,
            wind: 0.,
            storm: 0.,
            snow: 0.,
            shelter: 0.,
            drips: 0.,
            gutter: 0.,
            canopy: 0.,
            dry: 0.,
            bare: 0.,
            front: 0.,
            wind_pan: 0.,
            gust: 0.,
            strength: 0.,
            levels: [0.; 5],
            hazard: [0.; 4],
            wait,
        }
    }
    pub fn update(&mut self, state: WeatherAudio) {
        self.target = state.bounded();
    }
    pub fn strike(&mut self, delay_seconds: f32, distance: f32, pan: f32, strength: f32) {
        if self.thunder.len() >= 8 || strength <= 0. {
            return;
        }
        let delay = f64::from(super::finite(delay_seconds, 0., 120.));
        let frame = self.head + (delay * self.rate).round() as u64;
        let seed = (self.bolts.next() * 4294967296.) as u32;
        self.thunder.push(Thunder::new(
            frame,
            super::finite(distance, 0., 100000.) as f64,
            super::finite(pan, -1., 1.) as f64,
            super::finite(strength, 0., 1.) as f64,
            self.rate,
            seed,
        ));
    }
    fn control(&mut self) {
        let t = self.target;
        let interval = CONTROL as f64 / self.rate;
        let smooth = 1. - (-interval / 0.16).exp();
        let run_on = 1. - (-interval / 0.52).exp();
        let run_off = 1. - (-interval / 2.4).exp();
        self.wet = mix(self.wet, t.rain as f64, smooth);
        self.wind = mix(self.wind, t.wind as f64, smooth);
        self.snow = mix(self.snow, t.snow as f64, smooth);
        self.storm = mix(self.storm, t.storm as f64, smooth);
        self.shelter = mix(self.shelter, t.shelter as f64, smooth);
        let caught = self.wet * self.shelter;
        let eaves = t.drips.map_or(caught, f64::from);
        let downpipe = t.gutter.map_or(0.74 * caught * self.wet, f64::from);
        self.drips = mix(
            self.drips,
            eaves,
            if t.drips.is_none() && eaves < self.drips {
                run_off
            } else {
                run_on
            },
        );
        self.gutter = mix(
            self.gutter,
            downpipe,
            if t.gutter.is_none() && downpipe < self.gutter {
                run_off
            } else {
                run_on
            },
        );
        self.canopy = mix(
            self.canopy,
            match t.season {
                0 => 1.,
                1 => 0.63,
                _ => 0.17,
            },
            smooth,
        );
        self.dry = mix(self.dry, f64::from(t.season == 2), smooth);
        self.bare = mix(self.bare, f64::from(t.season == 3), smooth);
        self.gust = self.eddy.next(&mut self.rng, self.rate);
        let leaves = self.flicker.next(&mut self.rng, self.rate);
        let target_gust = t.gust as f64;
        self.front = mix(
            self.front,
            target_gust,
            1. - (-interval / if target_gust > self.front { 0.34 } else { 0.78 }).exp(),
        );
        self.wind_pan = mix(
            self.wind_pan,
            t.wind_pan as f64,
            1. - (-interval / 0.58).exp(),
        );
        let breeze = (0.48 + 0.74 * self.gust + 0.24 * leaves)
            * (self.wind + self.storm * 0.56)
            * (1. - 0.65 * self.shelter);
        let veil = self.wet * (0.86 + 0.21 * leaves) * (1. - 0.81 * self.shelter);
        let soft = 1. - 0.65 * self.snow;
        let scale = (self.rate / 48000.).sqrt();
        self.levels = [
            0.139 * veil
                + 0.015 * self.gutter
                + breeze * (0.022 * self.canopy + 0.037 * self.dry * leaves) * soft
                + 0.0014 * self.snow,
            0.221 * veil
                + 0.089 * self.gutter
                + 0.046 * caught
                + breeze * (0.036 + 0.109 * self.canopy + 0.147 * self.dry * leaves) * soft
                + 0.004 * self.snow * (1. + leaves),
            0.29 * veil + 0.273 * caught + 0.218 * self.gutter + 0.26 * breeze,
            0.11 * self.wet + 0.232 * caught + breeze * (0.73 + 0.33 * self.storm),
            breeze * (0.071 + 0.32 * self.bare + 0.27 * self.storm),
        ]
        .map(|v| v * scale);
        self.texture[0].tune(247. + 145. * self.gust + self.storm * 184.);
        self.texture[1].tune(231. + 141. * self.gust + self.storm * 184.);
        self.strength = self.wet.sqrt();
        self.hazard = [
            9. * self.strength + 99. * self.wet * self.wet,
            self.drips * (2.34 + 2.82 * leaves),
            self.gutter * (17. + 10. * self.gust),
            breeze * (self.dry * (5. + 23. * leaves) + self.canopy * 2.) * (1. - self.wet),
        ]
        .map(|v| v / self.rate);
        self.remain = CONTROL;
    }
    pub(crate) fn next(&mut self) -> [f64; 2] {
        let t = self.target;
        let silent = t.rain
            + t.wind
            + t.snow
            + t.storm
            + t.drips.unwrap_or(0.)
            + t.gutter.unwrap_or(0.)
            + t.gust
            == 0.
            && self.drops.pool.is_empty()
            && self.front < 1e-6
            && self.wet + self.wind + self.storm + self.snow + self.drips + self.gutter < 1e-6;
        let mut sample = [0.; 2];
        if !silent {
            if self.remain == 0 {
                self.control();
            }
            self.remain -= 1;
            let a = self.texture[0].next(self.levels);
            let b = self.texture[1].next(self.levels);
            sample = [0.98 * a + 0.18 * b, 0.98 * b + 0.18 * a];
            for i in 0..4 {
                self.wait[i] -= self.hazard[i];
                if self.wait[i] <= 0. {
                    let (kind, amount) = match i {
                        0 => (
                            if self.rng.next() < self.shelter {
                                DropKind::Roof
                            } else {
                                DropKind::Rain
                            },
                            0.39 + 0.61 * self.strength,
                        ),
                        1 => (DropKind::Eaves, 0.45 + 0.55 * self.drips),
                        2 => (DropKind::Pipe, 0.32 + 0.68 * self.gutter),
                        _ => (DropKind::Leaf, 0.62 + 0.38 * self.dry),
                    };
                    self.drops.tap(kind, amount);
                    self.wait[i] += self.rng.wait();
                }
            }
            self.drops.add(&mut sample);
            if self.front > 0.0001 {
                let x = self.wash_rng.noise();
                self.wash[0] += self.wash_alpha[0] * (x - self.wash[0]);
                self.wash[1] += self.wash_alpha[1] * (x - self.wash[1]);
                let wind = (1.65 * self.wash[0] + 0.74 * (self.wash[1] - self.wash[0]))
                    * self.front
                    * (0.22 + 0.12 * self.gust);
                let angle = (self.wind_pan + 1.) * std::f64::consts::PI * 0.25;
                sample[0] += wind * angle.cos();
                sample[1] += wind * angle.sin();
            }
        }
        let duck = self
            .thunder
            .iter()
            .map(|e| e.duck(self.head))
            .fold(0., f64::max);
        sample = sample.map(|v| v * (1. - 0.77 * duck));
        for e in self.thunder.iter_mut().rev() {
            let v = e.next(self.head, t.shelter as f64);
            sample[0] += v[0];
            sample[1] += v[1];
        }
        self.head += 1;
        self.thunder.retain(|e| e.end > self.head);
        sample
    }
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        assert_eq!(left.len(), right.len());
        for (l, r) in left.iter_mut().zip(right) {
            let [a, b] = self.next();
            *l = limit(a);
            *r = limit(b);
        }
    }
}
