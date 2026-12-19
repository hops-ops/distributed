//! WebGPU scene. Rooms come from `pit_room` / `terrain` in this module; the
//! shell only forwards replicated entities and reads the camera for input.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use game_sim::arena::HALF;
use game_sim::mobpit::{
    pit_room, terrain, PitRoomContext, Ramp, RoomTerrain, DOOR_HALF, ROOM_SIZE, WALL_HEIGHT,
    WALL_THICKNESS,
};
use serde::Deserialize;
use three_rs_wasm::attribute::BufferAttribute;
use three_rs_wasm::camera::{Camera, PerspectiveCamera};
use three_rs_wasm::geometry::{Attribute, BoxGeometry, BufferGeometry, SphereGeometry};
use three_rs_wasm::material::{Material, MeshStandardMaterial};
use three_rs_wasm::math::{Color, Quaternion, Vector3};
use three_rs_wasm::render_target::{RenderTarget, RenderTargetOptions};
use three_rs_wasm::renderer::Renderer;
use three_rs_wasm::scene::{Light, Mesh, NodeKind, Object3D, Scene, ToneMapping};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, PointerEvent, WheelEvent};

use crate::step::step_components;

/// `takahirox/three-rs-wasm` commit this crate links.
const THREE_RS_REV: &str = "e66d38c3fa8d4dfd39464ef38f2b98a950c52f1e";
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
}

#[wasm_bindgen]
impl PitRenderer {
    /// Open a WebGPU device on `canvas` and an empty scene. Fails when the
    /// browser has no WebGPU adapter (`three-rs-wasm` has no WebGL2 fallback).
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or shader failure.
    pub async fn mount(canvas: HtmlCanvasElement) -> Result<PitRenderer, JsValue> {
        let inner = Inner::mount(canvas.clone())
            .await
            .map_err(|err| JsValue::from_str(&err))?;
        let inner = Rc::new(RefCell::new(inner));
        listen(&canvas, &inner)?;
        Ok(Self { inner })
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
    pub fn set_follow(&self, x: f64, up: f64, y: f64) {
        self.inner.borrow_mut().follow = Vector3::new(x, up, y);
    }

    /// # Errors
    ///
    /// A string when `json` is not the entity array the shell sends.
    pub fn sync(&self, json: &str) -> Result<(), JsValue> {
        self.with(|inner| inner.sync(json))
    }

    /// # Errors
    ///
    /// A string when the device rejects the frame.
    pub fn render(&self) -> Result<(), JsValue> {
        self.with(|inner| inner.render_frame())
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

    pub fn info(&self) -> String {
        let frames = self.inner.borrow().frames;
        format!(
            "three-rs-wasm {THREE_RS_REV} · wgpu 26 WebGPU (vendor depthSlice patch not applied) · frame {frames}"
        )
    }
}

impl PitRenderer {
    fn with(&self, body: impl FnOnce(&mut Inner) -> Result<(), String>) -> Result<(), JsValue> {
        body(&mut self.inner.borrow_mut()).map_err(|err| JsValue::from_str(&err))
    }
}

struct RoomChunk {
    root: Object3D,
    terrain: RoomTerrain,
}

struct Body {
    root: Object3D,
    appearance: String,
}

struct Inner {
    canvas: HtmlCanvasElement,
    renderer: Renderer,
    surface: wgpu::Surface<'static>,
    configuration: wgpu::SurfaceConfiguration,
    target: RenderTarget,
    scene: Scene,
    camera: Object3D,
    box_geom: Arc<BufferGeometry>,
    sphere_geom: Arc<BufferGeometry>,
    materials: HashMap<u32, Arc<Material>>,
    rooms: HashMap<(i32, i32), RoomChunk>,
    bodies: HashMap<String, Body>,
    focus: Option<(u32, i32, i32)>,
    /// Entity key of the local player, hidden in first person.
    mine: Option<String>,
    follow: Vector3,
    orbit_yaw: f64,
    orbit_pitch: f64,
    distance: f64,
    first_person: bool,
    look_yaw: f64,
    look_pitch: f64,
    dragging: Option<(i32, i32, i32)>,
    frames: u32,
}

impl Inner {
    async fn mount(canvas: HtmlCanvasElement) -> Result<Self, String> {
        let (width, height) = pixel_size(&canvas);
        canvas.set_width(width);
        canvas.set_height(height);
        let renderer = Renderer::new().await.map_err(|err| {
            format!("WebGPU adapter unavailable ({err}). three-rs-wasm has no WebGL2 fallback")
        })?;
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..Default::default()
        });
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|err| err.to_string())?;
        let mut configuration = surface
            .get_default_config(&renderer.adapter, width, height)
            .ok_or_else(|| "WebGPU canvas surface is unavailable".to_owned())?;
        configuration.view_formats = vec![configuration.format.add_srgb_suffix()];
        surface.configure(&renderer.device, &configuration);
        let mut target = RenderTarget::with_options(
            &renderer.device,
            width,
            height,
            RenderTargetOptions {
                samples: 1,
                format: configuration.format.add_srgb_suffix(),
                // The sRGB view format encodes once. Encoding in the shader as
                // well would bake sRGB into an sRGB target.
                encode_srgb: false,
                ..Default::default()
            },
        )
        .map_err(|err| err.to_string())?;
        target.set_canvas(true);

        let mut scene = Scene::new();
        scene.background = Color::from_hex(0x120f14);
        let camera = scene.insert(NodeKind::Camera(Camera::Perspective(PerspectiveCamera {
            aspect: (width as f64) / (height as f64),
            fov: 50.0,
            near: 0.05,
            far: 4000.0,
            ..Default::default()
        })));
        let hemi = scene.insert(NodeKind::Light(Light::Hemisphere {
            sky: Color::from_hex(0xc5d4e8),
            ground: Color::from_hex(0x3a2a22),
            intensity: 0.7,
        }));
        scene.get_mut(hemi).map_err(|err| err.to_string())?.position = Vector3::Y;
        let sun = scene.insert(NodeKind::Light(Light::Directional {
            color: Color::from_hex(0xfff1d6),
            intensity: 0.85,
            target: Vector3::ZERO,
        }));
        scene.get_mut(sun).map_err(|err| err.to_string())?.position =
            Vector3::new(-30.0, 50.0, 20.0);

        let box_geom = Arc::new(BoxGeometry::build(1.0, 1.0, 1.0).map_err(|err| err.to_string())?);
        let sphere_geom =
            Arc::new(SphereGeometry::build(0.5, 12, 8).map_err(|err| err.to_string())?);

        Ok(Self {
            canvas,
            renderer,
            surface,
            configuration,
            target,
            scene,
            camera,
            box_geom,
            sphere_geom,
            materials: HashMap::new(),
            rooms: HashMap::new(),
            bodies: HashMap::new(),
            focus: None,
            mine: None,
            follow: Vector3::new(0.0, 1.2, 0.0),
            // Camera sits south of the player, looking toward +game y.
            orbit_yaw: std::f64::consts::PI,
            orbit_pitch: 0.65,
            distance: 22.0,
            first_person: false,
            look_yaw: std::f64::consts::FRAC_PI_2,
            look_pitch: 0.0,
            dragging: None,
            frames: 0,
        })
    }

    fn set_focus(&mut self, seed: u32, x: i32, y: i32) -> Result<(), String> {
        if self.focus == Some((seed, x, y)) {
            return Ok(());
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
            .filter(|room| !wanted.contains(room))
            .collect();
        for room in stale {
            if let Some(chunk) = self.rooms.remove(&room) {
                self.scene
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
        Ok(())
    }

    fn build_room(&mut self, seed: u32, x: i32, y: i32) -> Result<RoomChunk, String> {
        let ctx = PitRoomContext { seed, x, y };
        let layout = pit_room(&ctx);
        let ground = terrain(&ctx);
        let root = self.scene.insert(NodeKind::Group);
        {
            let node = self.scene.get_mut(root).map_err(|err| err.to_string())?;
            node.name = format!("pit.{x}.{y}");
            node.position = Vector3::new(
                (x as f64) * (ROOM_SIZE as f64),
                0.0,
                (y as f64) * (ROOM_SIZE as f64),
            );
        }
        let floor = mesh_from_terrain(&ground)?;
        let biome = BIOMES
            .get(usize::from(layout.biome))
            .copied()
            .unwrap_or(0x8a8f99);
        self.spawn(root, Arc::new(floor), biome, Pose::default())?;

        let segment = (HALF - DOOR_HALF) as f64;
        let off = (DOOR_HALF as f64) + segment / 2.0;
        let out = (HALF as f64) + (WALL_THICKNESS as f64) / 2.0;
        let wall_h = WALL_HEIGHT as f64;
        let wall_color = 0x4b5668;
        let open = layout.open;
        for side in [-1.0, 1.0] {
            let open_across = open & (if side > 0.0 { 4 } else { 8 }) != 0;
            let open_along = open & (if side > 0.0 { 1 } else { 2 }) != 0;
            for along in [-1.0, 1.0] {
                if !open_across {
                    self.block(
                        root,
                        wall_color,
                        Pose {
                            position: Vector3::new(along * off, wall_h / 2.0, side * out),
                            scale: Vector3::new(segment, wall_h, WALL_THICKNESS as f64),
                            ..Pose::default()
                        },
                    )?;
                }
                if !open_along {
                    self.block(
                        root,
                        wall_color,
                        Pose {
                            position: Vector3::new(side * out, wall_h / 2.0, along * off),
                            scale: Vector3::new(segment, wall_h, WALL_THICKNESS as f64),
                            yaw: std::f64::consts::FRAC_PI_2,
                        },
                    )?;
                }
                self.block(
                    root,
                    wall_color,
                    Pose {
                        position: Vector3::new(side * out, wall_h / 2.0, along * out),
                        scale: Vector3::new(WALL_THICKNESS as f64, wall_h, WALL_THICKNESS as f64),
                        ..Pose::default()
                    },
                )?;
            }
            if !open_across {
                self.block(
                    root,
                    0x4dd0e1,
                    Pose {
                        position: Vector3::new(0.0, 0.04, side * (HALF as f64)),
                        scale: Vector3::new((DOOR_HALF as f64) * 2.0, 0.08, 0.3),
                        ..Pose::default()
                    },
                )?;
            }
            if !open_along {
                self.block(
                    root,
                    0x4dd0e1,
                    Pose {
                        position: Vector3::new(side * (HALF as f64), 0.04, 0.0),
                        scale: Vector3::new(0.3, 0.08, (DOOR_HALF as f64) * 2.0),
                        ..Pose::default()
                    },
                )?;
            }
        }

        for obstacle in &layout.obstacles {
            let base = sample_height(&ground, obstacle.x, obstacle.y) as f64;
            let radius = obstacle.r as f64;
            match obstacle.look {
                1 => self.sphere(
                    root,
                    0x6e6a62,
                    Pose {
                        position: Vector3::new(
                            obstacle.x as f64,
                            base + radius * 0.55,
                            obstacle.y as f64,
                        ),
                        scale: Vector3::new(radius * 2.0, radius * 1.3, radius * 2.0),
                        ..Pose::default()
                    },
                )?,
                2 => self.block(
                    root,
                    0x2f6b3a,
                    Pose {
                        position: Vector3::new(obstacle.x as f64, base + 1.6, obstacle.y as f64),
                        scale: Vector3::new(radius * 1.6, 3.2, radius * 1.6),
                        ..Pose::default()
                    },
                )?,
                3 => self.block(
                    root,
                    0x7fe3ff,
                    Pose {
                        position: Vector3::new(obstacle.x as f64, base + radius, obstacle.y as f64),
                        scale: Vector3::new(radius * 1.4, radius * 2.0, radius * 1.4),
                        yaw: 0.6,
                    },
                )?,
                _ => self.block(
                    root,
                    0x6a7382,
                    Pose {
                        position: Vector3::new(obstacle.x as f64, base + 1.2, obstacle.y as f64),
                        scale: Vector3::new(radius * 2.0, 2.4, radius * 2.0),
                        ..Pose::default()
                    },
                )?,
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
        Ok(RoomChunk {
            root,
            terrain: ground,
        })
    }

    fn sync(&mut self, json: &str) -> Result<(), String> {
        let drawn: Vec<Drawn> = serde_json::from_str(json).map_err(|err| err.to_string())?;
        let mut seen = HashSet::new();
        for entity in drawn {
            if entity.kind != "player" && entity.kind != "mob" {
                continue;
            }
            seen.insert(entity.k.clone());
            self.upsert(entity)?;
        }
        let stale: Vec<String> = self
            .bodies
            .keys()
            .filter(|key| !seen.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            if let Some(body) = self.bodies.remove(&key) {
                self.scene
                    .dispose(body.root)
                    .map_err(|err| err.to_string())?;
            }
        }
        Ok(())
    }

    fn upsert(&mut self, entity: Drawn) -> Result<(), String> {
        let appearance = format!(
            "{}:{}:{}:{}",
            entity.kind, entity.tier, entity.mine, entity.dead
        );
        let rebuild = self
            .bodies
            .get(&entity.k)
            .is_none_or(|body| body.appearance != appearance);
        if rebuild {
            if let Some(previous) = self.bodies.remove(&entity.k) {
                self.scene
                    .dispose(previous.root)
                    .map_err(|err| err.to_string())?;
            }
            let root = self.scene.insert(NodeKind::Group);
            self.scene
                .get_mut(root)
                .map_err(|err| err.to_string())?
                .name = entity.k.clone();
            if entity.kind == "mob" {
                let radius = mob_radius(entity.tier);
                self.sphere(
                    root,
                    if entity.dead {
                        0x666666
                    } else {
                        mob_color(entity.tier)
                    },
                    Pose {
                        scale: Vector3::splat(radius * 2.0),
                        ..Pose::default()
                    },
                )?;
                self.block(
                    root,
                    0xffe08a,
                    Pose {
                        position: Vector3::new(radius + 0.12, 0.1, 0.0),
                        scale: Vector3::new(0.24, 0.16, 0.16),
                        ..Pose::default()
                    },
                )?;
            } else {
                let color = if entity.dead {
                    0x666666
                } else if entity.mine {
                    0x6cb6ff
                } else {
                    0xd7dde6
                };
                self.block(
                    root,
                    color,
                    Pose {
                        scale: Vector3::new(0.9, 1.6, 0.9),
                        ..Pose::default()
                    },
                )?;
                self.block(
                    root,
                    0xffe08a,
                    Pose {
                        position: Vector3::new(0.55, 0.2, 0.0),
                        scale: Vector3::new(0.35, 0.18, 0.18),
                        ..Pose::default()
                    },
                )?;
            }
            self.bodies
                .insert(entity.k.clone(), Body { root, appearance });
        }
        let root = self
            .bodies
            .get(&entity.k)
            .map(|body| body.root)
            .ok_or_else(|| format!("missing body {}", entity.k))?;
        // `pit_step` stores feet height in `z` (terrain included). Mobs have
        // no height of their own, so they sit on the room's terrain.
        let ground = if entity.kind == "mob" {
            self.rooms
                .get(&(entity.rx, entity.ry))
                .map(|room| sample_height(&room.terrain, entity.x, entity.y))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let half = if entity.kind == "mob" {
            mob_radius(entity.tier)
        } else if entity.dead {
            0.2
        } else {
            0.8
        };
        let up = (entity.z as f64) + (ground as f64) + half;
        if entity.mine {
            self.mine = Some(entity.k.clone());
        }
        let node = self.scene.get_mut(root).map_err(|err| err.to_string())?;
        node.position = Vector3::new(
            (entity.rx as f64) * (ROOM_SIZE as f64) + (entity.x as f64),
            up,
            (entity.ry as f64) * (ROOM_SIZE as f64) + (entity.y as f64),
        );
        // Game yaw 0 faces +x. Positive yaw turns toward +game y, which is +Z here.
        node.quaternion = Quaternion::from_rotation_y(-(entity.face as f64));
        if entity.dead {
            node.scale = Vector3::new(1.0, 0.35, 1.0);
        } else {
            node.scale = Vector3::ONE;
        }
        Ok(())
    }

    fn render_frame(&mut self) -> Result<(), String> {
        self.resize()?;
        self.hide_self();
        self.place_camera()?;
        self.renderer
            .render(&mut self.scene, self.camera, &self.target)
            .map_err(|err| err.to_string())?;
        let frame = self
            .surface
            .get_current_texture()
            .map_err(|err| err.to_string())?;
        let format = self.configuration.format.add_srgb_suffix();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(format),
            ..Default::default()
        });
        self.renderer.blit_with_tone_mapping(
            &self.target,
            &view,
            format,
            self.scene.exposure,
            ToneMapping::None,
        );
        frame.present();
        self.frames = self.frames.wrapping_add(1);
        Ok(())
    }

    fn resize(&mut self) -> Result<(), String> {
        let (width, height) = pixel_size(&self.canvas);
        if width == self.configuration.width && height == self.configuration.height {
            return Ok(());
        }
        self.canvas.set_width(width);
        self.canvas.set_height(height);
        self.target
            .set_size(&self.renderer.device, width, height)
            .map_err(|err| err.to_string())?;
        self.configuration.width = width;
        self.configuration.height = height;
        self.surface
            .configure(&self.renderer.device, &self.configuration);
        Ok(())
    }

    fn hide_self(&mut self) {
        let Some(key) = self.mine.clone() else {
            return;
        };
        let Some(body) = self.bodies.get(&key) else {
            return;
        };
        let root = body.root;
        let hide = self.first_person;
        if let Ok(node) = self.scene.get_mut(root) {
            node.visible = !hide;
        }
    }

    fn place_camera(&mut self) -> Result<(), String> {
        let (width, height) = (self.configuration.width, self.configuration.height);
        if let NodeKind::Camera(Camera::Perspective(camera)) = &mut self
            .scene
            .get_mut(self.camera)
            .map_err(|err| err.to_string())?
            .kind
        {
            camera.aspect = (width as f64) / (height as f64).max(1.0);
        }
        let target = self.follow;
        if self.first_person {
            let eye = target + Vector3::new(0.0, EYE - 1.2, 0.0);
            let flat = self.look_pitch.cos();
            let dir = Vector3::new(
                self.look_yaw.cos() * flat,
                self.look_pitch.sin(),
                self.look_yaw.sin() * flat,
            );
            self.scene
                .get_mut(self.camera)
                .map_err(|err| err.to_string())?
                .position = eye;
            self.scene
                .look_at(self.camera, eye + dir)
                .map_err(|err| err.to_string())?;
        } else {
            let horizontal = self.distance * self.orbit_pitch.cos();
            let offset = Vector3::new(
                horizontal * self.orbit_yaw.sin(),
                self.distance * self.orbit_pitch.sin(),
                horizontal * self.orbit_yaw.cos(),
            );
            self.scene
                .get_mut(self.camera)
                .map_err(|err| err.to_string())?
                .position = target + offset;
            self.scene
                .look_at(self.camera, target)
                .map_err(|err| err.to_string())?;
        }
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
            let y = -horizontal * self.orbit_yaw.cos();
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
        self.first_person = first;
    }

    fn look(&mut self, dx: f64, dy: f64) {
        if self.first_person {
            self.look_yaw += dx * 0.0025;
            self.look_pitch = (self.look_pitch - dy * 0.0025).clamp(-1.3, 1.3);
        } else {
            self.orbit_yaw -= dx * 0.005;
            self.orbit_pitch = (self.orbit_pitch + dy * 0.005).clamp(0.2, 1.35);
        }
    }

    fn material(&mut self, hex: u32) -> Arc<Material> {
        if let Some(found) = self.materials.get(&hex) {
            return Arc::clone(found);
        }
        let mut standard = MeshStandardMaterial::default();
        standard.properties.color = Color::from_hex(hex);
        standard.roughness = 0.92;
        standard.metalness = 0.0;
        let material = Arc::new(Material::Standard(standard));
        self.materials.insert(hex, Arc::clone(&material));
        material
    }

    fn block(&mut self, parent: Object3D, color: u32, pose: Pose) -> Result<(), String> {
        self.spawn(parent, Arc::clone(&self.box_geom), color, pose)
    }

    fn sphere(&mut self, parent: Object3D, color: u32, pose: Pose) -> Result<(), String> {
        self.spawn(parent, Arc::clone(&self.sphere_geom), color, pose)
    }

    fn spawn(
        &mut self,
        parent: Object3D,
        geometry: Arc<BufferGeometry>,
        color: u32,
        pose: Pose,
    ) -> Result<(), String> {
        let material = self.material(color);
        let handle = self
            .scene
            .insert(NodeKind::Mesh(Mesh::new(geometry, material)));
        self.scene
            .add(parent, handle)
            .map_err(|err| err.to_string())?;
        let node = self.scene.get_mut(handle).map_err(|err| err.to_string())?;
        node.position = pose.position;
        node.scale = pose.scale;
        node.quaternion = Quaternion::from_rotation_y(pose.yaw);
        Ok(())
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
}

fn mob_radius(tier: u8) -> f64 {
    match tier {
        2 => 0.65,
        3 => 0.85,
        4 => 1.2,
        _ => 0.45,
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

fn mesh_from_terrain(terrain: &RoomTerrain) -> Result<BufferGeometry, String> {
    let nx = usize::from(terrain.nx);
    let ny = usize::from(terrain.ny);
    if nx < 2 || ny < 2 || terrain.heights.len() < nx * ny {
        return mesh_from(
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            vec![0.0; 6],
            vec![0, 1, 2],
        );
    }
    let mut positions = Vec::with_capacity(nx * ny * 3);
    let mut uvs = Vec::with_capacity(nx * ny * 2);
    for row in 0..ny {
        for column in 0..nx {
            let x = terrain.min_x + column as f32 * terrain.cell;
            let y = terrain.min_y + row as f32 * terrain.cell;
            let height = terrain.heights[row * nx + column];
            let up = if height < -100.0 { 0.0 } else { height };
            positions.extend([x, up, y]);
            uvs.extend([
                column as f32 / (nx - 1) as f32,
                row as f32 / (ny - 1) as f32,
            ]);
        }
    }
    let mut indices = Vec::new();
    for row in 0..ny - 1 {
        for column in 0..nx - 1 {
            let a = (row * nx + column) as u32;
            let corners = [a, a + 1, a + nx as u32, a + nx as u32 + 1];
            if corners
                .iter()
                .any(|index| terrain.heights[*index as usize] < -100.0)
            {
                continue;
            }
            indices.extend([
                a,
                a + 1,
                a + nx as u32 + 1,
                a,
                a + nx as u32 + 1,
                a + nx as u32,
            ]);
        }
    }
    if indices.is_empty() {
        return mesh_from(
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            vec![0.0; 6],
            vec![0, 1, 2],
        );
    }
    mesh_from(positions, uvs, indices)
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
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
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
    Ok(geometry)
}

fn pixel_size(canvas: &HtmlCanvasElement) -> (u32, u32) {
    let ratio = web_sys::window()
        .map(|window| window.device_pixel_ratio())
        .unwrap_or(1.0);
    let width = ((canvas.client_width().max(1) as f64) * ratio)
        .round()
        .max(1.0) as u32;
    let height = ((canvas.client_height().max(1) as f64) * ratio)
        .round()
        .max(1.0) as u32;
    (width, height)
}

/// Page-lifetime listeners. The closures are forgotten so the canvas can keep
/// calling them; the renderer lives as long as the page.
fn listen(canvas: &HtmlCanvasElement, inner: &Rc<RefCell<Inner>>) -> Result<(), JsValue> {
    let drag_state = Rc::clone(inner);
    let drag_canvas = canvas.clone();
    let down = Closure::wrap(Box::new(move |event: PointerEvent| {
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
    }) as Box<dyn FnMut(PointerEvent)>);
    canvas.add_event_listener_with_callback("pointerdown", down.as_ref().unchecked_ref())?;
    down.forget();

    let move_state = Rc::clone(inner);
    let pointer_move = Closure::wrap(Box::new(move |event: PointerEvent| {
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
        state.look(dx, dy);
    }) as Box<dyn FnMut(PointerEvent)>);
    canvas
        .add_event_listener_with_callback("pointermove", pointer_move.as_ref().unchecked_ref())?;
    pointer_move.forget();

    let up_state = Rc::clone(inner);
    let up = Closure::wrap(Box::new(move |event: PointerEvent| {
        let Ok(mut state) = up_state.try_borrow_mut() else {
            return;
        };
        if state
            .dragging
            .is_some_and(|(id, _, _)| id == event.pointer_id())
        {
            state.dragging = None;
        }
    }) as Box<dyn FnMut(PointerEvent)>);
    canvas.add_event_listener_with_callback("pointerup", up.as_ref().unchecked_ref())?;
    canvas.add_event_listener_with_callback("pointercancel", up.as_ref().unchecked_ref())?;
    up.forget();

    let wheel_state = Rc::clone(inner);
    let wheel = Closure::wrap(Box::new(move |event: WheelEvent| {
        event.prevent_default();
        let Ok(mut state) = wheel_state.try_borrow_mut() else {
            return;
        };
        let step = if event.delta_y() > 0.0 {
            1.08
        } else {
            1.0 / 1.08
        };
        state.distance = (state.distance * step).clamp(6.0, 60.0);
    }) as Box<dyn FnMut(WheelEvent)>);
    let options = web_sys::AddEventListenerOptions::new();
    options.set_passive(false);
    canvas.add_event_listener_with_callback_and_add_event_listener_options(
        "wheel",
        wheel.as_ref().unchecked_ref(),
        &options,
    )?;
    wheel.forget();
    Ok(())
}
