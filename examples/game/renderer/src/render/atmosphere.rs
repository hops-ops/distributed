//! The adapter selects a local visual clock and maps borough weather onto
//! physical targets. The world simulation and the sky tables are reusable.
use super::*;
use distributed_game_three::three_rs_wasm::math::Vector4;
use distributed_game_world::grass::Season as GrassSeason;
use distributed_game_world::weather::forecast::{Conditions, Light as Sunlight, Preset, Weather};

pub(super) const VECTORS: usize = 19;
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
        self.cycle.step_weather(mode, dt.clamp(0., 0.1), None);
        self.cycle.sun = self
            .cycle
            .weather
            .clock
            .light(self.cycle.weather.conditions);
        let s = self.cycle.sun;
        let c = self.cycle.weather.conditions;
        let haze = self.cycle.air().haze;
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

/// The air of this moment, as the sky shaders need it.
pub(super) struct Air {
    /// The sky just over the horizon.
    pub haze: Vector3,
    /// The ground far off, behind some of that haze.
    land: Vector3,
    /// How much the frame takes of the clear sky, and the light from all of it.
    gain: Vector4,
    /// How much brighter the haze is below the sun than away from it, and how
    /// much of the clear sky it hides.
    glow: Vector4,
}

/// How much of the light after sunset is left (panorama.wgsl).
fn blue_hour(sun: f64) -> f64 {
    smooth(-0.30, -0.10, sun) * (1. - smooth(-0.07, 0.06, sun))
}

/// Starlight and the glow of the air just over the horizon, and what the moon adds.
const NIGHT: Vector3 = Vector3::new(0.0040, 0.0075, 0.018);
const MOONLIT: Vector3 = Vector3::new(0.0050, 0.0110, 0.028);

pub(super) fn smooth(from: f64, to: f64, x: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

const LUMA: Vector3 = Vector3::new(0.25, 0.6, 0.15);

/// The colour of light that has come through clouds.
const CLOUD: Vector3 = Vector3::new(0.93, 1., 1.06);
/// The part of the light that snow throws back, as in `climate.wgsl`.
const SNOW: f64 = 0.6;

/// How closed a deck of clouds is.
pub(super) fn overcast(clouds: f64) -> f64 {
    smooth(0.52, 0.98, clouds)
}

/// How the frame keeps light (panorama.wgsl).
fn shown(light: Vector3) -> Vector3 {
    (light / (Vector3::ONE + 0.4 * light)).map(f64::sqrt)
}

fn linear(color: Vector3) -> Vector3 {
    color * color / (Vector3::ONE - 0.4 * color * color)
}

/// The light of the clear sky at a height, for a height of the sun and the
/// cosine of the angle between them on the ground (`daylight` in panorama.wgsl).
fn daylight(height: f64, sun: f64, from_sun: f64) -> Vector3 {
    let at = [
        39. * height.max(0.).sqrt(),
        (12. + 32. * sun.signum() * sun.abs().sqrt()).clamp(0., 44.),
        15. * (0.5 - 0.5 * from_sun).sqrt(),
    ];
    let mut kept = Vector3::ZERO;
    for corner in 0..8 {
        let mut weight = 1.;
        let mut index = 0;
        for ((v, bit), [last, stride]) in at.iter().zip(0..).zip([[39, 1], [44, 40], [15, 1800]]) {
            let low = (*v as usize).min(last - 1);
            let up = corner >> bit & 1;
            weight *= (1. - (v - (low + up) as f64).abs()).max(0.);
            index += (low + up) * stride;
        }
        let texel = DAYLIGHT_TABLE.as_chunks::<4>().0[index];
        kept += Vector3::new(texel[0].into(), texel[1].into(), texel[2].into()) * (weight / 255.);
    }
    kept * kept / (Vector3::splat(1.02) - kept * kept)
}

pub(super) struct SkyCycle {
    pub weather: Weather,
    pub sun: Sunlight,
    pub mode: u8,
    pub season: f32,
    pub rainbow: f32,
    /// How much of the ground lies under snow.
    pub frost: f32,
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
            frost: 0.,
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
    pub fn step_weather(&mut self, mode: u8, dt: f32, front: Option<Conditions>) {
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
        // Flow is integrated here. Use this frame's local wind even on
        // the first frame after joining a room or changing the sky mode.
        if let Some(conditions) = front {
            self.weather.customize(conditions, true);
        }
        self.weather.advance(f64::from(dt), [0., 0.].into());
        self.rainbow += (f32::from(mode == 2) - self.rainbow) * (1. - (-dt * 1.5).exp());
    }
    /// How much of the sky is behind clouds, rain, snow or fog.
    fn closed(&self) -> f64 {
        let c = self.weather.conditions;
        1. - (1. - overcast(c.clouds)) * (1. - c.rain) * (1. - c.snow) * (1. - c.fog)
    }
    pub fn flash(&self) -> f64 {
        self.weather.stroke.charge
    }
    pub fn air(&self) -> Air {
        let s = self.sun;
        let c = self.weather.conditions;
        let up = s.sun.y;
        // The camera opens up as the sun goes down, and the ozone turns the last
        // light blue.
        let low = 1. - smooth(-0.02, 0.35, up);
        let dusk = 1. - smooth(-0.13, 0., up);
        let gain = Vector3::new(1.15, 1.46, 1.62)
            .lerp(Vector3::new(1.3, 1.6, 2.3), low)
            .lerp(Vector3::new(1.95, 5.2, 4.7), dusk)
            * (3. - 2. * smooth(-0.12, -0.04, up))
            * smooth(-0.31, -0.12, up);
        // The blue hour (panorama.wgsl) and the glow of the night.
        let night =
            NIGHT + s.moonlight * MOONLIT + Vector3::new(0.008, 0.018, 0.05) * blue_hour(up);
        // More dust than the table has makes it pale.
        let edge = |from_sun| {
            let light = daylight(0.03, up, from_sun) * gain + night;
            shown(light.lerp(Vector3::splat(light.dot(LUMA)), 0.3 * s.daylight))
        };
        let [toward, away] = [edge(0.9), edge(-0.6)];
        let glow = toward - away;
        let clear = away + 0.3 * glow;
        let bright = linear(clear).dot(LUMA);
        let overcast = overcast(c.clouds);
        let veil = 1.
            - (1. - 0.63 * overcast) * (1. - c.fog) * (1. - 0.59 * c.rain) * (1. - 0.42 * c.snow);
        let dim = 0.9 - 0.42 * c.rain - 0.3 * c.storm + 0.25 * c.snow;
        let grey = shown(CLOUD * bright * dim);
        let above = (daylight(0.6, up, 0.) * gain).element_sum() / 3.;
        let ambient = (0.6 * above + 0.4 * bright) * (1. - 0.3 * c.rain - 0.2 * c.storm) + 0.012;
        let haze = clear.lerp(grey, veil) + Vector3::splat(self.flash() * 0.18);
        let lit = 2.7 * s.sunlight * up.max(0.) * s.tint + Vector3::splat(ambient);
        // After sunset the air down here lies in the shadow of the earth.
        let shade = 0.13 * (0.35 + 0.65 * smooth(-0.06, 0.22, up));
        let [_, cured, _] = GrassSeason::at(self.season).parameters();
        let meadow = Vector3::new(0.070, 0.095, 0.042)
            .lerp(Vector3::new(0.18, 0.145, 0.075), 0.8 * f64::from(cured))
            .lerp(Vector3::new(0.62, 0.66, 0.72), 0.9 * f64::from(self.frost));
        let land = shown(shade * linear(haze) + meadow * lit);
        // Nothing is left of the horizon in fog.
        let thick = (smooth(0., 0.8, c.fog) + 0.8 * c.snow + 0.6 * c.rain).min(1.);
        Air {
            haze,
            land: land.lerp(haze, thick),
            gain: gain.extend(ambient),
            glow: (glow * (1. - veil)).extend((c.fog + 0.55 * c.snow + 0.35 * c.rain).min(1.)),
        }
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
        sky.color = Color(sky.color.0.lerp(self.air().land, k));
        sky.clear_m += (clear - sky.clear_m) * k;
        sky.fade_m += (fade - sky.fade_m) * k;
        sky.light += (light - sky.light) * k;
    }

    pub fn write(&self, out: &mut Snapshot, air: &Air) {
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
        out[15] = air.gain.as_vec4().to_array();
        out[16] = air.glow.as_vec4().to_array();
        out[17] = air.land.extend(0.).as_vec4().to_array();
        out[13] = [drying, autumn, litter, GrassSeason::flowering(self.season)];
    }
    pub fn apply(&self, gpu: &mut GpuApp, light: f64) -> Result<(), String> {
        let s = self.sun;
        let c = self.weather.conditions;
        let key = gpu.sun_node();
        let fill = gpu.hemi_node();
        let node = gpu.scene_mut().get_mut(key).map_err(|e| e.to_string())?;
        node.position = crate::solar::key(s) * 82.;
        let sunset = s.sunset * (1. - c.rain);
        let cloud = self.closed() * (1. - s.night);
        if let NodeKind::Light(Light::Directional {
            color, intensity, ..
        }) = &mut node.kind
        {
            // Cloud-scattered light belongs in the hemisphere. A sun below
            // the horizon cannot project a second set of warm window bars.
            let (tint, strength) = if s.sun.y > 0. {
                (s.tint, 4.4 * s.sunlight)
            } else {
                (palette(0x96caff).0, 1.5 * s.moonlight)
            };
            *color = Color(tint.lerp(Vector3::ONE, self.flash()));
            *intensity = (strength + 1.76 * self.flash()) * light.max(0.83);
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
            let blue = palette(0xb1d5ff).0.lerp(palette(0xf3b79f).0, 0.43 * sunset);
            // Clouds let through as much of it, but all colours alike.
            let grey = CLOUD * (blue.dot(LUMA) / CLOUD.dot(LUMA));
            let above = blue
                .lerp(grey, self.closed())
                .lerp(palette(0x678ccd).0, s.night);
            *color = Color(above);
            // The ground throws back more of the light, the more the sun lies on it. Snow
            // throws back three times as much as soil, in the colour that falls on it.
            let soil = palette(0x7f7a62).0.lerp(palette(0x3b496e).0, s.night);
            *ground = Color(soil.lerp(SNOW * above, self.frost.into()) * (1. + 0.9 * s.sunlight));
            // Shade is about half as bright as the sun on a wall, as in a photo.
            *intensity = std::f64::consts::PI
                * (0.24
                    + 1.44 * s.ambient
                    + 0.62 * cloud
                    + 0.3 * blue_hour(s.sun.y)
                    + 0.55 * self.flash());
        }
        Ok(())
    }
}
