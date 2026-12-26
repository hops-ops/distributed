//! FireyJS spread.js finite visual propagation, including opt-in short-range
//! radiation, bounded embers, smoke advection and fixed-clock damage cues.
use super::{hash01, smooth, FirePort, FirePreset, Random};
use std::f64::consts::TAU;
const STEP: f64 = 1. / 60.;
#[derive(Clone, Copy, Debug)]
pub struct FrontConfig {
    pub columns: usize,
    pub rows: usize,
    pub cell_size: f64,
    pub seed: u32,
    pub wind: [f64; 2],
    pub radiation: f64,
    pub ember_capacity: usize,
    pub ember_rate: f64,
    pub ember_range: f64,
    pub ember_lifetime: f64,
    pub damage_cues: bool,
}
impl Default for FrontConfig {
    fn default() -> Self {
        Self {
            columns: 32,
            rows: 24,
            cell_size: 1.,
            seed: 1,
            wind: [0.; 2],
            radiation: 0.,
            ember_capacity: 0,
            ember_rate: 1.,
            ember_range: 4.,
            ember_lifetime: 0.8,
            damage_cues: false,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct FuelCell {
    pub fuel: f32,
    pub fuel_rate: f32,
    pub moisture: f32,
    pub elevation: f64,
    pub char_threshold: f32,
}
impl Default for FuelCell {
    fn default() -> Self {
        Self {
            fuel: 0.82,
            fuel_rate: 1.,
            moisture: 0.,
            elevation: 0.,
            char_threshold: 1.,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrontStats {
    pub time: f64,
    pub fixed_steps: u64,
    pub active: usize,
    pub burning: usize,
    pub fuel_consumed: f64,
    pub embers: usize,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrontWeather {
    pub wind: Option<[f64; 2]>,
    pub rain: f64,
    pub radiation: Option<f64>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ember {
    pub from: [usize; 2],
    pub to: [usize; 2],
    pub progress: f32,
    pub life: f32,
    pub size: f32,
    pub heat: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrontSample {
    pub index: Option<usize>,
    pub heat: f32,
    pub fuel: f32,
    pub fuel_rate: f32,
    pub moisture: f32,
    pub char: f32,
    pub smoke: f32,
    pub elevation: f64,
}
#[derive(Clone, Debug)]
pub struct FireFront {
    pub config: FrontConfig,
    pub heat: Vec<f32>,
    pub fuel: Vec<f32>,
    pub fuel_rate: Vec<f32>,
    pub moisture: Vec<f32>,
    pub char: Vec<f32>,
    pub smoke: Vec<f32>,
    pub elevation: Vec<f64>,
    pub charred_at: Option<Vec<f32>>,
    pub embers: Vec<Ember>,
    pub stats: FrontStats,
    initial: Vec<FuelCell>,
    variation: Vec<f32>,
    work_heat: Vec<f32>,
    work_smoke: Vec<f32>,
    wind: [f64; 2],
    rain: f64,
    radiation: f64,
    carry: f64,
}
fn unit(x: f64) -> bool {
    (0. ..=1.).contains(&x)
}
impl FireFront {
    pub fn new(config: FrontConfig) -> Result<Self, &'static str> {
        Self::with_cells(config, |_, _, _| FuelCell::default())
    }
    pub fn with_cells(
        config: FrontConfig,
        mut sample: impl FnMut(f64, f64, usize) -> FuelCell,
    ) -> Result<Self, &'static str> {
        let n = config
            .columns
            .checked_mul(config.rows)
            .ok_or("grid too large")?;
        if n == 0
            || n > 1_000_000
            || config.cell_size <= 0.
            || !config.cell_size.is_finite()
            || config.wind.iter().any(|v| !v.is_finite())
            || !unit(config.radiation)
            || config.ember_capacity > 256
            || !(0. ..=120.).contains(&config.ember_rate)
            || !(1. ..=12.).contains(&config.ember_range)
            || !(0.05..=10.).contains(&config.ember_lifetime)
        {
            return Err("invalid fire front configuration");
        }
        let mut initial = Vec::with_capacity(n);
        for row in 0..config.rows {
            for col in 0..config.columns {
                let center = [
                    (col as f64 + 0.5 - config.columns as f64 * 0.5) * config.cell_size,
                    (row as f64 + 0.5 - config.rows as f64 * 0.5) * config.cell_size,
                ];
                let c = sample(center[0], center[1], row * config.columns + col);
                if !unit(f64::from(c.fuel))
                    || !unit(f64::from(c.moisture))
                    || !unit(f64::from(c.char_threshold))
                    || !(0. ..=2.).contains(&c.fuel_rate)
                    || !c.elevation.is_finite()
                {
                    return Err("invalid cell data");
                }
                initial.push(c);
            }
        }
        Ok(Self {
            config,
            heat: vec![0.; n],
            fuel: initial.iter().map(|c| c.fuel).collect(),
            fuel_rate: initial.iter().map(|c| c.fuel_rate).collect(),
            moisture: initial.iter().map(|c| c.moisture).collect(),
            char: vec![0.; n],
            smoke: vec![0.; n],
            elevation: initial.iter().map(|c| c.elevation).collect(),
            charred_at: config.damage_cues.then(|| vec![-1.; n]),
            embers: Vec::with_capacity(config.ember_capacity),
            stats: FrontStats::default(),
            variation: (0..n)
                .map(|i| {
                    (0.92 + 0.16 * hash01(config.seed ^ ((i + 1) as u32).wrapping_mul(0x9e3779b1)))
                        as f32
                })
                .collect(),
            initial,
            work_heat: vec![0.; n],
            work_smoke: vec![0.; n],
            wind: config.wind,
            rain: 0.,
            radiation: config.radiation,
            carry: 0.,
        })
    }
    pub fn reset(&mut self) {
        for (i, c) in self.initial.iter().enumerate() {
            self.fuel[i] = c.fuel;
            self.fuel_rate[i] = c.fuel_rate;
            self.moisture[i] = c.moisture;
            self.elevation[i] = c.elevation;
        }
        self.heat.fill(0.);
        self.char.fill(0.);
        self.smoke.fill(0.);
        self.work_heat.fill(0.);
        self.work_smoke.fill(0.);
        if let Some(ts) = self.charred_at.as_mut() {
            ts.fill(-1.);
        }
        self.embers.clear();
        self.stats = FrontStats::default();
        self.wind = self.config.wind;
        self.rain = 0.;
        self.radiation = self.config.radiation;
        self.carry = 0.;
    }
    pub fn center(&self, index: usize) -> [f64; 2] {
        let col = index % self.config.columns;
        let row = index / self.config.columns;
        [
            (col as f64 + 0.5 - self.config.columns as f64 * 0.5) * self.config.cell_size,
            (row as f64 + 0.5 - self.config.rows as f64 * 0.5) * self.config.cell_size,
        ]
    }
    pub fn cell_at(&self, x: f64, z: f64) -> Option<usize> {
        let c = (x / self.config.cell_size + self.config.columns as f64 * 0.5).floor();
        let r = (z / self.config.cell_size + self.config.rows as f64 * 0.5).floor();
        (c >= 0. && r >= 0. && c < self.config.columns as f64 && r < self.config.rows as f64)
            .then(|| r as usize * self.config.columns + c as usize)
    }
    pub fn sample(&self, x: f64, z: f64) -> FrontSample {
        self.cell_at(x, z)
            .map_or(FrontSample::default(), |i| FrontSample {
                index: Some(i),
                heat: self.heat[i],
                fuel: self.fuel[i],
                fuel_rate: self.fuel_rate[i],
                moisture: self.moisture[i],
                char: self.char[i],
                smoke: self.smoke[i],
                elevation: self.elevation[i],
            })
    }
    fn paint(
        &mut self,
        x: f64,
        z: f64,
        radius: f64,
        strength: f64,
        quench: bool,
    ) -> Result<usize, &'static str> {
        if !x.is_finite() || !z.is_finite() || !radius.is_finite() || radius < 0. || !unit(strength)
        {
            return Err("invalid fire front paint operation");
        }
        if strength == 0. {
            return Ok(0);
        }
        let mut touched = 0;
        if radius == 0. {
            if let Some(i) = self.cell_at(x, z) {
                if quench || (self.fuel[i] > 0. && self.fuel_rate[i] > 0.) {
                    self.heat[i] = if quench {
                        self.heat[i] * (1. - strength) as f32
                    } else {
                        self.heat[i].max(strength as f32)
                    };
                    touched = 1;
                }
            }
            return Ok(touched);
        }
        for i in 0..self.heat.len() {
            let p = self.center(i);
            let d = (p[0] - x).powi(2) + (p[1] - z).powi(2);
            if d > radius * radius || (!quench && (self.fuel[i] <= 0. || self.fuel_rate[i] <= 0.)) {
                continue;
            }
            let weight = 1. - 0.45 * d / (radius * radius);
            self.heat[i] = if quench {
                (f64::from(self.heat[i]) * (1. - strength * weight)) as f32
            } else {
                self.heat[i].max((strength * weight) as f32)
            };
            touched += 1;
        }
        Ok(touched)
    }
    pub fn ignite(
        &mut self,
        x: f64,
        z: f64,
        radius: f64,
        strength: f64,
    ) -> Result<usize, &'static str> {
        self.paint(x, z, radius, strength, false)
    }
    pub fn quench(
        &mut self,
        x: f64,
        z: f64,
        radius: f64,
        strength: f64,
    ) -> Result<usize, &'static str> {
        self.paint(x, z, radius, strength, true)
    }
    fn advance_embers(&mut self) {
        let mut i = 0;
        while i < self.embers.len() {
            let e = &mut self.embers[i];
            let p = f64::from(e.progress) + STEP / f64::from(e.life);
            if p < 1. {
                e.progress = p as f32;
                i += 1;
                continue;
            }
            let target = e.to[1] * self.config.columns + e.to[0];
            if self.fuel[target] > 1e-6 && self.fuel_rate[target] > 0. {
                self.heat[target] = self.heat[target].max(e.heat);
            }
            self.embers.swap_remove(i);
        }
    }
    /// Reuse the finite spread model's seeded ballistic source and optical
    /// flight. A layered fuel bed evaluates the landing against local stock.
    pub(crate) fn loft(&mut self, source: usize, consumed: f64, wind: [f32; 2]) {
        self.wind = wind.map(f64::from);
        self.emit_ember(source, consumed);
    }

    fn emit_ember(&mut self, source: usize, consumed: f64) {
        let c = self.config;
        if self.embers.len() >= c.ember_capacity || c.ember_rate == 0. {
            return;
        }
        let key = c.seed
            ^ ((self.stats.fixed_steps + 1) as u32).wrapping_mul(0x9e3779b1)
            ^ ((source + 1) as u32).wrapping_mul(0x85ebca6b);
        let intensity = (consumed * 220.).min(1.25) * f64::from(self.fuel_rate[source]);
        if hash01(key) >= 1. - (-c.ember_rate * STEP * intensity).exp() {
            return;
        }
        let h = |i: u32| hash01(key.wrapping_add(i));
        let max = c.ember_range.floor().max(1.);
        let min = (max * 0.5).ceil().max(1.);
        let distance = min + (h(7) * (max - min + 1.)).floor();
        let wind = self.wind[0].hypot(self.wind[1]);
        let angle = h(11) * TAU;
        let d = if wind > 1e-6 {
            [self.wind[0] / wind, self.wind[1] / wind]
        } else {
            [angle.cos(), angle.sin()]
        };
        let side = (h(19) - 0.5) * distance * 0.8;
        let mut dc = (d[0] * distance - d[1] * side + 0.5).floor() as isize;
        let mut dr = (d[1] * distance + d[0] * side + 0.5).floor() as isize;
        if dc == 0 && dr == 0 {
            if d[0].abs() >= d[1].abs() {
                dc = if d[0] < 0. { -1 } else { 1 };
            } else {
                dr = if d[1] < 0. { -1 } else { 1 };
            }
        }
        let from = [source % c.columns, source / c.columns];
        let x = from[0] as isize + dc;
        let z = from[1] as isize + dr;
        if x < 0 || z < 0 || x >= c.columns as isize || z >= c.rows as isize {
            return;
        }
        let to = [x as usize, z as usize];
        let target = to[1] * c.columns + to[0];
        if self.fuel[target] <= 1e-6 || self.fuel_rate[target] <= 0. {
            return;
        }
        self.embers.push(Ember {
            from,
            to,
            progress: 0.,
            life: (c.ember_lifetime * (0.76 + 0.48 * h(23))) as f32,
            size: (c.cell_size * (0.045 + 0.075 * h(31))) as f32,
            heat: (0.68 + 0.28 * h(37)) as f32,
        });
    }
    fn index(&self, x: isize, z: isize) -> Option<usize> {
        (x >= 0 && z >= 0 && x < self.config.columns as isize && z < self.config.rows as isize)
            .then(|| z as usize * self.config.columns + x as usize)
    }
    fn smoke_at(&self, x: f64, z: f64) -> f64 {
        let x0 = x.floor();
        let z0 = z.floor();
        let u = x - x0;
        let v = z - z0;
        let mut s = 0.;
        for (dx, w) in [(0, 1. - u), (1, u)] {
            for (dz, v) in [(0, 1. - v), (1, v)] {
                if let Some(i) = self.index(x0 as isize + dx, z0 as isize + dz) {
                    s += f64::from(self.smoke[i]) * w * v;
                }
            }
        }
        s
    }
    fn fixed_step(&mut self, cell_rain: Option<&[f32]>) -> bool {
        self.advance_embers();
        let c = self.config;
        let length = self.wind[0].hypot(self.wind[1]);
        let wind_strength = (length / 6.).min(1.);
        let dir = if length > 1e-8 {
            [self.wind[0] / length, self.wind[1] / length]
        } else {
            [0.; 2]
        };
        let shift = self.wind.map(|w| w * 0.22 * STEP / c.cell_size);
        let mut active = 0;
        let mut burning = 0;
        let mut changed = false;
        for row in 0..c.rows {
            for col in 0..c.columns {
                let i = row * c.columns + col;
                let rain = cell_rain.map_or(self.rain, |r| f64::from(r[i]));
                let old = f64::from(self.heat[i]);
                let wet = f64::from(self.moisture[i]);
                let has = self.fuel[i] > 1e-6 && self.fuel_rate[i] > 0.;
                let mut consumed = 0.;
                let next = if has {
                    let mut exposure = 0_f64;
                    for dz in -1_isize..=1 {
                        for dx in -1_isize..=1 {
                            if dx == 0 && dz == 0 {
                                continue;
                            }
                            let Some(neighbor) = self.index(col as isize + dx, row as isize + dz)
                            else {
                                continue;
                            };
                            let heat = f64::from(self.heat[neighbor]);
                            if heat <= 0. {
                                continue;
                            }
                            let diagonal = if dx != 0 && dz != 0 {
                                std::f64::consts::FRAC_1_SQRT_2
                            } else {
                                1.
                            };
                            let length = 1. / diagonal;
                            let align = (-dx as f64 * dir[0] - dz as f64 * dir[1]) / length;
                            let wind = 1. + 0.82 * wind_strength * align;
                            let slope = (self.elevation[i] - self.elevation[neighbor])
                                / (c.cell_size * length);
                            let terrain = (1. + 0.12 * slope).clamp(0.72, 1.38);
                            exposure = exposure.max(heat * diagonal * wind * terrain);
                        }
                    }
                    let mut radiant = 0_f64;
                    if self.radiation > 0. {
                        for dz in -2_isize..=2 {
                            for dx in -2_isize..=2 {
                                let d = dx * dx + dz * dz;
                                if !(4..=8).contains(&d) {
                                    continue;
                                }
                                if let Some(n) = self.index(col as isize + dx, row as isize + dz) {
                                    radiant = radiant.max(f64::from(self.heat[n]) / d as f64);
                                }
                            }
                        }
                    }
                    let dry = (1. - wet * 0.88).clamp(0.12, 1.);
                    let cooling = 0.3 + wet * 0.58 + rain * 1.1;
                    let response = f64::from(self.fuel_rate[i]).sqrt();
                    let incoming = exposure * 1.05 + radiant * self.radiation * 0.9;
                    let warmed = old * (-cooling * STEP).exp() + incoming * dry * response * STEP;
                    let threshold = 0.18 + wet * 0.48;
                    if warmed > threshold {
                        let rate = 0.28
                            * dry
                            * f64::from(self.variation[i])
                            * f64::from(self.fuel_rate[i]);
                        consumed =
                            f64::from(self.fuel[i]).min((warmed - threshold + 0.14) * rate * STEP);
                    }
                    (warmed + consumed * 1.35).clamp(0., 1.)
                } else {
                    old * (-(0.3 + rain * 1.1) * STEP).exp()
                };
                let moisture = (wet + rain * 0.2 * STEP - old * 0.24 * STEP - consumed * 0.45)
                    .clamp(0., 1.) as f32;
                let smoke = (self.smoke_at(col as f64 - shift[0], row as f64 - shift[1])
                    * (-0.62 * STEP).exp()
                    + consumed * 1.05)
                    .clamp(0., 1.) as f32;
                self.fuel[i] = (f64::from(self.fuel[i]) - consumed).max(0.) as f32;
                self.char[i] = (f64::from(self.char[i]) + consumed).clamp(0., 1.) as f32;
                if let Some(times) = self.charred_at.as_mut() {
                    if consumed > 0.
                        && times[i] < 0.
                        && self.char[i] >= self.initial[i].char_threshold
                    {
                        times[i] = ((self.stats.fixed_steps + 1) as f64 * STEP) as f32;
                    }
                }
                self.work_heat[i] = next as f32;
                self.work_smoke[i] = smoke;
                changed |= self.heat[i] != self.work_heat[i]
                    || self.smoke[i] != smoke
                    || self.moisture[i] != moisture
                    || consumed > 0.;
                self.moisture[i] = moisture;
                active += usize::from(next > 0.035);
                burning += usize::from(consumed > 0.);
                self.stats.fuel_consumed += consumed;
                if consumed > 0. {
                    self.emit_ember(i, consumed);
                }
            }
        }
        self.heat.copy_from_slice(&self.work_heat);
        self.smoke.copy_from_slice(&self.work_smoke);
        self.stats.active = active;
        self.stats.burning = burning;
        self.stats.embers = self.embers.len();
        self.stats.fixed_steps += 1;
        changed || !self.embers.is_empty()
    }
    pub fn step(
        &mut self,
        seconds: f64,
        weather: FrontWeather,
    ) -> Result<FrontStats, &'static str> {
        self.step_weather(seconds, weather, None)
    }

    /// Rain at each fuel cell, in row-major order. Wind remains shared by the grid.
    pub fn step_spatial(
        &mut self,
        seconds: f64,
        weather: FrontWeather,
        rain: &[f32],
    ) -> Result<FrontStats, &'static str> {
        if rain.len() != self.heat.len() || rain.iter().any(|&r| !unit(f64::from(r))) {
            return Err("invalid fire front rain field");
        }
        self.step_weather(seconds, weather, Some(rain))
    }

    fn step_weather(
        &mut self,
        seconds: f64,
        weather: FrontWeather,
        rain: Option<&[f32]>,
    ) -> Result<FrontStats, &'static str> {
        if !(0. ..=120.).contains(&seconds)
            || !unit(weather.rain)
            || weather.radiation.is_some_and(|r| !unit(r))
            || weather
                .wind
                .is_some_and(|w| w.iter().any(|v| !v.is_finite()))
        {
            return Err("invalid fire front timestep or weather");
        }
        if let Some(w) = weather.wind {
            self.wind = w;
        }
        if let Some(r) = weather.radiation {
            self.radiation = r;
        }
        self.rain = weather.rain;
        self.stats.time += seconds;
        self.carry += seconds;
        let n = ((self.carry + 1e-12) / STEP).floor() as u64;
        self.carry = (self.carry - n as f64 * STEP).max(0.);
        for i in 0..n {
            if !self.fixed_step(rain) {
                self.stats.fixed_steps += n - i - 1;
                break;
            }
        }
        Ok(self.stats)
    }
}

/// Bounded set of visible fire ports selected from the active front. Each
/// zone owns its strongest current source so sparse hotspots cover the area.
#[derive(Clone, Debug)]
pub struct FireArea {
    pub front: FireFront,
    pub preset: FirePreset,
    pub max_ports: usize,
    pub ports: Vec<FirePort>,
    pub time: f64,
    pub rate: f64,
    pub intensity: f64,
    pub glow: f64,
    pub progress: f64,
    phases: Vec<f64>,
    offsets: Vec<[f64; 4]>,
}
impl FireArea {
    pub fn new(
        front: FireFront,
        preset: FirePreset,
        max_ports: usize,
    ) -> Result<Self, &'static str> {
        if !matches!(
            preset,
            FirePreset::Forest | FirePreset::City | FirePreset::Wall | FirePreset::Campfire
        ) || max_ports == 0
            || max_ports > 4096
        {
            return Err("invalid fire area");
        }
        let mut rng = Random::new(front.config.seed.wrapping_add(397));
        let phases = (0..front.heat.len()).map(|_| rng.next() * 37.).collect();
        let offsets = (0..front.heat.len())
            .map(|_| std::array::from_fn(|_| rng.next() - 0.5))
            .collect();
        Ok(Self {
            front,
            preset,
            max_ports,
            ports: vec![],
            time: 0.,
            rate: 1.,
            intensity: 1.,
            glow: 0.,
            progress: 0.,
            phases,
            offsets,
        })
    }
    pub fn update(
        &mut self,
        time: f64,
        weather: FrontWeather,
    ) -> Result<&[FirePort], &'static str> {
        if !time.is_finite() || time < 0. {
            return Err("invalid fire area time");
        }
        if time < self.time {
            self.front.reset();
            self.time = 0.;
        }
        let mut dt = (time - self.time) * self.rate;
        while dt > 0. {
            let step = dt.min(120.);
            self.front.step(step, weather)?;
            dt -= step;
        }
        self.time = time;
        let c = self.front.config;
        let capacity = self.max_ports.min(self.front.heat.len());
        let zx = c.columns.min(capacity).min(
            (capacity as f64 * c.columns as f64 / c.rows as f64)
                .sqrt()
                .floor()
                .max(1.) as usize,
        );
        let zz = c.rows.min(capacity / zx);
        let mut candidates = vec![(0_usize, 0_f64); zx * zz];
        for i in 0..self.front.heat.len() {
            let score =
                f64::from(self.front.heat[i]) * smooth(0.001, 0.17, f64::from(self.front.fuel[i]));
            let zone = (i / c.columns) * zz / c.rows * zx + (i % c.columns) * zx / c.columns;
            if score > candidates[zone].1 {
                candidates[zone] = (i, score);
            }
        }
        self.ports.clear();
        let mut hot = 0.;
        for (i, score) in candidates {
            if score < 0.035 {
                continue;
            }
            let [x, z] = self.front.center(i);
            let phase = self.phases[i];
            let offset = self.offsets[i];
            let f = smooth(0.1, 0.91, score);
            let wave = ((x + 0.48 * z) * 0.53 / c.cell_size - time * 1.44).sin()
                + 0.79 * (z * 0.91 / c.cell_size + 0.61 * time).cos();
            let breath = 0.81 + 0.148 * wave + 0.147 * (phase + time * 1.64).sin();
            let fresh = 0.489 + 0.511 * smooth(0.07, 0.492, f64::from(self.front.fuel[i]));
            let profile = self.preset.info();
            self.ports.push(FirePort {
                position: [
                    x + offset[0] * c.cell_size * 0.63,
                    self.front.elevation[i],
                    z + offset[1] * c.cell_size * 0.63,
                ],
                tilt: [0.; 2],
                width: profile.width * c.cell_size * 0.81 * (0.38 + 0.62 * f),
                height: profile.height * c.cell_size * 0.57 * f * breath.max(0.25) * fresh,
                depth: profile.width * c.cell_size * 0.78,
                gain: self.intensity * score,
                phase,
            });
            hot += score;
        }
        self.glow = hot / capacity.max(1) as f64;
        self.progress =
            (self.front.stats.fuel_consumed / (c.columns * c.rows) as f64).clamp(0., 1.);
        Ok(&self.ports)
    }
}
