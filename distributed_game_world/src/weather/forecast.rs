//! Host-independent weather simulation, solar clock and local conditions.
//! Adapted from AllWeatherJS (see THIRD_PARTY_NOTICES.md). Angles supplied
//! by callers are in degrees, time is in seconds and velocities are in m/s.
use super::{
    air::{direct_tint, sun_position},
    storm::{Lightning, Stroke},
};
use crate::variation;
use glam::{dvec3, DVec2, DVec3};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    Clear,
    #[default]
    Fair,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Storm,
    Snow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Conditions {
    pub clouds: f64,
    pub speed: f64,
    pub rain: f64,
    pub fog: f64,
    pub snow: f64,
    pub storm: f64,
}

impl Preset {
    pub const ALL: [Self; 8] = [
        Self::Clear,
        Self::Fair,
        Self::Cloudy,
        Self::Fog,
        Self::Drizzle,
        Self::Rain,
        Self::Storm,
        Self::Snow,
    ];
    pub fn conditions(self) -> Conditions {
        let [clouds, speed, rain, fog, snow, storm] = match self {
            Self::Clear => [0.06, 2.1, 0., 0., 0., 0.],
            Self::Fair => [0.42, 4.6, 0., 0., 0., 0.],
            Self::Cloudy => [0.77, 5.1, 0., 0.03, 0., 0.],
            Self::Fog => [0.60, 1.3, 0., 0.89, 0., 0.],
            Self::Drizzle => [0.74, 3.8, 0.22, 0.16, 0., 0.],
            Self::Rain => [0.92, 7.3, 0.79, 0.15, 0., 0.],
            Self::Storm => [0.98, 13.2, 1., 0.1, 0., 1.],
            Self::Snow => [0.86, 2.6, 0., 0.21, 0.9, 0.],
        };
        Conditions {
            clouds,
            speed,
            rain,
            fog,
            snow,
            storm,
        }
    }
    pub fn next(self, season: u8, hour: f64, day: u32, window: u32) -> Self {
        let season = season as usize % 4;
        let index = window.wrapping_add(1).wrapping_mul(0x45d9f3b)
            ^ day.wrapping_add(23).wrapping_mul(0x27d4eb2d)
            ^ (season as u32 + 1).wrapping_mul(0x119de1f3);
        let chance = f64::from(variation(index)) / 4294967296.;
        if matches!(self, Self::Storm | Self::Rain | Self::Snow) {
            return Self::Cloudy;
        }
        if self == Self::Fog {
            return if (7.0..=14.).contains(&hour) {
                Self::Clear
            } else {
                Self::Cloudy
            };
        }
        let mist = if (8.5..=21.).contains(&hour) {
            0.
        } else {
            [0.19, 0.25, 0.49, 0.32][season]
        };
        if chance < mist {
            return Self::Fog;
        }
        if self != Self::Cloudy {
            return Self::Cloudy;
        }
        let p = (chance - mist) / (1. - mist);
        if p < [0.36, 0.51, 0.49, 0.46][season] {
            match season {
                3 => Self::Snow,
                0 if p < 0.11 => Self::Storm,
                _ => Self::Rain,
            }
        } else if p > 0.86 {
            Self::Clear
        } else {
            Self::Fair
        }
    }
}

pub(super) fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub hour: f64,
    pub day: u32,
    pub latitude: f64,
    pub north: f64,
    pub time_scale: f64,
    pub season: u8,
}
impl Default for Clock {
    fn default() -> Self {
        Self {
            hour: 17. + 40. / 60.,
            day: 225,
            latitude: 39.,
            north: 0.,
            time_scale: 1.,
            season: 0,
        }
    }
}
impl Clock {
    pub fn advance(&mut self, seconds: f64) {
        let h = self.hour + seconds * self.time_scale / 3600.;
        self.day = 1 + ((self.day as i64 - 1 + (h / 24.).floor() as i64).rem_euclid(365)) as u32;
        self.hour = h.rem_euclid(24.);
    }
    pub fn light(self, c: Conditions) -> Light {
        self.light_on(c, f64::from(self.day))
    }

    /// Illuminate the clock's hour at a fractional day of the year. Worlds
    /// with a faster seasonal cycle can move the solar declination smoothly
    /// without changing the integer calendar used for weather events.
    pub fn light_on(self, c: Conditions, day: f64) -> Light {
        let position = |hour, day| sun_position(hour, day, self.latitude, self.north);
        let sun = position(self.hour, day);
        let moon = position(self.hour + 11.47, day + 172.);
        let night = 1. - smooth(-0.19, 0.051, sun.y);
        let sunset = (1. - smooth(0.055, 0.52, sun.y)) * smooth(-0.175, 0.017, sun.y);
        let daylight = smooth(-0.053, 0.104, sun.y);
        let moonlight = smooth(-0.01, 0.22, moon.y) * night;
        let overcast = smooth(0.52, 0.98, c.clouds);
        let tint = direct_tint(sun.y);
        let haze = 1.
            - (1. - overcast * 0.63) * (1. - c.fog) * (1. - 0.59 * c.rain) * (1. - 0.42 * c.snow);
        let reflect = 1. - 0.46 * c.rain - 0.23 * c.storm + 0.23 * c.snow;
        let light = (1. - night) * reflect;
        let tone = light * (0.6 - 0.15 * overcast);
        let horizon = dvec3(0.009, 0.015, 0.037)
            + light
                * (dvec3(0.232, 0.356, 0.631) + sunset * dvec3(0.331, 0.001, -0.247))
                * (1. - haze)
            + tone * haze * dvec3(0.934, 1., 1.091);
        let sunlight = daylight
            * (1. - 0.82 * overcast)
            * (1. - 0.88 * c.rain)
            * (1. - 0.77 * c.snow)
            * (1. - 0.92 * c.fog);
        let ambient = 0.065 + 0.51 * (1. - night) * (0.82 + 0.18 * daylight) * reflect;
        Light {
            sun,
            moon,
            night,
            sunset,
            daylight,
            moonlight,
            tint,
            horizon,
            sunlight,
            ambient,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Light {
    pub sun: DVec3,
    pub moon: DVec3,
    pub night: f64,
    pub sunset: f64,
    pub daylight: f64,
    pub moonlight: f64,
    pub tint: DVec3,
    pub horizon: DVec3,
    pub sunlight: f64,
    pub ambient: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Deposits {
    pub wetness: f64,
    pub leaf_water: f64,
    pub fabric: f64,
    pub snow_cover: f64,
}
impl Deposits {
    fn update(&mut self, dt: f64, c: Conditions) {
        let dry = 1.28 - 0.82 * c.clouds;
        let apply = |x: &mut f64, goal: f64, up: f64, down: f64| {
            *x += (goal - *x) * -(-dt / if goal > *x { up } else { down }).exp_m1();
        };
        apply(&mut self.wetness, c.rain, 4.4, 39. / dry);
        apply(&mut self.leaf_water, c.rain, 1.45, 12. / dry);
        apply(&mut self.fabric, c.rain, 3.3, 25. / dry);
        apply(
            &mut self.snow_cover,
            c.snow,
            42.,
            110. / (dry + c.rain * 2.7),
        );
    }
}

#[derive(Clone, Debug)]
pub struct Weather {
    pub clock: Clock,
    pub conditions: Conditions,
    pub deposits: Deposits,
    pub preset: Preset,
    pub elapsed: f64,
    pub flow: DVec3,
    pub air_travel: f64,
    pub direction: f64,
    pub transition: f64,
    pub stroke: Stroke,
    pub flashes: bool,
    lightning: Lightning,
    target: Conditions,
    seed: u32,
    forecast_every: Option<f64>,
    epoch: u32,
}
impl Weather {
    pub fn new(preset: Preset, seed: u32) -> Self {
        let c = preset.conditions();
        let offset = |n| f64::from(variation(n) as i32) / 2147483648. * 12672.;
        let mut lightning = Lightning::new(seed);
        let stroke = lightning.sample(0., c.storm, DVec2::ZERO);
        Self {
            clock: Clock::default(),
            conditions: c,
            deposits: Deposits {
                wetness: c.rain,
                fabric: c.rain,
                leaf_water: c.rain,
                snow_cover: c.snow,
            },
            preset,
            elapsed: 0.,
            flow: dvec3(offset(seed), 0., offset(seed.wrapping_mul(587))),
            air_travel: 0.,
            direction: 249.,
            transition: 3.,
            stroke,
            flashes: true,
            lightning,
            target: c,
            seed,
            forecast_every: None,
            epoch: 0,
        }
    }
    pub fn set(&mut self, preset: Preset, immediate: bool) {
        self.preset = preset;
        self.target = preset.conditions();
        if immediate {
            self.conditions = self.target;
            if self.target.storm < 0.15 {
                self.stroke = Stroke::default();
                self.lightning.reset();
            }
        }
    }
    pub fn customize(&mut self, conditions: Conditions, immediate: bool) -> bool {
        let Conditions {
            clouds,
            speed,
            rain,
            fog,
            snow,
            storm,
        } = conditions;
        if ![clouds, speed, rain, fog, snow, storm]
            .iter()
            .all(|v| v.is_finite())
        {
            return false;
        }
        self.target = Conditions {
            clouds: clouds.clamp(0., 1.),
            speed: speed.clamp(0., 45.),
            rain: rain.clamp(0., 1.),
            fog: fog.clamp(0., 1.),
            snow: snow.clamp(0., 1.),
            storm: storm.clamp(0., 1.),
        };
        if immediate {
            self.conditions = self.target;
        }
        true
    }
    pub fn forecast_every(&mut self, interval: Option<f64>) -> bool {
        if interval.is_some_and(|s| s < 1. || !s.is_finite()) {
            return false;
        }
        self.forecast_every = interval;
        self.epoch = interval.map_or(0, |dt| (self.elapsed / dt).floor() as u32);
        true
    }
    /// Global cloud charge begins at contact. The descending leader retains
    /// its own much fainter optical charge in `stroke`.
    pub fn charge(&self) -> f64 {
        if self.elapsed < self.stroke.source.time {
            0.
        } else {
            self.stroke.charge
        }
    }
    pub fn wind(&self) -> DVec2 {
        let (x, z) = self.direction.to_radians().sin_cos();
        DVec2::new(x, -z) * (0.45 * self.conditions.speed)
    }
    pub fn advance(&mut self, dt: f64, observer: DVec2) -> bool {
        if !(0.0..=86400.).contains(&dt) || !observer.is_finite() {
            return false;
        }
        let end = self.elapsed + dt;
        if let Some(interval) = self.forecast_every {
            while f64::from(self.epoch + 1) * interval <= end {
                self.epoch += 1;
                self.step(f64::from(self.epoch) * interval - self.elapsed, observer);
                self.set(
                    self.preset.next(
                        self.clock.season,
                        self.clock.hour,
                        self.clock.day,
                        self.epoch.wrapping_add(self.seed),
                    ),
                    false,
                );
            }
        }
        self.step(end - self.elapsed, observer);
        true
    }
    fn step(&mut self, dt: f64, observer: DVec2) {
        let tau = self.transition.max(0.);
        let response = |t: f64| if t == 0. { 1. } else { -(-dt / t).exp_m1() };
        let mix = response(tau);
        let precip = response(tau * 1.35);
        let t = self.target;
        let c = &mut self.conditions;
        let distance = dt * t.speed + tau * (c.speed - t.speed) * mix;
        c.speed += (t.speed - c.speed) * mix;
        c.clouds += (t.clouds - c.clouds) * mix;
        c.fog += (t.fog - c.fog) * mix;
        c.rain += (t.rain - c.rain) * precip;
        c.snow += (t.snow - c.snow) * precip;
        c.storm += (t.storm - c.storm) * precip;
        self.air_travel += distance * 0.306;
        let (x, z) = self.direction.to_radians().sin_cos();
        self.flow.x -= x * distance * 1.531;
        self.flow.z += z * distance * 1.531;
        self.flow.y = -0.038 * self.air_travel;
        self.deposits.update(dt, *c);
        self.elapsed += dt;
        self.clock.advance(dt);
        self.stroke = self.lightning.sample(
            self.elapsed,
            if self.flashes { c.storm } else { 0. },
            observer,
        );
    }
}
