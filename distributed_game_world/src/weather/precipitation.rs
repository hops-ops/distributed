//! Seeded rain and snow particles, roof occlusion and surface contacts.
//! Port of AllWeatherJS `src/precipitation-core.js` (MIT).
use crate::variation;
use glam::{dvec2, dvec3, DVec2, DVec3, Vec3Swizzles};
use std::{
    f64::consts::{PI, TAU},
    fmt,
};

fn clamp(x: f64, max: f64) -> f64 {
    x.clamp(0., max)
}
fn wrap(x: f64, width: f64) -> f64 {
    x - (x / width).floor() * width
}
fn random(key: u32) -> f64 {
    f64::from(variation(key)) / 4294967296.
}
fn key_at(key: u32, offset: u32) -> f64 {
    random(key.wrapping_add(offset))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Low,
    #[default]
    Medium,
    High,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub rain: usize,
    pub snow: usize,
    pub impacts: usize,
    pub radius: f64,
    pub ground_radius: f64,
}
impl Quality {
    pub fn budget(self) -> Budget {
        match self {
            Self::Low => Budget {
                rain: 640,
                snow: 440,
                impacts: 80,
                radius: 13.,
                ground_radius: 6.,
            },
            Self::Medium => Budget {
                rain: 1480,
                snow: 1100,
                impacts: 160,
                radius: 17.,
                ground_radius: 8.,
            },
            Self::High => Budget {
                rain: 2700,
                snow: 2100,
                impacts: 280,
                radius: 21.,
                ground_radius: 10.,
            },
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub radius: f64,
    pub above: f64,
    pub below: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrecipitationConfig {
    pub quality: Quality,
    pub seed: u32,
    pub volume: Option<Volume>,
    pub rain_density: f64,
    pub snow_density: f64,
    pub drop_diameters: Option<[f64; 2]>,
}
impl Default for PrecipitationConfig {
    fn default() -> Self {
        Self {
            quality: Quality::Medium,
            seed: 1,
            volume: None,
            rain_density: 1.,
            snow_density: 1.,
            drop_diameters: None,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Season {
    #[default]
    Summer,
    Spring,
    Autumn,
    Winter,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WeatherInput {
    pub time: Option<f64>,
    pub wind: DVec2,
    pub wind_strength: f64,
    pub rain: f64,
    pub snow: f64,
    pub wetness: Option<f64>,
    pub season: Season,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RainSegment {
    pub start: DVec3,
    pub end: DVec3,
    pub radius: f64,
    pub frame_end: f64,
}

/// Query host geometry. The defaults describe an open, flat world at y=0.
/// Enable `has_roof` for roof sweeps and `has_receiver` for clipped airborne
/// segments. A receiver can intercept a drop even when its own pool is full.
pub trait PrecipitationHost {
    fn ground(&mut self, _position: DVec2) -> Option<f64> {
        None
    }
    /// Local fraction of the supplied peak rainfall. An advected shower
    /// may leave parts of the active volume dry without moving its slots.
    fn rain_fraction(&self, _position: DVec2) -> f64 {
        1.
    }
    /// Local fraction of peak snowfall; the default preserves the uniform
    /// snowfall fixtures used by the original weather port.
    fn snow_fraction(&self, _position: DVec2) -> f64 {
        1.
    }
    fn has_roof(&self) -> bool {
        false
    }
    fn roof(&mut self, _position: DVec2) -> Option<f64> {
        None
    }
    fn has_receiver(&self) -> bool {
        false
    }
    fn receive(&mut self, _segment: RainSegment) -> bool {
        false
    }
}
impl PrecipitationHost for () {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrecipitationError {
    InvalidConfig,
    InvalidControls,
    InvalidHeight,
}
impl fmt::Display for PrecipitationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {Self::InvalidConfig=>"expected positive finite volume, density (0,6] and optional 0.2–6 mm drop diameters",Self::InvalidControls=>"expected a finite eye and precipitation controls",Self::InvalidHeight=>"ground or roof sampler returned a nonfinite height"})
    }
}
impl std::error::Error for PrecipitationError {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Particle {
    pub position: DVec3,
    pub velocity: DVec2,
    pub alpha: f64,
    pub angle: f64,
    pub size: f64,
    pub speed: f64,
    pub diameter: f64,
    pub hidden: bool,
    key: u32,
    cycle: i64,
    phase: f64,
    drag: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impact {
    pub position: DVec3,
    pub age: f64,
    pub life: f64,
    pub size: f64,
    pub snow: bool,
    pub drift: DVec2,
    pub slope: DVec2,
    pub wetness: f64,
    pub angle: f64,
    pub margin: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub quality: Quality,
    pub budget: Budget,
    pub rain: usize,
    pub snow: usize,
    pub impacts: usize,
    pub intercepted: usize,
    pub received: usize,
    pub ground_samples: usize,
    pub roof_samples: usize,
}
struct Layer {
    slots: Vec<Particle>,
    count: usize,
    snow: bool,
    mean_speed: f64,
}
impl Layer {
    fn new(count: usize, seed: u32, snow: bool, diameters: Option<[f64; 2]>) -> Self {
        let mut total = 0.;
        let slots = (0..count)
            .map(|i| {
                let key = seed ^ (i as u32).wrapping_add(1).wrapping_mul(0x9e37_79b1);
                let mass = random(key);
                let size = diameters.map_or_else(
                    || {
                        if snow {
                            0.018 + 0.044 * mass
                        } else {
                            0.004 + 0.007 * mass
                        }
                    },
                    |[a, b]| a + (b - a) * mass,
                );
                let speed = if diameters.is_some() {
                    9.65 - 10.3 * (-600. * size).exp()
                } else if snow {
                    0.68 + 0.97 * mass
                } else {
                    10.8 + 8.2 * mass
                };
                total += speed;
                Particle {
                    key,
                    cycle: 0,
                    hidden: false,
                    position: DVec3::ZERO,
                    velocity: DVec2::ZERO,
                    alpha: 0.,
                    angle: 0.,
                    phase: TAU * key_at(key, 1),
                    size,
                    speed,
                    diameter: if diameters.is_some() || snow {
                        size
                    } else {
                        0.3 * size
                    },
                    drag: if snow {
                        0.77 + 0.22 * key_at(key, 2)
                    } else {
                        0.49 + 0.26 * (1. - mass)
                    },
                }
            })
            .collect();
        Self {
            slots,
            count: 0,
            snow,
            mean_speed: total / count as f64,
        }
    }
}

/// Camera-relative air volume with persistent world-space contacts.
pub struct PrecipitationField {
    config: PrecipitationConfig,
    volume: Volume,
    budget: Budget,
    rain: Layer,
    snow: Layer,
    impacts: Vec<Impact>,
    stats: Stats,
    time: Option<f64>,
    last_eye: DVec3,
}
impl PrecipitationField {
    pub fn new(config: PrecipitationConfig) -> Result<Self, PrecipitationError> {
        if !(0.0..=6.).contains(&config.rain_density)
            || config.rain_density == 0.
            || !(0.0..=6.).contains(&config.snow_density)
            || config.snow_density == 0.
            || config.drop_diameters.is_some_and(|[a, b]| {
                !a.is_finite() || !b.is_finite() || a < 0.0002 || b > 0.006 || a > b
            })
        {
            return Err(PrecipitationError::InvalidConfig);
        }
        let base = config.quality.budget();
        let budget = Budget {
            rain: (base.rain as f64 * config.rain_density).ceil() as usize,
            snow: (base.snow as f64 * config.snow_density).ceil() as usize,
            ..base
        };
        let volume = config.volume.unwrap_or(Volume {
            radius: base.radius,
            above: 10.,
            below: 6.,
        });
        if volume.radius <= 0.
            || volume.above <= 0.
            || volume.below <= 0.
            || !(4. * volume.radius * volume.radius + volume.above + volume.below).is_finite()
        {
            return Err(PrecipitationError::InvalidConfig);
        }
        Ok(Self {
            config,
            volume,
            budget,
            rain: Layer::new(budget.rain, config.seed, false, config.drop_diameters),
            snow: Layer::new(budget.snow, config.seed ^ 0x51ad_895d, true, None),
            impacts: Vec::with_capacity(budget.impacts),
            stats: Stats {
                quality: config.quality,
                budget,
                rain: 0,
                snow: 0,
                impacts: 0,
                intercepted: 0,
                received: 0,
                ground_samples: 0,
                roof_samples: 0,
            },
            time: None,
            last_eye: DVec3::ZERO,
        })
    }
    pub fn rain(&self) -> &[Particle] {
        &self.rain.slots[..self.rain.count]
    }
    pub fn snow(&self) -> &[Particle] {
        &self.snow.slots[..self.snow.count]
    }
    pub fn impacts(&self) -> &[Impact] {
        &self.impacts
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn volume(&self) -> Volume {
        self.volume
    }

    pub fn update(
        &mut self,
        eye: DVec3,
        weather: WeatherInput,
        dt: Option<f64>,
        host: &mut impl PrecipitationHost,
    ) -> Result<Stats, PrecipitationError> {
        if !eye.is_finite()
            || !weather.wind.is_finite()
            || [weather.wind_strength, weather.rain, weather.snow]
                .iter()
                .any(|v| !v.is_finite())
            || weather.wetness.is_some_and(|v| !v.is_finite())
            || weather.time.is_some_and(|v| !v.is_finite())
            || dt.is_some_and(|v| !v.is_finite())
        {
            return Err(PrecipitationError::InvalidControls);
        }
        let now = weather
            .time
            .unwrap_or(self.time.unwrap_or(0.) + dt.unwrap_or(0.));
        let elapsed = dt.unwrap_or(self.time.map_or(0., |t| now - t));
        let v = self.volume;
        let height = v.above + v.below;
        let reset = self.time.is_none_or(|t| {
            elapsed < 0. || elapsed > 0.25 || now < t || (now - t - elapsed).abs() > 0.5
        }) || (eye.xz() - self.last_eye.xz()).length_squared() > v.radius * v.radius
            || (eye.y - self.last_eye.y).abs() > height / 2.;
        let wetness = clamp(weather.wetness.unwrap_or(weather.rain), 1.);
        let rain = clamp(weather.rain, 1.);
        let snow = clamp(weather.snow, 1.);
        let reach2 = v.radius.min(self.budget.ground_radius).powi(2);
        let winter = weather.season == Season::Winter;
        let rain_speed = if self.config.drop_diameters.is_some() {
            self.rain.mean_speed
        } else {
            14.9
        };
        let contact_density = PI * reach2 / (4. * v.radius * v.radius * height);
        let load = contact_density
            * (rain * self.budget.rain as f64 * rain_speed * 0.385
                + snow * self.budget.snow as f64 * 1.165 * if winter { 0.35 } else { 0.23 });
        let admission = if self.config.volume.is_some() && load > 0. {
            (0.84 * self.budget.impacts as f64 / load).min(1.)
        } else {
            1.
        };
        self.time = Some(now);
        self.last_eye = eye;
        self.stats.ground_samples = 0;
        self.stats.roof_samples = 0;
        self.stats.intercepted = 0;
        self.stats.received = 0;
        let mut context = Step {
            host,
            stats: &mut self.stats,
            impacts: &mut self.impacts,
            eye,
            time: now,
            wind: weather.wind,
            wind_strength: clamp(weather.wind_strength, 2.),
            wetness,
            winter,
            volume: v,
            custom_volume: self.config.volume.is_some(),
            reach2,
            admission,
        };
        if reset {
            context.impacts.clear();
        } else {
            context.age_contacts(elapsed)?;
        }
        let rain_visible = context.advance(&mut self.rain, rain, elapsed, reset)?;
        let snow_visible = context.advance(&mut self.snow, snow, elapsed, reset)?;
        context.stats.rain = rain_visible;
        context.stats.snow = snow_visible;
        context.stats.impacts = context.impacts.len();
        Ok(self.stats)
    }
}

struct Step<'a, H: PrecipitationHost> {
    host: &'a mut H,
    stats: &'a mut Stats,
    impacts: &'a mut Vec<Impact>,
    eye: DVec3,
    time: f64,
    wind: DVec2,
    wind_strength: f64,
    wetness: f64,
    winter: bool,
    volume: Volume,
    custom_volume: bool,
    reach2: f64,
    admission: f64,
}
impl<H: PrecipitationHost> Step<'_, H> {
    fn ground(&mut self, p: DVec2) -> Result<f64, PrecipitationError> {
        let Some(y) = self.host.ground(p) else {
            return Ok(0.);
        };
        self.stats.ground_samples += 1;
        if !y.is_finite() {
            Err(PrecipitationError::InvalidHeight)
        } else {
            Ok(y)
        }
    }
    fn roof(&mut self, p: DVec2) -> Result<f64, PrecipitationError> {
        if !self.host.has_roof() {
            return Ok(f64::NEG_INFINITY);
        }
        self.stats.roof_samples += 1;
        let Some(y) = self.host.roof(p) else {
            return Ok(f64::NEG_INFINITY);
        };
        if !y.is_finite() {
            Err(PrecipitationError::InvalidHeight)
        } else {
            Ok(y)
        }
    }
    fn sheltered(&mut self, p: DVec2, y: f64, r: f64) -> Result<bool, PrecipitationError> {
        if !self.host.has_roof() {
            return Ok(false);
        }
        for delta in [
            DVec2::ZERO,
            dvec2(-r, -r),
            dvec2(r, -r),
            dvec2(-r, r),
            dvec2(r, r),
        ] {
            if self.roof(p + delta)? > y {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn land(
        &mut self,
        p: &Particle,
        snow: bool,
        y: f64,
        elapsed: f64,
    ) -> Result<(), PrecipitationError> {
        if self.impacts.len() >= self.stats.budget.impacts {
            return Ok(());
        }
        if self.admission < 1.
            && random(
                p.key
                    .wrapping_add((p.cycle as u32).wrapping_mul(0x6ac6_90c5))
                    .wrapping_add(10),
            ) >= self.admission
        {
            return Ok(());
        }
        let key = p.key ^ (p.cycle as u32);
        let life = if snow {
            if self.winter {
                0.35
            } else {
                0.23
            }
        } else {
            0.29 + 0.19 * key_at(key, 7)
        };
        let age = ((y - p.position.y) / p.speed).max(0.);
        if age >= life || age > elapsed + 0.04 {
            return Ok(());
        }
        let xz = p.position.xz() - p.velocity * age;
        if xz.distance_squared(self.eye.xz()) > self.reach2 {
            return Ok(());
        }
        let floor = self.ground(xz)?;
        let size = 0.65 + 0.55 * key_at(key, 9);
        let step = 0.105f64.max(
            size * if snow {
                0.086
            } else {
                0.1035 + 0.13 * self.wetness
            },
        );
        if (floor - y).abs() > 0.16 || self.sheltered(xz, floor, step)? {
            return Ok(());
        }
        let l = self.ground(xz - DVec2::X * step)?;
        let r = self.ground(xz + DVec2::X * step)?;
        let a = self.ground(xz - DVec2::Y * step)?;
        let b = self.ground(xz + DVec2::Y * step)?;
        if (r - l).abs().max((b - a).abs()) > 1.7 * step
            || (l + r - 2. * floor).abs().max((a + b - 2. * floor).abs()) > 0.038
        {
            return Ok(());
        }
        self.impacts.push(Impact {
            position: dvec3(xz.x, floor, xz.y),
            age,
            life,
            size,
            snow,
            drift: DVec2::ZERO,
            slope: dvec2(r - l, b - a) / (2. * step),
            wetness: self.wetness,
            angle: key_at(key, 8) * TAU,
            margin: step,
        });
        Ok(())
    }
    fn age_contacts(&mut self, dt: f64) -> Result<(), PrecipitationError> {
        let mut active = 0;
        for i in 0..self.impacts.len() {
            let mut hit = self.impacts[i];
            hit.age += dt;
            let xz = hit.position.xz();
            if hit.age >= hit.life || xz.distance_squared(self.eye.xz()) > self.reach2 {
                continue;
            }
            let drift = if hit.snow {
                0.095
            } else if hit.age < 0.146 {
                0.035
            } else {
                0.
            };
            hit.drift += self.wind * drift * dt;
            let reach = hit.margin + hit.drift.abs().max_element();
            if self.sheltered(xz, hit.position.y, reach)?
                || (self.ground(xz)? - hit.position.y).abs() > 0.03
            {
                continue;
            }
            self.impacts[active] = hit;
            active += 1;
        }
        self.impacts.truncate(active);
        Ok(())
    }
    fn receive(
        &mut self,
        p: &Particle,
        dt: f64,
        floor: f64,
        top: f64,
        bottom: f64,
    ) -> Result<bool, PrecipitationError> {
        let start = p.position + dvec3(-p.velocity.x * dt, p.speed * dt, -p.velocity.y * dt);
        let stop = top.max(bottom);
        if start.y <= stop {
            return Ok(false);
        }
        let mut end = if p.position.y >= stop {
            1.
        } else {
            (start.y - stop) / (p.speed * dt)
        };
        if p.position.y <= floor {
            let gap = start.y - self.ground(start.xz())?;
            if gap <= 0. {
                return Ok(false);
            }
            end = end.min(gap / (gap + floor - p.position.y));
        }
        let segment = RainSegment {
            start,
            end: start + dvec3(p.velocity.x, -p.speed, p.velocity.y) * dt * end,
            radius: 0.5 * p.diameter,
            frame_end: end,
        };
        if !self.host.receive(segment) {
            return Ok(false);
        }
        self.stats.received += 1;
        self.stats.intercepted += 1;
        Ok(true)
    }
    fn crosses_roof(
        &mut self,
        p: &Particle,
        edge: f64,
        dt: f64,
        bottom: f64,
    ) -> Result<bool, PrecipitationError> {
        let samples = (p.velocity.abs().max_element() * dt / 0.25).ceil().min(8.) as usize;
        for j in 1..samples {
            let back = dt * j as f64 / samples as f64;
            if p.position.y + p.speed * back >= bottom
                && edge + p.speed * back <= self.roof(p.position.xz() - p.velocity * back)?
            {
                self.stats.intercepted += 1;
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn finish_fall(
        &mut self,
        p: &Particle,
        snow: bool,
        dt: f64,
        full: bool,
        bottom: f64,
        sweep: bool,
    ) -> Result<(), PrecipitationError> {
        if p.position.y + p.speed * dt < bottom {
            return Ok(());
        }
        if sweep
            && self.crosses_roof(
                p,
                p.position.y - if snow { 0.5 * p.size } else { 0. },
                dt,
                bottom,
            )?
        {
            return Ok(());
        }
        let top = self.roof(p.position.xz())?;
        let floor = self.ground(p.position.xz())?;
        if self.host.has_receiver() && !snow && full && self.receive(p, dt, floor, top, bottom)? {
            return Ok(());
        }
        if top >= bottom && top > floor {
            self.stats.intercepted += 1;
        } else if full && floor >= bottom {
            self.land(p, snow, floor, dt)?;
        }
        Ok(())
    }
    fn advance(
        &mut self,
        layer: &mut Layer,
        amount: f64,
        dt: f64,
        reset: bool,
    ) -> Result<usize, PrecipitationError> {
        let snow = layer.snow;
        let target = amount * layer.slots.len() as f64;
        let old = if reset { 0 } else { layer.count };
        layer.count = if target < 0.5 {
            0
        } else {
            target.ceil() as usize
        };
        let Volume {
            radius,
            above,
            below,
        } = self.volume;
        let width = 2. * radius;
        let height = above + below;
        let bottom = self.eye.y - below;
        let radius2 = radius * radius;
        let bottom_fade = 1.25f64.min(below * 5. / 24.);
        let top_fade = 2f64.min(above / 5.);
        let near_scale = (radius / self.stats.budget.radius).min(1.).powi(2);
        let near = 0.065 * near_scale;
        let near_fade = 0.95 * near_scale;
        let phase_offset = self.time * if snow { 1.71 } else { 1.04 };
        let gust = self.wind_strength * 0.045;
        let max_flow = self.wind.abs().max_element() * (1. + gust);
        let sweep = self.host.has_roof()
            && (if snow {
                max_flow * 0.99 + 0.17
            } else {
                max_flow * 0.75
            }) * dt
                > 0.25;
        let mut visible = 0;
        for (i, p) in layer.slots[..layer.count].iter_mut().enumerate() {
            let fresh = i >= old;
            let full = (i + 1) as f64 <= target;
            p.alpha = 0.;
            let phase = p.phase + phase_offset;
            let drag = p.drag * (1. + gust * phase.sin());
            p.velocity = self.wind * drag;
            if snow {
                p.velocity += dvec2(0.17 * phase.cos(), 0.13 * (phase * 1.31).sin());
                p.angle = phase * 0.71;
            }
            if fresh {
                p.position.y =
                    bottom + wrap(height * key_at(p.key, 3) - self.time * p.speed, height);
                p.cycle = (self.time * p.speed / height).floor() as i64;
                p.hidden = false;
            } else {
                p.position += dvec3(p.velocity.x, -p.speed, p.velocity.y) * dt;
            }
            let mut wrapped = fresh || p.position.y < bottom || p.position.y >= bottom + height;
            if wrapped {
                if !fresh {
                    if (self.custom_volume || self.host.has_receiver())
                        && !p.hidden
                        && dt > 0.
                        && p.position.y < bottom
                    {
                        let fraction = if snow {
                            self.host.snow_fraction(p.position.xz())
                        } else {
                            self.host.rain_fraction(p.position.xz())
                        };
                        if fraction > key_at(p.key, 12) {
                            self.finish_fall(p, snow, dt, full, bottom, sweep)?;
                        }
                    }
                    p.position.y = bottom + wrap(p.position.y - bottom, height);
                    p.cycle = p.cycle.wrapping_add(1);
                    p.hidden = false;
                }
                let key = p.key ^ (p.cycle as u32).wrapping_mul(0x85eb_ca6b);
                p.position.x = self.eye.x + width * (key_at(key, 4) - 0.5);
                p.position.z = self.eye.z + width * (key_at(key, 5) - 0.5);
            }
            let mut delta = p.position.xz() - self.eye.xz();
            if delta.abs().max_element() > radius {
                delta = dvec2(
                    wrap(delta.x + radius, width) - radius,
                    wrap(delta.y + radius, width) - radius,
                );
                p.position.x = self.eye.x + delta.x;
                p.position.z = self.eye.z + delta.y;
                p.hidden = false;
                wrapped = true;
            }
            if p.hidden {
                continue;
            }
            let fraction = if snow {
                self.host.snow_fraction(p.position.xz())
            } else {
                self.host.rain_fraction(p.position.xz())
            }
            .clamp(0., 1.);
            let local_opacity = if fraction >= 1. {
                1.
            } else {
                ((fraction - key_at(p.key, 12)) * 8.).clamp(0., 1.)
            };
            if local_opacity <= 0. {
                continue;
            }
            let full = full && local_opacity > 0.5;
            let edge = p.position.y - if snow { 0.5 * p.size } else { 0. };
            if sweep && !wrapped && self.crosses_roof(p, edge, dt, bottom)? {
                p.hidden = true;
                continue;
            }
            let top = self.roof(p.position.xz())?;
            let y = self.ground(p.position.xz())?;
            if self.host.has_receiver()
                && !snow
                && !wrapped
                && full
                && dt > 0.
                && self.receive(p, dt, y, top, bottom)?
            {
                p.hidden = true;
                continue;
            }
            if p.position.y <= y || edge <= top {
                p.hidden = true;
                if top > y {
                    self.stats.intercepted += 1;
                } else if full {
                    self.land(p, snow, y, if fresh { 0.5 } else { dt })?;
                }
                continue;
            }
            let dy = p.position.y - self.eye.y;
            let horizontal2 = delta.length_squared();
            if horizontal2 >= radius2 {
                continue;
            }
            let fade = clamp((radius2 - horizontal2) / (0.47 * radius2), 1.)
                * clamp((p.position.y - bottom) / bottom_fade, 1.)
                * clamp((bottom + height - p.position.y) / top_fade, 1.)
                * clamp((horizontal2 + dy * dy - near) / near_fade, 1.);
            if fade == 0. {
                continue;
            }
            p.alpha = fade * (target - i as f64).min(1.) * local_opacity;
            visible += 1;
        }
        Ok(visible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mixed(time: Option<f64>) -> WeatherInput {
        WeatherInput {
            time,
            wind: dvec2(3., -2.),
            wind_strength: 0.7,
            rain: 0.84,
            snow: 0.65,
            wetness: Some(1.),
            season: Season::Summer,
        }
    }
    #[test]
    fn moving_camera_reproduces_the_upstream_seeded_fixture() {
        let config = PrecipitationConfig {
            seed: (-41i32) as u32,
            quality: Quality::Low,
            ..PrecipitationConfig::default()
        };
        let mut f = PrecipitationField::new(config).unwrap();
        let mut b = PrecipitationField::new(config).unwrap();
        for i in 0..80 {
            let here = dvec3(i as f64 / 12., 1.65, -(i as f64) / 9.);
            let weather = mixed(Some(i as f64 / 60.));
            f.update(here, weather, None, &mut ()).unwrap();
            b.update(here, weather, None, &mut ()).unwrap();
        }
        assert_eq!(f.rain(), b.rain());
        assert_eq!(f.snow(), b.snow());
        assert_eq!(f.impacts(), b.impacts());
        let stats = f.stats();
        assert_eq!((stats.rain, stats.snow, stats.impacts), (296, 163, 27));
        assert!(
            f.rain()[0].position.distance(dvec3(
                0.10877820140925029,
                4.999206400297893,
                -12.613568999013514
            )) < 1e-9
        );
        assert!(
            f.snow()[0].position.distance(dvec3(
                17.59049019362981,
                10.072971513409257,
                -15.496534908984566
            )) < 1e-9
        );
        assert!((f.impacts()[0].age - 0.4088184876336066).abs() < 1e-10);
        for (x, y, time) in [
            (-900., 2., 1.35),
            (-900., 17., 1.36),
            (-899., 17., 0.),
            (-899., 17., 64.),
        ] {
            let mut expected = PrecipitationField::new(config).unwrap();
            let here = dvec3(x, y, -6.);
            let weather = mixed(Some(time));
            f.update(here, weather, None, &mut ()).unwrap();
            expected.update(here, weather, None, &mut ()).unwrap();
            assert_eq!(f.rain(), expected.rain());
            assert_eq!(f.snow(), expected.snow());
            assert_eq!(f.impacts(), expected.impacts());
        }
    }
    #[test]
    fn moving_shower_admits_only_the_local_rain_slots_and_contacts() {
        struct Shower {
            edge: f64,
        }
        impl PrecipitationHost for Shower {
            fn rain_fraction(&self, p: DVec2) -> f64 {
                if p.x > self.edge {
                    1.
                } else {
                    0.
                }
            }
        }
        let mut field = PrecipitationField::new(PrecipitationConfig::default()).unwrap();
        let mut host = Shower { edge: 0. };
        let weather = WeatherInput {
            rain: 1.,
            ..WeatherInput::default()
        };
        for _ in 0..60 {
            field
                .update(dvec3(0., 1.65, 0.), weather, Some(1. / 60.), &mut host)
                .unwrap();
        }
        assert!(field.stats().rain > 0);
        assert!(field
            .rain()
            .iter()
            .filter(|p| p.alpha > 0.)
            .all(|p| p.position.x > 0.));
        assert!(field.impacts().iter().all(|hit| hit.position.x > 0.));
        host.edge = 100.;
        for _ in 0..90 {
            field
                .update(dvec3(0., 1.65, 0.), weather, Some(1. / 60.), &mut host)
                .unwrap();
        }
        assert_eq!(field.stats().rain, 0);
        assert!(field.impacts().is_empty());
    }
    #[test]
    fn neighboring_rain_and_snow_bands_have_distinct_contacts() {
        struct Mixed;
        impl PrecipitationHost for Mixed {
            fn rain_fraction(&self, p: DVec2) -> f64 {
                if p.x < -1. {
                    1.
                } else {
                    0.
                }
            }
            fn snow_fraction(&self, p: DVec2) -> f64 {
                if p.x > 1. {
                    1.
                } else {
                    0.
                }
            }
        }
        let mut field = PrecipitationField::new(PrecipitationConfig::default()).unwrap();
        for _ in 0..240 {
            field
                .update(
                    dvec3(0., 1.65, 0.),
                    WeatherInput {
                        rain: 0.8,
                        snow: 0.8,
                        season: Season::Winter,
                        ..Default::default()
                    },
                    Some(1. / 60.),
                    &mut Mixed,
                )
                .unwrap();
        }
        assert!(field.rain().iter().any(|p| p.alpha > 0.));
        assert!(field.snow().iter().any(|p| p.alpha > 0.));
        assert!(field
            .rain()
            .iter()
            .filter(|p| p.alpha > 0.)
            .all(|p| p.position.x < -1.));
        assert!(field
            .snow()
            .iter()
            .filter(|p| p.alpha > 0.)
            .all(|p| p.position.x > 1.));
        assert!(field.impacts().iter().all(|hit| if hit.snow {
            hit.position.x > 1.
        } else {
            hit.position.x < -1.
        }));
    }
    struct Sloped {
        edge: f64,
        samples: usize,
    }
    impl PrecipitationHost for Sloped {
        fn ground(&mut self, p: DVec2) -> Option<f64> {
            Some(0.025 * p.x - 0.04 * p.y)
        }
        fn has_roof(&self) -> bool {
            true
        }
        fn roof(&mut self, p: DVec2) -> Option<f64> {
            self.samples += 1;
            (p.x <= self.edge).then_some(3.8)
        }
    }
    #[test]
    fn sloped_ground_and_roof_footprints_remain_consistent() {
        let mut f = PrecipitationField::new(PrecipitationConfig::default()).unwrap();
        let mut host = Sloped {
            edge: -0.28,
            samples: 0,
        };
        for _ in 0..32 {
            host.edge += 0.041;
            host.samples = 0;
            let state = f
                .update(dvec3(0., 1.65, 0.), mixed(None), Some(0.02), &mut host)
                .unwrap();
            assert_eq!(state.roof_samples, host.samples);
            assert!(state.impacts > 0);
            for hit in f.impacts() {
                assert!(hit.position.x - hit.margin - hit.drift.x.abs() > host.edge);
                assert!(
                    (hit.position.y - (0.025 * hit.position.x - 0.04 * hit.position.z)).abs()
                        < 1e-10
                );
                assert!(hit.slope.distance(dvec2(0.025, -0.04)) < 1e-10);
            }
        }
        host.edge = 50.;
        f.update(dvec3(0., 1.65, 0.), mixed(None), Some(0.), &mut host)
            .unwrap();
        assert_eq!(f.stats().impacts, 0);
        assert!(f.stats().intercepted > 0);
        for _ in 0..6 {
            f.update(DVec3::Y, WeatherInput::default(), Some(0.1), &mut host)
                .unwrap();
        }
        assert_eq!(
            f.stats().rain
                + f.stats().snow
                + f.stats().impacts
                + f.stats().ground_samples
                + f.stats().roof_samples,
            0
        );
    }
    #[test]
    fn metric_diameters_and_external_receiver_get_the_clipped_segment() {
        #[derive(Default)]
        struct Receiver(Vec<RainSegment>);
        impl PrecipitationHost for Receiver {
            fn has_receiver(&self) -> bool {
                true
            }
            fn receive(&mut self, s: RainSegment) -> bool {
                self.0.push(s);
                false
            }
        }
        let mut f = PrecipitationField::new(PrecipitationConfig {
            quality: Quality::Low,
            volume: Some(Volume {
                radius: 8.,
                above: 5.,
                below: 2.5,
            }),
            drop_diameters: Some([0.002, 0.002]),
            ..PrecipitationConfig::default()
        })
        .unwrap();
        let mut host = Receiver::default();
        let eye = dvec3(0., 1.65, 0.);
        let controls = WeatherInput {
            rain: 1. / 640.,
            ..WeatherInput::default()
        };
        f.update(eye, controls, Some(0.), &mut host).unwrap();
        f.rain.slots[0].position = dvec3(0., 1.1, 0.);
        f.rain.slots[0].hidden = false;
        f.update(eye, controls, Some(0.02), &mut host).unwrap();
        let p = f.rain()[0];
        assert_eq!(p.diameter, 0.002);
        assert!((6.54..6.56).contains(&p.speed));
        assert!((p.position.y - 1.1 + p.speed * 0.02).abs() < 1e-10);
        assert_eq!(host.0.len(), 1);
        assert_eq!(host.0[0].radius, 0.001);
    }
}
