//! WebGPU scene. Rooms come from `pit_room` / `terrain` in this module; the
//! shell only forwards replicated entities and reads the camera for input.
//! GPU mount, the frame loop and mesh upload live in [`distributed_game_three`].

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use distributed_game_three::gpu::{listen_canvas, CanvasListeners, GpuApp};
use distributed_game_three::three_rs_wasm::attribute::BufferAttribute;
use distributed_game_three::three_rs_wasm::camera::Camera;
use distributed_game_three::three_rs_wasm::compute::{BufferAccess, GpuBuffer};
use distributed_game_three::three_rs_wasm::geometry::{Attribute, BufferGeometry, SphereGeometry};
use distributed_game_three::three_rs_wasm::material::{
    Material, MeshBasicMaterial, MeshPhongMaterial, Side, Texture,
};
use distributed_game_three::three_rs_wasm::math::{Color, Frustum, Quaternion, Vector3};
use distributed_game_three::three_rs_wasm::scene::{Fog, Light, Mesh, NodeKind, Object3D};
use distributed_game_three::three_rs_wasm::shader::ShaderProgram;
use distributed_game_three::{RendererConfig, THREE_RS_REV};
use distributed_game_world::Plant;
use game_sim::arena::{HALF, PLAYER_RADIUS};
use game_sim::mobpit::{
    floor_patch, pit_room, terrain, FloorPatch, PitRoomContext, PitRoomLayout, Ramp, RoomTerrain,
    DOOR_HALF, ROOM_SIZE, WALL_HEIGHT,
};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, PointerEvent, WheelEvent};

mod environment;
use crate::habitat;
use crate::step::step_components;
use crate::terrain_mesh::visible_terrain;
use crate::wall_layout::wall_pieces;
use environment::Environment;

/// Rooms kept around the authority room (2 → a 5×5, matching the Babylon page).
const ROOM_VIEW: i32 = 2;
const EYE: f64 = 1.6;

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
}

/// One predicted tick. State is `x y vx vy dash cd z vz air buf held`.
/// Input is `mx my buttons yaw pitch shot delayMs`.
///
/// # Errors
///
/// A string when either buffer is the wrong length.
#[wasm_bindgen(js_name = pitStepFields)]
pub fn pit_step_fields(
    state: &[f64],
    input: &[f64],
    seed: u32,
    room_x: i32,
    room_y: i32,
) -> Result<Vec<f64>, JsValue> {
    step_components(state, input, seed, room_x, room_y)
        .map(|next| next.to_vec())
        .map_err(|err| JsValue::from_str(&err.to_string()))
}

#[wasm_bindgen]
pub struct PitRenderer {
    inner: Rc<RefCell<Inner>>,
    listeners: Option<CanvasListeners>,
}

#[wasm_bindgen]
impl PitRenderer {
    /// Open a WebGPU device on `canvas` and an empty scene. Fails when the
    /// browser has no WebGPU adapter (`three-rs-wasm` has no WebGL2 fallback).
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or shader failure.
    pub async fn mount(canvas: HtmlCanvasElement, habitats: bool) -> Result<PitRenderer, JsValue> {
        let inner = Inner::mount(canvas.clone(), habitats)
            .await
            .map_err(|err| JsValue::from_str(&err))?;
        let inner = Rc::new(RefCell::new(inner));
        let listeners = listen(&canvas, &inner)?;
        Ok(Self {
            inner,
            listeners: Some(listeners),
        })
    }

    /// Drop canvas listeners so a later [`Self::mount`] on the same canvas
    /// sees one response per gesture.
    pub fn dispose(&mut self) {
        self.listeners.take();
    }

    /// Pin Babylon alpha/beta/radius and clear inertial orbit.
    #[wasm_bindgen(js_name = setCamera)]
    pub fn set_camera(&self, alpha: f64, beta: f64, radius: f64) {
        let mut inner = self.inner.borrow_mut();
        inner.orbit_yaw = alpha + std::f64::consts::FRAC_PI_2;
        inner.orbit_pitch = (std::f64::consts::FRAC_PI_2 - beta).clamp(
            std::f64::consts::FRAC_PI_2 - 1.45,
            std::f64::consts::FRAC_PI_2 - 0.01,
        );
        inner.distance = radius.clamp(6.0, 60.0);
        inner.orbit_pending = Vector3::ZERO;
    }

    /// # Errors
    ///
    /// A string when the room mesh or the frame cannot be built.
    #[wasm_bindgen(js_name = setFocus)]
    pub fn set_focus(&self, seed: u32, x: i32, y: i32) -> Result<(), JsValue> {
        self.with(|inner| inner.set_focus(seed, x, y))
    }

    /// Camera look-at point. `x` / `y` are world metres on the floor; `up` is
    /// height.
    #[wasm_bindgen(js_name = setFollow)]
    pub fn set_follow(&self, x: f64, up: f64, y: f64, dt_ms: f64) {
        let mut inner = self.inner.borrow_mut();
        let at = inner.world(x, up, y);
        if inner.first_person {
            inner.follow = at;
        } else {
            let k = 1.0 - (-dt_ms / 120.0).exp();
            inner.follow = inner.follow.lerp(at, k);
        }
    }

    /// Weather and lighting are shared with the Babylon page.
    #[wasm_bindgen(js_name = setSky)]
    #[expect(
        clippy::too_many_arguments,
        reason = "scalar wasm boundary avoids an allocation each frame"
    )]
    pub fn set_sky(
        &self,
        color: u32,
        tint: u32,
        clear_m: f64,
        fade_m: f64,
        light: f64,
        flash: f64,
        dt_ms: f64,
    ) {
        let mut inner = self.inner.borrow_mut();
        let k = 1.0 - (-dt_ms / 600.0).exp();
        let desired = if let Some(env) = &inner.environment {
            let fog = palette(0xa7cfc3);
            Color(
                fog.0
                    .lerp(palette(0x526d81).0, env.air.rain as f64)
                    .lerp(palette(0xb2c4d8).0, env.air.snow as f64),
            )
        } else {
            palette(color)
        };
        let shade = palette(tint);
        inner.sky.color = Color(inner.sky.color.0.lerp(desired.0, k));
        inner.sky.tint = Color(inner.sky.tint.0.lerp(shade.0, k));
        inner.sky.clear_m += (clear_m - inner.sky.clear_m) * k;
        inner.sky.fade_m += (fade_m - inner.sky.fade_m) * k;
        inner.sky.light +=
            (light * flash - inner.sky.light) * (k * if flash > 1.0 { 20.0 } else { 1.0 }).min(1.0);
    }

    /// Set local atmospheric conditions from the replicated weather phase.
    #[wasm_bindgen(js_name = setWeather)]
    pub fn set_weather(&self, phase: u8) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            env.weather = phase;
        }
    }

    #[wasm_bindgen(js_name = setLod)]
    pub fn set_lod(&self, on: bool) {
        self.inner.borrow_mut().lod = on;
    }

    pub fn shake(&self, x: f64, y: f64, roll: f64) {
        self.inner.borrow_mut().shake = Vector3::new(x, y, roll);
    }

    /// Project a game point onto the CSS canvas, using the last rendered camera.
    pub fn project(&self, x: f64, up: f64, y: f64) -> Vec<f64> {
        let inner = self.inner.borrow();
        let Ok(node) = inner.gpu.scene().get(inner.gpu.camera_node()) else {
            return Vec::new();
        };
        let NodeKind::Camera(Camera::Perspective(camera)) = &node.kind else {
            return Vec::new();
        };
        let Ok(projection) = camera.projection_matrix() else {
            return Vec::new();
        };
        let clip = projection * node.matrix_world.inverse() * inner.world(x, up, y).extend(1.0);
        if clip.w <= 0.0 {
            return Vec::new();
        }
        let ndc = clip / clip.w;
        if ndc.z < 0.0 || ndc.z > 1.0 || ndc.x.abs() > 1.05 || ndc.y.abs() > 1.05 {
            return Vec::new();
        }
        vec![
            (ndc.x + 1.0) * 0.5 * inner.gpu.canvas().client_width() as f64,
            (1.0 - ndc.y) * 0.5 * inner.gpu.canvas().client_height() as f64,
        ]
    }

    #[wasm_bindgen(js_name = setTint)]
    pub fn set_tint(&self, tint: u32) {
        self.inner.borrow_mut().tint = tint;
    }

    /// # Errors
    ///
    /// A string when `json` is not the entity array the shell sends.
    pub fn sync(&self, json: &str, dt_ms: f64) -> Result<(), JsValue> {
        self.with(|inner| inner.sync(json, dt_ms))
    }

    /// Synchronize live beam segments, impact discs and shot markers.
    /// # Errors
    /// Returns a string for malformed effect input or a scene error.
    pub fn effects(&self, json: &str) -> Result<(), JsValue> {
        self.with(|inner| inner.sync_effects(json))
    }

    /// Per-kind retained and active slots (beams, sparks, markers), followed
    /// by cumulative slot allocations, slot reuses and mesh allocations.
    #[wasm_bindgen(js_name = effectStats)]
    pub fn effect_stats(&self) -> Vec<u32> {
        let inner = self.inner.borrow();
        let mut stats = vec![0; 6];
        for effect in inner.effects.values() {
            let i = effect.slot.kind.index() * 2;
            stats[i] += 1;
            stats[i + 1] += 1;
        }
        for (i, available) in inner.effect_pool.free.iter().enumerate() {
            stats[i * 2] += available.len() as u32;
        }
        stats.extend([
            inner.effect_pool.created,
            inner.effect_pool.reused,
            inner.effect_pool.meshes,
        ]);
        stats
    }

    /// # Errors
    ///
    /// A string when the device rejects the frame.
    pub fn render(&self, dt_ms: f64) -> Result<(), JsValue> {
        self.with(|inner| inner.render_frame(dt_ms))
    }

    #[wasm_bindgen(js_name = forwardX)]
    pub fn forward_x(&self) -> f64 {
        self.inner.borrow().forward().0
    }

    #[wasm_bindgen(js_name = forwardY)]
    pub fn forward_y(&self) -> f64 {
        self.inner.borrow().forward().1
    }

    #[wasm_bindgen(js_name = aimYaw)]
    pub fn aim_yaw(&self) -> f64 {
        self.inner.borrow().aim().0
    }

    #[wasm_bindgen(js_name = aimPitch)]
    pub fn aim_pitch(&self) -> f64 {
        self.inner.borrow().aim().1
    }

    pub fn view(&self) -> String {
        if self.inner.borrow().first_person {
            "first".to_owned()
        } else {
            "third".to_owned()
        }
    }

    #[wasm_bindgen(js_name = setView)]
    pub fn set_view(&self, view: &str) {
        self.inner.borrow_mut().set_view(view);
    }

    /// Pixel deltas. First person orbits the look; third person orbits the camera.
    pub fn look(&self, dx: f64, dy: f64) {
        self.inner.borrow_mut().look(dx, dy);
    }

    #[wasm_bindgen(js_name = lodCounts)]
    pub fn lod_counts(&self) -> Vec<usize> {
        self.inner.borrow().lod_counts.to_vec()
    }

    /// Loaded groups, rain intensity and snow coverage for diagnostics.
    #[wasm_bindgen(js_name = landscapeStats)]
    pub fn landscape_stats(&self) -> Vec<f32> {
        let inner = self.inner.borrow();
        let count = inner
            .rooms
            .values()
            .filter(|room| room.landscape.is_some())
            .count();
        let (rain, snow) = inner
            .environment
            .as_ref()
            .map_or((0., 0.), |env| (env.air.rain, env.air.snow));
        vec![count as f32, rain, snow]
    }

    /// Room-owned vegetation batches, including those outside the current view.
    #[wasm_bindgen(js_name = habitatRooms)]
    pub fn habitat_rooms(&self) -> usize {
        self.inner
            .borrow()
            .rooms
            .values()
            .filter(|room| room.cover.is_some())
            .count()
    }

    /// Number of triangles in the visible meshes intersecting the camera frustum.
    pub fn triangles(&self) -> usize {
        let inner = self.inner.borrow();
        let Ok(camera_node) = inner.gpu.scene().get(inner.gpu.camera_node()) else {
            return 0;
        };
        let NodeKind::Camera(Camera::Perspective(camera)) = &camera_node.kind else {
            return 0;
        };
        let Ok(projection) = camera.projection_matrix() else {
            return 0;
        };
        let frustum = Frustum::from_projection(projection * camera_node.matrix_world.inverse());
        inner
            .gpu
            .scene()
            .roots()
            .into_iter()
            .filter_map(|root| inner.gpu.scene().traverse(root, true).ok())
            .flatten()
            .filter_map(|handle| inner.gpu.scene().get(handle).ok())
            .filter_map(|node| {
                let geometry = node.geometry()?;
                if node.frustum_culled
                    && geometry.bounding_sphere.is_some_and(|sphere| {
                        !frustum.intersects_sphere(sphere.transformed(node.matrix_world))
                    })
                {
                    return None;
                }
                Some(geometry.draw_count() / 3)
            })
            .sum()
    }

    /// Orbit alpha/beta/radius in Babylon's coordinate convention.
    #[wasm_bindgen(js_name = cameraState)]
    pub fn camera_state(&self) -> Vec<f64> {
        let inner = self.inner.borrow();
        vec![
            inner.orbit_yaw - std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2 - inner.orbit_pitch,
            inner.distance,
        ]
    }

    pub fn info(&self) -> String {
        let inner = self.inner.borrow();
        format!(
            "three-rs-wasm {THREE_RS_REV} · wgpu 26 {} (vendor depthSlice patch not applied) · frame {}",
            inner.gpu.device_info(),
            inner.frames
        )
    }

    /// Offscreen RGBA8 of the current camera. Width and height are the first
    /// eight bytes, little-endian, then tightly packed pixels.
    ///
    /// # Errors
    ///
    /// A string when the target cannot be copied.
    pub async fn readback(&self) -> Result<Vec<u8>, JsValue> {
        let pending = self
            .inner
            .borrow_mut()
            .gpu
            .begin_readback()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        pending
            .finish()
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }
}

impl PitRenderer {
    fn with(&self, body: impl FnOnce(&mut Inner) -> Result<(), String>) -> Result<(), JsValue> {
        body(&mut self.inner.borrow_mut()).map_err(|err| JsValue::from_str(&err))
    }
}

struct Vegetation {
    wind: GpuBuffer,
    time: f32,
    material: Arc<Material>,
}

impl Vegetation {
    async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let wind = GpuBuffer::zeroed(gpu.renderer(), 16, BufferAccess::Uniform)
            .map_err(|err| err.to_string())?;
        let program = ShaderProgram::new(gpu.renderer(), include_str!("cover.wgsl"), &[&wind])
            .await
            .map_err(|err| err.to_string())?;
        let mut leaves = MeshPhongMaterial::default();
        leaves.properties.vertex_colors = true;
        leaves.properties.side = Side::Double;
        leaves.properties.vertex_program = Some(Arc::new(program));
        leaves.specular = Color::BLACK;
        Ok(Self {
            wind,
            time: 0.,
            material: Arc::new(Material::Phong(leaves)),
        })
    }

    fn advance(&mut self, gpu: &GpuApp, dt_ms: f64, wind: f32, snow: f32) -> Result<(), String> {
        self.time = (self.time + dt_ms.min(100.) as f32 * 0.002) % (std::f32::consts::TAU * 5.);
        let strength = 0.07 + 0.26 * wind;
        let mut bytes = [0; 12];
        bytes[..4].copy_from_slice(&self.time.to_le_bytes());
        bytes[4..8].copy_from_slice(&strength.to_le_bytes());
        bytes[8..].copy_from_slice(&snow.to_le_bytes());
        self.wind
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|err| err.to_string())
    }
}

struct RoomChunk {
    context: PitRoomContext,
    landscape: Option<Object3D>,
    plants: Vec<Plant>,
    cover: Option<Object3D>,
    root: Object3D,
    terrain: RoomTerrain,
    lods: Vec<LodMesh>,
}

impl RoomChunk {
    // A second ring keeps the high-detail environment resident a little
    // beyond the fog. Chunk roots, terrain and gameplay remain on the 5×5.
    fn update_landscape(
        &mut self,
        gpu: &mut GpuApp,
        env: &Environment,
        player: Vector3,
    ) -> Result<(), String> {
        let distance = (player.x.abs() - f64::from(HALF))
            .max(0.)
            .hypot((player.z.abs() - f64::from(HALF)).max(0.));
        if let Some(group) = self.landscape {
            if distance > 63. {
                gpu.dispose(group).map_err(|e| e.to_string())?;
                self.landscape = None;
            }
        } else if distance <= 54. {
            let group = gpu.insert_group();
            gpu.scene_mut()
                .add(self.root, group)
                .map_err(|e| e.to_string())?;
            let layout = pit_room(&self.context);
            env.room(gpu, group, &self.context, &layout, &self.terrain)?;
            self.landscape = Some(group);
        }
        Ok(())
    }

    fn update_cover(
        &mut self,
        gpu: &mut GpuApp,
        vegetation: &Vegetation,
        eye: Vector3,
    ) -> Result<(), String> {
        // The shader fades the last tips at 36 m. Keep a small hysteresis
        // band outside that radius so orbiting at a boundary won't churn meshes.
        let dx = (eye.x.abs() - f64::from(HALF)).max(0.);
        let dz = (eye.z.abs() - f64::from(HALF)).max(0.);
        let distance_squared = dx * dx + dz * dz;
        if let Some(node) = self.cover {
            if distance_squared > 44. * 44. {
                gpu.dispose(node).map_err(|err| err.to_string())?;
                self.cover = None;
            } else {
                gpu.set_visible(node, distance_squared <= 37. * 37.)
                    .map_err(|err| err.to_string())?;
            }
        } else if !self.plants.is_empty() && distance_squared <= 37. * 37. {
            let batch = habitat::Cover::grow(&self.plants);
            let mut geometry = mesh_from(batch.positions, batch.wind, batch.indices)?;
            set_colors(&mut geometry, batch.colors)?;
            self.cover = Some(
                gpu.spawn_with_material(
                    self.root,
                    Arc::new(geometry),
                    Arc::clone(&vegetation.material),
                    Default::default(),
                )
                .map_err(|err| err.to_string())?,
            );
        }
        Ok(())
    }
}

struct LodMesh {
    node: Object3D,
    levels: [Arc<BufferGeometry>; 3],
    level: usize,
}

struct Body {
    root: Object3D,
    mesh: Object3D,
    nose: Option<Object3D>,
    blade: Option<Object3D>,
    swing: Option<Object3D>,
    tele: Option<(Object3D, Object3D)>,
    bar: Option<(Object3D, Object3D)>,
    ring: Option<Object3D>,
    appearance: String,
    hp_shown: f64,
    last_xz: Option<(f32, f32)>,
    stride: f64,
    movement: f64,
    lod_level: Option<usize>,
    slam: Option<SlamArea>,
}

struct Inner {
    gpu: GpuApp,
    camera: Object3D,
    box_geom: Arc<BufferGeometry>,
    sphere_geom: Arc<BufferGeometry>,
    boulders: [Arc<BufferGeometry>; 3],
    capsule_geom: Arc<BufferGeometry>,
    columns: [Arc<BufferGeometry>; 3],
    trees: [Arc<BufferGeometry>; 3],
    grid: Option<Arc<Texture>>,
    environment: Option<Environment>,
    sky: Sky,
    fog_program: Arc<ShaderProgram>,
    tint: u32,
    interest_geom: Arc<BufferGeometry>,
    swing_geom: Arc<BufferGeometry>,
    mob_round: [[Arc<BufferGeometry>; 3]; 2],
    lod: bool,
    lod_counts: [usize; 3],
    shake: Vector3,
    effects: HashMap<String, Effect>,
    effect_pool: EffectPool,
    overlays: HashMap<(u32, u8), Arc<Material>>,
    lit_overlays: HashMap<(u32, u8), Arc<Material>>,
    beam_geom: Arc<BufferGeometry>,
    spark_geom: Arc<BufferGeometry>,
    materials: HashMap<u32, Arc<Material>>,
    rooms: HashMap<(i32, i32), RoomChunk>,
    bodies: HashMap<String, Body>,
    focus: Option<(u32, i32, i32)>,
    follow: Vector3,
    orbit_yaw: f64,
    orbit_pitch: f64,
    distance: f64,
    orbit_pending: Vector3,
    first_person: bool,
    look_yaw: f64,
    look_pitch: f64,
    dragging: Option<(i32, i32, i32)>,
    frames: u32,
}

impl Inner {
    async fn mount(canvas: HtmlCanvasElement, habitats: bool) -> Result<Self, String> {
        let mut lighting = distributed_game_three::LightingConfig::outdoor();
        lighting.sky = 0xffffff;
        lighting.ground = 0x000000;
        lighting.hemi_intensity = 0.65;
        lighting.sun_color = 0xffffff;
        lighting.sun_intensity = 0.6;
        lighting.sun_position = distributed_game_three::Vec3::new(20.0, 50.0, 15.0);
        let config = RendererConfig {
            fov: 0.8_f64.to_degrees(),
            samples: 4,
            srgb: false,
            lighting,
            orbit_distance: 20.0,
            ..RendererConfig::default()
        };
        let mut gpu = GpuApp::mount(canvas, config)
            .await
            .map_err(|err| err.to_string())?;
        let fog_program = Arc::new(
            gpu.compile_output_shader(RADIAL_FOG)
                .await
                .map_err(|err| err.to_string())?,
        );
        let camera = gpu.camera_node();
        let hemi = gpu.hemi_node();
        let sun = gpu.sun_node();
        let _ = (hemi, sun);

        let mut box_geometry =
            distributed_game_three::three_rs_wasm::geometry::BoxGeometry::build(1.0, 1.0, 1.0)
                .map_err(|err| err.to_string())?;
        box_geometry
            .compute_bounding_sphere()
            .map_err(|err| err.to_string())?;
        let box_geom = Arc::new(box_geometry);
        let sphere_geom = sphere_geometry(12)?;

        let capsule_geom = Arc::new(capsule()?);
        let columns = round_levels(0.5, 0.5, 2.4)?;
        let trees = round_levels(0.8, 0.0, 3.2)?;
        let (grid, environment) = if habitats {
            (None, Some(Environment::new(&mut gpu).await?))
        } else {
            (Some(Arc::new(grid_texture()?)), None)
        };
        let interest_geom = Arc::new(ring(0.998, 1.0, 96)?);
        let swing_geom = Arc::new(disc(
            2.2 + PLAYER_RADIUS as f64,
            -std::f64::consts::PI / 3.0,
            2.0 * std::f64::consts::PI / 3.0,
        )?);
        let mob_round = [round_levels(0.8, 0.0, 2.0)?, round_levels(1.2, 0.48, 2.8)?];
        Ok(Self {
            gpu,
            camera,
            box_geom,
            sphere_geom,
            boulders: [
                sphere_geometry(16)?,
                sphere_geometry(8)?,
                sphere_geometry(4)?,
            ],
            capsule_geom,
            columns,
            trees,
            grid,
            environment,
            sky: Sky::default(),
            fog_program,
            tint: 0,
            interest_geom,
            swing_geom,
            mob_round,
            lod: true,
            lod_counts: [0; 3],
            shake: Vector3::ZERO,
            effects: HashMap::new(),
            effect_pool: EffectPool::default(),
            overlays: HashMap::new(),
            lit_overlays: HashMap::new(),
            beam_geom: Arc::new(cylinder(1.0, 1.0, 1.0, 6)?),
            spark_geom: Arc::new(disc(1.0, 0.0, std::f64::consts::TAU)?),
            materials: HashMap::new(),
            rooms: HashMap::new(),
            bodies: HashMap::new(),
            focus: None,
            follow: Vector3::ZERO,
            // Camera sits south of the player, looking toward +game y.
            orbit_yaw: 0.0,
            orbit_pitch: if habitats {
                0.39
            } else {
                std::f64::consts::FRAC_PI_2 - 0.95
            },
            distance: if habitats { 14.0 } else { 20.0 },
            orbit_pending: Vector3::ZERO,
            first_person: false,
            look_yaw: std::f64::consts::FRAC_PI_2,
            look_pitch: 0.0,
            dragging: None,
            frames: 0,
        })
    }

    fn world(&self, x: f64, up: f64, y: f64) -> Vector3 {
        let (_, rx, ry) = self.focus.unwrap_or((0, 0, 0));
        Vector3::new(
            x - rx as f64 * ROOM_SIZE as f64,
            up,
            -(y - ry as f64 * ROOM_SIZE as f64),
        )
    }

    fn set_focus(&mut self, seed: u32, x: i32, y: i32) -> Result<(), String> {
        if self.focus == Some((seed, x, y)) {
            return Ok(());
        }
        let old = self.focus;
        if let Some((_, ox, oy)) = old {
            self.follow += Vector3::new(
                (ox - x) as f64 * ROOM_SIZE as f64,
                0.0,
                (y - oy) as f64 * ROOM_SIZE as f64,
            );
        }
        self.focus = Some((seed, x, y));
        let mut wanted = HashSet::new();
        for dy in -ROOM_VIEW..=ROOM_VIEW {
            for dx in -ROOM_VIEW..=ROOM_VIEW {
                wanted.insert((x + dx, y + dy));
            }
        }
        let stale: Vec<(i32, i32)> = self
            .rooms
            .keys()
            .copied()
            .filter(|room| {
                !wanted.contains(room) || old.is_some_and(|(previous, _, _)| seed != previous)
            })
            .collect();
        for room in stale {
            if let Some(chunk) = self.rooms.remove(&room) {
                self.gpu
                    .scene_mut()
                    .dispose(chunk.root)
                    .map_err(|err| err.to_string())?;
            }
        }
        for room in wanted {
            if self.rooms.contains_key(&room) {
                continue;
            }
            let chunk = self.build_room(seed, room.0, room.1)?;
            self.rooms.insert(room, chunk);
        }
        for (&(rx, ry), chunk) in &self.rooms {
            self.gpu
                .scene_mut()
                .get_mut(chunk.root)
                .map_err(|err| err.to_string())?
                .position = Vector3::new(
                (rx - x) as f64 * ROOM_SIZE as f64,
                0.0,
                -(ry - y) as f64 * ROOM_SIZE as f64,
            );
        }
        Ok(())
    }

    fn build_room(&mut self, seed: u32, x: i32, y: i32) -> Result<RoomChunk, String> {
        let ctx = PitRoomContext { seed, x, y };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let root = self.gpu.scene_mut().insert(NodeKind::Group);
        {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(root)
                .map_err(|err| err.to_string())?;
            node.name = format!("pit.{x}.{y}");
            node.scale.z = -1.0;
        }
        let floor = mesh_from_terrain(&ground, self.environment.as_ref().map(|_| (&ctx, &layout)))?;
        let biome = BIOMES
            .get(usize::from(layout.biome))
            .copied()
            .unwrap_or(0x8a8f99);
        let (material, plants) = if let Some(environment) = &self.environment {
            (
                Arc::clone(&environment.ground),
                habitat::plants(&ctx, &layout, &ground),
            )
        } else {
            let mut material = MeshPhongMaterial::default();
            material.properties.color = scaled_color(biome, 0.42);
            material.properties.map = self.grid.clone();
            material.properties.vertex_program = Some(Arc::clone(&self.fog_program));
            material.specular = Color::BLACK;
            (Arc::new(Material::Phong(material)), Vec::new())
        };
        let ground_node = self.spawn_material(root, Arc::new(floor), material, Pose::default())?;
        if self.environment.is_some() {
            self.gpu
                .scene_mut()
                .get_mut(ground_node)
                .map_err(|e| e.to_string())?
                .receive_shadow = true;
        }

        let wall_h = WALL_HEIGHT as f64;
        let wall_color = scale_hex(biome, 0.55);
        let open = layout.open;
        if self.environment.is_none() {
            for piece in wall_pieces(open) {
                self.block(
                    root,
                    wall_color,
                    Pose {
                        position: Vector3::new(piece.x, wall_h / 2.0, piece.y),
                        scale: Vector3::new(piece.width, wall_h, piece.depth),
                        ..Pose::default()
                    },
                )?;
            }
        }
        for side in [-1.0, 1.0] {
            let open_across = open & (if side > 0.0 { 4 } else { 8 }) != 0;
            let open_along = open & (if side > 0.0 { 1 } else { 2 }) != 0;
            if !open_across {
                self.block(
                    root,
                    0x4dd0e1,
                    Pose {
                        position: Vector3::new(0.0, 0.04, side * (HALF as f64 - 0.075)),
                        scale: Vector3::new((DOOR_HALF as f64) * 2.0, 0.08, 0.15),
                        ..Pose::default()
                    },
                )?;
            }
            if !open_along {
                self.block(
                    root,
                    0x4dd0e1,
                    Pose {
                        position: Vector3::new(side * (HALF as f64 - 0.075), 0.04, 0.0),
                        scale: Vector3::new(0.15, 0.08, (DOOR_HALF as f64) * 2.0),
                        ..Pose::default()
                    },
                )?;
            }
        }

        let mut lods = Vec::new();
        if self.environment.is_none() {
            for obstacle in &layout.obstacles {
                let base = sample_height(&ground, obstacle.x, obstacle.y) as f64;
                let r = obstacle.r as f64;
                let (levels, color, height, scale) = match obstacle.look {
                    1 => (
                        &self.boulders,
                        0x6e6a62,
                        r * 0.55,
                        Vector3::new(r * 2.0, r * 1.3, r * 2.0),
                    ),
                    2 => (
                        &self.trees,
                        0x2f6b3a,
                        1.6,
                        Vector3::new(r * 1.25, 1.0, r * 1.25),
                    ),
                    3 => {
                        self.block(
                            root,
                            0x7fe3ff,
                            Pose {
                                position: Vector3::new(
                                    obstacle.x as f64,
                                    base + r,
                                    obstacle.y as f64,
                                ),
                                scale: Vector3::new(r * 1.4, r * 2.0, r * 1.4),
                                yaw: 0.6,
                            },
                        )?;
                        continue;
                    }
                    _ => (
                        &self.columns,
                        0x5d5566,
                        1.2,
                        Vector3::new(r * 2.0, 1.0, r * 2.0),
                    ),
                };
                let levels = levels.clone();
                let material = self.material(color);
                let position = Vector3::new(obstacle.x as f64, base + height, obstacle.y as f64);
                let node = self.spawn_material(
                    root,
                    Arc::clone(&levels[0]),
                    material,
                    Pose {
                        position,
                        scale,
                        ..Pose::default()
                    },
                )?;
                lods.push(LodMesh {
                    node,
                    levels,
                    level: 0,
                });
            }
        }
        for hole in &layout.holes {
            let width = (hole.x1 - hole.x0) as f64;
            let depth = (hole.y1 - hole.y0) as f64;
            self.block(
                root,
                0x07050a,
                Pose {
                    position: Vector3::new(
                        (hole.x0 + hole.x1) as f64 * 0.5,
                        -2.0,
                        (hole.y0 + hole.y1) as f64 * 0.5,
                    ),
                    scale: Vector3::new(width, 4.0, depth),
                    ..Pose::default()
                },
            )?;
        }
        if self.environment.is_none() {
            for platform in &layout.platforms {
                let width = (platform.x1 - platform.x0) as f64;
                let depth = (platform.y1 - platform.y0) as f64;
                let (bottom, top) = if platform.height > 0.0 {
                    (0.0, (platform.height as f64))
                } else {
                    (-4.0, 0.0)
                };
                self.block(
                    root,
                    0x8c7f6a,
                    Pose {
                        position: Vector3::new(
                            (platform.x0 + platform.x1) as f64 * 0.5,
                            (bottom + top) / 2.0,
                            (platform.y0 + platform.y1) as f64 * 0.5,
                        ),
                        scale: Vector3::new(width, (top - bottom).max(0.05), depth),
                        ..Pose::default()
                    },
                )?;
            }
            for ramp in &layout.ramps {
                let geometry = Arc::new(wedge(ramp)?);
                let color = if ramp.degrees > 45 {
                    0xb5653b
                } else {
                    0x9a9384
                };
                self.spawn(root, geometry, color, Pose::default())?;
            }
        }
        Ok(RoomChunk {
            context: ctx,
            landscape: None,
            plants,
            cover: None,
            root,
            terrain: ground,
            lods,
        })
    }

    fn sync(&mut self, json: &str, dt_ms: f64) -> Result<(), String> {
        let drawn: Vec<Drawn> = serde_json::from_str(json).map_err(|err| err.to_string())?;
        let mut seen = HashSet::new();
        for entity in drawn {
            if entity.kind != "player" && entity.kind != "mob" && entity.kind != "ghost" {
                continue;
            }
            seen.insert(entity.k.clone());
            self.upsert(entity, dt_ms)?;
        }
        let stale: Vec<String> = self
            .bodies
            .keys()
            .filter(|key| !seen.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            if let Some(body) = self.bodies.remove(&key) {
                self.gpu
                    .scene_mut()
                    .dispose(body.root)
                    .map_err(|err| err.to_string())?;
            }
        }
        Ok(())
    }

    fn upsert(&mut self, entity: Drawn, dt_ms: f64) -> Result<(), String> {
        let mob = entity.kind == "mob";
        let ghost = entity.kind == "ghost";
        let detailed = self.environment.is_some() && !ghost;
        let color = if detailed && mob {
            mob_color(entity.tier)
        } else if mob {
            mix_hex(mob_color(entity.tier), self.tint)
        } else if ghost {
            0xffffff
        } else if entity.dead {
            0x555555
        } else if entity.mine {
            0x6cc4ff
        } else {
            0xf2a65a
        };
        let appearance = format!("{}:{}:{}", entity.kind, entity.tier, color);
        let rebuild = self
            .bodies
            .get(&entity.k)
            .is_none_or(|body| body.appearance != appearance);
        let height = if mob { mob_height(entity.tier) } else { 1.8 };
        if rebuild {
            if let Some(previous) = self.bodies.remove(&entity.k) {
                self.gpu
                    .scene_mut()
                    .dispose(previous.root)
                    .map_err(|err| err.to_string())?;
            }
            let root = self.gpu.scene_mut().insert(NodeKind::Group);
            let (geometry, scale) = if let Some(env) = self.environment.as_mut().filter(|_| !ghost)
            {
                (
                    env.actor(mob, if mob { entity.tier } else { 0 }, color)?,
                    Vector3::ONE,
                )
            } else if mob {
                let r = mob_radius(entity.tier);
                if entity.tier >= 3 {
                    (
                        Arc::clone(&self.mob_round[usize::from(entity.tier == 4)][0]),
                        Vector3::ONE,
                    )
                } else {
                    (
                        Arc::clone(&self.box_geom),
                        Vector3::new(r * 2.0, height, r * 2.0),
                    )
                }
            } else {
                (Arc::clone(&self.capsule_geom), Vector3::ONE)
            };
            let material = if ghost {
                let mut mat = MeshBasicMaterial::default();
                mat.properties.color = palette(0xa3c4d6);
                mat.properties.opacity = 0.16;
                mat.properties.depth_write = false;
                mat.properties.transparent = true;
                mat.properties.wireframe = true;
                mat.properties.vertex_program = Some(Arc::clone(&self.fog_program));
                Arc::new(Material::Basic(mat))
            } else if let Some(env) = &self.environment {
                Arc::clone(&env.stone)
            } else {
                self.material(color)
            };
            let mesh = self.spawn_material(
                root,
                geometry,
                material,
                Pose {
                    scale,
                    position: Vector3::new(0.0, if detailed { 0. } else { height / 2.0 }, 0.0),
                    ..Pose::default()
                },
            )?;
            let (nose, blade, swing) = if !mob && !ghost {
                let mat = self.material(0xe8eef7);
                let nose = if detailed {
                    None
                } else {
                    Some(self.spawn_material(
                        root,
                        Arc::clone(&self.box_geom),
                        Arc::clone(&mat),
                        Pose {
                            scale: Vector3::new(0.35, 0.15, 0.2),
                            ..Pose::default()
                        },
                    )?)
                };
                let (blade_geom, blade_mat, pose) = if let Some(env) = &self.environment {
                    (
                        Arc::clone(&env.sword),
                        Arc::clone(&env.stone),
                        Pose::default(),
                    )
                } else {
                    (
                        Arc::clone(&self.box_geom),
                        mat,
                        Pose {
                            scale: Vector3::new(1.6, 0.08, 0.14),
                            ..Pose::default()
                        },
                    )
                };
                let blade = self.spawn_material(root, blade_geom, blade_mat, pose)?;
                let swing_mat = self.lit_overlay(0x4da3ff, 0.3);
                let swing = self.spawn_material(
                    root,
                    Arc::clone(&self.swing_geom),
                    swing_mat,
                    Pose::default(),
                )?;
                (nose, Some(blade), Some(swing))
            } else {
                (None, None, None)
            };
            let tele = if mob {
                let geom = Arc::new(disc(1.0, 0.0, std::f64::consts::TAU)?);
                let outline_mat = self.lit_overlay(0xff3b3b, 0.25);
                let fill_mat = self.lit_overlay(0xff3b3b, 0.45);
                let outline =
                    self.spawn_material(root, Arc::clone(&geom), outline_mat, Pose::default())?;
                let fill = self.spawn_material(root, geom, fill_mat, Pose::default())?;
                Some((outline, fill))
            } else {
                None
            };
            let bar = if ghost {
                None
            } else {
                let group = self.gpu.scene_mut().insert(NodeKind::Group);
                self.gpu
                    .scene_mut()
                    .add(root, group)
                    .map_err(|err| err.to_string())?;
                let back_mat = self.material(0x1b1b1b);
                self.spawn_material(
                    group,
                    Arc::clone(&self.box_geom),
                    back_mat,
                    Pose {
                        scale: Vector3::new(1.2, 0.14, 0.02),
                        ..Pose::default()
                    },
                )?;
                let fill_mat = self.lit_overlay(if mob { 0xe04848 } else { 0x4caf50 }, 1.0);
                let fill = self.spawn_material(
                    group,
                    Arc::clone(&self.box_geom),
                    fill_mat,
                    Pose::default(),
                )?;
                Some((group, fill))
            };
            let ring = if entity.mine && !ghost {
                let ring_mat = self.overlay_material(0x6cc4ff, opacity_step(0.65));
                Some(self.spawn_material(
                    root,
                    Arc::clone(&self.interest_geom),
                    ring_mat,
                    Pose::default(),
                )?)
            } else {
                None
            };
            self.bodies.insert(
                entity.k.clone(),
                Body {
                    root,
                    mesh,
                    nose,
                    blade,
                    swing,
                    tele,
                    bar,
                    ring,
                    appearance,
                    last_xz: None,
                    stride: 0.,
                    movement: 0.,
                    hp_shown: entity.hp / 100.0,
                    lod_level: (!detailed && mob && entity.tier >= 3).then_some(0),
                    slam: None,
                },
            );
        }
        let base = if mob {
            self.rooms
                .get(&(entity.rx, entity.ry))
                .map(|r| sample_height(&r.terrain, entity.x, entity.y) as f64)
                .unwrap_or(0.0)
        } else {
            entity.z as f64
        };
        let position = self.world(
            entity.rx as f64 * ROOM_SIZE as f64 + entity.x as f64,
            base,
            entity.ry as f64 * ROOM_SIZE as f64 + entity.y as f64,
        );
        let eye = self
            .gpu
            .scene_mut()
            .get(self.camera)
            .map_err(|err| err.to_string())?
            .position;
        let body = self
            .bodies
            .get_mut(&entity.k)
            .ok_or_else(|| format!("missing body {}", entity.k))?;
        let root = self
            .gpu
            .scene_mut()
            .get_mut(body.root)
            .map_err(|err| err.to_string())?;
        root.position = position;
        root.visible = true;
        let hide = entity.mine && self.first_person;
        let mesh = self
            .gpu
            .scene_mut()
            .get_mut(body.mesh)
            .map_err(|err| err.to_string())?;
        mesh.cast_shadow = detailed;
        mesh.receive_shadow = detailed;
        mesh.visible = !hide;
        // Drive footfall from distance in room coordinates. A rebase or a
        // correction must never spin the animation through an entire stride.
        if detailed {
            let xz = (entity.x, entity.y);
            let travel = body
                .last_xz
                .replace(xz)
                .map_or(0., |(x, z)| (x - xz.0).hypot(z - xz.1) as f64);
            let dt = dt_ms.clamp(1., 100.) * 0.001;
            let travel = travel.min(9. * dt);
            let pace = (travel / (3. * dt)).min(1.);
            body.movement += (pace - body.movement) * (1. - (-14. * dt).exp());
            body.stride = (body.stride + travel * 2.65) % std::f64::consts::TAU;
            mesh.position.y = body.movement * body.stride.sin().abs() * height * 0.048;
        }
        mesh.quaternion = Quaternion::from_rotation_y(entity.face as f64);
        if detailed {
            mesh.quaternion *=
                Quaternion::from_rotation_x(0.055 * body.stride.cos() * body.movement)
                    * Quaternion::from_rotation_z(-0.072 * body.movement);
        }
        if mob {
            let tele = if entity.state == 2 {
                1.0 + 0.15 * entity.tele / 255.0
            } else {
                1.0
            };
            if detailed {
                mesh.scale = Vector3::splat(tele);
            } else if entity.tier >= 3 {
                mesh.scale = Vector3::splat(tele);
                let level = lod_level(
                    body.lod_level.unwrap_or(0),
                    eye.distance(position),
                    self.lod,
                );
                body.lod_level = Some(level);
                if let NodeKind::Mesh(m) = &mut mesh.kind {
                    m.geometry = Arc::clone(&self.mob_round[usize::from(entity.tier == 4)][level]);
                }
            } else {
                mesh.scale = Vector3::new(
                    mob_radius(entity.tier) * 2.0,
                    height,
                    mob_radius(entity.tier) * 2.0,
                ) * tele;
            }
        }
        let face = entity.face as f64;
        if let Some(nose) = body.nose {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(nose)
                .map_err(|err| err.to_string())?;
            node.visible = !hide && !entity.dead;
            node.position = Vector3::new(face.cos() * 0.5, 1.3, -face.sin() * 0.5);
            node.quaternion = Quaternion::from_rotation_y(face);
        }
        if let Some(blade) = body.blade {
            let sweep = if entity.swing > 0 {
                ((6.0 - entity.swing as f64) / 6.0) * 2.0 * std::f64::consts::PI / 3.0
                    - std::f64::consts::PI / 3.0
            } else {
                -std::f64::consts::PI / 2.5
            };
            let a = face + sweep;
            let node = self
                .gpu
                .scene_mut()
                .get_mut(blade)
                .map_err(|err| err.to_string())?;
            node.visible = !entity.dead;
            node.position = Vector3::new(a.cos() * 0.8, 1.0, -a.sin() * 0.8);
            node.quaternion = Quaternion::from_rotation_y(a);
        }
        if let Some(swing) = body.swing {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(swing)
                .map_err(|err| err.to_string())?;
            node.visible = entity.swing > 0 && !entity.dead;
            node.position.y = 0.05 - base;
            node.quaternion = Quaternion::from_rotation_y(face);
        }
        if let Some((outline, fill)) = body.tele {
            let winding = entity.state == 2;
            let seed = self.focus.map(|f| f.0).unwrap_or(0);
            let patch = FloorPatch {
                seed,
                room_x: entity.rx,
                room_y: entity.ry,
                x: entity.x,
                y: entity.y,
                radius: entity.tele_radius as f32,
                rings: SLAM_RINGS as u8,
                segments: SLAM_SEGMENTS as u8,
            };
            for handle in [outline, fill] {
                self.gpu
                    .scene_mut()
                    .get_mut(handle)
                    .map_err(|err| err.to_string())?
                    .visible = winding;
            }
            if winding {
                let changed = body
                    .slam
                    .as_ref()
                    .is_none_or(|area| !area.matches(&patch, base));
                if changed {
                    let area = SlamArea {
                        heights: floor_patch(&patch),
                        patch,
                        base,
                        progress: -1.0,
                    };
                    let geom = area.geometry(1.0, 0.05)?;
                    if let NodeKind::Mesh(mesh) = &mut self
                        .gpu
                        .scene_mut()
                        .get_mut(outline)
                        .map_err(|err| err.to_string())?
                        .kind
                    {
                        mesh.geometry = Arc::new(geom);
                    }
                    body.slam = Some(area);
                }
                if let Some(area) = &mut body.slam {
                    let progress = (entity.tele / 255.0).max(0.05);
                    if (progress - area.progress).abs() > 0.001 {
                        let geom = area.geometry(progress, 0.06)?;
                        if let NodeKind::Mesh(mesh) = &mut self
                            .gpu
                            .scene_mut()
                            .get_mut(fill)
                            .map_err(|err| err.to_string())?
                            .kind
                        {
                            mesh.geometry = Arc::new(geom);
                        }
                        area.progress = progress;
                    }
                }
            } else {
                body.slam = None;
            }
        }
        if let Some((bar, fill)) = body.bar {
            let target = if entity.dead {
                0.0
            } else {
                (entity.hp / 100.0).clamp(0.0, 1.0)
            };
            body.hp_shown += (target - body.hp_shown) * (1.0 - (-dt_ms / 90.0).exp());
            let node = self
                .gpu
                .scene_mut()
                .get_mut(bar)
                .map_err(|err| err.to_string())?;
            node.position.y = if mob { height + 0.35 } else { 2.05 };
            node.visible = !hide
                && !(detailed && entity.mine)
                && (!detailed || !mob || target < 0.999 || entity.state == 2);
            let node = self
                .gpu
                .scene_mut()
                .get_mut(fill)
                .map_err(|err| err.to_string())?;
            node.position = Vector3::new(-0.58 + 0.58 * body.hp_shown, 0.0, 0.02);
            node.scale = Vector3::new((1.16 * body.hp_shown).max(0.001), 0.1, 0.02);
            node.visible = body.hp_shown > 0.002;
        }
        if let Some(ring) = body.ring {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(ring)
                .map_err(|err| err.to_string())?;
            node.visible = entity.interest > 0.0;
            node.scale = Vector3::splat(entity.interest);
            node.position.y = 0.03 - base;
        }
        Ok(())
    }

    fn sync_effects(&mut self, json: &str) -> Result<(), String> {
        let rows: Vec<EffectRow> = serde_json::from_str(json).map_err(|err| err.to_string())?;
        let seen: HashSet<_> = rows
            .iter()
            .filter(|row| !row.points.is_empty())
            .map(|row| row.id.as_str())
            .collect();
        // Recover expired slots before acquiring new ones, even if a burst of
        // shots expires and another arrives in the very same frame.
        let stale: Vec<_> = self
            .effects
            .keys()
            .filter(|id| !seen.contains(id.as_str()))
            .cloned()
            .collect();
        for id in stale {
            if let Some(effect) = self.effects.remove(&id) {
                self.release_effect(effect.slot)?;
            }
        }
        for row in rows {
            let Some(first) = row.points.first() else {
                continue;
            };
            let kind = row.kind();
            let key = (row.color, row.radius.to_bits(), row.born.to_bits());
            let opacity = opacity_step(row.opacity);
            let origin = self.world(first[0], first[2], first[1]);
            let mut effect = match self.effects.remove(&row.id) {
                Some(effect) if effect.slot.kind == kind => effect,
                previous => {
                    if let Some(effect) = previous {
                        self.release_effect(effect.slot)?;
                    }
                    Effect {
                        slot: self.take_effect(kind)?,
                        key: None,
                        opacity,
                    }
                }
            };
            if effect.key != Some(key) {
                self.configure_effect(&mut effect.slot, &row, opacity)?;
                effect.key = Some(key);
                effect.opacity = opacity;
            } else if effect.opacity != opacity {
                let material = self.overlay_material(row.color, opacity);
                for &mesh in &effect.slot.meshes {
                    let node = self
                        .gpu
                        .scene_mut()
                        .get_mut(mesh)
                        .map_err(|err| err.to_string())?;
                    if node.visible {
                        if let NodeKind::Mesh(mesh) = &mut node.kind {
                            mesh.materials[0] = Arc::clone(&material);
                        }
                    }
                }
                effect.opacity = opacity;
            }
            self.gpu
                .scene_mut()
                .get_mut(effect.slot.root)
                .map_err(|err| err.to_string())?
                .position = origin;
            self.effects.insert(row.id, effect);
        }
        Ok(())
    }

    fn take_effect(&mut self, kind: EffectKind) -> Result<EffectSlot, String> {
        let slot = if let Some(slot) = self.effect_pool.free[kind.index()].pop() {
            self.effect_pool.reused += 1;
            slot
        } else {
            self.effect_pool.created += 1;
            EffectSlot {
                root: self.gpu.scene_mut().insert(NodeKind::Group),
                meshes: Vec::new(),
                kind,
            }
        };
        self.gpu
            .scene_mut()
            .get_mut(slot.root)
            .map_err(|err| err.to_string())?
            .visible = true;
        Ok(slot)
    }

    fn release_effect(&mut self, slot: EffectSlot) -> Result<(), String> {
        let free = &mut self.effect_pool.free[slot.kind.index()];
        // Retain the normal peak, as the Babylon pools do, but never retain
        // an unbounded number of nodes after a multiplayer burst.
        if free.len() >= slot.kind.retained() {
            self.gpu
                .scene_mut()
                .dispose(slot.root)
                .map_err(|err| err.to_string())?;
        } else {
            self.gpu
                .scene_mut()
                .get_mut(slot.root)
                .map_err(|err| err.to_string())?
                .visible = false;
            free.push(slot);
        }
        Ok(())
    }

    fn configure_effect(
        &mut self,
        slot: &mut EffectSlot,
        row: &EffectRow,
        opacity: u8,
    ) -> Result<(), String> {
        let material = if slot.kind == EffectKind::Marker {
            self.lit_overlay(row.color, 1.0)
        } else {
            self.overlay_material(row.color, opacity)
        };
        let geometry = match slot.kind {
            EffectKind::Beam => Arc::clone(&self.beam_geom),
            EffectKind::Spark => Arc::clone(&self.spark_geom),
            EffectKind::Marker => Arc::clone(&self.sphere_geom),
        };
        let mut poses = Vec::new();
        if slot.kind == EffectKind::Beam {
            let first = row.points[0];
            let local = |point: [f64; 3]| {
                Vector3::new(
                    point[0] - first[0],
                    point[2] - first[2],
                    first[1] - point[1],
                )
            };
            for pair in row.points.windows(2) {
                let (a, b) = (local(pair[0]), local(pair[1]));
                let length = a.distance(b);
                if length < 0.0001 {
                    continue;
                }
                poses.push((
                    (a + b) / 2.0,
                    Vector3::new(row.radius, length, row.radius),
                    Quaternion::from_rotation_arc(Vector3::Y, (b - a) / length),
                ));
            }
        } else {
            let (position, rotation) = if let Some(n) = row.normal {
                let normal = Vector3::new(n[0], n[2], -n[1]).normalize_or_zero();
                if normal.length_squared() > 0.0 {
                    (
                        normal * 0.02,
                        Quaternion::from_rotation_arc(Vector3::Y, normal),
                    )
                } else {
                    (Vector3::ZERO, Quaternion::IDENTITY)
                }
            } else {
                (Vector3::ZERO, Quaternion::IDENTITY)
            };
            let size = if slot.kind == EffectKind::Spark {
                row.radius
            } else {
                row.radius * 2.0
            };
            poses.push((position, Vector3::splat(size), rotation));
        }
        while slot.meshes.len() < poses.len() {
            let handle = self.spawn_material(
                slot.root,
                Arc::clone(&geometry),
                Arc::clone(&material),
                Pose::default(),
            )?;
            slot.meshes.push(handle);
            self.effect_pool.meshes += 1;
        }
        for (i, &handle) in slot.meshes.iter().enumerate() {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(handle)
                .map_err(|err| err.to_string())?;
            node.visible = i < poses.len();
            if let Some(&(position, scale, rotation)) = poses.get(i) {
                node.position = position;
                node.scale = scale;
                node.quaternion = rotation;
                if let NodeKind::Mesh(mesh) = &mut node.kind {
                    mesh.materials[0] = Arc::clone(&material);
                }
            }
        }
        Ok(())
    }

    fn overlay_material(&mut self, color: u32, opacity: u8) -> Arc<Material> {
        let program = &self.fog_program;
        Arc::clone(self.overlays.entry((color, opacity)).or_insert_with(|| {
            let mut material = MeshBasicMaterial::default();
            overlay_properties(
                &mut material.properties,
                color,
                opacity as f64 / OPACITY_STEPS as f64,
                program,
            );
            Arc::new(Material::Basic(material))
        }))
    }

    fn lit_overlay(&mut self, color: u32, opacity: f64) -> Arc<Material> {
        let program = &self.fog_program;
        // Authored fixed alpha values have at most two decimal places.
        let key = (color, (opacity * 100.0).round() as u8);
        Arc::clone(self.lit_overlays.entry(key).or_insert_with(|| {
            let mut material = MeshPhongMaterial::default();
            overlay_properties(&mut material.properties, color, opacity, program);
            material.emissive = palette(color);
            material.specular = Color::BLACK;
            Arc::new(Material::Phong(material))
        }))
    }

    fn render_frame(&mut self, dt_ms: f64) -> Result<(), String> {
        self.advance_orbit(dt_ms);
        self.resize()?;
        self.place_camera()?;
        if let Some(env) = &mut self.environment {
            env.advance(
                &mut self.gpu,
                dt_ms,
                self.sky,
                if self.first_person {
                    0.
                } else {
                    self.distance as f32
                },
            )?;
        }
        self.update_lods()?;
        let camera_position = self
            .gpu
            .scene_mut()
            .get(self.camera)
            .map_err(|err| err.to_string())?
            .position;
        for body in self.bodies.values() {
            if let Some((bar, _)) = body.bar {
                self.gpu
                    .scene_mut()
                    .look_at(bar, camera_position)
                    .map_err(|err| err.to_string())?;
            }
        }
        let sky = self.sky;
        self.gpu.scene_mut().background = sky.color;
        let offset = if self.first_person { 0. } else { self.distance };
        let near = sky.clear_m + offset;
        self.gpu.scene_mut().fog = Some(Fog::Linear {
            color: sky.color,
            near,
            far: if self.environment.is_some() {
                (near + sky.fade_m).min(offset + 49.)
            } else {
                near + sky.fade_m
            },
        });
        let hemi = self.gpu.hemi_node();
        let sun = self.gpu.sun_node();
        if let NodeKind::Light(Light::Hemisphere {
            sky: color,
            ground,
            intensity,
            ..
        }) = &mut self
            .gpu
            .scene_mut()
            .get_mut(hemi)
            .map_err(|err| err.to_string())?
            .kind
        {
            if self.environment.is_some() {
                *color = palette(0xc2ddff);
                *ground = palette(0x8b7063);
                *intensity = std::f64::consts::PI * (0.68 + 0.2 * sky.light);
            } else {
                *color = sky.tint;
                *intensity = std::f64::consts::PI * 0.65 * sky.light;
            }
        }
        if let NodeKind::Light(Light::Directional {
            color, intensity, ..
        }) = &mut self
            .gpu
            .scene_mut()
            .get_mut(sun)
            .map_err(|err| err.to_string())?
            .kind
        {
            if let Some(env) = &self.environment {
                *color = palette(0xffdfac);
                *intensity =
                    std::f64::consts::PI * (1.4 - 0.64 * env.air.rain as f64) * sky.light.max(0.7);
            } else {
                *color = sky.tint;
                *intensity = std::f64::consts::PI * 0.6 * sky.light;
            }
        }
        self.gpu.present().map_err(|err| err.to_string())?;
        self.frames = self.gpu.frames();
        Ok(())
    }

    fn update_lods(&mut self) -> Result<(), String> {
        let eye = self
            .gpu
            .scene_mut()
            .get(self.camera)
            .map_err(|err| err.to_string())?
            .position;
        self.lod_counts = [0; 3];
        for room in self.rooms.values_mut() {
            let root = self
                .gpu
                .scene_mut()
                .get(room.root)
                .map_err(|err| err.to_string())?
                .position;
            if let Some(env) = &self.environment {
                room.update_landscape(&mut self.gpu, env, self.follow - root)?;
                room.update_cover(&mut self.gpu, &env.cover, eye - root)?;
            }
            for prop in &mut room.lods {
                let node = self
                    .gpu
                    .scene_mut()
                    .get_mut(prop.node)
                    .map_err(|err| err.to_string())?;
                let position =
                    root + Vector3::new(node.position.x, node.position.y, -node.position.z);
                let level = lod_level(prop.level, eye.distance(position), self.lod);
                self.lod_counts[level] += 1;
                if level != prop.level {
                    prop.level = level;
                    if let NodeKind::Mesh(mesh) = &mut node.kind {
                        mesh.geometry = Arc::clone(&prop.levels[level]);
                    }
                }
            }
        }
        for body in self.bodies.values() {
            if let Some(level) = body.lod_level {
                self.lod_counts[level] += 1;
            }
        }
        Ok(())
    }

    fn resize(&mut self) -> Result<(), String> {
        self.gpu.resize_to_canvas().map_err(|err| err.to_string())
    }

    fn place_camera(&mut self) -> Result<(), String> {
        let (width, height) = (self.gpu.size().0, self.gpu.size().1);
        if let NodeKind::Camera(Camera::Perspective(camera)) = &mut self
            .gpu
            .scene_mut()
            .get_mut(self.camera)
            .map_err(|err| err.to_string())?
            .kind
        {
            camera.aspect = (width as f64) / (height as f64).max(1.0);
            camera.fov = if self.first_person { 1.2_f64 } else { 0.8_f64 }.to_degrees();
        }
        let target = if self.first_person {
            self.follow
        } else {
            Vector3::new(
                self.follow.x,
                if self.environment.is_some() {
                    self.follow.y - 0.45
                } else {
                    0.0
                },
                self.follow.z,
            )
        };
        if self.first_person {
            let eye = target + Vector3::new(0.0, EYE - 1.2, 0.0);
            let flat = self.look_pitch.cos();
            let dir = Vector3::new(
                self.look_yaw.cos() * flat,
                self.look_pitch.sin(),
                -self.look_yaw.sin() * flat,
            );
            self.gpu
                .scene_mut()
                .get_mut(self.camera)
                .map_err(|err| err.to_string())?
                .position = eye;
            self.gpu
                .scene_mut()
                .look_at(self.camera, eye + dir)
                .map_err(|err| err.to_string())?;
        } else {
            let horizontal = self.distance * self.orbit_pitch.cos();
            let offset = Vector3::new(
                horizontal * self.orbit_yaw.sin(),
                self.distance * self.orbit_pitch.sin(),
                horizontal * self.orbit_yaw.cos(),
            );
            self.gpu
                .scene_mut()
                .get_mut(self.camera)
                .map_err(|err| err.to_string())?
                .position = target + offset;
            self.gpu
                .scene_mut()
                .look_at(self.camera, target)
                .map_err(|err| err.to_string())?;
        }
        let camera = self
            .gpu
            .scene_mut()
            .get_mut(self.camera)
            .map_err(|err| err.to_string())?;
        camera.position += camera.quaternion * Vector3::new(self.shake.x, self.shake.y, 0.0);
        camera.quaternion *= Quaternion::from_rotation_z(self.shake.z);
        Ok(())
    }

    fn forward(&self) -> (f64, f64) {
        if self.first_person {
            let x = self.look_yaw.cos();
            let y = self.look_yaw.sin();
            let length = x.hypot(y).max(1e-6);
            (x / length, y / length)
        } else {
            let horizontal = self.orbit_pitch.cos();
            let x = -horizontal * self.orbit_yaw.sin();
            let y = horizontal * self.orbit_yaw.cos();
            let length = x.hypot(y).max(1e-6);
            (x / length, y / length)
        }
    }

    fn aim(&self) -> (f64, f64) {
        if self.first_person {
            (self.look_yaw, self.look_pitch)
        } else {
            let (x, y) = self.forward();
            (y.atan2(x), 0.0)
        }
    }

    fn set_view(&mut self, view: &str) {
        let first = view == "first";
        if first && !self.first_person {
            let (x, y) = self.forward();
            self.look_yaw = y.atan2(x);
            self.look_pitch = 0.0;
        }
        if !first && self.first_person {
            self.orbit_yaw = (-self.look_yaw.cos()).atan2(self.look_yaw.sin());
        }
        if first != self.first_person {
            self.orbit_pending = Vector3::ZERO;
        }
        self.first_person = first;
    }

    fn look(&mut self, dx: f64, dy: f64) {
        if self.first_person {
            self.look_yaw -= dx * 0.0025;
            self.look_pitch = (self.look_pitch - dy * 0.0025).clamp(-1.3, 1.3);
        } else {
            self.orbit_yaw -= dx * 0.005;
            self.orbit_pitch =
                (self.orbit_pitch + dy * 0.005).clamp(std::f64::consts::FRAC_PI_2 - 1.45, 1.55);
        }
    }

    // Babylon's ArcRotate pointer sensitivity is 1/1000 rad/pixel with
    // a 0.9 inertia factor at 60Hz. Keep the outstanding displacement in
    // world units so the same gesture feels the same at 60 or 120Hz.
    fn drag(&mut self, dx: f64, dy: f64) {
        self.orbit_pending.x -= dx * 0.01;
        self.orbit_pending.y += dy * 0.01;
    }

    fn zoom(&mut self, delta: f64) {
        if self.first_person || delta == 0.0 {
            return;
        }
        // Babylon wheelDeltaPercentage=0.02, with its inward radius
        // estimate to avoid accumulating too much zoom across rapid events.
        let amount = -delta * 0.0002;
        let mut impulse = if amount > 0.0 {
            self.distance * amount / 1.02
        } else {
            self.distance * amount * 1.02
        };
        if impulse > 0.0 {
            let target = (self.distance + self.orbit_pending.z - impulse / 0.1).max(0.0);
            impulse = target * amount / 1.02;
        }
        self.orbit_pending.z =
            (self.orbit_pending.z - impulse / 0.1).clamp(6.0 - self.distance, 60.0 - self.distance);
    }

    fn advance_orbit(&mut self, dt_ms: f64) {
        if self.first_person {
            return;
        }
        let step = self.orbit_pending * (1.0 - 0.9_f64.powf(dt_ms * 60.0 / 1000.0));
        self.orbit_pending -= step;
        self.orbit_yaw += step.x;
        let pitch = self.orbit_pitch + step.y;
        self.orbit_pitch = pitch.clamp(
            std::f64::consts::FRAC_PI_2 - 1.45,
            std::f64::consts::FRAC_PI_2 - 0.01,
        );
        if self.orbit_pitch != pitch {
            self.orbit_pending.y = 0.0;
        }
        self.distance = (self.distance + step.z).clamp(6.0, 60.0);
    }

    fn material(&mut self, hex: u32) -> Arc<Material> {
        if let Some(found) = self.materials.get(&hex) {
            return Arc::clone(found);
        }
        let mut standard = MeshPhongMaterial::default();
        standard.properties.color = palette(hex);
        standard.properties.vertex_program = Some(Arc::clone(&self.fog_program));
        standard.shininess = 64.0;
        // three-rs normalizes the Blinn-Phong lobe; Babylon uses a simple
        // pow(N.H, power) specular response. Compensate the normalization.
        standard.specular = Color(Vector3::splat(0.1 * 8.0 / (standard.shininess + 2.0)));
        if hex == 0x4dd0e1 {
            standard.emissive = palette(hex);
            standard.properties.opacity = 0.55;
            standard.properties.transparent = true;
            standard.properties.depth_write = false;
        } else if hex == 0x7fe3ff {
            standard.emissive = palette(0x2a6f88);
            standard.properties.opacity = 0.85;
            standard.properties.transparent = true;
            standard.properties.depth_write = false;
        } else if hex == 0xe8eef7 {
            standard.emissive = Color::linear(0.6, 0.6, 0.7);
        } else if hex == 0x555555 {
            standard.properties.opacity = 0.4;
            standard.properties.transparent = true;
            standard.properties.depth_write = false;
        } else if hex == 0x9a9384 || hex == 0xb5653b {
            standard.properties.side = Side::Double;
            standard.specular = Color::BLACK;
        } else if hex == 0x07050a {
            standard.properties.side = Side::Back;
            standard.specular = Color::BLACK;
        }
        let material = Arc::new(Material::Phong(standard));
        self.materials.insert(hex, Arc::clone(&material));
        material
    }

    fn block(&mut self, parent: Object3D, color: u32, pose: Pose) -> Result<(), String> {
        self.spawn(parent, Arc::clone(&self.box_geom), color, pose)
    }

    fn spawn(
        &mut self,
        parent: Object3D,
        geometry: Arc<BufferGeometry>,
        color: u32,
        pose: Pose,
    ) -> Result<(), String> {
        let material = self.material(color);
        self.spawn_material(parent, geometry, material, pose)
            .map(|_| ())
    }

    fn spawn_material(
        &mut self,
        parent: Object3D,
        geometry: Arc<BufferGeometry>,
        material: Arc<Material>,
        pose: Pose,
    ) -> Result<Object3D, String> {
        let handle = self
            .gpu
            .scene_mut()
            .insert(NodeKind::Mesh(Mesh::new(geometry, material)));
        self.gpu
            .scene_mut()
            .add(parent, handle)
            .map_err(|err| err.to_string())?;
        let node = self
            .gpu
            .scene_mut()
            .get_mut(handle)
            .map_err(|err| err.to_string())?;
        node.position = pose.position;
        node.scale = pose.scale;
        node.quaternion = Quaternion::from_rotation_y(pose.yaw);
        Ok(handle)
    }
}

#[derive(Clone, Copy)]
struct Pose {
    position: Vector3,
    scale: Vector3,
    yaw: f64,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: Vector3::ZERO,
            scale: Vector3::ONE,
            yaw: 0.0,
        }
    }
}

const BIOMES: [u32; 4] = [0x8a8f99, 0xc9a86a, 0x3f7d4e, 0x7fbf6a];

// Combat overlays share their geometries, a bounded set of normal peak
// slots, and cached fade materials. Quantization avoids allocating a new
// material for the same color every rendered frame.
const OPACITY_STEPS: u8 = 64;
fn opacity_step(opacity: f64) -> u8 {
    (opacity.clamp(0.0, 1.0) * OPACITY_STEPS as f64).round() as u8
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EffectKind {
    Beam,
    Spark,
    Marker,
}
impl EffectKind {
    fn index(self) -> usize {
        match self {
            Self::Beam => 0,
            Self::Spark => 1,
            Self::Marker => 2,
        }
    }
    fn retained(self) -> usize {
        [16, 24, 12][self.index()]
    }
}
#[derive(Default)]
struct EffectPool {
    free: [Vec<EffectSlot>; 3],
    created: u32,
    reused: u32,
    meshes: u32,
}
struct EffectSlot {
    root: Object3D,
    meshes: Vec<Object3D>,
    kind: EffectKind,
}
struct Effect {
    slot: EffectSlot,
    key: Option<(u32, u64, u64)>,
    opacity: u8,
}

#[derive(Deserialize)]
struct EffectRow {
    id: String,
    points: Vec<[f64; 3]>,
    color: u32,
    radius: f64,
    born: f64,
    opacity: f64,
    normal: Option<[f64; 3]>,
}
impl EffectRow {
    fn kind(&self) -> EffectKind {
        if self.points.len() > 1 {
            EffectKind::Beam
        } else if self.normal.is_some() {
            EffectKind::Spark
        } else {
            EffectKind::Marker
        }
    }
}

#[derive(Deserialize)]
struct Drawn {
    k: String,
    kind: String,
    rx: i32,
    ry: i32,
    x: f32,
    y: f32,
    #[serde(default)]
    z: f32,
    #[serde(default)]
    face: f32,
    #[serde(default)]
    tier: u8,
    #[serde(default)]
    mine: bool,
    #[serde(default)]
    dead: bool,
    #[serde(default)]
    hp: f64,
    #[serde(default)]
    swing: u8,
    #[serde(default)]
    state: u8,
    #[serde(default)]
    tele: f64,
    #[serde(default, rename = "teleRadius")]
    tele_radius: f64,
    #[serde(default)]
    interest: f64,
}

fn mob_radius(tier: u8) -> f64 {
    match tier {
        2 => 0.7,
        3 => 0.8,
        4 => 1.2,
        _ => 0.5,
    }
}

fn mob_color(tier: u8) -> u32 {
    match tier {
        2 => 0xb48cf2,
        3 => 0xff6b6b,
        4 => 0xff2d55,
        _ => 0x9ad16b,
    }
}

/// Raw palette components used by Babylon's StandardMaterial/WebGL output.
fn palette(hex: u32) -> Color {
    Color::linear(
        ((hex >> 16) & 255) as f64 / 255.0,
        ((hex >> 8) & 255) as f64 / 255.0,
        (hex & 255) as f64 / 255.0,
    )
}

// The pinned three-rs fog first mixes by smoothstep(view depth). Babylon's
// linear fog measures the radial distance to the camera. Its output hook
// receives the already-fogged color, so adjust that blend to the desired
// coverage. At full opacity both renderers have the same fog color.
const RADIAL_FOG: &str = r#"
fn transform_output(value:vec4<f32>)->vec4<f32> {
    if u.fog_params.x != 1.0 { return value; }
    let near = u.fog_params.y;
    let far = u.fog_params.z;
    let original = smoothstep(near, far, -fragment_surface.view_position.z);
    let radial = clamp((length(fragment_surface.view_position)-near)/(far-near),0.0,1.0);
    if original >= 0.99999 || radial >= 1.0 { return vec4(u.fog_color.rgb,value.a); }
    let correction = (radial-original)/(1.0-original);
    return vec4(max(mix(value.rgb,u.fog_color.rgb,correction),vec3(0.0)),value.a);
}
"#;

fn scaled_color(hex: u32, factor: f64) -> Color {
    palette(scale_hex(hex, factor))
}

fn scale_hex(hex: u32, factor: f64) -> u32 {
    [16, 8, 0].into_iter().fold(0, |result, shift| {
        result | ((((hex >> shift) & 255) as f64 * factor).round() as u32) << shift
    })
}

fn grid_texture() -> Result<Texture, String> {
    const SIZE: u32 = 1024;
    let lines = (HALF * 2.0) as u32;
    let stripe = |p: u32| {
        let m = (p as f64 + 0.5) * lines as f64 / SIZE as f64;
        let line = m.round();
        let distance = (m - line).abs() * SIZE as f64 / lines as f64;
        let major = (line as u32).is_multiple_of(5);
        let width = if major { 3.0 } else { 1.5 };
        let coverage = (width / 2.0 + 0.5 - distance).clamp(0.0, 1.0);
        let color = if major {
            [154, 160, 170]
        } else {
            [200, 204, 210]
        };
        (coverage, color)
    };
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        let (v, vc) = stripe(y);
        for x in 0..SIZE {
            let (h, hc) = stripe(x);
            for c in 0..3 {
                let sample = (255.0 * (1.0 - h) + hc[c] as f64 * h) * (1.0 - v) + vc[c] as f64 * v;
                rgba.push(sample.round() as u8);
            }
            rgba.push(255);
        }
    }
    let mut texture = Texture::from_rgba(SIZE, SIZE, rgba, false).map_err(|err| err.to_string())?;
    texture.anisotropy = 8;
    texture.min_filter = Some(distributed_game_three::three_rs_wasm::material::Filter::Linear);
    texture.mipmap_filter = Some(distributed_game_three::three_rs_wasm::material::Filter::Linear);
    Ok(texture)
}

fn revolved(profile: &[(f64, f64)], segments: usize) -> Result<BufferGeometry, String> {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for (row, &(r, y)) in profile.iter().enumerate() {
        for k in 0..=segments {
            let a = std::f64::consts::TAU * k as f64 / segments as f64;
            positions.extend([(r * a.cos()) as f32, y as f32, (r * a.sin()) as f32]);
            uvs.extend([
                k as f32 / segments as f32,
                row as f32 / (profile.len() - 1) as f32,
            ]);
        }
    }
    for row in 0..profile.len() - 1 {
        for k in 0..segments {
            let a = (row * (segments + 1) + k) as u32;
            let b = a + segments as u32 + 1;
            indices.extend([a, b, a + 1, b, b + 1, a + 1]);
        }
    }
    mesh_from(positions, uvs, indices)
}

fn cylinder(bottom: f64, top: f64, height: f64, segments: usize) -> Result<BufferGeometry, String> {
    let y = height / 2.0;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    let point = |r: f64, h: f64, a: f64| [(r * a.cos()) as f32, h as f32, (r * a.sin()) as f32];
    for k in 0..=segments {
        let a = std::f64::consts::TAU * k as f64 / segments as f64;
        let normal = Vector3::new(a.cos(), (bottom - top) / height, a.sin()).normalize();
        for (r, h) in [(bottom, -y), (top, y)] {
            positions.extend(point(r, h, a));
            normals.extend([normal.x as f32, normal.y as f32, normal.z as f32]);
        }
        if k > 0 {
            let i = ((k - 1) * 2) as u32;
            if top > 0.0 {
                indices.extend([i, i + 1, i + 3]);
            }
            if bottom > 0.0 {
                indices.extend([i, i + 3, i + 2]);
            }
        }
    }
    for (r, h, up) in [(bottom, -y, -1.0), (top, y, 1.0)] {
        if r == 0.0 {
            continue;
        }
        let center = (positions.len() / 3) as u32;
        positions.extend([0.0, h as f32, 0.0]);
        normals.extend([0.0, up, 0.0]);
        for k in 0..=segments {
            let a = std::f64::consts::TAU * k as f64 / segments as f64;
            positions.extend(point(r, h, a));
            normals.extend([0.0, up, 0.0]);
            if k > 0 {
                let i = center + k as u32;
                if up > 0.0 {
                    indices.extend([center, i + 1, i]);
                } else {
                    indices.extend([center, i, i + 1]);
                }
            }
        }
    }
    let uv = vec![0.0; positions.len() / 3 * 2];
    let mut geom = mesh_from(positions, uv, indices)?;
    geom.set_attribute(
        "normal",
        Attribute::F32(BufferAttribute::new(normals, 3, false).map_err(|err| err.to_string())?),
    );
    Ok(geom)
}

fn lod_level(mut level: usize, distance: f64, enabled: bool) -> usize {
    if !enabled {
        return 0;
    }
    const AT: [f64; 2] = [18.0, 45.0];
    while level < 2 && distance > AT[level] * 1.05 {
        level += 1;
    }
    while level > 0 && distance < AT[level - 1] * 0.95 {
        level -= 1;
    }
    level
}

fn round_levels(bottom: f64, top: f64, height: f64) -> Result<[Arc<BufferGeometry>; 3], String> {
    Ok([
        Arc::new(cylinder(bottom, top, height, 40)?),
        Arc::new(cylinder(bottom, top, height, 12)?),
        Arc::new(cylinder(bottom, top, height, 4)?),
    ])
}

fn capsule() -> Result<BufferGeometry, String> {
    let r = PLAYER_RADIUS as f64;
    let straight = 0.9 - r;
    let mut profile = Vec::new();
    for k in 0..=8 {
        let a = std::f64::consts::FRAC_PI_2 * k as f64 / 8.0;
        profile.push((r * a.sin(), -straight - r * a.cos()));
    }
    for k in 0..=8 {
        let a = std::f64::consts::FRAC_PI_2 * k as f64 / 8.0;
        profile.push((r * a.cos(), straight + r * a.sin()));
    }
    revolved(&profile, 24)
}

fn disc(radius: f64, start: f64, angle: f64) -> Result<BufferGeometry, String> {
    let mut positions = vec![0.0, 0.0, 0.0];
    let mut indices = Vec::new();
    for k in 0..=48 {
        let a = start + angle * k as f64 / 48.0;
        positions.extend([(radius * a.cos()) as f32, 0.0, (radius * a.sin()) as f32]);
        if k > 0 {
            indices.extend([0, k + 1, k]);
        }
    }
    let uvs = vec![0.0; positions.len() / 3 * 2];
    mesh_from(positions, uvs, indices)
}

#[derive(Clone, Copy)]
struct Sky {
    color: Color,
    tint: Color,
    clear_m: f64,
    fade_m: f64,
    light: f64,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            color: palette(0x1c2230),
            tint: Color::WHITE,
            clear_m: 12.0,
            fade_m: 34.0,
            light: 0.7,
        }
    }
}

fn mob_height(tier: u8) -> f64 {
    match tier {
        2 => 1.5,
        3 => 2.0,
        4 => 2.8,
        _ => 0.9,
    }
}

fn mix_hex(base: u32, tint: u32) -> u32 {
    if tint == 0 {
        return base;
    }
    [16, 8, 0].into_iter().fold(0, |color, shift| {
        let a = ((base >> shift) & 255) as f64;
        let b = ((tint >> shift) & 255) as f64;
        color | (((0.4 * a + 0.6 * b).round() as u32) << shift)
    })
}

fn overlay_properties(
    properties: &mut distributed_game_three::three_rs_wasm::material::MaterialProperties,
    color: u32,
    opacity: f64,
    fog: &Arc<ShaderProgram>,
) {
    properties.color = palette(color);
    properties.opacity = opacity;
    properties.transparent = opacity < 1.0;
    properties.depth_write = opacity >= 1.0;
    properties.side = Side::Double;
    properties.vertex_program = Some(Arc::clone(fog));
}

fn ring(inner: f64, outer: f64, segments: u32) -> Result<BufferGeometry, String> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for k in 0..=segments {
        let a = std::f64::consts::TAU * k as f64 / segments as f64;
        for radius in [inner, outer] {
            vertices.extend([(radius * a.cos()) as f32, 0.0, (radius * a.sin()) as f32]);
        }
        if k > 0 {
            let i = (k - 1) * 2;
            indices.extend([i, i + 2, i + 1, i + 1, i + 2, i + 3]);
        }
    }
    let uvs = vec![0.0; vertices.len() / 3 * 2];
    mesh_from(vertices, uvs, indices)
}

const SLAM_RINGS: u32 = 6;
const SLAM_SEGMENTS: u32 = 32;

struct SlamArea {
    patch: FloorPatch,
    heights: Vec<f32>,
    base: f64,
    progress: f64,
}

impl SlamArea {
    fn matches(&self, patch: &FloorPatch, base: f64) -> bool {
        self.patch.seed == patch.seed
            && self.patch.room_x == patch.room_x
            && self.patch.room_y == patch.room_y
            && self.patch.radius == patch.radius
            && (self.patch.x - patch.x).hypot(self.patch.y - patch.y) < 0.05
            && (self.base - base).abs() < 0.05
    }

    fn geometry(&self, scale: f64, lift: f64) -> Result<BufferGeometry, String> {
        let index = |r: u32, k: u32| {
            if r == 0 {
                0
            } else {
                1 + (r - 1) * SLAM_SEGMENTS + k % SLAM_SEGMENTS
            }
        };
        let at = |r, k| {
            let h = self.heights[index(r, k) as usize];
            if h < -100.0 {
                self.heights[0] as f64 - 3.0
            } else {
                h as f64
            }
        };
        let height = |ring: f64, k: u32| {
            let r = (ring.floor() as u32).min(SLAM_RINGS - 1);
            let fraction = (ring - r as f64).min(1.0);
            at(r, k) + (at(r + 1, k) - at(r, k)) * fraction - self.base + lift
        };
        let mut vertices = vec![0.0, height(0.0, 0) as f32, 0.0];
        let mut indices = Vec::new();
        for r in 1..=SLAM_RINGS {
            for k in 0..SLAM_SEGMENTS {
                let a = std::f64::consts::TAU * k as f64 / SLAM_SEGMENTS as f64;
                let d = self.patch.radius as f64 * r as f64 * scale / SLAM_RINGS as f64;
                vertices.extend([
                    (d * a.cos()) as f32,
                    height(r as f64 * scale, k) as f32,
                    (-d * a.sin()) as f32,
                ]);
                if r == 1 {
                    indices.extend([0, index(r, k), index(r, k + 1)]);
                } else {
                    indices.extend([
                        index(r - 1, k),
                        index(r, k),
                        index(r, k + 1),
                        index(r - 1, k),
                        index(r, k + 1),
                        index(r - 1, k + 1),
                    ]);
                }
            }
        }
        let uvs = vec![0.0; vertices.len() / 3 * 2];
        mesh_from(vertices, uvs, indices)
    }
}

fn sphere_geometry(segments: u32) -> Result<Arc<BufferGeometry>, String> {
    let mut geometry =
        SphereGeometry::build(0.5, segments, segments).map_err(|err| err.to_string())?;
    geometry
        .compute_bounding_sphere()
        .map_err(|err| err.to_string())?;
    Ok(Arc::new(geometry))
}

fn sample_height(terrain: &RoomTerrain, x: f32, y: f32) -> f32 {
    if terrain.cell <= 0.0 || terrain.nx < 2 || terrain.ny < 2 {
        return 0.0;
    }
    let fx = (x - terrain.min_x) / terrain.cell;
    let fy = (y - terrain.min_y) / terrain.cell;
    let i = fx.floor() as i32;
    let j = fy.floor() as i32;
    if i < 0 || j < 0 || i + 1 >= i32::from(terrain.nx) || j + 1 >= i32::from(terrain.ny) {
        return 0.0;
    }
    let at = |column: i32, row: i32| -> f32 {
        terrain.heights[row as usize * usize::from(terrain.nx) + column as usize]
    };
    let (c0, c1, c2, c3) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
    if c0 < -100.0 || c1 < -100.0 || c2 < -100.0 || c3 < -100.0 {
        return 0.0;
    }
    let u = fx - i as f32;
    let v = fy - j as f32;
    (c0 * (1.0 - u) + c1 * u) * (1.0 - v) + (c2 * (1.0 - u) + c3 * u) * v
}

fn set_colors(mesh: &mut BufferGeometry, colors: Vec<f32>) -> Result<(), String> {
    mesh.set_attribute(
        "color",
        Attribute::F32(BufferAttribute::new(colors, 3, false).map_err(|err| err.to_string())?),
    );
    Ok(())
}

fn mesh_from_terrain(
    terrain: &RoomTerrain,
    habitat: Option<(&PitRoomContext, &PitRoomLayout)>,
) -> Result<BufferGeometry, String> {
    let mut mesh = visible_terrain(terrain);
    if habitat.is_some() {
        for uv in &mut mesh.uvs {
            *uv *= 6.;
        }
    }
    if mesh.indices.is_empty() {
        return mesh_from(
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            vec![0.0; 6],
            vec![0, 2, 1],
        );
    }
    let colors = habitat.map(|(ctx, layout)| habitat::ground_colors(ctx, layout, &mesh.positions));
    let mut geometry = mesh_from(mesh.positions, mesh.uvs, mesh.indices)?;
    if let Some(colors) = colors {
        set_colors(&mut geometry, colors)?;
    }
    Ok(geometry)
}

fn wedge(ramp: &Ramp) -> Result<BufferGeometry, String> {
    let corners = [
        (ramp.x0, ramp.y0),
        (ramp.x1, ramp.y0),
        (ramp.x1, ramp.y1),
        (ramp.x0, ramp.y1),
    ];
    let high = |index: usize| match ramp.uphill {
        0 => index == 1 || index == 2,
        1 => index == 0 || index == 3,
        2 => index == 2 || index == 3,
        _ => index == 0 || index == 1,
    };
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let mut push_quad = |quad: [[f32; 3]; 4]| {
        let base = (positions.len() / 3) as u32;
        for point in quad {
            positions.extend(point);
        }
        indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    };
    let top: [[f32; 3]; 4] = std::array::from_fn(|index| {
        let (x, y) = corners[index];
        let up = if high(index) { ramp.height } else { 0.0 };
        [x, up, y]
    });
    let bottom: [[f32; 3]; 4] = std::array::from_fn(|index| {
        let (x, y) = corners[index];
        [x, 0.0, y]
    });
    push_quad(top);
    for index in 0..4 {
        let next = (index + 1) % 4;
        push_quad([bottom[index], bottom[next], top[next], top[index]]);
    }
    let uvs = vec![0.0; (positions.len() / 3) * 2];
    mesh_from(positions, uvs, indices)
}

fn mesh_from(
    positions: Vec<f32>,
    uvs: Vec<f32>,
    indices: Vec<u32>,
) -> Result<BufferGeometry, String> {
    let mut geometry = BufferGeometry::default();
    geometry.set_attribute(
        "position",
        Attribute::F32(BufferAttribute::new(positions, 3, false).map_err(|err| err.to_string())?),
    );
    geometry.set_attribute(
        "uv",
        Attribute::F32(BufferAttribute::new(uvs, 2, false).map_err(|err| err.to_string())?),
    );
    geometry.set_index(Some(indices));
    geometry
        .compute_vertex_normals()
        .map_err(|err| err.to_string())?;
    geometry
        .compute_bounding_sphere()
        .map_err(|err| err.to_string())?;
    Ok(geometry)
}

/// Canvas listeners owned by [`PitRenderer`]. Dropping the guard removes
/// them so a remount sees one orbit response per gesture.
fn listen(
    canvas: &HtmlCanvasElement,
    inner: &Rc<RefCell<Inner>>,
) -> Result<CanvasListeners, JsValue> {
    let drag_state = Rc::clone(inner);
    let drag_canvas = canvas.clone();
    let move_state = Rc::clone(inner);
    let up_state = Rc::clone(inner);
    let wheel_state = Rc::clone(inner);
    listen_canvas(
        canvas,
        move |event: PointerEvent| {
            if event.button() != 0 {
                return;
            }
            let Ok(mut state) = drag_state.try_borrow_mut() else {
                return;
            };
            if state.first_person {
                return;
            }
            state.dragging = Some((event.pointer_id(), event.client_x(), event.client_y()));
            let _ = drag_canvas.set_pointer_capture(event.pointer_id());
        },
        move |event: PointerEvent| {
            let Ok(mut state) = move_state.try_borrow_mut() else {
                return;
            };
            let Some((id, x, y)) = state.dragging else {
                return;
            };
            if event.pointer_id() != id {
                return;
            }
            let dx = (event.client_x() - x) as f64;
            let dy = (event.client_y() - y) as f64;
            state.dragging = Some((id, event.client_x(), event.client_y()));
            state.drag(dx, dy);
        },
        move |event: PointerEvent| {
            let Ok(mut state) = up_state.try_borrow_mut() else {
                return;
            };
            if state
                .dragging
                .is_some_and(|(id, _, _)| id == event.pointer_id())
            {
                state.dragging = None;
            }
        },
        move |event: WheelEvent| {
            event.prevent_default();
            let Ok(mut state) = wheel_state.try_borrow_mut() else {
                return;
            };
            let scale = if event.delta_mode() == 1 { 40.0 } else { 1.0 };
            state.zoom(event.delta_y() * scale);
        },
    )
    .map_err(|err| JsValue::from_str(&err.to_string()))
}
