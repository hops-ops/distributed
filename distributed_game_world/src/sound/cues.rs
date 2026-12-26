//! FireyJS impact, contact, ignition, valve and quench cues. The offline
//! renderer and streaming bus use the same finite-length, seeded events.
use super::{fire::crack, pole, FireProfile, FireSynth, Resonator, Rng, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FireCue {
    Impact,
    Collapse,
    Spark,
    Match,
    Flint,
    Valve,
    Latch,
    Breath,
    Quench,
    Catch,
}
impl FireCue {
    pub const ALL: [Self; 10] = [
        Self::Impact,
        Self::Collapse,
        Self::Spark,
        Self::Match,
        Self::Flint,
        Self::Valve,
        Self::Latch,
        Self::Breath,
        Self::Quench,
        Self::Catch,
    ];
    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }
    pub fn name(self) -> &'static str {
        [
            "impact", "collapse", "spark", "match", "flint", "valve", "latch", "breath", "quench",
            "catch",
        ][self as usize]
    }
    pub fn named(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}

fn add(left: &mut [f32], right: &mut [f32], i: usize, s: f64, pan: f64) {
    left[i] += (s * (1. - pan)) as f32;
    right[i] += (s * (1. + pan)) as f32;
}
fn pulse(left: &mut [f32], right: &mut [f32], rate: f64, pitch: f64, parts: [f64; 5]) {
    let [time, hz, seconds, gain, side] = parts;
    if hz * pitch > rate * 0.44 {
        return;
    }
    let a = TAU * pitch * hz / rate;
    let q = (-1. / (seconds * rate)).exp();
    let b = 2. * q * a.cos();
    let c = -q * q;
    let mut x = 0.;
    let mut y = gain * a.sin();
    let end = left
        .len()
        .min(((time + seconds * 7.7) * rate).ceil() as usize);
    for i in (time * rate).round() as usize..end {
        add(left, right, i, y, side);
        let next = y * b + x * c;
        x = y;
        y = next;
    }
}

fn anvil(rng: &mut Rng, rate: f64, left: &mut [f32], right: &mut [f32], force: f64) {
    let pitch = 0.994 + 0.012 * rng.next();
    let tap = 1. - force;
    let spot = 0.19 + 0.59 * rng.next();
    let contact = 0.553 + 0.364 * rng.next() + 0.584 * tap;
    let body_scale = 0.456 + 0.509 * force + 0.197 * rng.next();
    let bank = [
        [102., 0.014, 0.39],
        [238., 0.02, 0.287],
        [446., 0.018, 0.146],
        [747., 0.034, 0.116],
        [919., 0.047, 0.067],
        [1166., 0.159, 0.079],
        [1179., 0.141, 0.04],
        [1416., 0.051, 0.056],
        [1801., 0.071, 0.078],
        [2165., 0.079, 0.057],
        [2458., 0.233, 0.061],
        [2467., 0.201, 0.058],
        [3063., 0.155, 0.066],
        [3854., 0.025, 0.121],
        [3997., 0.031, 0.081],
        [4748., 0.047, 0.078],
        [4862., 0.074, 0.051],
        [5330., 0.035, 0.109],
        [6596., 0.029, 0.045],
        [7433., 0.014, 0.048],
    ];
    for [hz, decay, gain] in bank {
        if hz > rate * 0.44 {
            continue;
        }
        let a = TAU * hz * pitch / rate;
        let r = (-1. / (rate * decay * if hz > 800. { contact } else { body_scale })).exp();
        let b = 2. * r * a.cos();
        let c = -r * r;
        let pan = rng.next() * 0.39 - 0.195;
        let excite = (0.517 + spot * hz.powf(0.526) * 0.469).sin().abs();
        let weight = if hz < 550. {
            1.12 * body_scale
        } else if hz < 1800. {
            0.94 * contact
        } else {
            contact * (0.79 + 0.41 * tap)
        };
        let amp = gain * (0.48 + rng.next() * 0.68) * weight * (0.261 + 1.089 * excite);
        let start = (rate
            * if hz < 800. {
                0.00033 * rng.next()
            } else {
                0.00014 + 0.00103 * rng.next()
            })
        .floor() as usize;
        let mut y = a.sin() * amp;
        let mut x = 0.;
        for i in start..left.len() {
            add(left, right, i, y, pan);
            let next = y * b + x * c;
            x = y;
            y = next;
        }
    }
    let mut post = Resonator::new(176., 143., rate);
    let mut edge = Resonator::new(2683., 912., rate);
    let f = pole(7510., rate);
    let b = pole(1296. + 390. * tap, rate);
    let rebound_at = 0.013 + 0.009 * force + 0.009 * rng.next();
    let [near_l, near_r, far_r, far_l] =
        [0.0091, 0.0143, 0.0327, 0.0427].map(|s| (rate * s).round() as usize);
    let (mut fast, mut body, mut wall_l, mut wall_r) = (0., 0., 0., 0.);
    for i in 0..left.len() {
        let t = i as f64 / rate;
        let n = rng.noise();
        fast += f * (n - fast);
        body += b * (fast - body);
        let rebound = 0.36 * (-(t - rebound_at).abs() * 432.).exp()
            + 0.11 * (-(t - rebound_at * 2.39).abs() * 163.).exp();
        let shock = 0.731 * post.next(n) * (-t * 62.).exp() + 0.961 * body * (-t * 79.).exp();
        let impact =
            (0.883 * (fast - body) + 0.528 * edge.next(n)) * (1.05 * (-t * 159.).exp() + rebound);
        let past = |a: &[f32], d: usize| if i >= d { a[i - d] as f64 } else { 0. };
        let l = past(left, near_l);
        let r = past(right, near_r);
        wall_l += 0.49 * (past(left, far_l) - wall_l);
        wall_r += 0.38 * (past(right, far_r) - wall_r);
        let tail = ((left.len() - 1 - i) as f64 / (0.046 * rate)).min(1.);
        left[i] = ((left[i] as f64 + shock + impact + 0.196 * r - 0.121 * l + 0.329 * wall_r
            - 0.154 * wall_l)
            * tail) as f32;
        right[i] = ((right[i] as f64 + shock + impact + 0.169 * l - 0.106 * r
            + 0.27 * wall_l
            + 0.133 * wall_r)
            * tail) as f32;
    }
}

fn collapse(
    profile: FireProfile,
    rng: &mut Rng,
    rate: f64,
    left: &mut [f32],
    right: &mut [f32],
    seed: u32,
) {
    let city = profile == FireProfile::City;
    let mut floor = Resonator::new(
        if city { 62. } else { 86. } + 21. * rng.next(),
        if city { 53. } else { 76. },
        rate,
    );
    let mut body = Resonator::new(
        if city { 154. } else { 217. } + 67. * rng.next(),
        169.,
        rate,
    );
    let mut wash = Resonator::new(
        if city { 541. } else { 613. },
        if city { 779. } else { 1046. },
        rate,
    );
    let mut scrape = Resonator::new(if city { 1866. } else { 2264. }, 2519., rate);
    let dl = (rate * if city { 0.043 } else { 0.079 }).round() as usize;
    let dr = (rate * if city { 0.073 } else { 0.094 }).round() as usize;
    crack(
        FireProfile::Wood,
        seed,
        rate,
        left,
        right,
        if city { 0.31 } else { 0.67 },
        0.,
    );
    for _ in 0..if city { 44 } else { 23 } {
        let t = 0.015 + if city { 0.794 } else { 0.593 } * rng.next().powf(1.43);
        let ix = (t * rate).round() as usize;
        let hz = if city { 1927. } else { 1187. } + if city { 2866. } else { 2011. } * rng.next();
        let scale = if city { 1.12 } else { 0.84 } * (0.335 + 0.86 * rng.next()) / (1. + 2.31 * t);
        let mut head = Resonator::new(hz, if city { 161. } else { 237. } + hz * 0.089, rate);
        let mut roll = Resonator::new(hz * 0.727, if city { 388. } else { 481. }, rate);
        let side = 0.54 * (rng.next() - 0.5);
        let mut env = 1.;
        let mut last = 0.;
        let decay = (-(if city { 246. } else { 341. }) * (1. + 0.63 * rng.next()) / rate).exp();
        for i in ix..left.len().min(ix + (rate * 0.036).ceil() as usize) {
            let n = rng.noise() * env;
            let x = scale * (0.129 * head.next(n) + 0.089 * roll.next(n) + 0.144 * (n - last));
            last = n;
            add(left, right, i, x, side);
            env *= decay;
        }
    }
    let scatter = 0.139 + 0.168 * rng.next();
    let swing = if city {
        0.32 + 0.295 * rng.next()
    } else {
        0.267 + 0.223 * rng.next()
    };
    let attack = 1. - pole(if city { 4.8 } else { 5.7 }, rate);
    let fall = 1. - pole(if city { 1.66 } else { 2.44 }, rate);
    let blur = pole(if city { 3612. } else { 2984. }, rate);
    let (mut force, mut air, mut dust, mut l, mut r, mut a, mut b) = (0., 0., 0., 0., 0., 0., 0.);
    for i in 0..left.len() {
        let n = rng.noise();
        let h = rng.noise();
        if i == 0 {
            force = 1.;
        } else if i == (rate * scatter).floor() as usize {
            force = if city { 0.69 } else { 0.29 };
        } else if i == (rate * swing).floor() as usize {
            force = if city { 0.41 } else { 0.163 };
        }
        force *= fall;
        dust += 0.4 * (1. - attack) * (force - dust);
        air += (1. - attack) * (force - air);
        let thud = (0.274 * floor.next(n) + 0.159 * body.next(h)) * air;
        let grit = dust * (0.173 * wash.next(h) + 0.127 * scrape.next(n));
        a += 0.37 * (if i >= dl { right[i - dl] as f64 } else { 0. } - a);
        b += 0.312 * (if i >= dr { left[i - dr] as f64 } else { 0. } - b);
        l += blur * (left[i] as f64 - l);
        r += blur * (right[i] as f64 - r);
        left[i] = (l * 0.819 + thud + grit + a * if city { 0.274 } else { 0.184 }) as f32;
        right[i] =
            (r * 0.819 + thud + grit * (1. + 0.631 * h) + b * if city { 0.245 } else { 0.176 })
                as f32;
    }
}

fn mechanical_impact(
    left: &mut [f32],
    right: &mut [f32],
    rng: &mut Rng,
    rate: f64,
    pitch: f64,
    lid: bool,
    parts: [f64; 3],
) {
    let [at, gain, scale] = parts;
    let elastic = [
        [454., 0.0036, 0.047],
        [1238., 0.003, 0.073],
        [2149., 0.0073, 0.084],
        [3582., 0.0052, 0.112],
        [3823., 0.006, 0.054],
        [6031., 0.0036, 0.073],
        [6891., 0.024, 0.021],
    ];
    for [hz, s, g] in elastic {
        let decay = s * if lid { 1.22 } else { 0.73 } * (0.81 + 0.47 * rng.next());
        let t = at + 0.00041 * rng.next();
        let amp = g * gain * (0.66 + 0.77 * rng.next());
        let pan = 0.44 * rng.next() - 0.22;
        pulse(left, right, rate, pitch, [t, hz * scale, decay, amp, pan]);
    }
    let begin = (at * rate).floor() as usize;
    let length = (0.031 * rate).round() as usize;
    let pan = 0.33 * rng.next() - 0.165;
    let fast = pole(7728., rate);
    let slow = pole(1283., rate);
    let (mut h, mut l) = (0., 0.);
    for j in 0..length.min(left.len().saturating_sub(begin)) {
        let n = rng.noise();
        let t = j as f64 / rate;
        h += fast * (n - h);
        l += slow * (h - l);
        add(
            left,
            right,
            begin + j,
            gain * (0.443 * (h - l) + 0.212 * l) * (-423. * t).exp(),
            pan,
        );
    }
}
fn action(
    cue: FireCue,
    rng: &mut Rng,
    rate: f64,
    left: &mut [f32],
    right: &mut [f32],
    profile: FireProfile,
) {
    use FireCue::*;
    let mechanical = matches!(cue, Flint | Valve | Latch);
    let scrape = cue == Match;
    let steam = cue == Quench;
    let gust = cue == Breath;
    let catching = cue == Catch;
    let pitch = 0.88 + 0.22 * rng.next();
    if mechanical {
        let small = cue == Flint;
        let lid = profile == FireProfile::Lighter;
        let valve = cue == Valve;
        let release = if profile == FireProfile::Blast {
            0.074
        } else if lid {
            0.11
        } else {
            0.045
        };
        if small {
            mechanical_impact(left, right, rng, rate, pitch, lid, [0.008, 0.44, 1.14]);
            for k in 0..11 {
                let u = k as f64 / 10.;
                let t = 0.068 + 0.081 * (1. - (1. - u).powf(1.37));
                pulse(
                    left,
                    right,
                    rate,
                    pitch,
                    [
                        t,
                        3313. + 713. * rng.next(),
                        0.0012 + rng.next() * 0.0012,
                        0.022 + 0.069 * rng.next(),
                        u * 0.39 - 0.27,
                    ],
                );
                pulse(
                    left,
                    right,
                    rate,
                    pitch,
                    [t, 1837., 0.0017, 0.027, -u * 0.21],
                );
            }
            mechanical_impact(left, right, rng, rate, pitch, lid, [0.1, 0.77, 1.033]);
            mechanical_impact(left, right, rng, rate, pitch, lid, [0.156, 0.43, 0.936]);
        } else if lid {
            for q in [
                [0.007, 0.163, 1.13],
                [release, 0.91, 1.],
                [release + 0.0089, 0.39, 1.08],
                [release + 0.03, 0.146, 1.29],
            ] {
                mechanical_impact(left, right, rng, rate, pitch, lid, q);
            }
        } else {
            let k = if profile == FireProfile::Blast {
                0.59
            } else {
                0.898
            };
            mechanical_impact(
                left,
                right,
                rng,
                rate,
                pitch,
                lid,
                [0.005, if valve { 0.624 } else { 0.743 }, k],
            );
            let second = 0.014 + 0.007 * rng.next();
            mechanical_impact(left, right, rng, rate, pitch, lid, [second, 0.31, k * 1.12]);
            mechanical_impact(
                left,
                right,
                rng,
                rate,
                pitch,
                lid,
                [release, if valve { 0.84 } else { 0.431 }, k * 1.19],
            );
            if valve && profile == FireProfile::Gas {
                mechanical_impact(left, right, rng, rate, pitch, lid, [0.072, 0.461, 1.31]);
            }
        }
    } else if scrape {
        for [hz, amp] in [
            [364., 0.041],
            [1191., 0.037],
            [2217., 0.029],
            [3991., 0.022],
        ] {
            pulse(left, right, rate, pitch, [0.007, hz, 0.0072, amp, -0.17]);
        }
        for i in 0..29 {
            let u = (i as f64 + rng.next()) / 29.;
            let t = 0.008 + 0.101 * (1. - (1. - u).powf(1.39));
            pulse(
                left,
                right,
                rate,
                pitch,
                [
                    t,
                    711. + 2611. * rng.next(),
                    0.0017 + 0.001 * rng.next(),
                    0.041 * rng.next() * (1. - 0.261 * u),
                    0.47 * u - 0.27,
                ],
            );
        }
    }
    if steam || scrape {
        for _ in 0..if steam { 186 } else { 58 } {
            let t = if steam {
                0.021 + 1.1 * rng.next().powf(1.6)
            } else {
                0.097 + 0.39 * rng.next().powf(1.63)
            };
            let f = if steam { 712. } else { 1100. }
                + rng.next().powf(1.72) * if steam { 5017. } else { 5950. };
            let sec = 0.00059 + 0.0021 * rng.next();
            let amp = (0.009 + 0.114 * rng.next().powi(3))
                * if steam { 0.586 } else { 0.643 }
                * (-t * if steam { 2.031 } else { 6.19 }).exp();
            pulse(left, right, rate, pitch, [t, f, sec, amp, rng.next() - 0.5]);
        }
    }
    let mut fibre = Resonator::new(1236. * pitch, 957., rate);
    let mut board = Resonator::new(381. * pitch, 219., rate);
    let mut jet = Resonator::new(if catching { 112. } else { 264. }, 201., rate);
    let lp = pole(
        if gust {
            256.
        } else if catching {
            198.
        } else if steam {
            396.
        } else {
            682.
        },
        rate,
    );
    let mid = pole(
        if gust {
            1046.
        } else if steam {
            1268.
        } else {
            1798.
        },
        rate,
    );
    let hp = pole(
        if gust {
            4457.
        } else if steam {
            7311.
        } else {
            9281.
        },
        rate,
    );
    let rough = pole(71., rate);
    let phase = rate * (0.005 + rng.next() * 0.003);
    let friction = if scrape {
        0.109 + 0.026 * rng.next()
    } else {
        0.
    };
    let (
        mut bottom,
        mut body,
        mut top,
        mut pressure,
        mut rasp,
        mut grit,
        mut exhale,
        mut spray,
        mut fizz,
    ) = (0., 0., 0., 0., 0., 0., 0., 0., 0.);
    for i in 0..left.len() {
        let t = i as f64 / rate;
        let n = rng.noise();
        bottom += lp * (n - bottom);
        body += mid * (n - body);
        top += hp * (n - top);
        pressure += rough * (n - pressure);
        let bright = top - body;
        let grain = body - bottom;
        let mut signal = 0.;
        if scrape || cue == Flint {
            let duration = if scrape { friction } else { 0.113 };
            let u = ((t - if scrape { 0.017 } else { 0.061 }) / duration).clamp(0., 1.);
            rasp -= 1.;
            if rasp <= 0. {
                grit = 0.17 + 0.83 * rng.next();
                rasp = phase * (0.21 + rng.next() * 0.81) * (1. - 0.66 * u);
            }
            grit *= (-1. / (0.00052 * rate)).exp();
            let swipe = (std::f64::consts::PI * u).sin().powf(0.58);
            let grind = swipe * (0.119 + grit + pressure.abs() * 2.21);
            let grit_tone = 0.19 * fibre.next(n * grind)
                + 0.206 * board.next(n * grind)
                + grind * (bright * (0.11 + 0.32 * u) + grain * 0.41);
            let a = (t
                - duration * if scrape { 1.013 } else { 0.85 }
                - if scrape { 0. } else { 0.061 })
            .max(0.);
            let flare = (1. - (-a / 0.018).exp()) * (-a / if scrape { 0.157 } else { 0.057 }).exp();
            if scrape {
                let pressure_rise = (1. - (-a / 0.027).exp()) * (-a / 0.163).exp();
                let rush =
                    (0.124 * jet.next(n) + 0.116 * bottom + 0.067 * grain + 0.021 * fibre.next(n))
                        * flare;
                let fire_hiss = (0.081 + 0.146 * grit) * bright * pressure_rise;
                signal = grit_tone * (0.411 - 0.187 * u) + (0.779 + 0.061 * n) * rush + fire_hiss;
            } else {
                signal = grit_tone * 0.539
                    + flare
                        * 0.38
                        * (0.068 * jet.next(n) + 0.167 * bottom + 0.117 * grain + 0.151 * bright);
            }
        } else if steam {
            let age = (t - 0.007).max(0.);
            let surge = (age - 0.172).max(0.);
            let front = (1. - (-age / 0.078).exp()) * (-age / 0.248).exp()
                + 0.445 * (1. - (-surge / 0.088).exp()) * (-surge / 0.266).exp();
            rasp -= 1.;
            if rasp <= 0. {
                grit = rng.next().powi(2) * 0.36;
                rasp = (0.0007 + rng.next().powi(2) * 0.034) * rate;
            }
            grit *= (-1. / (0.00073 * rate)).exp();
            let bristle = (0.09 + 0.741 * grit + pressure.abs() * 0.311) * bright;
            let rush = 0.043 * jet.next(n) + 0.038 * board.next(n) + 0.039 * fibre.next(n);
            signal = front * (0.137 * bottom + 0.127 * grain + rush + bristle);
            spray += hp * (rng.noise() - spray);
            fizz += mid * (spray - fizz);
            let tail = front * (0.061 + 0.266 * grit) * (spray - fizz);
            left[i] += tail as f32;
            right[i] -= (tail * 0.612) as f32;
        } else if gust || catching {
            let age = (t - if gust { 0.008 } else { 0.015 }).max(0.);
            let air = (1. - (-age / if gust { 0.079 } else { 0.064 }).exp())
                * (-age / if gust { 0.112 } else { 0.159 }).exp();
            let wick = matches!(
                profile,
                FireProfile::Wick | FireProfile::Oil | FireProfile::Match
            );
            let band = if gust {
                0.216 * bottom + 0.117 * jet.next(n) + 0.469 * grain + 0.131 * bright
            } else {
                (if wick { 0.176 } else { 0.743 }) * bottom
                    + (if wick { 0.062 } else { 0.19 }) * jet.next(n)
                    + 0.215 * grain
                    + 0.104 * bright
            };
            signal =
                air * if gust {
                    0.64
                } else if wick {
                    0.51
                } else {
                    0.832
                } * band
                    * (0.81 + pressure.abs() * 2.77);
        } else if cue == Valve {
            let a = (t - 0.071).max(0.);
            signal = (1. - (-a / 0.013).exp())
                * (-a / 0.084).exp()
                * (0.066 * jet.next(n) + 0.198 * bottom + 0.149 * grain + 0.044 * bright);
        }
        let delayed = (rate * 0.018).ceil() as usize;
        let reflected = if i as f64 > rate * 0.018 {
            left[i - delayed] as f64
        } else {
            0.
        };
        exhale += 0.39 * (reflected - exhale);
        left[i] += signal as f32;
        right[i] += (signal * 0.932 + 0.147 * exhale) as f32;
    }
}

pub(super) fn burst(
    profile: FireProfile,
    seed: u32,
    sample_rate: u32,
    strength: f32,
    distance: f32,
    pan: f32,
    cue: FireCue,
) -> [Vec<f32>; 2] {
    use FireCue::*;
    use FireProfile as P;
    let rate = f64::from(sample_rate);
    let mut rng = Rng::named(seed, profile.name());
    let steel = profile == P::Forge;
    let timber = matches!(
        profile,
        P::Wood
            | P::Embers
            | P::Stove
            | P::Torch
            | P::Barrel
            | P::Brazier
            | P::Sconce
            | P::Wild
            | P::City
            | P::Wall
    );
    let duration = match cue {
        Impact => {
            if steel {
                0.64
            } else if timber {
                0.167
            } else {
                0.42
            }
        }
        Collapse => 1.04,
        Spark => 0.139,
        Match => 0.73,
        Flint => 0.36,
        Valve => 0.48,
        Latch => 0.24,
        Breath => 0.55,
        Quench => 1.21,
        Catch => 0.74,
    };
    let count = ((rate * duration).round() as usize).max(8);
    let mut left = vec![0.; count];
    let mut right = left.clone();
    if cue == Spark {
        crack(P::Arc, seed, rate, &mut left, &mut right, 1.08, 0.);
        let mut insulator = Resonator::new(3028., 1063., rate);
        let mut cap = Resonator::new(734., 921., rate);
        let mut metal = Resonator::new(1743. + 42. * rng.next(), 63., rate);
        let dl = (0.0091 * rate).round() as usize;
        let dr = (0.0134 * rate).round() as usize;
        let (mut l, mut r) = (0., 0.);
        for i in 0..count {
            let t = i as f64 / rate;
            let n = rng.noise() * (-t * 378.).exp();
            let snap = (0.33 * insulator.next(n) + 0.64 * cap.next(n)) * (-t * 211.).exp()
                + 0.182 * metal.next(n);
            l += 0.42 * (if i >= dl { right[i - dl] as f64 } else { 0. } - l);
            r += 0.38 * (if i >= dr { left[i - dr] as f64 } else { 0. } - r);
            left[i] += (snap + 0.274 * l) as f32;
            right[i] += (0.88 * snap + 0.236 * r) as f32;
        }
    } else if cue == Collapse {
        collapse(profile, &mut rng, rate, &mut left, &mut right, seed);
    } else if cue != Impact {
        action(cue, &mut rng, rate, &mut left, &mut right, profile);
    } else if steel {
        anvil(&mut rng, rate, &mut left, &mut right, strength as f64);
    } else if timber || matches!(profile, P::Arc | P::Lava | P::Smelt) {
        crack(
            profile,
            seed,
            rate,
            &mut left,
            &mut right,
            if profile == P::Arc {
                0.93
            } else if profile == P::Embers {
                0.454
            } else {
                0.687
            },
            0.,
        );
    } else {
        let low = pole(327., rate);
        let air = pole(4241., rate);
        let (mut l, mut h) = (0., 0.);
        for i in 0..count {
            let n = rng.noise();
            let t = i as f64 / rate;
            l += low * (n - l);
            h += air * (n - h);
            let level = (1. - (-t / 0.008).exp()) * (-t / 0.073).exp();
            left[i] = (level * (1.37 * l + 0.17 * (h - l))) as f32;
            right[i] = left[i];
        }
    }
    let reach = strength as f64 / (1. + distance as f64 * 0.018);
    let gains = [
        reach * (1. - pan as f64).sqrt(),
        reach * (1. + pan as f64).sqrt(),
    ];
    for i in 0..count {
        let env = 1_f64
            .min(i as f64 / (0.00019 * rate))
            .min((count - 1 - i) as f64 / (0.011 * rate));
        left[i] = (0.94 * (left[i] as f64 * gains[0] * env).tanh()) as f32;
        right[i] = (0.94 * (right[i] as f64 * gains[1] * env).tanh()) as f32;
    }
    [left, right]
}

#[derive(Clone, Copy, Debug)]
pub struct FireBurst {
    pub time: f64,
    pub strength: f32,
    pub pan: Option<f32>,
    pub cue: FireCue,
}
#[derive(Clone, Debug)]
pub struct FireSoundOptions {
    pub profile: FireProfile,
    pub seed: u32,
    pub duration: f64,
    pub sample_rate: u32,
    pub intensity: f32,
    pub wind: f32,
    pub distance: f32,
    pub pan: f32,
    pub gain: f32,
    pub looping: bool,
    pub loop_fade: f32,
    pub bursts: Vec<FireBurst>,
}
impl Default for FireSoundOptions {
    fn default() -> Self {
        Self {
            profile: FireProfile::Wood,
            seed: 1,
            duration: 8.,
            sample_rate: 48000,
            intensity: 0.62,
            wind: 0.,
            distance: 0.,
            pan: 0.,
            gain: 1.,
            looping: false,
            loop_fade: 0.08,
            bursts: Vec::new(),
        }
    }
}

/// Finite PCM generation with optional scored events or seamless loop.
pub fn render_fire_sound(opts: &FireSoundOptions) -> Result<[Vec<f32>; 2], &'static str> {
    let rate = opts.sample_rate;
    if !(8000..=192000).contains(&rate) {
        return Err("sample rate outside 8000..192000");
    }
    if !opts.duration.is_finite() || opts.duration <= 0. || opts.duration > 600. {
        return Err("invalid render duration");
    }
    let f = super::finite;
    let intensity = f(opts.intensity, 0., 1.);
    let wind = f(opts.wind, 0., 1.);
    let gain = f(opts.gain, 0., 1.);
    let pan = f(opts.pan, -1., 1.);
    let distance = f(opts.distance, 0., 100000.);
    let r = f64::from(rate);
    let count = (opts.duration * r).ceil() as usize;
    if count > 16_777_216 {
        return Err("render exceeds PCM buffer capacity");
    }
    let mut left = vec![0.; count];
    let mut right = left.clone();
    if intensity > 0. && gain > 0. {
        let mut synth = FireSynth::new(opts.profile, opts.seed, rate, intensity, wind);
        synth.render(&mut left, &mut right, intensity, wind, 1.);
        let level = (intensity as f64).powf(0.82) * (0.25 + 0.75 * intensity as f64);
        let reach = level * gain as f64 / (1. + distance as f64 * 0.018);
        let gains = [
            reach * (1. - pan as f64).sqrt(),
            reach * (1. + pan as f64).sqrt(),
        ];
        let cutoff = pole(15200. / (1. + distance as f64 * 0.098), r);
        for (c, g) in [&mut left, &mut right].into_iter().zip(gains) {
            let mut a = 0.;
            for x in c {
                a += cutoff * (*x as f64 - a);
                *x = (0.94 * (a * g * 0.95).tanh()) as f32;
            }
        }
    }
    for (i, hit) in opts.bursts.iter().enumerate() {
        if !hit.time.is_finite() || hit.time < 0. || hit.time >= opts.duration {
            return Err("burst time outside render interval");
        }
        let start = (hit.time * r).round() as usize;
        if start >= count {
            return Err("burst time outside render interval");
        }
        let response = if hit.cue == FireCue::Impact {
            intensity.powf(0.82) * (0.25 + 0.75 * intensity)
        } else {
            1.
        };
        let [l, h] = burst(
            opts.profile,
            opts.seed.wrapping_add(7919 * (i as u32 + 1)),
            rate,
            f(hit.strength, 0., 1.) * gain * response,
            distance,
            f(hit.pan.unwrap_or(pan), -1., 1.),
            hit.cue,
        );
        for (v, s) in left[start..].iter_mut().zip(l) {
            *v = (*v + s).clamp(-0.94, 0.94);
        }
        for (v, s) in right[start..].iter_mut().zip(h) {
            *v = (*v + s).clamp(-0.94, 0.94);
        }
    }
    if opts.looping {
        let fade = (count / 4)
            .min((f(opts.loop_fade, 0.001, 2.) as f64 * r).round() as usize)
            .max(2)
            .min(count / 4);
        if fade >= 2 {
            for c in [&mut left, &mut right] {
                let middle = count - 2 * fade;
                let mut out = Vec::with_capacity(count - fade);
                out.extend_from_slice(&c[fade..fade + middle]);
                for i in 0..fade {
                    let t = i as f64 / (fade - 1) as f64 * std::f64::consts::FRAC_PI_2;
                    out.push(
                        (c[count - fade + i] * t.cos() as f32 + c[i] * t.sin() as f32)
                            .clamp(-0.94, 0.94),
                    );
                }
                *c = out;
            }
        }
    } else {
        let n = (count / 2)
            .min((r * 0.012).round() as usize)
            .max(2)
            .min(count / 2);
        if n >= 2 {
            for c in [&mut left, &mut right] {
                for i in 0..n {
                    let t = i as f32 / (n - 1) as f32;
                    let up = t * t * (3. - 2. * t);
                    c[i] *= up;
                    c[count - n + i] *= 1. - up;
                }
                c[0] = 0.;
                c[count - 1] = 0.;
            }
        }
    }
    Ok([left, right])
}
