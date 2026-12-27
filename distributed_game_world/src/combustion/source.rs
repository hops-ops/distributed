//! Absolute-clock emitters and backtraced fuel/enthalpy volumes adapted from
//! FireyJS fire.js, combustion.js and math.js (MIT).
use super::{mix, smooth, FireKind, FirePreset, PaletteId, Quality, Random};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FireDebug {
    Final,
    Density,
    Heat,
    Flow,
    Sheet,
    Slices,
    Particles,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkPattern {
    Flare,
    Scale,
    Electrode,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FirePort {
    pub position: [f64; 3],
    pub tilt: [f64; 2],
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub gain: f64,
    pub phase: f64,
}
impl FirePort {
    pub fn new(preset: FirePreset) -> Self {
        let p = preset.info();
        Self {
            position: [0.; 3],
            tilt: [0.; 2],
            width: p.width,
            height: p.height,
            depth: p.width,
            gain: 1.,
            phase: 0.,
        }
    }
    fn valid(&self) -> bool {
        self.position
            .iter()
            .chain(&self.tilt)
            .all(|x| x.is_finite())
            && [self.width, self.height, self.depth]
                .into_iter()
                .all(|x| (1e-5..=1e5).contains(&x))
            && (0. ..=2.).contains(&self.gain)
            && self.phase.is_finite()
    }
}
pub fn default_ports(preset: FirePreset, seed: u32) -> Vec<FirePort> {
    let n = if preset == FirePreset::Gas {
        28
    } else if preset == FirePreset::Wall {
        9
    } else {
        1
    };
    (0..n)
        .map(|i| {
            let mut p = FirePort::new(preset);
            p.phase = Random::new(seed.wrapping_add(i as u32 * 173)).next() * 37.;
            if preset == FirePreset::Gas {
                let a = i as f64 * TAU / 28.;
                p.position = [a.cos() * 0.042, 0., a.sin() * 0.042];
                p.tilt = [a.cos() * 0.564, a.sin() * 0.564];
                p.gain = 0.97 + 0.047 * (5.638 * i as f64).sin();
            }
            if preset == FirePreset::Wall {
                p.position = [(i as f64 - 4.) * 0.79, 0., (i as f64 * 3.1).sin() * 0.07];
                p.height = 2.55 + 0.33 * (i as f64 * 2.7).sin();
            }
            p
        })
        .collect()
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireControls {
    pub intensity: f64,
    pub palette: PaletteId,
    pub wind: [f64; 2],
    pub pressure: f64,
    pub smoke: f64,
    pub sparks: f64,
    pub debug: FireDebug,
}
impl FireControls {
    pub fn new(preset: FirePreset) -> Self {
        Self {
            intensity: 1.,
            palette: preset.info().palette,
            wind: [0.; 2],
            pressure: if matches!(preset, FirePreset::Hall | FirePreset::Vacuum) {
                0.
            } else {
                1.
            },
            smoke: preset.info().smoke,
            sparks: 1.,
            debug: FireDebug::Final,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct FireOptions {
    pub quality: Quality,
    pub capacity: usize,
    pub cold_start: bool,
    pub initial_burst: bool,
    pub repeat: bool,
    pub spark_pattern: SparkPattern,
}
impl Default for FireOptions {
    fn default() -> Self {
        Self {
            quality: Quality::Balanced,
            capacity: 0,
            cold_start: false,
            initial_burst: true,
            repeat: false,
            spark_pattern: SparkPattern::Flare,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireState {
    pub time: f64,
    pub power: f64,
    pub lit: bool,
    pub wind: [f64; 2],
    pub draft: [f64; 2],
    pub aloft: [f64; 2],
    pub palette: PaletteId,
    pub radiance: f64,
    pub ash: f64,
    pub soot: f64,
    pub debug: FireDebug,
    pub burst_at: Option<f64>,
    pub burst_strength: f64,
    pub valve: f64,
    pub supply: Option<f64>,
    pub feed: [f64; 4],
    pub cut_age: Option<f64>,
    pub ignition_age: Option<f64>,
    pub front_age: f64,
    pub liner_heat: f64,
    pub center: [f64; 3],
    pub light: f64,
    pub light_position: [f64; 3],
    pub light_distance: f64,
    pub base: f64,
    pub tip: f64,
    pub pressure: f64,
}
#[derive(Clone, Debug)]
pub struct FireSource {
    pub preset: FirePreset,
    pub seed: u32,
    pub options: FireOptions,
    pub controls: FireControls,
    pub state: FireState,
    pub ports: Vec<FirePort>,
    pub port_gain: Vec<f64>,
    born_cold: bool,
    on_at: f64,
    off_at: f64,
    from: f64,
    cut_power: f64,
    burst_at: f64,
    residual: Vec<f64>,
    delay: Vec<f64>,
    history: WindHistory,
}
fn jet(p: FirePreset) -> bool {
    p.info().kind == FireKind::Jet
}
fn rocket(p: FirePreset) -> bool {
    matches!(
        p,
        FirePreset::Afterburner | FirePreset::Methalox | FirePreset::Vacuum | FirePreset::Hall
    )
}
fn decay(p: FirePreset) -> f64 {
    match p.info().kind {
        FireKind::Arc => 0.106,
        FireKind::Wood => 0.532,
        FireKind::Wick if p == FirePreset::Lighter => 0.109,
        FireKind::Wick => 0.238,
        FireKind::Gas => 0.145,
        _ => 0.35,
    }
}
fn buildup(p: FirePreset) -> f64 {
    match p {
        FirePreset::Afterburner => 0.78,
        FirePreset::Hall => 0.774,
        FirePreset::Vacuum => 0.51,
        FirePreset::Methalox => 0.48,
        _ => match p.info().kind {
            FireKind::Arc => 0.048,
            FireKind::Wood => 0.468,
            FireKind::Wick => 0.215,
            FireKind::Gas => 0.131,
            _ => 0.27,
        },
    }
}
fn wind_scale(p: FirePreset) -> f64 {
    if rocket(p) {
        0.
    } else {
        match p {
            FirePreset::Stove => 0.009,
            FirePreset::Lamp => 0.031,
            _ => match p.info().kind {
                FireKind::Gas => 0.035,
                FireKind::Wick => 0.12,
                _ => 0.085,
            },
        }
    }
}
pub fn jet_supply(preset: FirePreset, time: f64) -> f64 {
    if preset == FirePreset::Dragon {
        let u = time.rem_euclid(6.68);
        let breath = smooth(0.064, 0.474, u) * (1. - smooth(4.09, 4.55, u));
        let surge = (-(u - 0.529).powi(2) / 0.049).exp();
        let pause = (-(u - 2.22).powi(2) / 0.064).exp();
        breath * (0.931 + 0.067 * (time * 5.2).sin() + 0.18 * surge - 0.379 * pause).clamp(0., 1.)
    } else {
        let u = time.rem_euclid(5.63);
        0.086 + 0.914 * smooth(0.11, 0.426, u) * (1. - smooth(2.91, 3.407, u))
    }
}
pub fn gust(time: f64, age: f64, phase: f64) -> f64 {
    let sinc = |x: f64| if x.abs() < 0.00001 { 1. } else { x.sin() / x };
    let center = time - 0.5 * age;
    1. + 0.17 * sinc(0.917 * age) * (1.834 * center + phase).sin()
        + 0.093 * sinc(2.07 * age) * (4.14 * center + 0.58 * phase).sin()
}
#[derive(Clone, Debug, Default)]
pub struct WindHistory {
    changes: Vec<(f64, [f64; 2])>,
    time: f64,
    prime: bool,
}
impl WindHistory {
    pub fn new(prime_at_start: bool) -> Self {
        Self {
            prime: prime_at_start,
            ..Self::default()
        }
    }
    pub fn begin(&mut self, time: f64, wind: [f64; 2]) {
        if self.changes.is_empty()
            || time < self.time
            || time == 0.
            || (self.prime && self.time == 0.)
        {
            self.changes.clear();
            self.changes.push((time, wind));
        } else if self.changes.last().is_some_and(|v| v.1 != wind) {
            if self.changes.len() == 256 {
                self.changes.remove(0);
            }
            self.changes.push((time, wind));
        }
        self.time = time;
    }
    pub fn over(&self, age: f64) -> [f64; 2] {
        let Some(&(latest, wind)) = self.changes.last() else {
            return [0.; 2];
        };
        let start = self.time - age;
        if age < 1e-6 || start >= latest || self.changes.len() == 1 {
            return wind;
        }
        let mut sum = [0.; 2];
        let mut end = self.time;
        for &(time, velocity) in self.changes.iter().rev() {
            let begin = time.max(start);
            let dt = (end - begin).max(0.);
            for i in 0..2 {
                sum[i] += dt * velocity[i];
            }
            end = begin;
            if end <= start {
                break;
            }
        }
        if end > start {
            for (i, v) in sum.iter_mut().enumerate() {
                *v += (end - start) * self.changes[0].1[i];
            }
        }
        sum.map(|v| v / age)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Split {
    pub slot: i32,
    pub position: [f64; 3],
    pub time: f64,
    pub strength: f64,
    pub swirl: f64,
}
pub const SPLIT_PERIOD: f64 = 0.761;
pub fn split_at(seed: u32, slot: i32, preset: FirePreset) -> Split {
    let mut rng = Random::new((seed ^ 0x44333).wrapping_add((slot as u32).wrapping_mul(84541)));
    let ash = preset == FirePreset::Embers;
    let torch = matches!(preset, FirePreset::Torch | FirePreset::Sconce);
    let chance = if ash {
        0.31
    } else if torch {
        0.47
    } else if preset == FirePreset::Forge {
        0.44
    } else {
        0.81
    };
    let a = rng.next() * TAU;
    let radius = (0.11 + 0.219 * rng.next()) * if torch { 0.57 } else { 1. };
    let y = if ash {
        0.017
    } else if torch {
        0.042
    } else {
        0.084 + rng.next() * 0.122
    };
    let time = (slot as f64 + 0.08 + 0.84 * rng.next()) * SPLIT_PERIOD;
    let strength = if rng.next() > chance {
        0.
    } else {
        (0.19 + 0.81 * rng.next().powf(1.74))
            * if ash {
                0.61
            } else if torch {
                0.66
            } else {
                1.
            }
    };
    Split {
        slot,
        position: [a.cos() * radius, y, a.sin() * radius],
        time,
        strength,
        swirl: rng.next() * TAU,
    }
}
impl FireSource {
    pub fn new(preset: FirePreset, seed: u32) -> Self {
        Self::with_options(preset, seed, FireOptions::default()).expect("default fire source")
    }
    pub fn with_options(
        preset: FirePreset,
        seed: u32,
        mut options: FireOptions,
    ) -> Result<Self, &'static str> {
        let ports = default_ports(preset, seed);
        if options.capacity == 0 {
            options.capacity = ports.len();
        }
        if !(1..=4096).contains(&options.capacity) || ports.len() > options.capacity {
            return Err("invalid fire capacity");
        }
        let controls = FireControls::new(preset);
        let born_cold = options.cold_start
            && !matches!(
                preset.info().kind,
                FireKind::Spark | FireKind::Ember | FireKind::Arc
            );
        let state = FireState {
            time: 0.,
            power: 0.,
            lit: true,
            wind: [0.; 2],
            draft: [0.; 2],
            aloft: [0.; 2],
            palette: controls.palette,
            radiance: 1.,
            ash: 1.,
            soot: controls.smoke,
            debug: controls.debug,
            burst_at: None,
            burst_strength: 1.,
            valve: 0.,
            supply: None,
            feed: [1.; 4],
            cut_age: None,
            ignition_age: None,
            front_age: 1.,
            liner_heat: 0.,
            center: [0.; 3],
            light: 0.,
            light_position: [0.; 3],
            light_distance: 0.,
            base: -1.,
            tip: 2.,
            pressure: 1.,
        };
        let mut result = Self {
            preset,
            seed,
            options,
            controls,
            state,
            ports: vec![],
            port_gain: vec![],
            born_cold,
            on_at: if born_cold { 0. } else { f64::NEG_INFINITY },
            off_at: f64::NEG_INFINITY,
            from: if born_cold { 0. } else { 1. },
            cut_power: 0.,
            burst_at: if options.initial_burst && preset == FirePreset::Spark {
                0.
            } else {
                f64::NEG_INFINITY
            },
            residual: vec![],
            delay: vec![],
            history: WindHistory::new(true),
        };
        result.set_ports(ports)?;
        result.update(0.)?;
        Ok(result)
    }
    pub fn set(&mut self, controls: FireControls) -> Result<(), &'static str> {
        if ![controls.intensity, controls.smoke, controls.sparks]
            .into_iter()
            .all(|x| (0. ..=2.).contains(&x))
            || !(0. ..=1.).contains(&controls.pressure)
            || controls.wind.iter().any(|v| !v.is_finite())
        {
            return Err("invalid fire controls");
        }
        self.controls = controls;
        Ok(())
    }
    pub fn set_ports(&mut self, ports: Vec<FirePort>) -> Result<(), &'static str> {
        if ports.len() > self.options.capacity || ports.iter().any(|p| !p.valid()) {
            return Err("invalid fire ports");
        }
        self.delay = ports
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if self.preset == FirePreset::Gas {
                    ((-0.591 * p.position[0] + 0.8066 * p.position[2])
                        / p.position[0].hypot(p.position[2]).max(0.0001))
                    .clamp(-1., 1.)
                    .acos()
                        * 0.082
                } else if self.preset == FirePreset::Wall {
                    ((2 * i + 1) as f64 - ports.len() as f64).abs() / ports.len().max(1) as f64
                        * 0.39
                } else {
                    0.
                }
            })
            .collect();
        self.port_gain = ports.iter().map(|p| p.gain).collect();
        self.residual = vec![0.; ports.len()];
        self.ports = ports;
        Ok(())
    }
    fn envelope(&self, t: f64) -> f64 {
        if self.state.lit {
            self.from
                + (1. - self.from)
                    * smooth(
                        if self.preset == FirePreset::Lighter {
                            0.107
                        } else {
                            0.
                        },
                        buildup(self.preset),
                        t - self.on_at,
                    )
        } else {
            self.from * (1. - smooth(0., decay(self.preset), t - self.off_at))
        }
    }
    fn chase(&self) -> bool {
        self.options.capacity > 1 && matches!(self.preset, FirePreset::Gas | FirePreset::Wall)
    }
    fn chase_age(&self, t: f64) -> f64 {
        (if self.state.lit {
            t
        } else {
            t.min(self.off_at)
        } - self.on_at)
            .max(0.)
    }
    fn reach(&self, i: usize, age: f64) -> f64 {
        self.residual[i]
            + (1. - self.residual[i])
                * smooth(
                    0.,
                    if self.preset == FirePreset::Gas {
                        0.08
                    } else {
                        0.228
                    },
                    age - self.delay[i],
                )
    }
    pub fn ignite(&mut self, time: f64) {
        if !time.is_finite() || time < 0. {
            return;
        }
        let residual = self.envelope(time);
        if self.chase() {
            let age = self.chase_age(time);
            for i in 0..self.residual.len() {
                self.residual[i] = residual * self.reach(i, age);
            }
        }
        self.from = residual;
        self.on_at = time;
        self.state.lit = true;
        if self.options.initial_burst {
            self.burst_at = time;
            self.state.burst_strength = 1.;
        }
    }
    pub fn extinguish(&mut self, time: f64) {
        if !self.state.lit || !time.is_finite() || time < 0. {
            return;
        }
        self.from = self.envelope(time);
        self.cut_power = self.from * self.controls.intensity;
        self.off_at = time;
        self.state.lit = false;
        self.burst_at = f64::NEG_INFINITY;
    }
    pub fn burst(&mut self, time: f64, strength: f64) {
        if time.is_finite() && time >= 0. && (0. ..=1.).contains(&strength) {
            self.burst_at = time;
            self.state.burst_strength = strength;
        }
    }
    pub fn reset(&mut self) {
        self.state.lit = true;
        self.state.burst_strength = 1.;
        self.on_at = if self.born_cold {
            0.
        } else {
            f64::NEG_INFINITY
        };
        self.off_at = f64::NEG_INFINITY;
        self.from = if self.born_cold { 0. } else { 1. };
        self.cut_power = 0.;
        self.burst_at = if self.options.initial_burst && self.preset == FirePreset::Spark {
            0.
        } else {
            f64::NEG_INFINITY
        };
        self.residual.fill(0.);
        self.history = WindHistory::new(true);
        let _ = self.update(0.);
    }
    pub fn needs_frame(&self) -> bool {
        !self.ports.is_empty()
            && ((self.state.lit
                && self.controls.intensity > 0.
                && (self.preset != FirePreset::Spark || self.state.time - self.burst_at < 1.))
                || self.state.time - self.off_at < 2.1)
    }
    pub fn update(&mut self, t: f64) -> Result<&FireState, &'static str> {
        if !t.is_finite() || t < 0. {
            return Err("invalid fire time");
        }
        let profile = self.preset.info();
        let kind = profile.kind;
        let wick = kind == FireKind::Wick;
        let wood = kind == FireKind::Wood;
        let burst = t - self.burst_at;
        let burst_at =
            (self.preset == FirePreset::Spark && burst >= 0. && self.burst_at.is_finite())
                .then_some(self.burst_at);
        let electrode = self.preset == FirePreset::Spark
            && self.options.spark_pattern == SparkPattern::Electrode;
        let flash = if burst_at.is_some() {
            self.state.burst_strength
                * if electrode {
                    0.93 * (-burst * 15.).exp()
                        + 0.346 * (-(burst - 0.104).powi(2) / 0.000421).exp()
                } else {
                    (-burst
                        * if self.options.spark_pattern == SparkPattern::Scale {
                            18.
                        } else {
                            8.
                        })
                    .exp()
                }
        } else {
            0.
        };
        let energy = self.controls.intensity
            * if self.preset == FirePreset::Spark {
                flash
            } else {
                self.envelope(t)
            };
        let mut power = energy;
        let mut valve = 0.;
        let mut feed = [1.; 4];
        if jet(self.preset) {
            let step = if self.preset == FirePreset::Dragon {
                0.281
            } else {
                0.179
            };
            if self.options.repeat {
                feed = std::array::from_fn(|i| jet_supply(self.preset, t - i as f64 * step));
            }
            valve = energy * feed[0];
            power =
                energy * (0.413 * feed[0] + 0.327 * feed[1] + 0.183 * feed[2] + 0.077 * feed[3]);
        }
        let since = t - self.off_at;
        let relit = t - self.on_at;
        let mut local_pressure = 1.;
        let age = self.chase_age(t).min(1.);
        if self.chase() && !self.ports.is_empty() {
            local_pressure = 0.;
            for i in 0..self.ports.len() {
                let reach = self.reach(i, age);
                local_pressure += reach;
                let local = age - self.delay[i];
                let puff = if self.preset == FirePreset::Gas {
                    0.27 * smooth(0., 0.07, local) * (1. - smooth(0.067, 0.18, local))
                } else {
                    0.
                };
                self.port_gain[i] = self.ports[i].gain * (reach + puff * (1. - self.residual[i]));
            }
            local_pressure /= self.ports.len() as f64;
        }
        let wind = self
            .controls
            .wind
            .map(|v| (v * wind_scale(self.preset)).clamp(-1.1, 1.1));
        let flow = if wood || wick {
            gust(
                t,
                if wick { 0.121 } else { 0.328 },
                self.seed as f64 * 0.017,
            )
        } else {
            1.
        };
        let draft = wind.map(|w| w * flow);
        self.history.begin(t, wind);
        let aloft = if wood || wick {
            let flight = if wick { 0.173 } else { 0.528 } / profile.speed;
            let drift = gust(t, flight, self.seed as f64 * 0.017);
            self.history.over(flight).map(|w| w * drift)
        } else {
            draft
        };
        let mut radiance = if wood {
            0.9 + 0.15 * (t * profile.speed * 4.19 + self.seed as f64 * 0.031).sin()
                + 0.07 * (t * 8.9).cos()
        } else {
            1.
        };
        let mut center = [0.; 3];
        let mut liner_heat = 0.;
        if wick {
            let style = match self.preset {
                FirePreset::Match => 1.36,
                FirePreset::Lighter => 0.77,
                FirePreset::Lamp => 0.21,
                _ => 0.35,
            };
            let clock = t * profile.speed + self.seed as f64 * 0.013;
            let breath = 0.57 * (5.41 * clock + 0.83 * (2.07 * clock).sin()).sin()
                + 0.32 * (11.57 * clock + 0.47).sin()
                + 0.126 * (21.3 * clock).cos();
            let intake = breath * (0.291 + 0.523 * style);
            let flare = if self.from == 1. || !self.state.lit {
                0.
            } else {
                (1. - self.from) * smooth(0.032, 0.16, relit) * (1. - smooth(0.22, 0.91, relit))
            };
            radiance = 1.
                + intake * 0.142
                + flare
                    * if self.preset == FirePreset::Match {
                        1.17
                    } else {
                        0.16
                    };
        }
        radiance *= local_pressure;
        if kind == FireKind::Magic {
            let clock = t * profile.speed;
            radiance = 0.99 + 0.157 * (clock * 4.673 + 0.783 * (1.389 * clock).sin()).sin();
        }
        if jet(self.preset) {
            let clock = t * profile.speed + self.seed as f64 * 0.016;
            radiance = 0.979
                + 0.087 * (7.31 * clock + 0.53 * (4.316 * clock).sin()).sin()
                + 0.062 * (12.74 * clock).cos();
        }
        if rocket(self.preset) {
            let clock = t * profile.speed + self.seed as f64 * 0.016;
            let swell = (clock * 6.38 + 0.71 * (1.412 * clock).sin()).sin() * 0.459
                + (clock * 15.353 + 0.938 * (2.46 * clock).sin()).sin() * 0.317
                + (22.116 * clock).cos() * 0.224;
            let buildup = buildup(self.preset);
            let surge = if self.state.lit {
                (1. - self.from)
                    * smooth(0.08, buildup, relit)
                    * (1. - smooth(buildup, 1.53 * buildup, relit))
            } else {
                0.
            };
            let electric = self.preset == FirePreset::Hall;
            radiance = 1.
                + swell
                    * if self.preset == FirePreset::Methalox {
                        0.073
                    } else if electric {
                        0.029
                    } else {
                        0.057
                    }
                + surge * if electric { 0.09 } else { 0.26 };
            if !self.state.lit {
                liner_heat =
                    self.cut_power * smooth(0., 0.36, since) * (1. - smooth(0.36, 2.04, since));
            }
        }
        if self.preset == FirePreset::Embers {
            let surge = t * (1.12 + 0.773 * draft[0].hypot(draft[1]));
            let wake = 0.617 * surge - 0.977 * surge.sin();
            radiance = 0.92 + 0.157 * surge.sin() + 0.118 * wake.sin();
            center = [
                0.128 * (surge - 1.42).sin() + 0.074 * wake.sin(),
                0.049 + 0.023 * radiance,
                0.137 * wake.cos() + 0.058 * surge.cos(),
            ];
        }
        let port = self
            .ports
            .iter()
            .max_by(|a, b| (a.height * a.gain).total_cmp(&(b.height * b.gain)));
        let mut light = 0.;
        let mut light_position = [0.; 3];
        let mut light_distance = 0.;
        if let Some(p) = port {
            let phase = t * profile.speed + self.seed as f64 * 0.001;
            let wobble = (phase * 7.).sin() * 0.078
                + (phase * 13.4).sin() * 0.052
                + (phase * 23.1).sin() * 0.041;
            let pulse = if kind == FireKind::Arc {
                0.48 + 0.52 * (t * 37.).sin().abs()
            } else if wood
                || wick
                || rocket(self.preset)
                || jet(self.preset)
                || kind == FireKind::Magic
                || self.preset == FirePreset::Embers
            {
                radiance
            } else {
                local_pressure * (1. + wobble * if kind == FireKind::Gas { 0.1 } else { 1. })
            };
            let near: f64 = if electrode {
                0.091
            } else if wick {
                0.062
            } else if kind == FireKind::Arc {
                0.021
            } else if kind == FireKind::Gas {
                0.035
            } else {
                0.008
            };
            light = profile.light * near.max(p.height * p.height) * p.gain * power * pulse;
            light_position = [
                p.position[0] + p.tilt[0] * p.height * 0.27,
                p.position[1]
                    + p.height
                        * if matches!(
                            self.preset,
                            FirePreset::Campfire
                                | FirePreset::Barrel
                                | FirePreset::Stove
                                | FirePreset::Brazier
                        ) {
                            0.405
                        } else {
                            0.28
                        },
                p.position[2] + p.tilt[1] * p.height * 0.27,
            ];
            light_distance = p.height * if wick { 20. } else { 5.8 };
        }
        if self.ports.len() > 1 && self.preset == FirePreset::Gas {
            light_position = [0., 0.028, 0.];
            light_distance = 0.29;
        }
        if self.ports.len() > 1 && self.preset == FirePreset::Wall {
            light_position = [0., 0.67, 0.];
        }
        let s = &mut self.state;
        s.time = t;
        s.power = power;
        s.valve = valve;
        s.supply = (jet(self.preset) && self.options.repeat).then_some(energy);
        s.feed = feed;
        s.wind = wind;
        s.draft = draft;
        s.aloft = aloft;
        s.palette = self.controls.palette;
        s.radiance = radiance;
        s.ash = self.controls.sparks;
        s.soot = self.controls.smoke;
        s.debug = self.controls.debug;
        s.burst_at = burst_at;
        s.cut_age = (!s.lit).then_some(since.max(0.));
        s.ignition_age = (s.lit && relit.is_finite()).then_some(relit);
        s.front_age = age;
        s.liner_heat = liner_heat;
        s.center = center;
        s.light = light;
        s.light_position = light_position;
        s.light_distance = light_distance;
        s.pressure = self.controls.pressure;
        s.base = if s.lit {
            -1.
        } else {
            smooth(0., decay(self.preset), since) * if wood { 0.67 } else { 0.47 } - 0.13
        };
        s.tip = if s.lit && relit < buildup(self.preset) {
            0.058 + 1.12 * (self.from + (1. - self.from) * smooth(0., buildup(self.preset), relit))
        } else {
            2.
        };
        Ok(s)
    }
}

const VENTS: [[f64; 5]; 9] = [
    [-0.094, 0.044, 0.106, 0.88, 0.22],
    [0.109, -0.032, 0.094, 0.99, 1.52],
    [0.009, -0.126, 0.113, 0.75, 0.32],
    [-0.028, 0.156, 0.081, 0.68, 0.01],
    [-0.245, -0.077, 0.072, 0.52, 1.43],
    [0.239, 0.093, 0.084, 0.57, 1.28],
    [0.068, 0.211, 0.064, 0.43, 0.14],
    [-0.166, 0.173, 0.054, 0.45, 0.29],
    [0.197, -0.178, 0.063, 0.49, 0.24],
];
#[derive(Clone, Copy, Debug)]
struct Vent {
    x: f64,
    z: f64,
    r: f64,
    h: f64,
    angle: f64,
    phase: f64,
    sense: f64,
}
/// CPU generated volume with interleaved fuel and enthalpy bytes. Its local
/// axes correspond to x, rising y, z, with three delayed layers for multiple
/// ports. Regeneration at an arbitrary time is independent of earlier frames.
#[derive(Clone, Debug)]
pub struct FuelField {
    pub dimensions: [usize; 3],
    pub layers: usize,
    pub bytes: Vec<u8>,
    pub center: [f64; 3],
    pub radiance: f64,
    pub margin: f64,
    roots: [Vent; 9],
    noise: Vec<f32>,
    values: Vec<f32>,
    preset: FirePreset,
    previous: Option<f64>,
}
impl FuelField {
    pub fn new(seed: u32, preset: FirePreset, quality: Quality, capacity: usize) -> Self {
        let layers = if capacity <= 1 { 1 } else { 3 };
        let count = quality.info().slices;
        let n = if count < 20 {
            21
        } else if count < 45 {
            if layers > 1 {
                26
            } else {
                30
            }
        } else if layers > 1 {
            34
        } else {
            40
        };
        let ny = (n as f64 * 1.41).round() as usize;
        let intake = match preset {
            FirePreset::Brazier => 431,
            FirePreset::Barrel => 78,
            FirePreset::Sconce => 689,
            FirePreset::Forge => 1131,
            FirePreset::Wall => 72,
            _ => 0,
        };
        let mut rng = Random::new(seed.wrapping_add(113 + intake));
        let noise = (0..1024).map(|_| (rng.next() * 2. - 1.) as f32).collect();
        let mut rng = Random::new(seed.wrapping_add(8417 + intake));
        let torch = matches!(preset, FirePreset::Torch | FirePreset::Sconce);
        let forced = matches!(preset, FirePreset::Forge | FirePreset::Stove);
        let style = if torch {
            0.49
        } else if forced {
            0.849
        } else if preset == FirePreset::Barrel {
            0.83
        } else {
            1.
        };
        let roots = std::array::from_fn(|i| {
            let [x, z, r, h, angle] = VENTS[i];
            Vent {
                x: x * style * 1.24,
                z: z * style * 1.31,
                r: r * if torch { 0.78 } else { 0.965 },
                h: h * if forced { 0.87 } else { 1. },
                angle,
                phase: rng.next() * 879.6,
                sense: if i % 2 == 1 { 1. } else { -1. },
            }
        });
        Self {
            dimensions: [n, ny, n * layers],
            layers,
            bytes: vec![0; n * ny * n * 2 * layers],
            center: [0.; 3],
            radiance: 0.,
            margin: 0.5 / n as f64,
            roots,
            noise,
            values: vec![0.; n * ny * n * 2],
            preset,
            previous: None,
        }
    }
    fn advect(&mut self, time: f64, offset: usize) -> f64 {
        self.values.fill(0.);
        let n = self.dimensions[0];
        let ny = self.dimensions[1];
        let torch = matches!(self.preset, FirePreset::Torch | FirePreset::Sconce);
        let forced = matches!(self.preset, FirePreset::Forge | FirePreset::Stove);
        let stream = |x: f64| {
            let i = x.floor() as i64;
            let u = x - x.floor();
            mix(
                f64::from(self.noise[(i & 1023) as usize]),
                f64::from(self.noise[((i + 1) & 1023) as usize]),
                u * u * (3. - 2. * u),
            )
        };
        let stride = 2 * n;
        let plane = stride * ny;
        let mut weight = 0.;
        let mut mean = [0.; 3];
        for j in 0..ny {
            let y = (j as f64 + 0.5) / ny as f64;
            let age = ((0.5329 + 5. * y).sqrt() - 0.73) * 0.4;
            let draw = (-(if torch { 1.69 } else { 1.034 }) * age).exp();
            let born = time - age;
            let plume = 0.69 * stream(2.07 * born + 5.14) + 0.31 * stream(4.17 * born + 47.2);
            let tx = stream(2.43 * born + 471.);
            let tz = stream(2.81 * born + 97.);
            let wave = born * 14.19 + plume * 2.56 + stream(1.33 * born) * 3.11;
            let surge = wave.sin();
            let gather = draw * (1. + 0.21 * age * surge);
            let base = j * stride;
            for root in self.roots {
                let progress = age / (0.194 + 0.434 * root.h);
                if progress >= 1.38 {
                    continue;
                }
                let f = born * 4.48 + root.phase;
                let feed = (0.861
                    + 0.536 * stream(f)
                    + 0.273 * stream(f * 2.131)
                    + 0.196 * plume
                    + 0.079 * surge)
                    .clamp(0.123, 1.42);
                let shear = stream(f * 1.36 + 131.);
                let fuel = (0.767 + 0.273 * feed + 0.134 * stream(f * 0.633 + 24.))
                    * (0.997 + 0.058 * plume);
                let p = progress / fuel;
                if p >= 1. {
                    continue;
                }
                let turn = 0.32 * root.phase + age * (8.1 + 2.6 * shear) * root.sense;
                let curl = (0.25 + 1.17 * age) * (0.048 + 0.044 * surge);
                let wander = (0.012 + 0.316 * age) * if torch { 0.86 } else { 1. };
                let px = root.x * gather
                    + wander * (0.69 * stream(f * 1.23 + 371.) + 0.97 * tx)
                    + curl * turn.cos();
                let pz = root.z * gather
                    + wander * (0.72 * stream(f * 1.14 + 96.) + 0.84 * tz)
                    + curl * turn.sin();
                let a = root.angle
                    + root.sense
                        * (0.57 * shear + age * 3.79 + 0.31 * (wave + 0.13 * root.phase).sin());
                let (sn, cs) = a.sin_cos();
                let stretch = 1. - 0.723 * smooth(0.4, 1., p);
                let breadth =
                    (0.72 + 0.33 * feed) * (1.007 + 0.103 * smooth(0., 0.11, age) + 0.137 * surge);
                let rx = 0.018 + 1.402 * root.r * breadth * stretch;
                let rz = 0.018 + root.r * (0.624 + 0.138 * stream(f + 337.)) * breadth * stretch;
                let fold = 0.847 * shear + 0.169 * surge;
                let mass = feed
                    * (1. - 0.287 * p)
                    * (1. - smooth(0.62, 1., p))
                    * (1. - smooth(0.91, 1., y));
                let heat = (0.66 + 0.26 * feed - 0.197 * p + 0.217 * stream(f * 1.183 + 137.))
                    .clamp(0., 1.);
                let w = mass * heat * rx * rz * (0.6 + age);
                weight += w;
                mean[0] += px * w;
                mean[1] += y * w;
                mean[2] += pz * w;
                let u = (px + 0.5) * n as f64 - 0.5;
                let v = (pz + 0.5) * n as f64 - 0.5;
                let bx = (cs.abs() * rx + sn.abs() * rz * 1.32) * n as f64;
                let bz = (sn.abs() * rx + cs.abs() * rz * 1.32) * n as f64;
                let left = (u - bx).ceil().max(0.) as isize;
                let right = (u + bx).floor().min(n as f64 - 1.) as isize;
                let lo = (v - bz).ceil().max(0.) as isize;
                let hi = (v + bz).floor().min(n as f64 - 1.) as isize;
                let aa = cs / (n as f64 * rx);
                let bb = sn / (n as f64 * rx);
                let cc = -sn / (n as f64 * rz);
                let dd = cs / (n as f64 * rz);
                for k in lo..=hi {
                    let dz = k as f64 - v;
                    for j in left..=right {
                        let dx = j as f64 - u;
                        let s = dx * aa + dz * bb;
                        let t = dx * cc + dz * dd + fold * (s * s - 0.234);
                        let d = 1. - s * s - t * t;
                        if d <= 0. {
                            continue;
                        }
                        let dm = d * d * mass;
                        let i = base + k as usize * plane + j as usize * 2;
                        self.values[i] = (f64::from(self.values[i]) + dm) as f32;
                        self.values[i + 1] = (f64::from(self.values[i + 1]) + dm * heat) as f32;
                    }
                }
            }
        }
        for j in (0..self.values.len()).step_by(2) {
            let mass = f64::from(self.values[j]);
            if mass == 0. {
                self.bytes[offset + j] = 0;
                self.bytes[offset + j + 1] = 0;
            } else {
                self.bytes[offset + j] =
                    (255. * mass / (0.681 + mass * 0.83)).round().min(255.) as u8;
                self.bytes[offset + j + 1] =
                    (255. * f64::from(self.values[j + 1]) / (0.024 + mass)).min(255.) as u8;
            }
        }
        let inv = 1. / (weight * self.layers as f64).max(0.00001);
        for (x, v) in self.center.iter_mut().zip(mean) {
            *x += v * inv;
        }
        (0.442
            + weight / ny as f64
                * if torch {
                    47.
                } else if forced {
                    36.
                } else {
                    31.
                })
        .clamp(0.576, 1.39)
    }
    pub fn update(&mut self, time: f64) -> f64 {
        if !time.is_finite() {
            return self.radiance;
        }
        if self.previous == Some(time) {
            return self.radiance;
        }
        self.previous = Some(time);
        self.center = [0.; 3];
        self.radiance = 0.;
        for i in 0..self.layers {
            self.radiance += self.advect(
                time - 0.274 * i as f64 - 0.103 * (i * i) as f64,
                self.values.len() * i,
            );
        }
        self.radiance /= self.layers as f64;
        self.radiance
    }
    /// Trilinear sampling is available to a CPU ray marcher or test host.
    pub fn sample(&self, position: [f64; 3], layer: usize) -> [f64; 2] {
        let n = self.dimensions[0];
        let ny = self.dimensions[1];
        let layer = layer.min(self.layers - 1);
        let u = [
            (position[0] + 0.5) * n as f64 - 0.5,
            position[1] * ny as f64 - 0.5,
            (position[2] + 0.5) * n as f64 - 0.5,
        ];
        let floor = u.map(|x| x.floor());
        let frac = std::array::from_fn::<_, 3, _>(|i| u[i] - floor[i]);
        let mut out = [0.; 2];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let id = [
                        floor[0] as isize + dx,
                        floor[1] as isize + dy,
                        floor[2] as isize + dz,
                    ];
                    if id[0] < 0
                        || id[1] < 0
                        || id[2] < 0
                        || id[0] >= n as isize
                        || id[1] >= ny as isize
                        || id[2] >= n as isize
                    {
                        continue;
                    }
                    let w = if dx == 0 { 1. - frac[0] } else { frac[0] }
                        * if dy == 0 { 1. - frac[1] } else { frac[1] }
                        * if dz == 0 { 1. - frac[2] } else { frac[2] };
                    let j = ((id[2] as usize + layer * n) * ny * n
                        + id[1] as usize * n
                        + id[0] as usize)
                        * 2;
                    for (c, v) in out.iter_mut().enumerate() {
                        *v += f64::from(self.bytes[j + c]) / 255. * w;
                    }
                }
            }
        }
        out
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleKind {
    Spark,
    Smoke,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FireParticle {
    pub kind: ParticleKind,
    pub position: [f64; 3],
    pub tail: [f64; 3],
    pub size: f64,
    pub opacity: f64,
    pub color: [f64; 3],
}
impl FireSource {
    /// Seeded fixed-pool particle evaluation at absolute clock time. Paths are
    /// reconstructed from the emission time, retaining wind history.
    pub fn particles(&self) -> Vec<FireParticle> {
        let mut out = Vec::new();
        if self.ports.is_empty() {
            return out;
        }
        let profile = self.preset.info();
        let quality = self.options.quality.info();
        let sparks = (f64::from(profile.sparks) * quality.particles).ceil() as usize;
        let smoke = (profile.smoke * quality.particles * 65.).ceil() as usize;
        let mut rng = Random::new(self.seed.wrapping_add(817));
        let t = self.state.time;
        for i in 0..sparks + smoke {
            let a = std::array::from_fn::<_, 8, _>(|_| rng.next());
            let p = self.ports[i % self.ports.len()];
            let angle = a[0] * TAU;
            if i < sparks {
                let ballistic = matches!(profile.kind, FireKind::Spark | FireKind::Arc);
                let life = if ballistic {
                    0.42 + a[2] * 0.55
                } else {
                    0.86 + a[2] * 1.55
                };
                let mut age = (t * profile.speed / life + a[1]).fract();
                if profile.kind == FireKind::Spark {
                    let Some(start) = self.state.burst_at else {
                        continue;
                    };
                    age = (t - start) / life;
                    if !(0. ..1.).contains(&age) {
                        continue;
                    }
                }
                let feed = self.state.supply.map_or(self.state.power, |s| {
                    s * jet_supply(self.preset, t - age * life / profile.speed)
                });
                if a[3] > self.state.ash * feed * p.gain {
                    continue;
                }
                let alpha = smooth(0., 0.06, age) * (1. - smooth(0.5, 1., age)) * feed;
                let (pos, tail) = if ballistic {
                    let u = age * life / profile.speed;
                    let speed = (0.45 + a[4] * 1.6)
                        * if profile.kind == FireKind::Spark {
                            1.9
                        } else {
                            3.3
                        };
                    let fly = |s: f64| {
                        [
                            angle.cos() * speed * s,
                            (0.37 + a[6] * 1.65) * speed * s - 6.6 * s * s,
                            angle.sin() * speed * s,
                        ]
                    };
                    (fly(u), fly((u - 0.02).max(0.)))
                } else {
                    let wind = self.history.over(age * life / profile.speed);
                    let orbit = angle
                        + age
                            * if profile.kind == FireKind::Magic {
                                9.
                            } else {
                                2.4
                            };
                    let radius = (0.07 + a[4] * 0.29) * (0.7 + age * 0.64);
                    let y = 0.065 + age * (0.73 + a[5] * 1.5);
                    let pos = [
                        (wind[0] + p.tilt[0]) * y + orbit.cos() * radius,
                        y,
                        (wind[1] + p.tilt[1]) * y + orbit.sin() * radius,
                    ];
                    (
                        pos,
                        [
                            pos[0] + orbit.sin() * radius * 0.041,
                            pos[1] - 0.027,
                            pos[2] - orbit.cos() * radius * 0.041,
                        ],
                    )
                };
                if pos[1] < 0. {
                    continue;
                }
                let transform = |v: [f64; 3]| {
                    [
                        p.position[0] + v[0] * p.width,
                        p.position[1] + v[1] * p.height,
                        p.position[2] + v[2] * p.depth,
                    ]
                };
                out.push(FireParticle {
                    kind: ParticleKind::Spark,
                    position: transform(pos),
                    tail: transform(tail),
                    size: p.height * (0.0022 + 0.0054 * a[4] * a[4]) * (1. - 0.48 * age),
                    opacity: alpha,
                    color: self.state.palette.info().core,
                });
            } else {
                let puff = t * profile.speed / (2.4 + 2.7 * a[2]) + a[1];
                let age = puff.fract();
                let travel = age * (2.4 + 2.7 * a[2]) / profile.speed;
                let wind = self.history.over(travel);
                let carry = self.cut_power
                    * (1.
                        - smooth(
                            travel,
                            travel + 0.4,
                            self.state.cut_age.unwrap_or(f64::INFINITY),
                        ))
                    * (1. - smooth(0.92, 2.1, self.state.cut_age.unwrap_or(f64::INFINITY)));
                let amount = self.state.soot * p.gain * self.state.power.max(carry);
                let rise = age
                    * p.height
                    * if matches!(self.preset, FirePreset::Forest | FirePreset::City) {
                        4.7
                    } else {
                        2.6
                    };
                let orbit = angle + puff.floor() * 2.39996 + age * 3.1;
                let radius = 0.19 * (p.width + rise);
                let pos = [
                    p.position[0] + orbit.cos() * radius + wind[0] * rise * 1.35,
                    p.position[1] + 0.32 * p.height + rise,
                    p.position[2] + orbit.sin() * radius + wind[1] * rise * 1.35,
                ];
                let size = (0.25 + age * 0.56) * p.height * (0.74 + a[4] * 0.68);
                let alpha = smooth(0., 0.18, age) * (1. - smooth(0.32, 1., age)) * amount * 0.64
                    / quality.particles;
                if alpha > 1e-5 {
                    out.push(FireParticle {
                        kind: ParticleKind::Smoke,
                        position: pos,
                        tail: pos,
                        size,
                        opacity: alpha,
                        color: [0.14, 0.13, 0.145],
                    });
                }
            }
        }
        out
    }
}

/// Typed equivalent of the source host adapter's weather blackboard.
#[derive(Clone, Copy, Debug)]
pub enum WindDirection {
    Angle(f64),
    Vector([f64; 2]),
}
#[derive(Clone, Copy, Debug, Default)]
pub struct FireWeatherSignals {
    pub wind_speed: Option<f64>,
    pub wind_direction: Option<WindDirection>,
    pub rain: Option<f64>,
    pub wetness: Option<f64>,
    pub snow: Option<f64>,
    pub water_level: Option<f64>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FireWeather {
    pub wind: Option<[f64; 2]>,
    pub rain: Option<f64>,
    pub wetness: Option<f64>,
    pub snow: Option<f64>,
    pub water_level: Option<f64>,
}
pub fn read_fire_weather(signals: FireWeatherSignals, include_water_level: bool) -> FireWeather {
    let speed = signals.wind_speed.filter(|v| v.is_finite());
    let magnitude = speed.unwrap_or(1.).max(0.);
    let direction = match signals.wind_direction {
        Some(WindDirection::Angle(a)) if a.is_finite() => Some([a.cos(), a.sin()]),
        Some(WindDirection::Vector(v)) if v.iter().all(|a| a.is_finite()) => Some(v),
        _ => None,
    };
    let wind = if let Some(v) = direction {
        if magnitude > 0. {
            let length = v[0].hypot(v[1]);
            Some(if length > 1e-8 {
                v.map(|x| x * magnitude / length)
            } else {
                [magnitude, 0.]
            })
        } else {
            None
        }
    } else {
        speed.filter(|s| *s > 0.).map(|s| [s, 0.])
    };
    let unit = |v: Option<f64>| v.filter(|x| x.is_finite()).map(|x| x.clamp(0., 1.));
    FireWeather {
        wind,
        rain: unit(signals.rain),
        wetness: unit(signals.wetness),
        snow: unit(signals.snow),
        water_level: if include_water_level {
            signals.water_level.filter(|v| v.is_finite())
        } else {
            None
        },
    }
}
pub fn fire_signal_keys(id: &str, prefix: &str) -> Option<[String; 2]> {
    (!id.is_empty() && !prefix.is_empty()).then(|| {
        [
            format!("{prefix}.{id}.heat"),
            format!("{prefix}.{id}.smoke"),
        ]
    })
}
impl FireSource {
    pub fn update_volumetric(
        &mut self,
        seconds: f64,
        field: &mut FuelField,
    ) -> Result<&FireState, &'static str> {
        self.update(seconds)?;
        if self.preset.info().kind == FireKind::Wood {
            let radiance = field.update(seconds * self.preset.info().speed);
            self.state.light *= radiance / self.state.radiance.max(1e-6);
            self.state.radiance = radiance;
            self.state.center = field.center;
        }
        Ok(&self.state)
    }
    pub fn apply_weather(&mut self, weather: FireWeather) -> Result<(), &'static str> {
        let mut controls = self.controls;
        if let Some(wind) = weather.wind {
            controls.wind = wind;
        }
        self.set(controls)
    }
    pub fn signals(&self) -> [f64; 2] {
        [
            self.state.power.clamp(0., 1.),
            (self.state.soot * self.state.power).clamp(0., 1.),
        ]
    }
}

/// Shared periodic band-limited turbulence atlas from the upstream
/// three-octave flow texture. RGBA channels are independent vector noise.
pub const FLOW_TEXTURE_SIZE: usize = 64;
pub fn flow_texture() -> Vec<u8> {
    let size = FLOW_TEXTURE_SIZE;
    let mut data = vec![0; size * size * size * 4];
    let mut rng = Random::new(0xca7e);
    let mut samples = vec![0_f32; size * size * size];
    for channel in 0..4 {
        samples.fill(0.);
        for (octave, amp) in [0.61, 0.27, 0.12].into_iter().enumerate() {
            let n = 8_usize << octave;
            let mask = n - 1;
            let grid = (0..n * n * n)
                .map(|_| rng.next() as f32)
                .collect::<Vec<_>>();
            // Trilinear interpolation is separable. Expand each lattice
            // row in X once, then interpolate those rows into two rolling
            // XY planes. Keep f64 through the Z mix, rounding to f32 only
            // at the original octave boundary.
            let stride = size / n;
            let axis: [_; FLOW_TEXTURE_SIZE] = std::array::from_fn(|i| {
                let a = i / stride;
                let t = smooth(0., 1., (i % stride) as f64 / stride as f64);
                (a, (a + 1) & mask, t)
            });
            let mut rows = vec![[0.; FLOW_TEXTURE_SIZE]; n];
            let mut expand = |z: usize, plane: &mut [f64]| {
                let source = &grid[z * n * n..][..n * n];
                for (row, values) in rows.iter_mut().zip(source.chunks_exact(n)) {
                    for (out, &(a, b, t)) in row.iter_mut().zip(&axis) {
                        *out = mix(f64::from(values[a]), f64::from(values[b]), t);
                    }
                }
                for (row, &(a, b, t)) in plane.chunks_exact_mut(size).zip(&axis) {
                    let (lo, hi) = (&rows[a], &rows[b]);
                    for x in 0..size {
                        row[x] = mix(lo[x], hi[x], t);
                    }
                }
            };
            let mut low = vec![0.; size * size];
            let mut high = vec![0.; size * size];
            expand(0, &mut low);
            for (z, block) in samples.chunks_exact_mut(stride * size * size).enumerate() {
                expand((z + 1) & mask, &mut high);
                for (plane, &(_, _, w)) in block.chunks_exact_mut(size * size).zip(&axis) {
                    for ((v, &a), &b) in plane.iter_mut().zip(&low).zip(&high) {
                        *v = (f64::from(*v) + amp * mix(a, b, w)) as f32;
                    }
                }
                std::mem::swap(&mut low, &mut high);
            }
        }
        for (i, &v) in samples.iter().enumerate() {
            data[4 * i + channel] = (f64::from(v) * 255.).round() as u8;
        }
    }
    data
}
