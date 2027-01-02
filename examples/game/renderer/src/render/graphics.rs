//! Presentation-only rendering policy and world lighting. The same camera
//! and room origin drive geometry, clustered lights, probes and history.
use super::*;
use distributed_game_three::{
    cluster::{LocalLight, Shape, MAX_LIGHTS},
    film::{Atmosphere, EyeExposure, Film, Inspection, Pass, SunlitRoom},
    render::{
        probes::{Access, Emitter, Field},
        quality::{Controller, FrameCost, PassCost, Quality, Tier},
    },
};

/// Capture the material's final, per-fragment roughness and metalness from
/// the three-rs surface hook. Its standard lighting still uses the same BRDF.
/// One that has the light from all around already sets `material_light_owned`. To the passes
/// after it that is a rough metal: nothing scatters in it, and nothing is mirrored.
pub(super) fn guide_surface(source: &str) -> String {
    debug_assert!(source.contains("fn transform_surface("));
    format!(
        "{}\n{}\n{}",
        source.replace("fn transform_surface(", "fn optical_surface("),
        distributed_game_three::material::MATERIAL_GUIDE_WGSL,
        r#"
var<private> material_guide:f32;
var<private> material_reflection_owned:bool;
var<private> material_light_owned:bool;
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface {
    let surface=optical_surface(s,input);
    material_guide=dg_pack_material(surface.roughness,surface.metalness)+f32(material_reflection_owned);
    if material_light_owned {material_guide=dg_pack_material(1.,1.);}
    return surface;
}
"#,
    )
}

/// Use the HDR alpha guide only on opaque fragments. Transparent glass,
/// particles and dust retain their blending alpha.
pub(super) fn guide_output(source: &str) -> String {
    debug_assert!(source.contains("fn transform_output("));
    format!(
        "{}\n{}",
        source.replace("fn transform_output(", "fn optical_output("),
        r#"
fn transform_output(c:vec4<f32>)->vec4<f32> {
    let value=optical_output(c);
    if u.maps.y<.5 && value.a==1. && material_guide>=2.25 {
        return vec4(value.rgb,material_guide);
    }
    return value;
}
"#,
    )
}

const ALL: u8 = 7;
const BOUNCE: u8 = 1;
const GLOSS: u8 = 2;
const SHAFTS: u8 = 4;

// A static surface can keep the same depth, normal and position while
// adaptation replaces its light list or shadow footprint. Check what
// actually reaches the draw, after per-frame and per-view overrides.
struct DirectLighting {
    budget: usize,
    active: usize,
    detail: bool,
    hearths_lit: bool,
    map_size: Option<u32>,
}

impl DirectLighting {
    fn changed(&self, old: &Self) -> bool {
        let capped = self.active.max(old.active) >= self.budget.min(old.budget);
        self.detail != old.detail
            || self.hearths_lit != old.hearths_lit
            || self.map_size != old.map_size
            || (self.budget != old.budget && capped)
    }
}

pub(super) struct Graphics {
    control: Controller,
    /// What the player wants at most. On automatic quality `control` can be at less.
    pub chosen: Tier,
    direct: Option<DirectLighting>,
    probes: Option<Field>,
    refresh_at: f32,
    probe_beams: Vec<Lamp>,
    origin: Vector3,
    eye: Option<Vector3>,
    adaptation_eye: Option<Vector3>,
    exposure: EyeExposure,
    effects: u8,
    inspect: Inspection,
    uploads: u32,
    pub fallback: Option<String>,
    transport_deferred: bool,
}

fn limits(tier: Tier, habitats: bool, transport: bool) -> Controller {
    let light = if habitats { tier } else { Tier::Low };
    Controller::with_limits(Quality {
        geometry: tier,
        lighting: light,
        shadows: light,
        screen: if transport { tier } else { Tier::Low },
    })
}

impl Graphics {
    pub fn new(quality: Option<u8>, habitats: bool) -> Self {
        let ceiling = quality.map_or(Tier::High, Tier::from_index);
        Self {
            control: limits(ceiling, habitats, habitats && quality.is_some()),
            chosen: ceiling,
            direct: None,
            fallback: None,
            transport_deferred: false,
            probes: (habitats && quality.is_some()).then(Field::default),
            refresh_at: 0.,
            probe_beams: Vec::new(),
            origin: Vector3::ZERO,
            eye: None,
            adaptation_eye: None,
            exposure: EyeExposure::default(),
            effects: ALL,
            inspect: Inspection::Final,
            uploads: 0,
        }
    }

    /// Retain geometry, shadows, local lighting and photographic output
    /// when a device cannot build one of the optional effect pipelines.
    pub fn disable_transport(&mut self, reason: Option<String>) {
        self.probes = None;
        self.transport_deferred = false;
        self.fallback = reason;
        self.control = limits(self.control.quality().geometry, true, false);
    }

    /// Skip compilation for a compact Low mount until a higher tier is selected.
    pub fn defer_transport(&mut self) {
        self.disable_transport(None);
        self.transport_deferred = true;
    }

    fn enable_transport(&mut self) {
        self.probes = Some(Field::default());
        self.control = limits(self.control.quality().geometry, true, true);
        self.relight();
    }

    /// World changes discard the cache. A neighbouring room reuses samples.
    pub fn clear(&mut self) {
        if let Some(field) = &mut self.probes {
            field.clear();
        }
        self.eye = None;
        self.reset_eye();
    }

    pub(super) fn reset_eye(&mut self) {
        self.adaptation_eye = None;
        self.exposure.reset();
    }

    /// Explicit lighting edits can arrive while simulation time is paused.
    /// Reuse geometry access and visibility paths on the next presentation.
    pub fn relight(&mut self) {
        self.refresh_at = 0.;
    }

    pub fn room_changed(&mut self, x: i32, y: i32) {
        if self.eye.is_none() {
            return;
        }
        if let Some(field) = &mut self.probes {
            let size = f64::from(ROOM_SIZE);
            let x = f64::from(x) * size;
            let z = -f64::from(y) * size;
            let half = size * 0.5;
            if field.invalidate(
                [x - half, f64::NEG_INFINITY, z - half],
                [x + half, f64::INFINITY, z + half],
            ) {
                self.refresh_at = 0.;
            }
        }
    }

    fn emitter(origin: Vector3, source: LocalLight) -> Emitter {
        let point = origin + Vector3::from_array(source.position.map(f64::from));
        Emitter {
            point: point.to_array(),
            normal: match source.shape {
                Shape::Point => [0.; 3],
                Shape::Spot { direction, .. } => direction,
                Shape::Rectangle { normal, .. } => normal,
            },
            power: source.power,
            radius: source.range,
        }
    }

    // A second room can remain on its previous mesh for this submission.
    // Use the same damage for sky access, bounce paths and visible masonry.
    pub(super) fn visible_damage(room: &RoomChunk) -> &city::Damage {
        room.structure
            .as_ref()
            .map_or(&room.city.damage, |m| &m.damage)
    }

    /// Sample only resident geometry. Unknown neighbours keep the open-sky
    /// fallback until room_changed marks their cells for a new survey.
    fn access(
        rooms: &HashMap<(i32, i32), RoomChunk>,
        rain: &rain::Rain,
        point: [f64; 3],
    ) -> Access {
        let [x, h, z] = point;
        let side = f64::from(ROOM_SIZE);
        let key = (
            (x / side + 0.5).floor() as i32,
            (-z / side + 0.5).floor() as i32,
        );
        let Some(room) = rooms.get(&key) else {
            return Access::Sky(1.);
        };
        let x = x - side * f64::from(key.0);
        let y = -z - side * f64::from(key.1);
        if let Some((height, _)) = room.terrain.surface(x as f32, y as f32) {
            if h < f64::from(height) - 0.35 {
                return Access::Solid;
            }
        }
        if let Some(roof) = room
            .cuts
            .roof_at(&room.terrain.heights, [x as f32, y as f32])
        {
            if h < f64::from(roof.top) {
                return if h >= f64::from(roof.base) {
                    Access::Solid
                } else {
                    Access::Sky(0.02)
                };
            }
        }
        if crate::architecture::city::covered_at(
            &room.buildings,
            Self::visible_damage(room),
            [x as f32, y as f32, h as f32],
        ) {
            return Access::Sky(0.085);
        }
        let upland = game_sim::mobpit::upland::upland(room.context.seed, key);
        if upland
            .roof(x as f32, y as f32)
            .is_some_and(|roof| h < f64::from(roof))
        {
            return Access::Sky(0.02);
        }
        // Pergolas, ruins and foliage share the rain solver's roof grid.
        Access::Sky(1. - 0.915 * rain.cover_at(point))
    }

    pub fn update(&mut self, gpu: &mut GpuApp, scene: ProbeScene<'_>) {
        if gpu.cinematic() {
            let at = scene.origin + scene.eye;
            if self
                .adaptation_eye
                .is_some_and(|previous| previous.distance_squared(at) > 64.)
            {
                self.reset_eye();
            }
            self.adaptation_eye = Some(at);
            let access = if scene.env.below {
                0.
            } else {
                // The cinematic room material is linear. Adapt here for
                // houses just as for other shelter, once per camera.
                match Self::access(scene.rooms, &scene.env.rain, at.to_array()) {
                    Access::Solid => 0.,
                    Access::Sky(access) => access,
                }
            };
            let gain = self.exposure.advance(
                access,
                scene.env.cycle.sun.daylight as f32,
                scene.dt,
                scene.reduced,
            );
            gpu.set_cinematic_exposure(Some(gain));
        }
        if gpu.temporal_stats().mode != TemporalMode::Off {
            let env = scene.env;
            let direct = DirectLighting {
                budget: match env.local.budget {
                    0 => MAX_LIGHTS,
                    limit => limit.min(MAX_LIGHTS),
                },
                active: env.local.active(),
                hearths_lit: env.fire.source.state.lit,
                detail: env.shade.as_ref().is_some_and(|shade| shade.enabled(gpu)),
                map_size: gpu
                    .scene()
                    .get(gpu.sun_node())
                    .ok()
                    .and_then(|sun| sun.shadow.map_size),
            };
            if self.direct.as_ref().is_some_and(|old| direct.changed(old)) {
                gpu.reset_temporal();
            }
            self.direct = Some(direct);
        }
        let Some(field) = &mut self.probes else {
            return;
        };
        let ProbeScene {
            rooms,
            env,
            eye,
            subject,
            focus,
            origin,
            beams,
            paused,
            ..
        } = scene;
        let above = !env.below && env.camera_water_depth(eye) <= 0.;
        let rain = env.air.rain;
        let snow = env.air.snow;
        let wet = env.air.wetness.max(rain * 0.65);
        let sun = env.cycle.sun;
        let haze = env.horizon;
        let zenith = haze * Vector3::new(0.38, 0.61, 0.98) * (0.66 + 0.34 * sun.daylight);
        let film = Film {
            tier: Some(self.control.quality().screen),
            inspect: self.inspect,
            indirect: self.effects & BOUNCE != 0 && above,
            shafts: self.effects & SHAFTS != 0 && above,
            reflections: self.effects & GLOSS != 0 && above,
        };
        gpu.set_film(film);
        if gpu.shot().is_none_or(|shot| !shot.has(Pass::Surface)) {
            return;
        }
        let radiance = |color: Vector3| {
            if gpu.cinematic() {
                color.map(display_radiance)
            } else {
                color
            }
        };
        gpu.set_atmosphere(Atmosphere {
            sky: radiance(zenith).as_vec3().to_array(),
            horizon: radiance(haze).as_vec3().to_array(),
            density: 0.0008 + 0.0027 * rain + 0.0012 * snow,
            wetness: wet,
            reach: 52.,
        });
        // Trace only the occupied storey. Cottage eaves and flat city
        // ceilings have different encodings in the daylight field.
        let [main, [_, cover, _, pitch], front] = env.house();
        let [west, north, east, south] = main;
        let [floor, ceiling] = env.storey(eye, subject);
        gpu.set_sunlit_room(
            if above && sun.sun.y > 0. && cover > 0. && gpu.cinematic() {
                SunlitRoom {
                    min: [west, floor, north],
                    max: [east, ceiling, south],
                    extension_xz: (front != main).then_some(front),
                    density: 0.009 * cover * (1. - 0.65 * wet),
                    // Only the open-plan ground floor has a continuous
                    // reflecting surface. Rely on the screen gather for
                    // upper decks with stairwells and partitions. Cottages
                    // have their own visibility-tested bounce field.
                    floor_albedo: if pitch < 0. && floor == 0. {
                        [0.40, 0.24, 0.12]
                    } else {
                        [0.; 3]
                    },
                }
            } else {
                SunlitRoom::default()
            },
        );
        if !gpu.shot().is_some_and(|shot| shot.needs_probes()) {
            return;
        }
        // Keep the player and nearby receiving surfaces in the field on
        // elevated or wide orbits. The lattice stays fixed in world space.
        let extent = Vector3::new(9., 3., 9.);
        let center = origin + subject + (eye - subject).clamp(-extent, extent);
        // Refresh dynamic irradiance at most ten times per simulation second.
        // A paused replay can still move or remove an occupied car.
        // Compare its clipped beams to the last upload, leaving animation
        // and identical paused redraws on the ordinary refresh schedule.
        if self.origin == origin
            && (!paused || self.probe_beams == beams)
            && env.time < self.refresh_at
            && env.time >= self.refresh_at - 0.11
            && self
                .eye
                .is_some_and(|old| old.distance_squared(center) < 4.)
        {
            return;
        }
        let dusk = env.local.evening;
        let town = (dusk > 0.)
            .then(|| local_lights::lamps(rooms, focus, beams))
            .into_iter()
            .flatten()
            .map(|mut lamp| {
                // Match the smooth dusk ramp in climate.wgsl. Headlights
                // stop at the first obstacle and use a much wider core
                // than windows (local_lights.wgsl). Avoid flooding probes
                // near a bumper with the high far-field beam power.
                let mut gain = dusk;
                if matches!(lamp.shape, Shape::Spot { .. }) {
                    lamp.range = lamp.range.min(lamp.air_range);
                    gain *= 3.6 * (1. + 3. * 3.) / (150. + 3. * 3.);
                }
                lamp.power = lamp.power.map(|c| c * gain);
                lamp
            });
        let sources = town
            .chain(env.fire.sources.iter().copied())
            .map(|light| Self::emitter(origin, light));
        if field.refresh_occluded(
            center.to_array(),
            |point| Self::access(rooms, &env.rain, point),
            sources,
            |region| {
                let mut boxes = Vec::new();
                for (&key, room) in rooms {
                    crate::architecture::city::probes::blockers(
                        &mut boxes,
                        region,
                        key,
                        &room.buildings,
                        Self::visible_damage(room),
                    );
                }
                boxes
            },
        ) {
            gpu.upload_probes(field, origin.to_array());
            beams.clone_into(&mut self.probe_beams);
            self.uploads = self.uploads.saturating_add(1);
            self.eye = Some(center);
            self.origin = origin;
            self.refresh_at = env.time + 0.1;
        }
    }
}

pub(super) struct ProbeScene<'a> {
    pub env: &'a environment::Environment,
    pub rooms: &'a HashMap<(i32, i32), RoomChunk>,
    pub focus: Option<(u32, i32, i32)>,
    pub eye: Vector3,
    pub subject: Vector3,
    pub origin: Vector3,
    pub beams: &'a [Lamp],
    pub paused: bool,
    pub dt: f32,
    pub reduced: bool,
}

impl Inner {
    pub(super) fn apply_quality(&mut self) -> Result<(), String> {
        let q = self.graphics.control.quality();
        self.geometry_tier = q.geometry as u8;
        if let Some(env) = &mut self.environment {
            env.local.budget = q.lighting.lights();
        }
        self.apply_shadows(q.shadows >= Tier::High)
    }

    pub(super) fn apply_shadows(&mut self, detail: bool) -> Result<(), String> {
        if let Some(env) = &mut self.environment {
            if let Some(shade) = &env.shade {
                shade.set_enabled(&mut self.gpu, detail)?;
            } else if detail {
                // Compact habitats allocate the close map only on explicit demand.
                env.shade = Some(shade::Shade::new(&mut self.gpu)?);
            }
            // The sun and the close pass address whole atlas layers. A
            // forced detail pass at Low must also grow the wide viewport.
            let small = !detail && self.graphics.control.quality().shadows == Tier::Low;
            let sun = self.gpu.sun_node();
            let light = self
                .gpu
                .scene_mut()
                .get_mut(sun)
                .map_err(|e| e.to_string())?;
            light.shadow.map_size = Some(if small { 1024 } else { shade::TEXELS });
            light.shadow.radius = if small { 0.8 } else { 1.6 };
        }
        Ok(())
    }
}

#[wasm_bindgen]
impl PitRenderer {
    /// Select an intermediate output and enabled lighting passes. The bit
    /// mask is diffuse light, wet reflection and air, from the low bit up.
    #[wasm_bindgen(js_name = inspectFilm)]
    pub fn inspect_film(&self, inspect: u8, effects: u8) {
        let graphics = &mut self.inner.borrow_mut().graphics;
        graphics.effects = effects & ALL;
        graphics.inspect = match inspect {
            1 => Inspection::Depth,
            2 => Inspection::Normals,
            3 => Inspection::Indirect,
            4 => Inspection::Reflection,
            5 => Inspection::Air,
            6 => Inspection::Probes,
            7 => Inspection::Obscurance,
            8 => Inspection::Bloom,
            9 => Inspection::Exposure,
            10 => Inspection::Radiance,
            _ => Inspection::Final,
        };
    }

    /// Start optional lighting compilation only if it was deferred at mount.
    /// The caller can keep rendering and receiving input while it completes.
    #[wasm_bindgen(js_name = prepareQuality)]
    pub fn prepare_quality(&self, tier: u8) -> Option<js_sys::Promise> {
        let pending = {
            let mut inner = self.inner.borrow_mut();
            if !inner.graphics.transport_deferred || Tier::from_index(tier) == Tier::Low {
                return None;
            }
            inner.graphics.transport_deferred = false;
            match inner.gpu.prepare_transport() {
                Ok(pending) => pending,
                Err(err) => {
                    inner.graphics.disable_transport(Some(err.to_string()));
                    return None;
                }
            }
        };
        let inner = self.inner.clone();
        Some(wasm_bindgen_futures::future_to_promise(async move {
            let result = pending.await;
            let mut inner = inner.borrow_mut();
            match result.and_then(|prepared| inner.gpu.install_transport(prepared)) {
                Ok(()) => inner.graphics.enable_transport(),
                Err(err) => inner.graphics.disable_transport(Some(err.to_string())),
            }
            Ok(JsValue::UNDEFINED)
        }))
    }

    /// Pin all four independent budgets. Subsequent calls to observeQuality
    /// may lower them, with this level as the ceiling.
    #[wasm_bindgen(js_name = setQuality)]
    pub fn set_quality(&self, tier: u8) -> Result<(), JsValue> {
        let mut inner = self.inner.borrow_mut();
        inner.graphics.chosen = Tier::from_index(tier);
        inner.graphics.control = limits(
            inner.graphics.chosen,
            inner.environment.is_some(),
            inner.graphics.probes.is_some(),
        );
        inner.apply_quality().map_err(|e| JsValue::from_str(&e))
    }

    /// Apply the independent levels in a recorded presentation.
    #[wasm_bindgen(js_name = setFrameBudgets)]
    pub fn set_frame_budgets(
        &self,
        geometry: u8,
        lights: u8,
        shadows: u8,
        screen: u8,
    ) -> Result<(), JsValue> {
        let mut inner = self.inner.borrow_mut();
        inner
            .graphics
            .control
            .restore([geometry, lights, shadows, screen]);
        inner.apply_quality().map_err(|e| JsValue::from_str(&e))
    }

    /// Existing frame-pacer completion and CPU callback. Optionally provide
    /// measured total, shadow, cluster, post and scene times in milliseconds.
    /// An empty slice starts a fresh pressure window after a pause.
    /// Returns true only when a setting changed.
    #[wasm_bindgen(js_name = observeQuality)]
    pub fn observe_quality(&self, at: f64, times: &[f32]) -> Result<bool, JsValue> {
        let mut inner = self.inner.borrow_mut();
        let Some((&[cpu_ms, queue_ms, deferred], rest)) = times.split_first_chunk::<3>() else {
            inner.graphics.control.suspend();
            return Ok(false);
        };
        let passes = rest.split_first_chunk::<4>().map(
            |(&[total_ms, shadows_ms, lights_ms, screen_ms], scene)| PassCost {
                total_ms,
                shadows_ms,
                lights_ms,
                screen_ms,
                scene_ms: scene.first().copied().unwrap_or_default(),
            },
        );
        let sample = FrameCost {
            cpu_ms,
            queue_ms,
            deferred: deferred > 0.,
            active_lights: inner.environment.as_ref().map(|env| env.local.active()),
            passes,
        };
        if inner.graphics.control.observe(at, sample).is_none() {
            return Ok(false);
        }
        inner.apply_quality().map_err(|e| JsValue::from_str(&e))?;
        Ok(true)
    }

    /// Geometry, lights, shadows and film, logical and physical transient
    /// targets, transient bytes, stages, active lights reaching probes, lit
    /// probes, rebuilt cells, uploads, inspection index, effect mask and
    /// optional-pipeline fallback flag, blocked probe paths, new segment tests
    /// and whether the shot uses the original photographic finish.
    #[wasm_bindgen(js_name = filmStats)]
    pub fn film_stats(&self) -> Vec<u32> {
        let inner = self.inner.borrow();
        let mut stats = vec![0; 18];
        stats[14] = u32::from(inner.graphics.fallback.is_some());
        for (dst, level) in stats
            .iter_mut()
            .zip(inner.graphics.control.quality().levels())
        {
            *dst = u32::from(level);
        }
        if let Some(shot) = inner.gpu.shot() {
            let temporal = inner.gpu.temporal_stats();
            stats[4] = shot.plan.lifetimes().len() as u32;
            stats[5] = shot.plan.slots().len() as u32;
            stats[6] = shot
                .scratch_bytes(temporal.scene, temporal.output)
                .min(u64::from(u32::MAX)) as u32;
            stats[7] = shot.plan.steps().len() as u32;
            stats[12] = shot.film.inspect as u32;
            stats[17] = u32::from(shot.film.tier.is_none());
            stats[13] = u32::from(shot.has(Pass::Indirect))
                | u32::from(shot.has(Pass::Reflection)) << 1
                | u32::from(shot.has(Pass::Air)) << 2;
        }
        if let Some(field) = inner.graphics.probes.as_ref() {
            let p = field.stats();
            stats[8] = p.sources;
            stats[9] = p.illuminated;
            stats[10] = p.rebuilt;
            stats[11] = inner.graphics.uploads;
            stats[15] = p.blocked;
            stats[16] = p.traced;
        }
        stats
    }
}
