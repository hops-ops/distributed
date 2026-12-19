//! WebGPU scene. Rooms come from `pit_room` / `terrain` in this module; the
//! shell only forwards replicated entities and reads the camera for input.
//! GPU mount, meshes, camera, lights and the frame loop live in
//! [`distributed_game_three`].

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use distributed_game_three::gpu::{listen_orbit, GpuApp, Pose};
use distributed_game_three::mesh::{Heightfield, Wedge};
use distributed_game_three::{game_to_three, RendererConfig, Vec3, ViewMode};
use game_sim::arena::HALF;
use game_sim::mobpit::{
    pit_room, terrain, PitRoomContext, Ramp, RoomTerrain, DOOR_HALF, ROOM_SIZE, WALL_HEIGHT,
    WALL_THICKNESS,
};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::step::step_components;

/// Rooms kept around the authority room (2 → a 5×5, matching the Babylon page).
const ROOM_VIEW: i32 = 2;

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
        listen_orbit(&canvas, &inner.borrow().gpu)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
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
        self.inner
            .borrow_mut()
            .gpu
            .borrow_mut()
            .set_follow(game_to_three(x, up, y));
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
        self.inner.borrow().gpu.borrow().camera().forward_game().0
    }

    #[wasm_bindgen(js_name = forwardY)]
    pub fn forward_y(&self) -> f64 {
        self.inner.borrow().gpu.borrow().camera().forward_game().1
    }

    #[wasm_bindgen(js_name = aimYaw)]
    pub fn aim_yaw(&self) -> f64 {
        self.inner.borrow().gpu.borrow().camera().aim().0
    }

    #[wasm_bindgen(js_name = aimPitch)]
    pub fn aim_pitch(&self) -> f64 {
        self.inner.borrow().gpu.borrow().camera().aim().1
    }

    pub fn view(&self) -> String {
        match self.inner.borrow().gpu.borrow().camera().view() {
            ViewMode::First => "first".to_owned(),
            ViewMode::Third => "third".to_owned(),
        }
    }

    #[wasm_bindgen(js_name = setView)]
    pub fn set_view(&self, view: &str) {
        let mode = if view == "first" {
            ViewMode::First
        } else {
            ViewMode::Third
        };
        self.inner
            .borrow()
            .gpu
            .borrow_mut()
            .camera_mut()
            .set_view(mode);
    }

    /// Pixel deltas. First person orbits the look; third person orbits the camera.
    pub fn look(&self, dx: f64, dy: f64) {
        self.inner
            .borrow()
            .gpu
            .borrow_mut()
            .camera_mut()
            .look(dx, dy);
    }

    pub fn info(&self) -> String {
        self.inner.borrow().gpu.borrow().info()
    }
}

impl PitRenderer {
    fn with(&self, body: impl FnOnce(&mut Inner) -> Result<(), String>) -> Result<(), JsValue> {
        body(&mut self.inner.borrow_mut()).map_err(|err| JsValue::from_str(&err))
    }
}

struct RoomChunk {
    root: distributed_game_three::gpu::GpuNode,
    terrain: Heightfield,
}

struct Body {
    root: distributed_game_three::gpu::GpuNode,
    appearance: String,
}

struct Inner {
    gpu: Rc<RefCell<GpuApp>>,
    rooms: HashMap<(i32, i32), RoomChunk>,
    bodies: HashMap<String, Body>,
    focus: Option<(u32, i32, i32)>,
    /// Entity key of the local player, hidden in first person.
    mine: Option<String>,
}

impl Inner {
    async fn mount(canvas: HtmlCanvasElement) -> Result<Self, String> {
        let gpu = GpuApp::mount(canvas, RendererConfig::default())
            .await
            .map_err(|err| err.to_string())?;
        Ok(Self {
            gpu: Rc::new(RefCell::new(gpu)),
            rooms: HashMap::new(),
            bodies: HashMap::new(),
            focus: None,
            mine: None,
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
                self.gpu
                    .borrow_mut()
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
        let ground = heightfield(&terrain(&ctx));
        let mut gpu = self.gpu.borrow_mut();
        let root = gpu.insert_group();
        gpu.set_name(root, format!("pit.{x}.{y}"))
            .map_err(|err| err.to_string())?;
        gpu.set_position(
            root,
            Vec3::new(
                (x as f64) * (ROOM_SIZE as f64),
                0.0,
                (y as f64) * (ROOM_SIZE as f64),
            ),
        )
        .map_err(|err| err.to_string())?;
        let biome = BIOMES
            .get(usize::from(layout.biome))
            .copied()
            .unwrap_or(0x8a8f99);
        gpu.spawn_mesh(root, &ground.mesh(), biome, Pose::default())
            .map_err(|err| err.to_string())?;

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
                    gpu.spawn_box(
                        root,
                        wall_color,
                        Pose {
                            position: Vec3::new(along * off, wall_h / 2.0, side * out),
                            scale: Vec3::new(segment, wall_h, WALL_THICKNESS as f64),
                            ..Pose::default()
                        },
                    )
                    .map_err(|err| err.to_string())?;
                }
                if !open_along {
                    gpu.spawn_box(
                        root,
                        wall_color,
                        Pose {
                            position: Vec3::new(side * out, wall_h / 2.0, along * off),
                            scale: Vec3::new(segment, wall_h, WALL_THICKNESS as f64),
                            yaw: std::f64::consts::FRAC_PI_2,
                        },
                    )
                    .map_err(|err| err.to_string())?;
                }
                gpu.spawn_box(
                    root,
                    wall_color,
                    Pose {
                        position: Vec3::new(side * out, wall_h / 2.0, along * out),
                        scale: Vec3::new(WALL_THICKNESS as f64, wall_h, WALL_THICKNESS as f64),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
            }
            if !open_across {
                gpu.spawn_box(
                    root,
                    0x4dd0e1,
                    Pose {
                        position: Vec3::new(0.0, 0.04, side * (HALF as f64)),
                        scale: Vec3::new((DOOR_HALF as f64) * 2.0, 0.08, 0.3),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
            }
            if !open_along {
                gpu.spawn_box(
                    root,
                    0x4dd0e1,
                    Pose {
                        position: Vec3::new(side * (HALF as f64), 0.04, 0.0),
                        scale: Vec3::new(0.3, 0.08, (DOOR_HALF as f64) * 2.0),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
            }
        }

        for obstacle in &layout.obstacles {
            let base = ground.sample(obstacle.x, obstacle.y) as f64;
            let radius = obstacle.r as f64;
            match obstacle.look {
                1 => gpu
                    .spawn_sphere(
                        root,
                        0x6e6a62,
                        Pose {
                            position: Vec3::new(
                                obstacle.x as f64,
                                base + radius * 0.55,
                                obstacle.y as f64,
                            ),
                            scale: Vec3::new(radius * 2.0, radius * 1.3, radius * 2.0),
                            ..Pose::default()
                        },
                    )
                    .map_err(|err| err.to_string())?,
                2 => gpu
                    .spawn_box(
                        root,
                        0x2f6b3a,
                        Pose {
                            position: Vec3::new(obstacle.x as f64, base + 1.6, obstacle.y as f64),
                            scale: Vec3::new(radius * 1.6, 3.2, radius * 1.6),
                            ..Pose::default()
                        },
                    )
                    .map_err(|err| err.to_string())?,
                3 => gpu
                    .spawn_box(
                        root,
                        0x7fe3ff,
                        Pose {
                            position: Vec3::new(
                                obstacle.x as f64,
                                base + radius,
                                obstacle.y as f64,
                            ),
                            scale: Vec3::new(radius * 1.4, radius * 2.0, radius * 1.4),
                            yaw: 0.6,
                        },
                    )
                    .map_err(|err| err.to_string())?,
                _ => gpu
                    .spawn_box(
                        root,
                        0x6a7382,
                        Pose {
                            position: Vec3::new(obstacle.x as f64, base + 1.2, obstacle.y as f64),
                            scale: Vec3::new(radius * 2.0, 2.4, radius * 2.0),
                            ..Pose::default()
                        },
                    )
                    .map_err(|err| err.to_string())?,
            };
        }
        for hole in &layout.holes {
            let width = (hole.x1 - hole.x0) as f64;
            let depth = (hole.y1 - hole.y0) as f64;
            gpu.spawn_box(
                root,
                0x07050a,
                Pose {
                    position: Vec3::new(
                        (hole.x0 + hole.x1) as f64 * 0.5,
                        -2.0,
                        (hole.y0 + hole.y1) as f64 * 0.5,
                    ),
                    scale: Vec3::new(width, 4.0, depth),
                    ..Pose::default()
                },
            )
            .map_err(|err| err.to_string())?;
        }
        for platform in &layout.platforms {
            let width = (platform.x1 - platform.x0) as f64;
            let depth = (platform.y1 - platform.y0) as f64;
            let (bottom, top) = if platform.height > 0.0 {
                (0.0, (platform.height as f64))
            } else {
                (-4.0, 0.0)
            };
            gpu.spawn_box(
                root,
                0x8c7f6a,
                Pose {
                    position: Vec3::new(
                        (platform.x0 + platform.x1) as f64 * 0.5,
                        (bottom + top) / 2.0,
                        (platform.y0 + platform.y1) as f64 * 0.5,
                    ),
                    scale: Vec3::new(width, (top - bottom).max(0.05), depth),
                    ..Pose::default()
                },
            )
            .map_err(|err| err.to_string())?;
        }
        for ramp in &layout.ramps {
            let color = if ramp.degrees > 45 {
                0xb5653b
            } else {
                0x9a9384
            };
            gpu.spawn_mesh(root, &wedge(ramp).mesh(), color, Pose::default())
                .map_err(|err| err.to_string())?;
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
                self.gpu
                    .borrow_mut()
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
                self.gpu
                    .borrow_mut()
                    .dispose(previous.root)
                    .map_err(|err| err.to_string())?;
            }
            let mut gpu = self.gpu.borrow_mut();
            let root = gpu.insert_group();
            gpu.set_name(root, entity.k.clone())
                .map_err(|err| err.to_string())?;
            if entity.kind == "mob" {
                let radius = mob_radius(entity.tier);
                gpu.spawn_sphere(
                    root,
                    if entity.dead {
                        0x666666
                    } else {
                        mob_color(entity.tier)
                    },
                    Pose {
                        scale: Vec3::splat(radius * 2.0),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
                gpu.spawn_box(
                    root,
                    0xffe08a,
                    Pose {
                        position: Vec3::new(radius + 0.12, 0.1, 0.0),
                        scale: Vec3::new(0.24, 0.16, 0.16),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
            } else {
                let color = if entity.dead {
                    0x666666
                } else if entity.mine {
                    0x6cb6ff
                } else {
                    0xd7dde6
                };
                gpu.spawn_box(
                    root,
                    color,
                    Pose {
                        scale: Vec3::new(0.9, 1.6, 0.9),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
                gpu.spawn_box(
                    root,
                    0xffe08a,
                    Pose {
                        position: Vec3::new(0.55, 0.2, 0.0),
                        scale: Vec3::new(0.35, 0.18, 0.18),
                        ..Pose::default()
                    },
                )
                .map_err(|err| err.to_string())?;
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
                .map(|room| room.terrain.sample(entity.x, entity.y))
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
        let mut gpu = self.gpu.borrow_mut();
        gpu.set_position(
            root,
            Vec3::new(
                (entity.rx as f64) * (ROOM_SIZE as f64) + (entity.x as f64),
                up,
                (entity.ry as f64) * (ROOM_SIZE as f64) + (entity.y as f64),
            ),
        )
        .map_err(|err| err.to_string())?;
        // Game yaw 0 faces +x. Positive yaw turns toward +game y, which is +Z here.
        gpu.set_yaw(root, -(entity.face as f64))
            .map_err(|err| err.to_string())?;
        if entity.dead {
            gpu.set_scale(root, Vec3::new(1.0, 0.35, 1.0))
                .map_err(|err| err.to_string())?;
        } else {
            gpu.set_scale(root, Vec3::ONE)
                .map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    fn render_frame(&mut self) -> Result<(), String> {
        self.hide_self();
        self.gpu
            .borrow_mut()
            .render()
            .map_err(|err| err.to_string())
    }

    fn hide_self(&mut self) {
        let Some(key) = self.mine.clone() else {
            return;
        };
        let Some(body) = self.bodies.get(&key) else {
            return;
        };
        let root = body.root;
        let hide = self.gpu.borrow().camera().view() == ViewMode::First;
        let _ = self.gpu.borrow_mut().set_visible(root, !hide);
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

fn heightfield(terrain: &RoomTerrain) -> Heightfield {
    Heightfield {
        min_x: terrain.min_x,
        min_y: terrain.min_y,
        cell: terrain.cell,
        nx: terrain.nx,
        ny: terrain.ny,
        heights: terrain.heights.clone(),
        hole_below: -100.0,
    }
}

fn wedge(ramp: &Ramp) -> Wedge {
    Wedge {
        x0: ramp.x0,
        y0: ramp.y0,
        x1: ramp.x1,
        y1: ramp.y1,
        height: ramp.height,
        uphill: ramp.uphill,
    }
}
