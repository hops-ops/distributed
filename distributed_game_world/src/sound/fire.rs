//! FireyJS procedural stereo combustion excitation and modal spatial response.
use super::{pole, Resonator, Rng, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FireProfile {
    Wood,
    Embers,
    Stove,
    Barrel,
    Torch,
    Sconce,
    Brazier,
    Wick,
    Oil,
    Match,
    Lighter,
    Gas,
    Blast,
    Wild,
    City,
    Wall,
    Dragon,
    Arc,
    Forge,
    Smelt,
    Pour,
    Lava,
    Magma,
    Magic,
    Afterburner,
    Methalox,
    Vacuum,
    Hall,
    Pyroclastic,
}
impl FireProfile {
    pub const ALL: [Self; 29] = [
        Self::Wood,
        Self::Embers,
        Self::Stove,
        Self::Barrel,
        Self::Torch,
        Self::Sconce,
        Self::Brazier,
        Self::Wick,
        Self::Oil,
        Self::Match,
        Self::Lighter,
        Self::Gas,
        Self::Blast,
        Self::Wild,
        Self::City,
        Self::Wall,
        Self::Dragon,
        Self::Arc,
        Self::Forge,
        Self::Smelt,
        Self::Pour,
        Self::Lava,
        Self::Magma,
        Self::Magic,
        Self::Afterburner,
        Self::Methalox,
        Self::Vacuum,
        Self::Hall,
        Self::Pyroclastic,
    ];
    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }
    pub fn name(self) -> &'static str {
        NAMES[self as usize]
    }
    pub fn named(value: &str) -> Option<Self> {
        let name = value.to_ascii_lowercase();
        let alias = match name.as_str() {
            "campfire" => "wood",
            "candle" => "wick",
            "wildfire" => "wild",
            "welding" => "arc",
            "smelting" => "smelt",
            "pyroclastic-flow" => "pyroclastic",
            v => v,
        };
        NAMES
            .iter()
            .position(|s| *s == alias)
            .and_then(|i| Self::from_index(i as u8))
    }
    fn timbre(self) -> Timbre {
        TIMBRES[self as usize]
    }
}
const NAMES: [&str; 29] = [
    "wood",
    "embers",
    "stove",
    "barrel",
    "torch",
    "sconce",
    "brazier",
    "wick",
    "oil",
    "match",
    "lighter",
    "gas",
    "blast",
    "wild",
    "city",
    "wall",
    "dragon",
    "arc",
    "forge",
    "smelt",
    "pour",
    "lava",
    "magma",
    "magic",
    "afterburner",
    "methalox",
    "vacuum",
    "hall",
    "pyroclastic",
];
#[derive(Clone, Copy)]
struct Timbre {
    gain: f64,
    low: f64,
    mid: f64,
    air: f64,
    rate: f64,
    snap: f64,
    space: f64,
    breath: f64,
    spool: f64,
}
const fn shape(v: [f64; 9]) -> Timbre {
    Timbre {
        gain: v[0],
        low: v[1],
        mid: v[2],
        air: v[3],
        rate: v[4],
        snap: v[5],
        space: v[6],
        breath: v[7],
        spool: v[8],
    }
}
const TIMBRES: [Timbre; 29] = [
    shape([1.68, 0.052, 0.054, 0.013, 12.41, 0.671, 0.079, 0.236, 0.]),
    shape([1.74, 0.019, 0.016, 0.004, 5.11, 0.336, 0.086, 0.24, 0.]),
    shape([1.13, 0.084, 0.093, 0.016, 13.3, 0.479, 0.341, 0.23, 0.]),
    shape([1.09, 0.106, 0.123, 0.023, 15.2, 0.53, 0.385, 0.314, 0.]),
    shape([1.13, 0.072, 0.077, 0.022, 6.48, 0.219, 0.095, 0.29, 0.]),
    shape([1.05, 0.061, 0.083, 0.013, 6.94, 0.274, 0.583, 0.196, 0.]),
    shape([1.29, 0.063, 0.078, 0.016, 9.73, 0.393, 0.14, 0.278, 0.]),
    shape([0.131, 0.013, 0.024, 0.011, 0.31, 0.033, 0.08, 0.19, 0.]),
    shape([0.21, 0.024, 0.028, 0.009, 1.3, 0.04, 0.21, 0.18, 0.]),
    shape([0.417, 0.021, 0.029, 0.019, 11., 0.094, 0.071, 0.323, 0.]),
    shape([0.27, 0.018, 0.036, 0.014, 2.1, 0.047, 0.107, 0.18, 0.]),
    shape([0.67, 0.048, 0.088, 0.034, 0.19, 0.04, 0.184, 0.146, 0.]),
    shape([0.87, 0.309, 0.251, 0.118, 5., 0.13, 0.06, 0.37, 0.]),
    shape([0.994, 0.269, 0.192, 0.076, 63., 0.667, 0.201, 0.49, 0.]),
    shape([0.89, 0.365, 0.196, 0.059, 22., 0.786, 0.645, 0.38, 0.]),
    shape([0.91, 0.219, 0.213, 0.063, 25., 0.32, 0.11, 0.286, 0.]),
    shape([0.916, 0.348, 0.253, 0.088, 7., 0.35, 0.472, 0.618, 0.]),
    shape([0.68, 0.054, 0.11, 0.091, 154., 1.027, 0.371, 0.21, 0.]),
    shape([0.83, 0.145, 0.153, 0.042, 27., 0.437, 0.48, 0.41, 0.]),
    shape([0.73, 0.133, 0.119, 0.024, 12., 0.356, 0.41, 0.388, 0.]),
    shape([0.81, 0.133, 0.182, 0.056, 78., 0.491, 0.494, 0.32, 0.]),
    shape([0.784, 0.215, 0.105, 0.032, 5., 0.51, 0.183, 0.47, 0.]),
    shape([0.737, 0.319, 0.126, 0.024, 9., 0.51, 0.631, 0.53, 0.]),
    shape([0.62, 0.091, 0.053, 0.014, 2.2, 0.12, 0.76, 0.66, 0.]),
    shape([0.85, 0.441, 0.358, 0.142, 4., 0.098, 0.142, 0.27, 1.]),
    shape([0.83, 0.581, 0.39, 0.151, 21., 0.29, 0.221, 0.37, 0.44]),
    shape([0.052, 0.031, 0.011, 0., 0., 0., 0.026, 0.29, 0.]),
    shape([0.28, 0.057, 0.032, 0.003, 0., 0., 0.18, 0.27, 0.]),
    shape([0.934, 0.573, 0.27, 0.059, 23., 0.521, 0.391, 0.61, 0.]),
];
const MODES: [[f64; 4]; 29] = [
    [116., 161., 533., 634.],
    [181., 293., 913., 871.],
    [103., 126., 356., 385.],
    [144., 66., 536., 784.],
    [206., 187., 788., 895.],
    [148., 157., 552., 604.],
    [164., 137., 693., 771.],
    [247., 289., 1086., 1263.],
    [202., 111., 703., 426.],
    [355., 367., 1849., 2325.],
    [341., 216., 1036., 966.],
    [276., 127., 937., 1461.],
    [96., 127., 617., 1036.],
    [97., 124., 373., 621.],
    [62., 81., 311., 496.],
    [131., 138., 507., 731.],
    [78., 66., 462., 579.],
    [159., 196., 1856., 2225.],
    [115., 151., 691., 816.],
    [96., 117., 493., 487.],
    [143., 174., 963., 1509.],
    [54., 57., 247., 271.],
    [39., 56., 184., 121.],
    [158., 96., 616., 178.],
    [102., 148., 619., 790.],
    [61., 67., 244., 311.],
    [46., 28., 139., 73.],
    [109., 54., 369., 121.],
    [48., 63., 182., 245.],
];

#[derive(Clone, Copy, Default)]
struct Vent {
    mute: i64,
    tail: i64,
    step: f64,
    high: f64,
    decay: f64,
    open: f64,
    relax: f64,
    level: f64,
    fast: f64,
    slow: f64,
    past: f64,
    pressure: f64,
    attack: f64,
    strike: f64,
    phase: f64,
    angle: f64,
    k: f64,
    j: f64,
    body: f64,
    prev: f64,
    maturity: f64,
    tip: f64,
    weight: f64,
    side_l: f64,
    side_r: f64,
}
impl Vent {
    fn new(
        rng: &mut Rng,
        rate: f64,
        weight: f64,
        pan: f64,
        deep: bool,
        electric: bool,
        delay: f64,
    ) -> Self {
        let tone = if deep {
            0.22
        } else if electric {
            1.56
        } else {
            1.
        };
        let size = weight.min(1.).powf(0.56);
        let span = (0.00039 + 0.00246 * rng.next().powf(1.67) + 0.00251 * size)
            * if deep {
                6.63
            } else if electric {
                0.34
            } else {
                1.
            };
        let base = tone * (681. + 3273. * (1. - size).powf(1.37) + 1413. * rng.next());
        let mute = (delay * rate).floor() as i64;
        let step = TAU * base.min(rate * 0.39) / rate;
        let high = TAU * (base * (1.736 + 0.89 * rng.next())).min(rate * 0.446) / rate;
        let open = pole(tone * (2871. + 8121. * rng.next()), rate);
        let relax = pole(tone * (757. + 1716. * rng.next()), rate);
        let strike = pole(
            (if deep {
                214.
            } else if electric {
                3800.
            } else {
                1469.
            }) * (0.78 + rng.next() * 0.57),
            rate,
        );
        let phase = rng.next() * TAU;
        let angle = rng.next() * TAU;
        let tone_hz = 321. + 614. * (1. - size) + 328. * rng.next();
        let a = TAU * tone_hz / rate;
        let loss = (-std::f64::consts::PI * (71. + 516. * rng.next().powi(2)) / rate).exp();
        let prev = -a.sin() * (0.34 + 0.68 * rng.next());
        let tip = (0.52 + 0.44 * rng.next()) * if deep || electric { 1. } else { 0.821 };
        let weight = weight * if rng.next() > 0.5 { 1. } else { -1. };
        Self {
            mute,
            tail: (span * 6. * rate).ceil() as i64 + mute,
            step,
            high,
            decay: (-1. / (span * rate)).exp(),
            open,
            relax,
            level: 1.,
            strike,
            phase,
            angle,
            k: 2. * loss * a.cos(),
            j: -loss * loss,
            prev,
            maturity: if deep || electric {
                0.
            } else {
                (1.51 * size).min(1.)
            },
            tip,
            weight,
            side_l: (1. - pan).sqrt(),
            side_r: (1. + pan).sqrt(),
            ..Self::default()
        }
    }
    fn next(&mut self, n: f64, deep: bool) -> f64 {
        let u = self.level;
        self.attack += self.strike * (1. - self.attack);
        self.fast += self.open * (0.34 + u * 0.66) * (n - self.fast);
        self.slow += self.relax * (self.fast - self.slow);
        self.pressure += 0.37 * (self.slow - self.pressure);
        self.phase += self.step * (0.972 + 0.058 * u + 0.078 * n);
        self.angle += self.high * (0.983 + 0.061 * u + 0.104 * n);
        let snap = (self.phase.sin() * 0.618 + self.angle.sin() * 0.382) * u * u;
        let grain = self.fast - self.slow;
        let resonance = self.k * self.body + self.j * self.prev;
        self.prev = self.body;
        self.body = resonance;
        let hard = self.tip * (0.379 * snap + 1.071 * grain + 0.23 * (n - self.past) * u);
        let core = if deep {
            0.153 * snap + 0.81 * self.pressure + 0.397 * self.slow + 0.29 * grain
        } else {
            hard + 0.439 * self.slow + self.maturity * (0.735 * resonance + 0.479 * self.pressure)
        };
        self.past = n;
        self.level *= self.decay;
        self.weight * u * self.attack * core
    }
}
fn is_deep(profile: FireProfile) -> bool {
    matches!(
        profile,
        FireProfile::Lava | FireProfile::Magma | FireProfile::Methalox | FireProfile::Pyroclastic
    )
}
fn timber(profile: FireProfile) -> bool {
    matches!(
        profile,
        FireProfile::Wood
            | FireProfile::Embers
            | FireProfile::Stove
            | FireProfile::Barrel
            | FireProfile::Brazier
            | FireProfile::Torch
            | FireProfile::Sconce
    )
}

/// Isolated irregular fracture: the main fissure and delayed small vents.
pub(super) fn crack(
    profile: FireProfile,
    seed: u32,
    rate: f64,
    left: &mut [f32],
    right: &mut [f32],
    amount: f64,
    pan: f64,
) {
    let mut rng = Rng::named(seed, profile.name());
    let deep = is_deep(profile);
    let electric = profile == FireProfile::Arc;
    let n = 2 + (5. * rng.next()).floor() as usize;
    for j in 0..n {
        let delay = if j == 0 {
            0.
        } else {
            0.0008 + 0.076 * rng.next().powf(1.87)
        };
        let weight = if j == 0 {
            0.521 + 0.241 * rng.next()
        } else {
            0.029 + 0.334 * rng.next().powf(1.87)
        };
        let mut vent = Vent::new(&mut rng, rate, weight, pan, deep, electric, delay);
        for i in vent.mute as usize..left.len().min(vent.tail as usize) {
            let v = amount * vent.next(rng.noise(), deep);
            left[i] += (v * vent.side_l) as f32;
            right[i] += (v * vent.side_r) as f32;
        }
    }
}

struct Channels {
    wet: bool,
    ember: bool,
    torch: bool,
    thermal: bool,
    resonators: [Resonator; 4],
    rng: Rng,
    rate: f64,
    next: f64,
    life: f64,
    gate: f64,
    level: f64,
    side: f64,
    q: f64,
    step: f64,
}
impl Channels {
    fn new(rate: f64, profile: FireProfile, mut rng: Rng) -> Self {
        let wet = profile == FireProfile::Pour;
        let ember = profile == FireProfile::Embers;
        let torch = matches!(profile, FireProfile::Torch | FireProfile::Sconce);
        let thermal = wet || matches!(profile, FireProfile::Smelt | FireProfile::Forge);
        let f = if wet {
            1.37
        } else if torch {
            1.24
        } else if ember {
            0.691
        } else {
            1.
        };
        let resonators = [
            (707. * f, 291.),
            (2363. * f, 139.),
            (4472. * f, 773.),
            (3361. * f, 1722.),
        ]
        .map(|(h, b)| Resonator::new(h, b, rate));
        let next = rng.next() * rate;
        Self {
            wet,
            ember,
            torch,
            thermal,
            resonators,
            rng,
            rate,
            next,
            life: 0.,
            gate: 0.,
            level: 0.,
            side: 0.,
            q: 0.,
            step: pole(
                if ember {
                    5.3
                } else if thermal {
                    8.6
                } else {
                    6.34
                },
                rate,
            ),
        }
    }
    fn next(&mut self, n: f64, pressure: f64) -> [f64; 2] {
        self.next -= 1.;
        if self.next <= 0. {
            let size = self.rng.next();
            self.life = (0.031 + if self.ember { 0.171 } else { 0.337 } * size * size) * self.rate;
            self.level = (0.005 + 0.037 * self.rng.next().powf(1.57))
                * if self.ember {
                    0.064
                } else if self.torch {
                    0.313
                } else if self.wet {
                    1.306
                } else if self.thermal {
                    0.741
                } else {
                    0.353
                };
            self.next = self.life
                + self.rate
                    * (0.13
                        + if self.ember {
                            4.37
                        } else if self.wet {
                            0.45
                        } else {
                            1.896
                        } * self.rng.next().powf(1.51));
            self.side = (self.rng.next() - 0.5) * 1.24;
        }
        self.life -= 1.;
        let cut = f64::from(self.life > 0.);
        self.gate += self.step * (cut - self.gate);
        self.q += 0.063 * (n - self.q);
        let v = self.level
            * self.gate
            * (0.77 + 0.623 * pressure)
            * if self.ember {
                0.81 + 0.354 * n.abs()
            } else {
                1.
            };
        let weights = [0.367, 0.317, 0.536, 0.799];
        let signal = v
            * (self
                .resonators
                .iter_mut()
                .zip(weights)
                .map(|(a, w)| w * a.next(n))
                .sum::<f64>()
                + 0.21 * (n - self.q));
        [signal * (1. - self.side), signal * (1. + self.side)]
    }
}

struct Cavity {
    resonators: [Resonator; 4],
    volume: f64,
}
impl Cavity {
    fn new(profile: FireProfile, rate: f64) -> Self {
        use FireProfile::*;
        let (hz, width, volume) = match profile {
            Brazier => (395., 26., 0.029),
            Magic => (274.7, 3.38, 0.154),
            Hall => (831., 7.34, 0.031),
            Dragon => (146., 39., 0.236),
            Barrel => (288., 57., 0.117),
            Methalox => (181., 91., 0.119),
            Gas => (471., 69., 0.043),
            _ => (412., 88., 0.034),
        };
        Self {
            resonators: [
                (hz, width),
                (hz * 1.496, width * 0.864),
                (hz * 2.013, width * 2.38),
                (hz * 3.097, width * 2.86),
            ]
            .map(|(h, b)| Resonator::new(h, b, rate)),
            volume,
        }
    }
    fn next(&mut self, n: f64, s: f64, gust: f64, draft: f64, rush: f64) -> [f64; 2] {
        let [a, b, c, d] = &mut self.resonators;
        let lower = a.next(n) * (0.72 + 0.16 * gust) + b.next(s) * (0.46 + 0.261 * draft);
        let left = c.next(n) * (0.36 + 0.134 * gust);
        let right = d.next(s) * (0.24 + 0.227 * draft);
        let tone = (lower + left + right) * self.volume * (0.84 + 0.27 * rush);
        let side = (left - right) * self.volume * 0.81;
        [tone + side, tone - side]
    }
}

struct Pocket {
    t: f64,
    dt: f64,
    hz: f64,
    loss: f64,
    x: f64,
    velocity: f64,
    dust: f64,
    weight: f64,
    rupture: f64,
    second: f64,
    pan: f64,
}
struct Pockets {
    rng: Rng,
    rate: f64,
    pour: bool,
    deep: bool,
    voices: Vec<Pocket>,
    next: f64,
}
impl Pockets {
    fn new(seed: u32, rate: f64, profile: FireProfile) -> Self {
        let mut rng = Rng::named(seed, "fumarole");
        let next = rate * (0.04 + rng.next() * 0.16);
        Self {
            rng,
            rate,
            pour: profile == FireProfile::Pour,
            deep: profile == FireProfile::Magma,
            voices: Vec::with_capacity(6),
            next,
        }
    }
    fn next(&mut self, n: f64, grit: f64, power: f64) -> [f64; 2] {
        self.next -= 1.;
        if self.next <= 0. && self.voices.len() < 6 {
            let size = self.rng.next();
            let dt = 1.
                / (self.rate
                    * (0.139 + 0.286 * size + 0.059 * self.rng.next())
                    * if self.pour {
                        0.336
                    } else if self.deep {
                        1.29
                    } else {
                        1.
                    });
            let hz = TAU
                * (119. + 236. * (1. - size).powf(1.27) + 63. * self.rng.next())
                * if self.pour {
                    1.93
                } else if self.deep {
                    0.659
                } else {
                    0.724
                }
                / self.rate;
            let loss = if self.pour {
                0.052
            } else if self.deep {
                0.164
            } else {
                0.119
            } + 0.093 * self.rng.next();
            let weight = (0.176 + 0.268 * size)
                * (0.37 + 0.72 * self.rng.next())
                * if self.pour {
                    0.366
                } else if self.deep {
                    0.78
                } else {
                    0.866
                };
            let rupture = 0.146 + 0.131 * self.rng.next();
            let second = if self.rng.next() < 0.52 {
                0.24 + 0.55 * self.rng.next()
            } else {
                0.
            };
            let pan = (self.rng.next() - 0.5) * 1.31;
            self.voices.push(Pocket {
                t: 0.,
                dt,
                hz,
                loss,
                x: 0.,
                velocity: 0.,
                dust: 0.,
                weight,
                rupture,
                second,
                pan,
            });
            self.next = self.rate
                * (0.052 + 0.719 * self.rng.next().powf(2.137))
                * if self.pour {
                    0.174
                } else if self.deep {
                    0.87
                } else {
                    1.
                }
                / (0.45 + 0.72 * power);
        }
        let mut sum = 0.;
        let mut stereo = 0.;
        for k in (0..self.voices.len()).rev() {
            let v = &mut self.voices[k];
            let t = v.t;
            let gap = t - v.rupture;
            let u = 1. - t;
            let strain = (1. - gap.abs() * 6.2).max(0.);
            let second = v.second * (1. - (gap - 0.253).abs() * 11.3).max(0.);
            let pulse = (strain + 0.93 * second).powi(2);
            let frequency = (v.hz
                * (0.736 + 0.354 * t + 0.412 * strain + 0.319 * second + 0.094 * n))
                .min(1.19);
            let burst = if gap > 0. {
                (1. - (-gap * 218.).exp()) / (1. + gap * 26.)
            } else {
                0.
            };
            let excite = pulse * (0.39 + 1.72 * n) + burst * (1.03 * grit - 1.24);
            v.velocity += frequency * (excite - v.x - v.loss * v.velocity);
            v.x += v.velocity * frequency;
            v.dust += 0.167 * (grit - v.dust);
            let pressure = v.weight
                * u
                * u
                * (v.x + 0.29 * v.velocity + 0.37 * burst * v.dust + 0.134 * second * grit);
            sum += pressure;
            stereo += pressure * v.pan;
            v.t += v.dt;
            if v.t >= 1. {
                self.voices.swap_remove(k);
            }
        }
        [(sum - stereo) * 0.727, (sum + stereo) * 0.727]
    }
}

struct Delay {
    buffer: Vec<f32>,
    index: usize,
}
impl Delay {
    fn new(seconds: f64, rate: f64) -> Self {
        Self {
            buffer: vec![0.; (seconds * rate).ceil() as usize],
            index: 0,
        }
    }
    fn read(&self) -> f64 {
        f64::from(self.buffer[self.index])
    }
    fn write(&mut self, s: f64) {
        self.buffer[self.index] = s as f32;
        self.index = (self.index + 1) % self.buffer.len();
    }
}

/// Continuous modal stereo fire generator. Fixed pools and delay lines keep
/// combustion pressure and vent history across arbitrary callback boundaries.
pub struct FireSynth {
    profile: FireProfile,
    settings: Timbre,
    rate: f64,
    rng: Rng,
    resonators: [Resonator; 9],
    trail: Option<Channels>,
    shell: Option<Cavity>,
    liquid: Option<Pockets>,
    active: Vec<Vent>,
    response: [Delay; 2],
    wash: [Delay; 2],
    echo: [f64; 2],
    band: [f64; 2],
    mid: [f64; 2],
    dc: [f64; 2],
    phase: f64,
    wheel: f64,
    pitch: f64,
    silence: f64,
    strength: f64,
    breeze: f64,
    release: f64,
    impulse: f64,
    delayed: f64,
    decay: f64,
    eddy: f64,
    sub: f64,
    puff_step: f64,
    wheel_step: f64,
    smooth: f64,
    inertial: f64,
    cool: f64,
}
impl FireSynth {
    pub fn new(
        profile: FireProfile,
        seed: u32,
        sample_rate: u32,
        intensity: f32,
        wind: f32,
    ) -> Self {
        use FireProfile::*;
        let rate = f64::from(sample_rate.clamp(8000, 192000));
        let mut rng = Rng::named(seed, profile.name());
        let [lo, lo_width, mid, mid_width] = MODES[profile as usize];
        let resonators = [
            (1.3, 1.95),
            (9.71, 12.7),
            (36.8, 43.2),
            (lo, lo_width),
            (lo * 1.94, lo_width * 1.88),
            (mid, mid_width),
            (mid, mid_width),
            (2633., 3460.),
            (2981., 3651.),
        ]
        .map(|(h, b)| Resonator::new(h, b, rate));
        let wild = matches!(profile, Wild | City);
        let trail =
            (timber(profile) || wild || matches!(profile, Forge | Pour | Smelt)).then(|| {
                Channels::new(
                    rate,
                    profile,
                    Rng::named(seed, &format!("vent{}", profile.name())),
                )
            });
        let shell = matches!(
            profile,
            Magic | Hall | Dragon | Barrel | Brazier | Methalox | Gas | Blast
        )
        .then(|| Cavity::new(profile, rate));
        let liquid =
            matches!(profile, Lava | Magma | Pour).then(|| Pockets::new(seed, rate, profile));
        let puff_step =
            TAU * match profile {
                Arc => 97.,
                Afterburner => 111.,
                Hall => 83.,
                Magic => 147.,
                _ => 68.,
            } / rate;
        let wheel_step =
            TAU * match profile {
                Afterburner => 981.,
                Hall => 446.,
                Magic => 220.28,
                _ => 179.,
            } / rate;
        let wall = profile == Sconce;
        let response = [
            Delay::new(if wall { 0.0041 } else { 0.0217 }, rate),
            Delay::new(if wall { 0.0073 } else { 0.0273 }, rate),
        ];
        let wash = [Delay::new(0.0741, rate), Delay::new(0.0919, rate)];
        let silence = rng.next() * 0.024 * rate;
        Self {
            profile,
            settings: profile.timbre(),
            rate,
            rng,
            resonators,
            trail,
            shell,
            liquid,
            active: Vec::with_capacity(34),
            response,
            wash,
            echo: [0.; 2],
            band: [0.; 2],
            mid: [0.; 2],
            dc: [0.; 2],
            phase: 0.,
            wheel: 0.,
            pitch: 0.,
            silence,
            strength: super::finite(intensity, 0., 1.) as f64,
            breeze: super::finite(wind, 0., 1.) as f64,
            release: 0.,
            impulse: 1.,
            delayed: 1.,
            decay: pole(7400., rate),
            eddy: pole(893., rate),
            sub: pole(31., rate),
            puff_step,
            wheel_step,
            smooth: pole(6., rate),
            inertial: pole(1.17, rate),
            cool: (-1. / (if profile == Embers { 0.083 } else { 0.126 } * rate)).exp(),
        }
    }
    fn group(&mut self, activity: f64) {
        use FireProfile::*;
        let p = self.profile;
        let arc = p == Arc;
        let deep = is_deep(p);
        let timber = timber(p);
        let near = timber || p == Match;
        let wild = matches!(p, Wild | City);
        let w = if arc {
            0.114 + 0.456 * self.rng.next().powf(1.68)
        } else if deep {
            0.063 + 0.315 * self.rng.next().powi(2)
        } else if timber {
            0.019 + 0.493 * self.rng.next().powf(3.84)
        } else if near || wild {
            0.033 + 0.411 * self.rng.next().powf(4.39)
        } else {
            0.046 + 0.419 * self.rng.next().powf(3.8)
        };
        let pan = (self.rng.next() - 0.5)
            * if near {
                1.693
            } else if wild {
                1.828
            } else {
                1.25
            };
        if near {
            self.release = (self.release + 0.03 + w * 0.748).min(1.44);
        }
        let n = if arc {
            1
        } else {
            1 + (self.rng.next().powf(1.76) * if near { 3.92 } else { 3.71 }).floor() as usize
        };
        for i in 0..n {
            if self.active.len() >= 34 {
                break;
            }
            let weight = if i == 0 {
                w
            } else {
                w * (0.11 + 0.48 * self.rng.next())
            };
            let delay = if i == 0 {
                0.
            } else {
                0.00056 + (0.057 + 0.0067 * i as f64) * self.rng.next().powf(1.79)
            };
            self.active.push(Vent::new(
                &mut self.rng,
                self.rate,
                weight,
                pan,
                deep,
                arc,
                delay,
            ));
        }
        let burst = if near {
            0.716 + (self.release * 2.7).min(1.97)
        } else {
            1.
        };
        let wait =
            -self.rng.next().max(1e-7).ln() / (self.settings.rate * activity * burst).max(0.0001);
        self.silence = self.rate * (0.0007 + wait);
    }
    pub(crate) fn next(&mut self, power: f64, wind: f64, drive: f64) -> [f64; 2] {
        use FireProfile::*;
        let p = self.profile;
        let settings = self.settings;
        let near = timber(p) || p == Match;
        let deep = is_deep(p);
        let arc = p == Arc;
        let turbine = p == Afterburner;
        let rocket = p == Methalox;
        let magic = p == Magic;
        let hall = p == Hall;
        let ember = p == Embers;
        let roar =
            turbine || rocket || matches!(p, Pyroclastic | Wild | City | Blast | Wall | Dragon);
        self.strength += self.smooth * (power - self.strength);
        self.breeze += self.smooth * (wind - self.breeze);
        self.impulse += self.smooth * (drive - self.impulse);
        self.delayed += self.inertial * (drive - self.delayed);
        let rush = ((self.impulse - self.delayed) * 1.93).clamp(-0.51, 0.73);
        let n = self.rng.noise();
        let ns = self.rng.noise();
        let a = n * 0.479 + self.rng.noise() * 0.878;
        let b = n * 0.479 + self.rng.noise() * 0.878;
        let draft = self.resonators[0].next(self.rng.noise());
        let gust = self.resonators[1].next(self.rng.noise());
        let grains = self.resonators[2].next(ns);
        let pressure = (1.
            + settings.breath * (0.87 * draft + 0.53 * gust + 0.17 * grains)
            + self.breeze * 0.37 * gust
            + 0.52 * rush)
            .max(0.15);
        let agitation =
            (1. + 0.47 * draft + 0.51 * gust + 0.31 * grains + self.breeze * 0.42 + 0.931 * rush)
                .max(0.21);
        let throttle = 1. - settings.spool * 0.32 * (1. - self.strength);
        self.phase =
            (self.phase + self.puff_step * throttle * (1. + 0.037 * draft + 0.028 * gust)) % TAU;
        self.wheel =
            (self.wheel + self.wheel_step * throttle * (1. + 0.009 * draft + 0.004 * gust)) % TAU;
        self.pitch = (self.pitch + self.wheel_step * 1.023 * (1. + 0.014 * draft)) % TAU;
        for (i, v) in [a, b].into_iter().enumerate() {
            self.band[i] += self.decay * (v - self.band[i]);
            self.mid[i] += self.eddy * (self.band[i] - self.mid[i]);
        }
        let bass = self.resonators[3].next(n);
        let low_mid = self.resonators[4].next(ns);
        let mut common = settings.low * (0.94 * bass + 0.447 * low_mid);
        let mut hiss = settings.air
            * if p == Gas {
                0.89 + 0.11 * agitation
            } else if roar {
                0.69 + 0.31 * agitation
            } else {
                0.49 + 0.51 * agitation
            };
        if arc {
            let edge = (0.51 * self.phase.sin() + 0.91 * grains).max(0.026);
            common += 0.021 * (self.phase.sin() * 4.3).tanh() + 0.011 * (self.phase * 3.).sin();
            hiss *= 0.47 + edge * 1.18;
        } else if roar {
            let cell = bass + 0.49 * low_mid;
            let surge = (cell - 0.13).max(0.);
            let shock = (cell * if rocket { 2.16 } else { 1.55 }).tanh();
            hiss *= 0.813 + 0.61 * surge;
            common += settings.low * (0.416 * shock - 0.13 * cell);
            if turbine {
                let blades = 0.049 * self.wheel.sin()
                    + 0.029 * (self.wheel * 2.).sin()
                    + 0.048 * self.pitch.sin();
                common += blades * (0.91 + 0.26 * gust) + 0.016 * self.phase.sin();
            }
            if rocket {
                common +=
                    0.053 * self.phase.sin() * low_mid + 0.116 * (surge * surge * 2.7).tanh() * ns;
            }
            if p == Dragon {
                common += 0.27
                    * (self.phase.sin() * 0.71 + 0.739 * low_mid).tanh()
                    * (0.56 + 0.456 * draft);
            }
        } else if magic {
            common += 0.027 * self.phase.sin()
                + 0.017 * self.wheel.sin() * gust
                + 0.023 * self.pitch.sin() * draft;
        } else if hall {
            common +=
                0.029 * self.phase.sin() + 0.012 * self.wheel.sin() + 0.006 * self.pitch.sin();
        } else if p == Gas {
            common += 0.009 * self.wheel.sin() * (0.63 + 0.22 * draft) + 0.006 * self.phase.sin();
        } else if near {
            self.release *= self.cool;
            hiss *= (0.272 + self.release * 0.986)
                * (0.593 + 0.54 * low_mid.max(0.) + 0.46 * grains.max(0.));
            common *= (0.89 + 0.19 * gust)
                * if ember {
                    0.42 + 0.695 * self.release
                } else {
                    0.897 + 0.358 * self.release
                };
        }
        let turbulence = if turbine || rocket {
            0.69 + 0.31 * self.strength
        } else {
            1.
        };
        let band = settings.mid
            * turbulence
            * if near {
                (if ember { 0.23 } else { 0.61 }) + 0.65 * self.release
            } else {
                1.
            };
        let mut out = [
            (common
                + (self.resonators[5].next(a) * 0.85 + self.mid[0] * 0.45) * band
                + (self.resonators[7].next(a) * 0.574 + self.band[0] - self.mid[0]) * hiss)
                * pressure,
            (common
                + (self.resonators[6].next(b) * 0.85 + self.mid[1] * 0.45) * band
                + (self.resonators[8].next(b) * 0.574 + self.band[1] - self.mid[1]) * hiss)
                * pressure,
        ];
        if let Some(trail) = &mut self.trail {
            let v = trail.next(ns, gust.max(-0.7));
            out[0] += v[0];
            out[1] += v[1];
        }
        if let Some(shell) = &mut self.shell {
            let v = shell.next(n, ns, gust, draft, rush);
            out[0] += v[0];
            out[1] += v[1];
        }
        if let Some(liquid) = &mut self.liquid {
            let v = liquid.next(n, ns, self.strength);
            out[0] += v[0];
            out[1] += v[1];
        }
        if settings.rate > 0. {
            self.silence -= 1.;
            if self.silence <= 0. {
                self.group(agitation * (0.29 + 0.71 * self.strength));
            }
        }
        for j in (0..self.active.len()).rev() {
            let v = &mut self.active[j];
            v.mute -= 1;
            if v.mute <= 0 {
                let sample = v.next(self.rng.noise(), deep);
                let q = if near {
                    0.327 * (sample * 3.07).tanh()
                } else {
                    sample
                } * settings.snap;
                out[0] += q * v.side_l;
                out[1] += q * v.side_r;
            }
            v.tail -= 1;
            if v.tail <= 0 {
                self.active.swap_remove(j);
            }
        }
        let [el, er] = [self.response[0].read(), self.response[1].read()];
        let [ml, mr] = [self.wash[0].read(), self.wash[1].read()];
        self.echo[0] += 0.39 * (el - self.echo[0]);
        self.echo[1] += 0.34 * (er - self.echo[1]);
        self.response[0].write(out[0] + 0.136 * self.echo[1]);
        self.response[1].write(out[1] + 0.119 * self.echo[0]);
        self.wash[0].write(self.echo[0] + 0.35 * mr);
        self.wash[1].write(self.echo[1] + 0.37 * ml);
        out[0] += settings.space * (0.47 * self.echo[1] + 0.39 * ml + 0.17 * mr);
        out[1] += settings.space * (0.47 * self.echo[0] + 0.39 * mr + 0.17 * ml);
        for (i, s) in out.iter_mut().enumerate() {
            self.dc[i] += self.sub * (*s - self.dc[i]);
            *s = (*s - 0.91 * self.dc[i]) * 0.66 * settings.gain;
        }
        out
    }
    pub fn render(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        power: f32,
        wind: f32,
        drive: f32,
    ) {
        assert_eq!(left.len(), right.len());
        let power = f64::from(super::finite(power, 0., 1.));
        let wind = f64::from(super::finite(wind, 0., 1.));
        let drive = f64::from(super::finite(drive, 0., 2.));
        for (l, r) in left.iter_mut().zip(right) {
            let v = self.next(power, wind, drive);
            *l = v[0] as f32;
            *r = v[1] as f32;
        }
    }
}
