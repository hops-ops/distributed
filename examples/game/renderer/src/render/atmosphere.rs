//! The adapter selects a local visual clock and maps borough weather onto
//! physical targets. The world simulation and the sky tables are reusable.
use super::*;
use distributed_game_world::grass::Season as GrassSeason;
use distributed_game_world::weather::forecast::{Light as Sunlight, Preset, Weather};

pub(super) const VECTORS: usize = 15;
pub(super) type Snapshot = [[f32; 4]; VECTORS];
// One allocation for each baked field. A const slice can be emitted in
// both codegen units when WebGL and WebGPU borrow the same large image.
pub(super) static DAYLIGHT_TABLE: [u8; 40 * 45 * 16 * 4] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/sky.rgba"));
pub(super) static CLOUD_COVER: [u8; 256 * 256 * 2] =
    *include_bytes!(concat!(env!("OUT_DIR"), "/cover.rg"));

/// The WebGL renderer uses the same clock, forecast interpolation and
/// integrated daylight as WebGPU. The two scenes have opposite north axes.
#[wasm_bindgen]
pub struct FallbackSky {
    cycle: SkyCycle,
}

#[wasm_bindgen]
impl FallbackSky {
    #[wasm_bindgen(constructor)]
    pub fn new(hour: f64, season: f32, rate: f64) -> Result<Self, String> {
        if !hour.is_finite() || !season.is_finite() || !rate.is_finite() {
            return Err("Sky clock requires finite values".into());
        }
        let mut cycle = SkyCycle::default();
        cycle.configure(hour, season, rate, false);
        Ok(Self { cycle })
    }

    pub fn daylight(&self) -> Vec<u8> {
        DAYLIGHT_TABLE.to_vec()
    }

    pub fn cover(&self) -> Vec<u8> {
        CLOUD_COVER.to_vec()
    }

    pub fn relief(&self, seed: u32) -> Vec<u8> {
        distributed_game_world::horizon::relief(seed)
    }

    pub fn hour(&self) -> f64 {
        self.cycle.weather.clock.hour
    }

    #[wasm_bindgen(js_name = setHour)]
    pub fn set_hour(&mut self, hour: f64) {
        if hour.is_finite() {
            let clock = &mut self.cycle.weather.clock;
            clock.hour = hour.rem_euclid(24.);
            clock.time_scale = 0.;
        }
    }

    /// Six vec4s for direct light, moonlight, beam colour, aerial
    /// perspective, cloud conditions and the fill lights. Keep phase
    /// across room changes even when the new borough changes the weather.
    pub fn advance(
        &mut self,
        mode: u8,
        dt: f32,
        flashes: bool,
        out: &mut [f32],
    ) -> Result<(), String> {
        if !dt.is_finite() || out.len() != 24 {
            return Err("Invalid sky frame".into());
        }
        self.cycle.weather.flashes = flashes;
        self.cycle.step(mode, dt.clamp(0., 0.1));
        let s = self.cycle.sun;
        let c = self.cycle.weather.conditions;
        let haze = self.cycle.haze().0;
        let frame = [
            [s.sun.x, s.sun.y, -s.sun.z, s.daylight],
            [s.moon.x, s.moon.y, -s.moon.z, s.night],
            [s.tint.x, s.tint.y, s.tint.z, s.sunlight],
            [haze.x, haze.y, haze.z, s.sunset],
            [c.clouds, c.rain, c.fog, c.snow],
            [self.cycle.flash(), s.moonlight, s.ambient, c.storm],
        ];
        for (dst, src) in out.iter_mut().zip(frame.iter().flatten()) {
            *dst = *src as f32;
        }
        Ok(())
    }
}

pub(super) struct SkyCycle {
    pub weather: Weather,
    pub sun: Sunlight,
    pub mode: u8,
    pub season: f32,
    pub rainbow: f32,
    hour: f64,
}

impl Default for SkyCycle {
    fn default() -> Self {
        let mut weather = Weather::new(Preset::Fair, 0);
        weather.transition = 0.5;
        weather.clock.hour = 17.95;
        weather.clock.season = 1;
        weather.clock.day = 217;
        weather.clock.north = 60.;
        weather.clock.time_scale = 0.;
        let sun = weather.clock.light(weather.conditions);
        Self {
            weather,
            sun,
            mode: u8::MAX,
            season: 0.25,
            rainbow: 0.,
            hour: 17.95,
        }
    }
}

impl SkyCycle {
    pub fn configure(&mut self, hour: f64, season: f32, scale: f64, flashes: bool) {
        if self.hour != hour {
            self.hour = hour;
            self.weather.clock.hour = hour.rem_euclid(24.);
        }
        self.season = season.rem_euclid(1.);
        self.weather.clock.season = (self.season.mul_add(4., 0.5) as u8) % 4;
        // Representative dates in May, August, November and February.
        self.weather.clock.day = 1 + ((self.season * 365.) as u32 + 125) % 365;
        self.weather.clock.time_scale = scale.clamp(0., 3600.);
        self.weather.flashes = flashes;
    }
    pub fn step(&mut self, mode: u8, dt: f32) {
        let preset = match mode {
            0 => Preset::Storm,
            1 => Preset::Rain,
            2 => Preset::Fair,
            3 => Preset::Clear,
            4 => Preset::Snow,
            5 => Preset::Fog,
            6 => Preset::Cloudy,
            7 => Preset::Drizzle,
            8 => Preset::Fair,
            _ => Preset::Fair,
        };
        if mode != self.mode {
            self.weather.set(preset, self.mode == u8::MAX);
            self.mode = mode;
        }
        self.weather.advance(f64::from(dt), [0., 0.].into());
        self.sun = self.weather.clock.light(self.weather.conditions);
        self.rainbow += (f32::from(mode == 2) - self.rainbow) * (1. - (-dt * 1.5).exp());
    }
    pub fn flash(&self) -> f64 {
        self.weather.stroke.charge
    }
    pub fn haze(&self) -> Color {
        let s = self.sun;
        let c = self.weather.conditions;
        let murk = (c.storm * 0.59 + c.fog * 0.32 + c.rain * 0.25).min(1.);
        let horizon = s.horizon.map(f64::sqrt);
        let t = s.sunset * (1. - murk);
        let warm = Vector3::new(1., 0.69, 0.48);
        let mist = Vector3::new(horizon.x, horizon.y, horizon.z)
            .lerp(Vector3::new(0.65, 0.82, 0.86), 0.44 * s.daylight)
            .lerp(warm, t * 0.69)
            .lerp(Vector3::new(0.27, 0.39, 0.53), murk * 0.76)
            .lerp(Vector3::new(0.75, 0.82, 0.9), c.snow * 0.74)
            .lerp(Vector3::new(0.089, 0.14, 0.265), s.night);
        Color(mist + Vector3::splat(self.flash() * 0.18))
    }
    pub(super) fn plant_season(&self) -> Season {
        match self.weather.clock.season {
            0 => Season::Spring,
            1 => Season::Summer,
            2 => Season::Autumn,
            _ => Season::Winter,
        }
    }

    pub(super) fn scene_sky(&self, sky: &mut Sky, boss_distance: u8, dt: f32) {
        let c = self.weather.conditions;
        let [clear, fade, light] =
            crate::sky_model::visibility(c.rain, c.snow, c.storm, c.fog, boss_distance);
        let k = 1. - (-f64::from(dt) / 0.6).exp();
        sky.color = Color(sky.color.0.lerp(self.haze().0, k));
        sky.clear_m += (clear - sky.clear_m) * k;
        sky.fade_m += (fade - sky.fade_m) * k;
        sky.light += (light - sky.light) * k;
    }

    pub fn write(&self, out: &mut Snapshot) {
        let s = self.sun;
        let c = self.weather.conditions;
        let wind = self.weather.wind();
        let flash = self.weather.stroke;
        let top = flash.source.cloud.normalize_or_zero();
        out[5] = s.sun.extend(s.daylight).as_vec4().to_array();
        out[6] = s.moon.extend(s.night).as_vec4().to_array();
        out[7] = s.tint.extend(s.sunlight).as_vec4().to_array();
        out[8] = [
            c.clouds as f32,
            c.fog as f32,
            c.storm as f32,
            s.sunset as f32,
        ];
        out[9] = [
            wind.x as f32,
            wind.y as f32,
            self.weather.flow.x as f32,
            self.weather.flow.z as f32,
        ];
        out[10] = top.extend(flash.bolt).as_vec4().to_array();
        out[11] = [
            self.flash() as f32,
            self.rainbow,
            self.season,
            s.moonlight as f32,
        ];
        let [drying, autumn, litter] = GrassSeason::at(self.season).parameters();
        out[13] = [drying, autumn, litter, GrassSeason::flowering(self.season)];
    }
    pub fn apply(&self, gpu: &mut GpuApp, light: f64) -> Result<(), String> {
        let s = self.sun;
        let c = self.weather.conditions;
        let key = gpu.sun_node();
        let fill = gpu.hemi_node();
        let node = gpu.scene_mut().get_mut(key).map_err(|e| e.to_string())?;
        let dir = if s.night > 0.55 { s.moon } else { s.sun };
        node.position = Vector3::new(dir.x, dir.y.max(0.22), dir.z).normalize() * 82.;
        let sunset = s.sunset * (1. - c.rain);
        let cloud = (1. - s.sunlight) * (1. - s.night);
        if let NodeKind::Light(Light::Directional {
            color, intensity, ..
        }) = &mut node.kind
        {
            let direct = Vector3::new(s.tint.x, s.tint.y, s.tint.z);
            *color = Color(
                direct
                    .lerp(Vector3::new(1., 0.57, 0.29), 0.48 * sunset)
                    .lerp(palette(0x96caff).0, s.night),
            );
            *intensity = std::f64::consts::PI
                * (1.30 * s.sunlight + 0.41 * cloud + 0.48 * s.moonlight + 0.56 * self.flash())
                * light.max(0.83);
        }
        if let NodeKind::Light(Light::Hemisphere {
            sky: color,
            ground,
            intensity,
            ..
        }) = &mut gpu
            .scene_mut()
            .get_mut(fill)
            .map_err(|e| e.to_string())?
            .kind
        {
            *color = Color(
                palette(0xb1d5ff)
                    .0
                    .lerp(palette(0xf3b79f).0, 0.43 * sunset)
                    .lerp(palette(0x678ccd).0, s.night),
            );
            *ground = Color(palette(0x8c7164).0.lerp(palette(0x3b496e).0, s.night));
            // Shade is about half as bright as the sun on a wall, as in a photo.
            *intensity = std::f64::consts::PI
                * (0.24 + 1.44 * s.ambient + 0.42 * cloud + 0.55 * self.flash());
        }
        Ok(())
    }
}
