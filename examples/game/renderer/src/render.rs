//! WebGPU scene. Rooms come from `pit_room` / `terrain` in this module; the
//! shell only forwards replicated entities and reads the camera for input.
//! GPU mount, the frame loop and mesh upload live in [`distributed_game_three`].

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use crate::architecture::city::{lights as city_lights, Lamp};
use crate::architecture::strata;
use crate::cinematic_camera::{Framing, Preset};
use distributed_game_three::gpu::{listen_canvas, CanvasListeners, CanvasOutput, GpuApp};
use distributed_game_three::three_rs_wasm::attribute::BufferAttribute;
use distributed_game_three::three_rs_wasm::camera::Camera;
use distributed_game_three::three_rs_wasm::compute::{BufferAccess, GpuBuffer};
use distributed_game_three::three_rs_wasm::geometry::{Attribute, BufferGeometry, SphereGeometry};
use distributed_game_three::three_rs_wasm::material::{
    Material, MeshBasicMaterial, MeshPhongMaterial, Side, Texture,
};
use distributed_game_three::three_rs_wasm::math::{
    Box3, Color, Frustum, Matrix4, Quaternion, Vector3,
};
use distributed_game_three::three_rs_wasm::scene::{Fog, Light, Mesh, NodeKind, Object3D};
use distributed_game_three::three_rs_wasm::shader::ShaderProgram;
use distributed_game_three::visibility::Forecast;
use distributed_game_three::{RendererConfig, TemporalMode, THREE_RS_REV};
use distributed_game_world::botany::{self, Detail, Root, Season};
use distributed_game_world::masonry::Material as Substance;
use distributed_game_world::water::coast::Coast;
use game_sim::arena::{HALF, PLAYER_RADIUS};
use game_sim::mobpit::arms::{range, yard};
use game_sim::mobpit::boundary;
use game_sim::mobpit::{
    city, pit_room, terrain, FloorPatch, PitRoomContext, PitRoomLayout, RoomTerrain, DOORWAYS,
    DOOR_HALF, ROOM_SIZE, WALL_HEIGHT,
};
use game_sim::vesper::{Kit, SWORD};
use serde::Deserialize;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlCanvasElement, PointerEvent, WheelEvent};

mod atmosphere;
mod audio;
mod avatar;
mod burns;
mod camp;
mod cascade;
mod clip;
mod closeup;
mod clouds;
mod compute;
mod denoise;
#[path = "render/underwater/camera.rs"]
mod dive_camera;
mod drifts;
mod environment;
mod excavation;
mod fauna;
mod fight;
mod finishes;
mod fire;
mod firearms;
mod fitting;
mod flight;
mod foreground;
mod foundry;
mod grass;
mod grotto;
mod grove;
mod growth;
mod guardians;
mod landmark;
mod look;
mod particles;
mod portrait;
mod quadruped;
mod sparring;
use portrait::Portrait;
mod companion_cues;
mod companion_models;
mod raptor;
mod replica;
mod shards;
use crate::habitat::focus as close_plants;
mod graphics;
mod lantern;
mod life;
mod lightning;
mod local_lights;
mod magma;
mod mountains;
mod overcast;
mod overgrowth;
mod panorama;
mod practice;
mod props;
use practice::Training;
mod rain;
mod reef;
mod ruin;
mod seabed;
mod shade;
mod star;
mod surf;
mod temple;
mod temporal;
mod tracks;
mod traffic;
mod tree_cover;
mod vista;
mod warmup;
mod water;
mod wildfire;
mod wood;
use crate::habitat;
use crate::locomotion::within_a_turn;
use crate::room_window::{
    self, Demand, MeshCache, RoomWindow, StreamBudget, TerrainCache, CITY_REACH, HABITAT_REACH,
};
use crate::step::step_components;
use crate::terrain_mesh::visible_terrain;
use crate::wall_layout::wall_pieces;
use environment::Environment;

/// Compile independent effects against a shared device, then attach their
/// nodes in a fixed order. These closures live only during GPU startup.
type Attach<T> = Box<dyn FnOnce(&mut GpuApp) -> Result<T, String>>;

const EYE: f64 = 1.6;

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
}

/// Asset and terrain workers instantiate the same compiled module.
#[wasm_bindgen(js_name = rendererModule)]
pub fn renderer_module() -> JsValue {
    wasm_bindgen::module()
}

/// Visual preparation only. Movement and collision keep their own terrain.
#[wasm_bindgen(js_name = terrainSamples)]
pub fn terrain_samples(seed: u32, x: i32, y: i32) -> Vec<f32> {
    terrain(&PitRoomContext { seed, x, y }).heights
}

/// One predicted tick. State is `x y vx vy dash cd z vz air buf held ambient travel drive dents`.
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

/// Predict movement and the local avatar's heading in a reusable frame.
/// The 15 state values precede the 7 input values. On return slot 15
/// contains the heading in radians, or NaN when the command didn't turn.
///
/// # Errors
///
/// A string when the buffer doesn't contain one state and one input.
#[wasm_bindgen(js_name = pitStepFrame)]
pub fn pit_step_frame(frame: &mut [f64], seed: u32, x: i32, y: i32) -> Result<(), JsValue> {
    crate::step::step_frame(frame, seed, x, y).map_err(|err| JsValue::from_str(&err.to_string()))
}

/// Apply an authoritative soil change before replaying movement, even while
/// the renderer is waiting for its device or the next room's first mesh.
#[wasm_bindgen(js_name = pitStepEarth)]
pub fn pit_step_earth(seed: u32, x: i32, y: i32, bytes: &[u8]) -> bool {
    use game_sim::mobpit::earth::{observe, Excavation};
    let Some(cuts) = Excavation::unpack(bytes) else {
        return false;
    };
    observe(PitRoomContext { seed, x, y }, cuts);
    true
}

/// Water-only deltas update prediction without rebuilding the floor.
#[wasm_bindgen(js_name = pitStepPools)]
pub fn pit_step_pools(seed: u32, x: i32, y: i32, bytes: &[u8]) -> bool {
    game_sim::mobpit::earth::observe_pools(PitRoomContext { seed, x, y }, bytes)
}

/// Predict a fixed command against the last known physical airframes.
///
/// # Errors
/// Rejects a malformed state, stand report or input.
#[wasm_bindgen(js_name = flightStepFields)]
pub fn flight_step_fields(
    state: &[f64],
    input: &[f64],
    reports: &[f64],
    seed: u32,
) -> Result<Vec<f64>, JsValue> {
    crate::step::airfield::predict(state, input, reports, seed).map_err(JsValue::from_str)
}

/// Request control deflections for an airborne channel crossing.
///
/// # Errors
/// Rejects a malformed state or waypoint.
#[wasm_bindgen(js_name = flightCruise)]
pub fn flight_cruise(
    state: &[f64],
    seed: u32,
    destination: &[f64],
    engage: bool,
) -> Result<Vec<f64>, JsValue> {
    crate::step::airfield::cruise(state, seed, destination, engage).map_err(JsValue::from_str)
}

/// Read the door, height and return-to-field indicators from the simulation.
///
/// # Errors
/// Rejects a malformed state or stand report.
#[wasm_bindgen(js_name = flightInstruments)]
pub fn flight_instruments(state: &[f64], reports: &[f64], seed: u32) -> Result<Vec<f64>, JsValue> {
    crate::step::airfield::instruments(state, reports, seed).map_err(JsValue::from_str)
}

#[wasm_bindgen]
pub struct PitRenderer {
    inner: Rc<RefCell<Inner>>,
    listeners: Option<CanvasListeners>,
}

impl PitRenderer {
    fn install_avatars(&self, models: Rc<avatar::Models>) {
        let mut inner = self.inner.borrow_mut();
        inner.avatars = Some(models);
        inner.avatars_due = true;
        for body in inner.bodies.values_mut() {
            if body.avatar.is_some() {
                body.appearance = None;
            }
        }
    }
}

#[wasm_bindgen]
impl PitRenderer {
    /// Predict a vehicle at the edge of this room without changing the
    /// camera origin, moving seats, or taking ownership of the next room.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed state and input buffers.
    #[wasm_bindgen(js_name = streetStep)]
    pub fn street_step(
        &self,
        state: &[f64],
        input: &[f64],
        seed: u32,
        x: i32,
        y: i32,
        previous: i8,
    ) -> Result<Vec<f64>, JsValue> {
        let inner = &mut *self.inner.borrow_mut();
        let context = PitRoomContext { seed, x, y };
        crate::step::step_with_neighbour(state, input, context, previous, move |target| {
            inner.road_ahead(target)
        })
        .map(|(next, preview)| {
            let mut words = next.to_vec();
            words.push(f64::from(preview));
            words
        })
        .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Open a WebGPU device on `canvas` and an empty scene. Fails when the
    /// browser has no WebGPU adapter (`three-rs-wasm` has no WebGL2 fallback).
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or shader failure.
    // The first six positional arguments are the existing Wasm ABI.
    #[allow(clippy::too_many_arguments)]
    pub async fn mount(
        #[wasm_bindgen(unchecked_param_type = "HTMLCanvasElement | OffscreenCanvas")]
        canvas: HtmlCanvasElement,
        habitats: bool,
        training: Option<u8>,
        airfield: Option<bool>,
        guardians: Option<js_sys::Promise>,
        software: Option<js_sys::Function>,
        temporal: Option<String>,
        quality: Option<String>,
        inspect: Option<bool>,
    ) -> Result<PitRenderer, JsValue> {
        let temporal = match temporal.as_deref() {
            Some("auto") if habitats => None,
            mode => Some(
                mode.unwrap_or("off")
                    .parse::<TemporalMode>()
                    .map_err(JsValue::from_str)?,
            ),
        };
        use distributed_game_three::render::quality::Tier;
        let fixed = match quality.as_deref() {
            None | Some("legacy" | "auto") => None,
            Some(tier) => Some(tier.parse::<Tier>().map_err(JsValue::from_str)?),
        };
        let (mut inner, software) = Inner::mount(
            canvas.clone(),
            habitats,
            training.unwrap_or(0),
            airfield.unwrap_or(false),
            guardians,
            Presentation {
                software,
                temporal,
                tiered: quality.as_deref() == Some("auto") || fixed.is_some(),
            },
        )
        .await
        .map_err(|err| JsValue::from_str(&err))?;
        let quality = if quality.as_deref() == Some("auto") {
            Some(if software { Tier::Low } else { Tier::High })
        } else {
            fixed
        };
        if let Some(tier) = quality {
            inner.graphics = graphics::Graphics::new(Some(tier as u8), habitats);
            if habitats {
                let film = distributed_game_three::film::Film {
                    tier: Some(tier),
                    ..Default::default()
                };
                // A compact view at Low never schedules the six optional
                // shaders. Keep direct mounts and explicit inspectors free
                // to switch to any stage without reopening the device.
                if software && tier == Tier::Low && inspect == Some(false) {
                    inner.graphics.defer_transport();
                    inner.gpu.set_film(film);
                } else if let Err(err) = inner.gpu.enable_transport(film).await {
                    inner.graphics.disable_transport(Some(err.to_string()));
                    inner.gpu.set_film(distributed_game_three::film::Film {
                        tier: Some(Tier::Low),
                        ..film
                    });
                }
            }
            inner.apply_quality().map_err(|e| JsValue::from_str(&e))?;
        }
        let inner = Rc::new(RefCell::new(inner));
        // Worker playback restores the recorded camera and has no DOM input.
        let listeners = if canvas.is_instance_of::<web_sys::OffscreenCanvas>() {
            None
        } else {
            Some(listen(&canvas, &inner)?)
        };
        Ok(Self { inner, listeners })
    }

    /// Drop canvas listeners so a later [`Self::mount`] on the same canvas
    /// sees one response per gesture.
    pub fn dispose(&mut self) {
        self.listeners.take();
    }

    /// Target candidates are the actual nearby rendered walkers. Each row
    /// contains block, route slot, feet, velocity and unobstructed sight.
    #[wasm_bindgen(js_name = streetPeople)]
    pub fn street_people(&self, seconds: f64) -> Vec<f32> {
        let mut inner = self.inner.borrow_mut();
        inner.street.seconds = seconds;
        inner.street.targets.clone()
    }

    /// Use the last displayed skeleton with the camera that drew it. A
    /// fixed offset from the replicated feet floats over a fallen person.
    #[wasm_bindgen(js_name = streetMarker)]
    pub fn street_marker(&self, x: i32, y: i32, slot: u16) -> Vec<f64> {
        let inner = self.inner.borrow();
        let Some(view) = &inner.presented else {
            return Vec::new();
        };
        let Some(index) = slot.checked_sub(1) else {
            return Vec::new();
        };
        let key = format!("street/{x}/{y}/{index}");
        let Some(mut ndc) = inner
            .bodies
            .get(&key)
            .and_then(|body| body.avatar.as_ref())
            .and_then(|avatar| avatar.marker(inner.gpu.scene()).ok())
            .and_then(|point| project_point(&view.projection, point))
        else {
            return Vec::new();
        };
        let (width, height) = inner.gpu.css_size();
        // When the player kneels over the target the marker can land
        // across their face. Lift it just clear of the nearer head and
        // ease the adjustment out as their silhouettes separate.
        if !inner.first_person {
            if let Some(head) = inner
                .bodies
                .get("controlled")
                .and_then(|body| body.avatar.as_ref())
                .and_then(|a| a.focus(inner.gpu.scene()).ok())
            {
                let project = |p| project_point(&view.projection, p);
                if let (Some(center), Some(top)) =
                    (project(head), project(head + Vector3::Y * 0.31))
                {
                    let dx = (ndc.x - center.x).abs() * 0.5 * width;
                    let dy = (ndc.y - center.y).abs() * 0.5 * height;
                    let pad = ((top.y - center.y).abs() * 0.5 * height).max(12.);
                    let overlap = crate::locomotion::smooth((27. + 1.5 * pad - dx) / (0.8 * pad))
                        * crate::locomotion::smooth(3.5 - dy / pad);
                    ndc.y += overlap * (top.y - ndc.y).max(0.);
                }
            }
        }
        vec![(ndc.x + 1.) * 0.5 * width, (1. - ndc.y) * 0.5 * height]
    }

    /// Voice profile then face, chest, hips and both hands in the game's
    /// world axes (x, y, height). Queries follow sync, after both rigs move.
    #[wasm_bindgen(js_name = fightSoundSources)]
    pub fn fight_sound_sources(&self, key: &str) -> Vec<f64> {
        let inner = self.inner.borrow();
        let Some(body) = inner.bodies.get(key) else {
            return Vec::new();
        };
        let Some(points) = body
            .avatar
            .as_ref()
            .and_then(|a| a.sound_sources(inner.gpu.scene()).ok())
        else {
            return Vec::new();
        };
        let origin = inner.world(0., 0., 0.);
        let mut sources = Vec::with_capacity(16);
        sources.push(body.appearance.and_then(|a| a.model).unwrap_or(0) as f64);
        for point in points {
            let p = point - origin;
            sources.extend([p.x, -p.z, p.y]);
        }
        sources
    }

    /// The motion bank is installed on entering a populated street.
    #[wasm_bindgen(js_name = setFightMotions)]
    pub fn set_fight_motions(&self, bytes: Vec<u8>) -> Result<(), JsValue> {
        self.with(|inner| inner.fights.install(bytes))
    }

    /// Both actors use this checkpoint. The client can read the resolved
    /// timing windows but cannot decide when contact scores.
    #[wasm_bindgen(js_name = fightFrame)]
    pub fn fight_frame(&self, key: &str, bytes: &[u8]) -> Result<String, JsValue> {
        self.inner
            .borrow_mut()
            .fights
            .observe(key, bytes)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// The tick in the pose on screen. Between room updates it can move
    /// through a committed wind-up but never predict an unconfirmed impact.
    #[wasm_bindgen(js_name = fightSoundTick)]
    pub fn fight_sound_tick(&self, key: &str) -> Option<f64> {
        self.inner.borrow().fights.presented(key)
    }

    /// Install the shared player models atomically. Existing bodies pick
    /// them up on the next sync, including players already in the room.
    #[wasm_bindgen(js_name = setAvatars)]
    pub fn set_avatars(&self, kael: Vec<u8>, lyra: Vec<u8>) -> Result<(), JsValue> {
        let models = avatar::Models::load(kael, lyra).map_err(|e| JsValue::from_str(&e))?;
        self.install_avatars(Rc::new(models));
        Ok(())
    }

    /// The browser editor uses the authority's exact slot layout and unlocks.
    #[wasm_bindgen(js_name = wardrobeCatalog)]
    pub fn wardrobe_catalog(&self) -> String {
        crate::wardrobe::catalog()
    }

    /// Visible rigs, Kael, Lyra, moving, attacking, jumping, dashing, firing,
    /// each of the three melee stages, guarding, and drawn as in the creator.
    #[wasm_bindgen(js_name = avatarStats)]
    pub fn avatar_stats(&self) -> Vec<u32> {
        let mut stats = [0; 13];
        for player in self
            .inner
            .borrow()
            .bodies
            .values()
            .filter_map(|b| b.avatar.as_ref())
        {
            player.count(&mut stats);
        }
        stats.to_vec()
    }

    /// The controlled or nearest usable ride. The simulation checks actual
    /// reach and ground contact again when it receives the command.
    #[wasm_bindgen(js_name = streetRide)]
    pub fn street_ride(&self) -> Option<String> {
        self.inner.borrow().street.name.map(str::to_owned)
    }

    /// Displayed chassis centre, yaw, tyre angles and contact counts.
    #[wasm_bindgen(js_name = streetPose)]
    pub fn street_pose(&self) -> Vec<f64> {
        self.inner.borrow().street.telemetry.to_vec()
    }

    /// Parked and occupied vehicles, residents, walkers, local drive word,
    /// distinct outfits and residents currently on the Vesper rig.
    #[wasm_bindgen(js_name = streetStats)]
    pub fn street_stats(&self) -> Vec<u32> {
        let inner = self.inner.borrow();
        let mut stats = inner.street.stats.to_vec();
        stats.push(
            inner
                .bodies
                .iter()
                .filter(|(key, body)| {
                    key.starts_with("street/") && body.avatar.as_ref().is_some_and(|a| a.visible)
                })
                .count() as u32,
        );
        stats
    }

    /// Grey is stationary, green shows object movement, blue is camera
    /// motion and red marks samples that reject history.
    #[wasm_bindgen(js_name = setMotionDebug)]
    pub fn set_motion_debug(&self, enabled: bool) {
        self.inner.borrow_mut().gpu.set_motion_debug(enabled);
    }

    /// Mode (0 off, 1 native, 2 upscale), scene and output sizes, samples,
    /// resets, moving instances, matched poses, deformed instances, edit
    /// regions, motion draw calls, mirrored geometry bytes and instances
    /// with a registered material deformation.
    #[wasm_bindgen(js_name = temporalStats)]
    pub fn temporal_stats(&self) -> Vec<u32> {
        let stats = self.inner.borrow().gpu.temporal_stats();
        let mode = match stats.mode {
            TemporalMode::Off => 0,
            TemporalMode::Native => 1,
            TemporalMode::Upscale => 2,
        };
        vec![
            mode,
            stats.scene[0],
            stats.scene[1],
            stats.output[0],
            stats.output[1],
            stats.samples,
            stats.resets,
            stats.draws,
            stats.matches,
            stats.deformed,
            stats.invalidations,
            stats.commands,
            stats.geometry_bytes.min(u64::from(u32::MAX)) as u32,
            stats.custom,
        ]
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
        inner.framing = Framing::new(Preset::Custom);
        inner.distance = radius.clamp(inner.min_orbit(), 60.0);
        inner.orbit_pending = Vector3::ZERO;
    }

    /// Select a walk camera while keeping the current heading.
    #[wasm_bindgen(js_name = setCameraPreset)]
    pub fn set_camera_preset(&self, name: &str) {
        let mut inner = self.inner.borrow_mut();
        if let Some(preset) =
            Preset::parse(name).filter(|_| inner.environment.is_some() && inner.airfield.is_none())
        {
            let inner = &mut *inner;
            let snap = (inner.frames == 0 || inner.clock.reduced) && inner.street.current.id() == 0;
            inner
                .framing
                .select(preset, snap, &mut inner.orbit_pitch, &mut inner.distance);
            inner.orbit_pending = Vector3::ZERO;
        }
    }

    #[wasm_bindgen(js_name = cameraPreset)]
    pub fn camera_preset(&self) -> String {
        self.inner.borrow().framing.preset.name().to_owned()
    }

    /// Set the arrival heading without replacing the selected walk framing.
    #[wasm_bindgen(js_name = setCameraBearing)]
    pub fn set_camera_bearing(&self, alpha: f64) {
        let mut inner = self.inner.borrow_mut();
        inner.orbit_yaw = alpha + std::f64::consts::FRAC_PI_2;
        inner.orbit_pending.x = 0.;
    }

    /// Stage a completed worker job without waiting for any other room.
    #[wasm_bindgen(js_name = stageTerrain)]
    pub fn stage_terrain(&self, seed: u32, x: i32, y: i32, heights: Vec<f32>) -> bool {
        self.inner
            .borrow_mut()
            .terrain_cache
            .stage((seed, x, y), heights)
    }

    /// A join or handoff can replay inputs before the next frame moves
    /// the camera. Both the old window and staged worker results are valid
    /// sources. Leave a cache miss to pitStepFields' ordinary cold path.
    #[wasm_bindgen(js_name = primePrediction)]
    pub fn prime_prediction(&self, seed: u32, x: i32, y: i32) -> bool {
        let inner = self.inner.borrow();
        let context = PitRoomContext { seed, x, y };
        if let Some(room) = inner.rooms.get(&(x, y)).filter(|r| r.context == context) {
            // The ticket can arrive before observePieces publishes this
            // destination as the focus. Keep that later notification intact.
            let watched = inner.news.get(&(x, y)).map(|news| news.report(seed));
            // RoomMovement applies the latest excavation report itself.
            // Seeding it from an altered surface would dig each hole twice.
            let floor = room.original.as_ref().unwrap_or(&room.terrain);
            return game_sim::mobpit::prime_prediction_with_pieces(
                context,
                &floor.heights,
                watched.as_ref(),
            );
        }
        inner
            .terrain_cache
            .get((seed, x, y))
            .is_some_and(|floor| game_sim::mobpit::prime_prediction(context, &floor.heights))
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
        // The first sample has no previous camera target. Easing from the
        // room origin would send the eye through the bed and props during
        // a cold join or device recovery. Adjacent handoffs keep momentum.
        // Rescue changes locations in one tick, sometimes by 16 km.
        // Forget the chase target before returning control on the apron.
        let rescue = inner.airfield.as_ref().is_some_and(|f| f.rescue.snap());
        if inner.first_person || inner.snap_follow || rescue {
            inner.follow = at;
            inner.snap_follow = false;
            inner.framing.reset_motion();
        } else {
            let k = inner.framing.follow_blend(dt_ms, inner.on_foot_framing());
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
        // The habitat cycle writes its own scene fog and light from the
        // current spatial front or local preview during the frame.
        if inner.environment.is_some() {
            return;
        }
        if let Some((_, x, y)) = inner.focus.filter(|&(_, x, y)| yard::practice((x, y))) {
            inner.sky = Sky {
                color: palette(0x9bbfca),
                tint: palette(0xe3f5ff),
                clear_m: if (x, y) == yard::RANGE { 94. } else { 21. },
                fade_m: if (x, y) == yard::RANGE { 54. } else { 63. },
                light: 1.07,
            };
            return;
        }
        let k = 1.0 - (-dt_ms / 600.0).exp();
        let desired = palette(color);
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
        let mut inner = self.inner.borrow_mut();
        if let Some(env) = &mut inner.environment {
            if env.weather != phase {
                env.weather = phase;
                inner.graphics.relight();
            }
        } else if let Some(grid) = &mut inner.grid {
            grid.weather = phase;
        }
    }

    /// These presentation choices never enter the flight commands.
    #[wasm_bindgen(js_name = setFlightView)]
    pub fn set_flight_view(&self, dusk: bool, rear: bool, blur: bool) {
        if let Some(field) = &mut self.inner.borrow_mut().airfield {
            field.dusk = dusk;
            field.rear = rear;
            field.blur = blur;
        }
    }

    /// Choose a local cloud formation. Rainfall and winds stay authoritative.
    #[wasm_bindgen(js_name = setClouds)]
    pub fn set_clouds(&self, formation: u8) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            env.set_clouds(formation);
        }
    }

    /// Seeded [bearing, spacing, density, height, cirrus] for an authored family.
    #[wasm_bindgen(js_name = cloudProfile)]
    pub fn cloud_profile(&self, family: u8) -> Vec<f32> {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .map(|env| env.cloud_profile(family))
            .unwrap_or_default()
    }

    /// Set the local volume parameters, or return to preset values with an empty slice.
    #[wasm_bindgen(js_name = setCloudProfile)]
    pub fn set_cloud_profile(&self, settings: &[f32]) -> Result<(), JsValue> {
        self.with(|inner| {
            if let Some(env) = &mut inner.environment {
                env.set_cloud_profile(settings)?;
            }
            Ok(())
        })
    }

    /// Local solar time in hours, season fraction, time multiplier and flashes.
    #[wasm_bindgen(js_name = setDaylight)]
    pub fn set_daylight(&self, hour: f64, season: f32, scale: f64, flashes: bool) {
        if hour.is_finite() && season.is_finite() && scale.is_finite() {
            let mut inner = self.inner.borrow_mut();
            if let Some(env) = &mut inner.environment {
                let old = (env.cycle.weather.clock.hour, env.cycle.season);
                env.cycle.configure(hour, season, scale, flashes);
                if old != (env.cycle.weather.clock.hour, env.cycle.season) {
                    // An explicit sun jump can change every colour without
                    // changing depth. Normal clock progression keeps history.
                    inner.graphics.relight();
                    inner.gpu.reset_temporal();
                }
            }
        }
    }

    /// Current local solar time in hours. The renderer advances it from frame deltas.
    #[wasm_bindgen(js_name = solarHour)]
    pub fn solar_hour(&self) -> f64 {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .map_or(0., |env| env.cycle.weather.clock.hour)
    }

    /// Local ocean spectrum and response of the porous banks. No simulation state is changed.
    #[wasm_bindgen(js_name = setOcean)]
    pub fn set_ocean(&self, profile: i8, foam: f32, lifetime: f32, wash: f32, drainage: f32) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            let scale = |v: f32| if v.is_finite() { v.clamp(0.05, 4.) } else { 1. };
            env.water
                .set_profile((0..=2).contains(&profile).then_some(profile as u8));
            env.water
                .set_controls(distributed_game_world::water::shore::FoamControls {
                    amount: scale(foam),
                    lifetime: scale(lifetime),
                    wash_off: scale(wash),
                    absorption: scale(drainage),
                });
        }
    }

    /// Reports the active transform backend after any device fallback.
    #[wasm_bindgen(js_name = oceanCompute)]
    pub fn ocean_compute(&self) -> bool {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .is_some_and(|env| env.water.gpu_fft_enabled())
    }

    /// Nine-probe pose at a point in room coordinates, for floating decorations.
    #[wasm_bindgen(js_name = hullPose)]
    pub fn hull_pose(&self, rx: i32, ry: i32, x: f32, y: f32, heading: f32) -> Vec<f32> {
        let inner = self.inner.borrow();
        let (Some(env), Some(room)) = (&inner.environment, inner.rooms.get(&(rx, ry))) else {
            return Vec::new();
        };
        let pose = env.water.buoyancy(&room.context, x, y, heading);
        vec![pose.heave, pose.pitch, pose.roll, pose.wet_fraction]
    }

    /// Local hull height, pitch, roll, time afloat, live wakes, and
    /// measured deck attachment errors (metres and quaternion distance),
    /// grip error, tip radius and height, catches, effort, bow rise,
    /// interior coverage and third-person weapon visibility.
    #[wasm_bindgen(js_name = skiffStats)]
    pub fn skiff_stats(&self) -> Vec<f64> {
        let inner = self.inner.borrow();
        let Some(env) = &inner.environment else {
            return Vec::new();
        };
        inner
            .vessels
            .iter()
            .find(|v| v.controlled)
            .and_then(|v| {
                let blade = inner
                    .bodies
                    .get("controlled")?
                    .avatar
                    .as_ref()?
                    .blade_visible();
                env.surf.skiff_stats(&inner.gpu, v, blade)
            })
            .unwrap_or_default()
    }

    /// The field guide uses the Rust catalog as its source of truth.
    #[wasm_bindgen(js_name = plantingCatalog)]
    pub fn planting_catalog(&self) -> String {
        let rows: Vec<_> = botany::BIOMES
            .iter()
            .map(|h| (h.id, h.label, h.water, h.members.len()))
            .collect();
        serde_json::to_string(&rows).expect("static habitat metadata")
    }

    /// Restart the visual planting in every streamed room. Room layouts and
    /// collision masks remain owned by the authoritative world.
    #[wasm_bindgen(js_name = setPlanting)]
    pub fn set_planting(&self, id: &str) -> bool {
        let Some(choice) = botany::habitat(id) else {
            return false;
        };
        let mut inner = self.inner.borrow_mut();
        let Some(env) = &mut inner.environment else {
            return false;
        };
        env.cover.preset = match choice {
            botany::Biome::Auto => None,
            botany::Biome::Preset(b) => Some(b.id),
        };
        true
    }

    #[wasm_bindgen(js_name = fireCatalog)]
    pub fn fire_catalog(&self) -> String {
        use distributed_game_world::combustion::{FirePreset, PaletteId};
        serde_json::to_string(&(
            FirePreset::ALL.map(FirePreset::id),
            PaletteId::ALL.map(PaletteId::id),
        ))
        .expect("static fire metadata")
    }

    #[wasm_bindgen(js_name = setFire)]
    pub fn set_fire(&self, preset: &str, palette: &str, lit: bool) -> bool {
        use distributed_game_world::combustion::{FirePreset, PaletteId};
        let Some(preset) = FirePreset::from_id(preset) else {
            return false;
        };
        let palette = match palette {
            "auto" => None,
            id => {
                let Some(color) = PaletteId::from_id(id) else {
                    return false;
                };
                Some(color)
            }
        };
        let mut inner = self.inner.borrow_mut();
        let Some(env) = &mut inner.environment else {
            return false;
        };
        env.fire.set(preset, palette, lit);
        inner.graphics.relight();
        true
    }

    /// Supply only the compact authoritative fields. Terrain and per-frame
    /// simulation stay native, including across a change of room owner.
    #[wasm_bindgen(js_name = observeLife)]
    pub fn observe_life(&self, packet: &str) -> Result<(), String> {
        let observations: Vec<life::Observation> =
            serde_json::from_str(packet).map_err(|e| e.to_string())?;
        let mut inner = self.inner.borrow_mut();
        for o in observations {
            if inner.focus.is_some_and(|(_, x, y)| x == o.rx && y == o.ry) {
                inner.clock.observe(o.epoch);
            }
            let now = inner.street.time(inner.clock.seconds);
            let Inner {
                gpu,
                rooms,
                environment,
                clock,
                ..
            } = &mut *inner;
            if let Some(room) = rooms.get_mut(&(o.rx, o.ry)) {
                let incoming = game_sim::mobpit::street::incident::observe(
                    &o.street,
                    &mut room.residents,
                    now,
                );
                if let Some(env) = environment
                    .as_mut()
                    .filter(|_| !clock.reduced && !incoming.is_empty())
                {
                    let blows: Vec<_> = incoming
                        .iter()
                        .filter(|i| {
                            i.age(now) < 0.51 && !room.incidents.iter().any(|prev| prev.same(**i))
                        })
                        .copied()
                        .filter_map(traffic::trails::debris)
                        .collect();
                    if !blows.is_empty() {
                        env.dust
                            .raise(gpu, room.root, &blows, env.time, |x, y| {
                                sample_height(&room.terrain, x, y)
                            })
                            .map_err(|e| e.to_string())?;
                    }
                }
                room.incidents = incoming;
                room.living.observe(o, &room.context, now);
            }
        }
        // Push only the facing bits of an observed neighbour into the
        // ice mesh. A crack may be owned across a doorway from this floe.
        let now = inner.clock.seconds as u32;
        for room in inner.rooms.values_mut() {
            room.living.age_unobserved(now);
        }
        let holes: Vec<_> = inner
            .rooms
            .iter()
            .filter(|(_, r)| r.living.cracks != 0)
            .map(|(&key, r)| (key, r.living.cracks))
            .collect();
        for (&(x, y), room) in &mut inner.rooms {
            if let Some(sheet) = &mut room.waterfall {
                sheet.sides = game_sim::mobpit::DOORWAYS.map(|(side, (dx, dy))| {
                    let border = match side {
                        1 => 0x0101_0101_0101_0101,
                        2 => 0x8080_8080_8080_8080,
                        4 => 0xff,
                        _ => 0xff00_0000_0000_0000,
                    };
                    holes
                        .iter()
                        .find(|(key, _)| *key == (x + dx, y + dy))
                        .map_or(0, |(_, mask)| mask & border)
                });
            }
        }
        Ok(())
    }

    /// How the stones of the walls around are now. Returns, as JSON, what a
    /// player collides with in the room in focus, where that changed.
    #[wasm_bindgen(js_name = observePieces)]
    pub fn observe_pieces(&self, packet: &str) -> Result<Option<String>, String> {
        let news = serde_json::from_str(packet).map_err(|e| e.to_string())?;
        let told = self.inner.borrow_mut().observe_pieces(news)?;
        Ok(told.map(|report| {
            serde_json::json!({
                "seed": report.seed,
                "x": report.x,
                "y": report.y,
                "damage": report.damage,
                "city": report.city,
                "parking": report.parking,
                "built": report.built,
                "loose": report.loose,
            })
            .to_string()
        }))
    }

    #[wasm_bindgen(js_name=worldMode)]
    pub fn world_mode(&self, mode: u8, seasonal: bool, roots: bool) {
        self.inner
            .borrow_mut()
            .clock
            .configure(mode.min(2), seasonal, roots);
    }

    #[wasm_bindgen(js_name=worldInfo)]
    pub fn world_info(&self) -> String {
        let inner = self.inner.borrow();
        inner
            .focus
            .and_then(|(_, x, y)| inner.rooms.get(&(x, y)))
            .map_or_else(
                || "{}".to_owned(),
                |r| {
                    let design = inner
                        .environment
                        .as_ref()
                        .is_some_and(|e| e.style.is_some());
                    inner.clock.info(r, &inner.rooms, design)
                },
            )
    }

    /// Read once, when the player first reaches an open bed. Keep the
    /// catalogue and preview silhouettes keyed to the same native recipes.
    #[wasm_bindgen(js_name=gardenSeeds)]
    pub fn garden_seeds(&self) -> String {
        let seeds: Vec<_> = (1..=game_sim::mobpit::living::SEED_COUNT)
            .filter_map(|id| {
                let species = botany::garden_seed_species(id)?.info();
                Some((id, habitat::garden_seed_name(id)?, species.scientific_name))
            })
            .collect();
        serde_json::to_string(&seeds).expect("fixed garden seed labels")
    }

    /// Current water surfaces, sampled ice and known landmarks for the map.
    #[wasm_bindgen(js_name=chartSurvey)]
    pub fn chart_survey(&self) -> String {
        let inner = self.inner.borrow();
        inner.clock.chart(&inner.rooms)
    }

    /// Project the local rainfall, snow and surface height on the shared
    /// clock. Opening the controls or scrubbing this series never changes it.
    #[wasm_bindgen(js_name=waterForecast)]
    pub fn water_forecast(&self) -> Vec<f32> {
        let inner = self.inner.borrow();
        let [x, y, _] = inner.clock.feet;
        inner
            .focus
            .and_then(|(_, rx, ry)| inner.rooms.get(&(rx, ry)))
            .map(|r| crate::outlook::forecast(&r.context, [x, y], inner.clock.seconds))
            .unwrap_or_default()
    }

    /// Install a complete landscape material set, or return to the baked
    /// defaults with an empty slice. Geometry and physics are unchanged.
    #[wasm_bindgen(js_name=setRegion)]
    pub fn set_region(&self, data: &[u8], strength: f32) -> Result<(), String> {
        let mut inner = self.inner.borrow_mut();
        let Inner {
            gpu, environment, ..
        } = &mut *inner;
        environment
            .as_mut()
            .ok_or("World renderer unavailable")?
            .finishes
            .install_region(gpu, data, strength)
    }

    /// Blending an installed set takes no texture uploads.
    #[wasm_bindgen(js_name=setRegionStrength)]
    pub fn set_region_strength(&self, strength: f32) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            env.finishes.set_region_strength(strength);
        }
    }

    #[wasm_bindgen(js_name=setConcept)]
    pub fn set_concept(&self, metadata: &str, side: u32, packed: &[u8]) -> Result<(), String> {
        let (style, tag) = if metadata.is_empty() {
            (None, "auto")
        } else {
            let proposal = crate::concept::parse_metadata(metadata)?;
            (Some(proposal.style), proposal.material)
        };
        let mut inner = self.inner.borrow_mut();
        let Inner {
            gpu,
            rooms,
            environment,
            ..
        } = &mut *inner;
        let env = environment.as_mut().ok_or("World renderer unavailable")?;
        env.finishes.apply_concept(gpu, rooms, tag, side, packed)?;
        if env.style != style {
            env.style = style;
            for room in rooms.values_mut() {
                room.refresh = room.landscape.is_some();
                room.living.authored = style.is_some();
                room.living.rebuild = true;
            }
        }
        Ok(())
    }

    /// Select a precomputed material. Validation precedes any replacement.
    #[wasm_bindgen(js_name = setFinish)]
    pub fn set_finish(&self, tag: &str, side: u32, data: &[u8]) -> Result<(), String> {
        let mut inner = self.inner.borrow_mut();
        let Inner {
            gpu,
            environment,
            rooms,
            ..
        } = &mut *inner;
        let env = environment.as_mut().ok_or("habitats not active")?;
        env.finishes.apply(gpu, rooms, tag, side, data)
    }

    #[wasm_bindgen(js_name = surfaceStats)]
    pub fn surface_stats(&self) -> Vec<f64> {
        let inner = self.inner.borrow();
        let (resident, uploads, _) = inner.gpu.renderer().resource_counts();
        let (geometry, bytes, _, _) = inner.gpu.renderer().transfer_counts();
        vec![
            resident as f64,
            uploads as f64,
            geometry as f64,
            bytes as f64,
        ]
    }

    /// Acoustic input for the separate, opt-in AudioWorklet guest.
    #[wasm_bindgen(js_name = soundFrame)]
    pub fn sound_frame(&self) -> Vec<f32> {
        let inner = self.inner.borrow();
        let Ok(camera) = inner.gpu.scene().get(inner.camera) else {
            return vec![0.; crate::audio_layout::FRAME_LEN];
        };
        let right = camera.quaternion * Vector3::new(1., 0., 0.);
        if let Some(field) = &inner.airfield {
            return field.sound(camera.position, right, inner.first_person && !field.rear);
        }
        let Some(env) = &inner.environment else {
            return vec![0.; crate::audio_layout::FRAME_LEN];
        };
        let mut frame = env.sound_frame(inner.follow, right);
        audio::append_water(&inner, env, camera.position, right, &mut frame);
        inner.street.audio(right, &mut frame);
        env.footfalls.write(right, &mut frame);
        frame
    }

    /// Apply the page's pacing budget to the backing buffer. Camera and
    /// marker coordinates continue to use CSS pixels at every budget.
    #[wasm_bindgen(js_name = setFramePixels)]
    pub fn set_frame_pixels(&self, pixels: u32) {
        self.inner
            .borrow_mut()
            .gpu
            .set_pixel_limit(Some(pixels.max(1)));
    }

    /// Habitats lighting. Zero disables it, one filters rays and two shows raw rays.
    #[wasm_bindgen(js_name = setDenoising)]
    pub fn set_denoising(&self, mode: u8) {
        let inner = &mut *self.inner.borrow_mut();
        if inner.environment.is_some() {
            inner.rays.set(&mut inner.gpu, mode);
        }
    }

    /// Preserve the original CSS size and density across replay devices.
    /// Cap playback targets even when the take has no frame pixel limit.
    #[wasm_bindgen(js_name = setRecordedDisplay)]
    pub fn set_recorded_display(&self, width: u32, height: u32, density: f64) {
        let [w, h] = [width, height].map(|n| n.clamp(1, 16_384));
        let scale = density
            .max(f64::EPSILON)
            .min(4096. / f64::from(w.max(h)))
            .min((8_294_400. / f64::from(w * h)).sqrt());
        self.inner
            .borrow_mut()
            .gpu
            .set_display_override(Some(([w, h], scale)));
    }

    /// The wide sun map always remains available in habitats. Drop only
    /// the extra close-up pass when the browser cannot sustain both.
    #[wasm_bindgen(js_name = setDetailShadows)]
    pub fn set_detail_shadows(&self, enabled: bool) -> Result<(), JsValue> {
        self.with(|inner| inner.apply_shadows(enabled))
    }

    /// On software WebGPU, spare optional shader translations and use
    /// fewer triangles for small details in the player's hands.
    #[wasm_bindgen(js_name = spareShaders)]
    pub fn spare_shaders(&self) {
        let inner = &mut *self.inner.borrow_mut();
        inner.arms.software = true;
        if inner.grid.is_some() || inner.training.is_some() || inner.environment.is_some() {
            inner
                .avatar_program
                .compact(&mut inner.gpu, inner.training.is_some());
        } else {
            inner.avatar_program.standard();
        }
        if let Some(env) = &mut inner.environment {
            env.solid = Arc::clone(&env.stones[ruin::SOLID]);
            env.solid_front = Arc::clone(&env.fronts[ruin::SOLID]);
            env.idols[0] = Arc::clone(&env.idols[1]);
        }
    }

    /// The first picture is there: have the shaders translated that others take.
    #[wasm_bindgen(js_name = prepareMore)]
    pub fn prepare_more(&self) -> Result<(), JsValue> {
        let mut inner = self.inner.borrow_mut();
        if let Some(env) = &mut inner.environment {
            env.road_due = true;
        }
        inner.prepare_shot().map_err(|e| JsValue::from_str(&e))?;
        inner
            .prepare_companions()
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Optional materials still waiting for a frame in which to be prepared.
    pub fn warming(&self) -> bool {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .is_some_and(|env| env.probes.pending())
    }

    #[wasm_bindgen(js_name = setReducedMotion)]
    pub fn set_reduced_motion(&self, reduced: bool) {
        let mut inner = self.inner.borrow_mut();
        inner.clock.reduced = reduced;
        if let Some(env) = &mut inner.environment {
            env.water.set_reduced_motion(reduced);
            env.magma.set_reduced_motion(reduced);
        } else if let Some(grid) = &mut inner.grid {
            grid.set_reduced_motion(reduced);
        }
    }

    #[wasm_bindgen(js_name = setLod)]
    pub fn set_lod(&self, on: bool) {
        self.inner.borrow_mut().lod = on;
    }

    pub fn shake(&self, x: f64, y: f64, roll: f64) {
        self.inner.borrow_mut().shake = Vector3::new(x, y, roll);
    }

    /// How hard the blow feels that the hero just landed on something solid, and
    /// what came down close by. 0 for neither.
    pub fn struck(&self) -> f64 {
        let mut inner = self.inner.borrow_mut();
        let blow = inner.knock.take_if(|(left, _)| *left <= 0.);
        blow.map_or(0., |k| k.1) + std::mem::take(&mut inner.tremor[1])
    }

    /// Project a game point onto the CSS canvas, using the last rendered camera.
    pub fn project(&self, x: f64, up: f64, y: f64) -> Vec<f64> {
        let inner = self.inner.borrow();
        let Some(view) = &inner.presented else {
            return Vec::new();
        };
        let Some(ndc) = project_point(&view.projection, view.local(x, up, y)) else {
            return Vec::new();
        };
        let (width, height) = inner.gpu.css_size();
        vec![(ndc.x + 1.0) * 0.5 * width, (1.0 - ndc.y) * 0.5 * height]
    }

    /// Test the body and four edges of its telegraph in one Wasm call, without
    /// allocating CSS coordinates. Draw conservatively before the first frame.
    pub fn visible(&self, x: f64, up: f64, y: f64, radius: f64) -> bool {
        let inner = self.inner.borrow();
        let Some(view) = &inner.presented else {
            return true;
        };
        let center = view.local(x, up, y);
        let test = |p| project_point(&view.projection, p).is_some();
        test(center)
            || test(center + Vector3::X * radius)
            || test(center - Vector3::X * radius)
            || test(center - Vector3::Z * radius)
            || test(center + Vector3::Z * radius)
    }

    #[wasm_bindgen(js_name = setTint)]
    pub fn set_tint(&self, tint: u32) {
        self.inner.borrow_mut().tint = tint;
    }

    /// # Errors
    ///
    /// A string when `json` is not the entity array the shell sends.
    pub fn sync(&self, json: &str, elapsed_ms: f64) -> Result<(), JsValue> {
        self.with(|inner| inner.sync(json, elapsed_ms))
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

    /// Visible botanical replacements and their actual triangle cost.
    #[wasm_bindgen(js_name = foregroundStats)]
    pub fn foreground_stats(&self) -> Vec<u32> {
        let mut totals = [0u32; 2];
        for room in self.inner.borrow().rooms.values() {
            let [plants, triangles] = room.foreground.stats();
            totals[0] += plants;
            totals[1] += triangles;
        }
        totals.to_vec()
    }

    /// Change only the visual grass budget and response. Terrain, cover
    /// placement, movement and harvesting remain authoritative.
    #[wasm_bindgen(js_name = setGrass)]
    pub fn set_grass(&self, quality: u8, height: f32, wind: f32, interaction: bool, form: u8) {
        if let Some(env) = &mut self.inner.borrow_mut().environment {
            env.grass.settings(quality, height, wind, interaction, form);
        }
    }

    /// Four candidate counts, triangle budget, draws, clipped groups and tiles.
    #[wasm_bindgen(js_name = grassStats)]
    pub fn grass_stats(&self) -> Vec<u32> {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .map_or([0; 8], |env| env.grass.stats)
            .to_vec()
    }

    /// Tongues, clipped tongues, active sites, groups, peaks, airborne
    /// puffs, drawn and clipped volumes, retired slots, atlas bytes and
    /// changed connectivity sites from the last frame.
    #[wasm_bindgen(js_name = wildfireStats)]
    pub fn wildfire_stats(&self) -> Vec<u32> {
        self.inner
            .borrow()
            .environment
            .as_ref()
            .map_or([0; 11], |env| env.wildfire.stats)
            .to_vec()
    }

    /// Room-owned vegetation batches, including those outside the current view.
    #[wasm_bindgen(js_name = habitatRooms)]
    pub fn habitat_rooms(&self) -> usize {
        self.inner
            .borrow()
            .rooms
            .values()
            .filter(|room| room.cover.is_some() || room.beds.visible())
            .count()
    }

    /// Whether the building in the player's room is there as a whole.
    pub fn built(&self) -> bool {
        let inner = self.inner.borrow();
        let room = inner.focus.and_then(|(_, x, y)| inner.rooms.get(&(x, y)));
        room.and_then(|room| room.ruin.as_ref())
            .is_none_or(ruin::Ruin::built)
    }

    /// Low, medium, high (default) or ultra visual detail. Collision and
    /// subscription radii never depend on the client's rendering budget.
    #[wasm_bindgen(js_name = setGeometryBudget)]
    pub fn set_geometry_budget(&self, tier: u8) {
        self.inner.borrow_mut().geometry_tier = tier.min(3);
    }

    /// Tier, terrain meshlets (all/visible/fine), detail pages (resident,
    /// writes, bytes, budget), patches and trees (candidates/drawn), trees
    /// behind ridges, GPU sample frame (0 = unavailable), rooms waiting
    /// and cumulative room builds.
    #[wasm_bindgen(js_name = visibilityStats)]
    pub fn visibility_stats(&self) -> Vec<u32> {
        let inner = self.inner.borrow();
        let mut stats = vec![0; 16];
        stats[0] = u32::from(inner.geometry_tier);
        if let Some(env) = &inner.environment {
            stats[1..8].copy_from_slice(&env.vista.stats);
        }
        if let Some(field) = &inner.airfield {
            stats[8..14].copy_from_slice(&field.visibility_stats());
        }
        stats[14] = inner.pending_rooms.len() as u32;
        stats[15] = inner.room_builds;
        stats
    }

    /// Triangle budget in the camera frustum, before GPU instance rejection.
    pub fn triangles(&self) -> usize {
        let inner = self.inner.borrow();
        let Some(view) = &inner.presented else {
            return 0;
        };
        let frustum = Frustum::from_projection(view.projection);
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
                let instances = node
                    .instance_count
                    .or(geometry.instance_count)
                    .or_else(|| inner.environment.as_ref()?.grass.candidates(geometry))
                    .or_else(|| inner.airfield.as_ref()?.candidates(geometry))
                    .unwrap_or(1);
                let mut count = geometry.draw_count();
                if let Some(range) = node.draw_range {
                    count = count
                        .saturating_sub(range.start)
                        .min(range.count.unwrap_or(count));
                }
                Some(count / 3 * instances as usize)
            })
            .sum()
    }

    /// Capture the lens controls before drawing. Pointer listeners write
    /// directly to the orbit accumulator, outside the presentation ABI.
    #[wasm_bindgen(js_name = captureCamera)]
    pub fn capture_camera(&self) -> Vec<f64> {
        let inner = self.inner.borrow();
        let pending = inner.orbit_pending;
        let mut values = vec![
            inner.orbit_yaw,
            inner.orbit_pitch,
            inner.distance,
            pending.x,
            pending.y,
            pending.z,
            inner.look_yaw,
            inner.look_pitch,
        ];
        if inner.framing.preset != Preset::Custom {
            values.extend(inner.framing.capture());
        }
        values
    }

    /// Restore one recorded camera sample on the offline renderer.
    ///
    /// # Errors
    ///
    /// Reject malformed control packets before changing any state.
    #[wasm_bindgen(js_name = restoreCamera)]
    pub fn restore_camera(&self, values: &[f64]) -> Result<(), JsValue> {
        let &[yaw, pitch, distance, x, y, z, look_yaw, look_pitch, ref framing @ ..] = values
        else {
            return Err("Expected camera controls".into());
        };
        if !values.iter().all(|v| v.is_finite()) || !(0.0..=60.0).contains(&distance) {
            return Err("Invalid camera controls".into());
        }
        let framing = if framing.is_empty() {
            Framing::new(Preset::Custom)
        } else {
            Framing::restore(framing).ok_or_else(|| JsValue::from_str("Invalid camera framing"))?
        };
        let mut inner = self.inner.borrow_mut();
        inner.framing = framing;
        inner.orbit_yaw = yaw;
        inner.orbit_pitch = pitch;
        inner.distance = distance;
        inner.orbit_pending = Vector3::new(x, y, z);
        inner.look_yaw = look_yaw;
        inner.look_pitch = look_pitch;
        Ok(())
    }

    /// Name otherwise identical fullscreen passes in GPU captures.
    #[wasm_bindgen(js_name = setPassListener)]
    pub fn set_pass_listener(&self, callback: Option<js_sys::Function>) {
        self.inner.borrow_mut().gpu.set_pass_listener(callback);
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
            "three-rs-wasm {THREE_RS_REV} · wgpu 26 {} (vendor depthSlice patch not applied) · frame {}{}{}{}",
            inner.gpu.device_info(),
            inner.frames,
            inner.airfield.as_ref().and_then(flight::World::fallback)
                .map_or_else(String::new, |reason| format!(" · direct draws ({reason})")),
            inner.airfield.as_ref().and_then(flight::World::motion_fallback)
                .map_or_else(String::new, |reason| format!(" · rigid aircraft motion ({reason})")),
            inner.graphics.fallback.as_ref()
                .map_or_else(String::new, |reason| format!(" · basic film ({reason})"))
        )
    }

    /// Update the foreground pose, or clear it when the weapon is stowed.
    ///
    /// # Errors
    ///
    /// Rejects malformed frames without changing the rendered pose.
    #[wasm_bindgen(js_name = setFirearm)]
    pub fn set_firearm(&self, json: &str) -> Result<(), JsValue> {
        let mut inner = self.inner.borrow_mut();
        if json.is_empty() {
            inner.arms.stow();
        } else {
            inner.arms.frame =
                serde_json::from_str(json).map_err(|err| JsValue::from_str(&err.to_string()))?;
        }
        Ok(())
    }

    /// Rewindable gallery positions use the very same fractional room
    /// tick as the server. One shared mesh per finish, no per-tick rebuild.
    #[wasm_bindgen(js_name=setRange)]
    pub fn set_range(&self, tick: f64, fallen: u8) {
        if !tick.is_finite() {
            return;
        }
        let mut view = self.inner.borrow_mut();
        let Inner { rooms, gpu, .. } = &mut *view;
        let Some(room) = rooms.get(&yard::RANGE) else {
            return;
        };
        for (i, &handle) in room.targets.iter().enumerate() {
            let [x, y, z] = range::target(i).feet(tick);
            if let Ok(node) = gpu.scene_mut().get_mut(handle) {
                node.position = Vector3::new(x.into(), z.into(), y.into());
                node.visible = fallen & (1 << i) == 0;
            }
        }
    }

    /// Whether the last foreground pass submitted a muzzle flash.
    #[wasm_bindgen(js_name = firearmFlash)]
    pub fn firearm_flash(&self) -> bool {
        self.inner.borrow().arms.flashed
    }

    /// Slot, triangles, resident builds, foreground draws, lens draws,
    /// held world meshes and resident world builds.
    #[wasm_bindgen(js_name = firearmStats)]
    pub fn firearm_stats(&self) -> Vec<u32> {
        let scene = self.inner.borrow();
        let mut stats = scene.arms.stats();
        stats.push(
            scene
                .bodies
                .values()
                .filter(|b| b.firearm.carry.is_some())
                .count() as u32,
        );
        stats.push(scene.rack.len() as u32);
        stats
    }

    /// Register or replace the shape of a species, near (level 0) or far (1).
    /// In metres, +X forward, +Y up and +Z to the right of the animal, with
    /// linear RGB, four joints and weights for each vertex, and
    /// `surface = [roughness, metalness, relief]`. It stays until the renderer
    /// goes. A textured model has two `uvs` for each vertex and its `coat`, an
    /// sRGB picture the vertex colours shade. The renderer closes the picture.
    /// A model with a tiled coat has `uvs` too and names its `tiles`, which
    /// `faunaCoat` registered. `relief` is how far they tilt the light, up to
    /// 2. Other models leave `tiles` empty and `relief` 0.
    ///
    /// # Errors
    ///
    /// A string that says which array does not fit.
    #[expect(
        clippy::too_many_arguments,
        reason = "typed arrays cross to wasm one by one"
    )]
    #[wasm_bindgen(js_name = faunaModel)]
    pub fn fauna_model(
        &self,
        key: &str,
        level: u8,
        bones: u32,
        positions: &[f32],
        normals: &[f32],
        colors: &[f32],
        indices: &[u32],
        joints: &[u16],
        weights: &[f32],
        surface: &[f32],
        uvs: &[f32],
        coat: Option<web_sys::ImageBitmap>,
        tiles: &str,
    ) -> Result<(), JsValue> {
        let arrays = fauna::model::Mesh {
            bones,
            positions,
            normals,
            colors,
            indices,
            joints,
            weights,
            surface,
            uvs,
        };
        self.with(|inner| {
            let coat = match (coat, tiles) {
                (None, "") => Ok(None),
                (Some(picture), "") => Texture::from_bitmap(picture)
                    .map(|picture| Some(fauna::Coat::Picture(picture)))
                    .map_err(|e| e.to_string()),
                (None, kind) => inner
                    .fauna
                    .coats
                    .get(kind)
                    .map(|tiles| Some(fauna::Coat::Tiles(tiles.clone())))
                    .ok_or_else(|| format!("no tiles named {kind:?}")),
                (Some(_), _) => Err("a picture and tiles at once".into()),
            };
            coat.and_then(|coat| fauna::Model::new(&arrays, &inner.avatar_program, coat))
                .and_then(|model| inner.fauna.models.set(key, level, model))
                .map_err(|e| format!("fauna model {key:?}: {e}"))
        })
    }

    /// Register or replace a kind of coat that repeats over the animals
    /// wearing it: two square RGBA pictures of one size. `pigment` holds its
    /// strands as shades of grey around 211 and `relief` their tangent-space
    /// normals. Neither is sRGB.
    ///
    /// # Errors
    /// A string if the pictures are not two squares of one size.
    #[wasm_bindgen(js_name = faunaCoat)]
    pub fn fauna_coat(&self, kind: &str, pigment: &[u8], relief: &[u8]) -> Result<(), JsValue> {
        self.with(|inner| {
            let tiles = fauna::Tiles::new(pigment, relief)
                .map_err(|e| format!("fauna coat {kind:?}: {e}"))?;
            inner.fauna.coats.insert(kind.into(), tiles);
            Ok(())
        })
    }

    /// One animal of a species, whose model can still follow. It is hidden
    /// until its first pose.
    ///
    /// # Errors
    ///
    /// A string when the scene refuses it.
    #[wasm_bindgen(js_name = faunaSpawn)]
    pub fn fauna_spawn(&self, key: &str) -> Result<u32, JsValue> {
        let inner = &mut *self.inner.borrow_mut();
        (inner.fauna)
            .spawn(inner.gpu.scene_mut(), key)
            .map_err(|e| JsValue::from_str(&e))
    }

    /// Pose an animal with a column-major world matrix for each bone, where
    /// the focused room is around the origin: x, height and -y of the room.
    /// Returns whether it is drawn. An empty palette hides it.
    ///
    /// # Errors
    ///
    /// A string when the palette does not fit the bones of the model.
    #[wasm_bindgen(js_name = faunaPose)]
    pub fn fauna_pose(&self, id: u32, level: u8, palette: &[f32]) -> Result<bool, JsValue> {
        let inner = &mut *self.inner.borrow_mut();
        (inner.fauna)
            .pose(inner.gpu.scene_mut(), id, level, palette)
            .map_err(|e| JsValue::from_str(&format!("fauna pose {id}: {e}")))
    }

    #[wasm_bindgen(js_name = faunaRemove)]
    pub fn fauna_remove(&self, id: u32) {
        let inner = &mut *self.inner.borrow_mut();
        inner.fauna.remove(inner.gpu.scene_mut(), id);
    }

    /// Remove all animals. The models stay.
    #[wasm_bindgen(js_name = faunaClear)]
    pub fn fauna_clear(&self) {
        let inner = &mut *self.inner.borrow_mut();
        inner.fauna.clear(inner.gpu.scene_mut());
    }

    /// `[floor, water]` heights at a point of the focused room now. NaN where
    /// there is no ground, or no open water.
    #[wasm_bindgen(js_name = faunaGround)]
    pub fn fauna_ground(&self, x: f64, y: f64) -> Vec<f32> {
        self.inner
            .borrow()
            .fauna_ground(x as f32, y as f32)
            .to_vec()
    }

    /// Models, animals, drawn animals and their triangles.
    #[wasm_bindgen(js_name = faunaStats)]
    pub fn fauna_stats(&self) -> Vec<u32> {
        let inner = self.inner.borrow();
        inner.fauna.stats(inner.gpu.scene()).to_vec()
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
            .begin_presented_readback()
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
    preset: Option<&'static str>,
    contact: [f32; 4],
    velocity: [f32; 2],
    previous: Option<[f64; 2]>,
    wind: GpuBuffer,
    substitutions: close_plants::Mask,
    uprooted: GpuBuffer,
    time: f32,
    material: Arc<Material>,
}

impl Vegetation {
    async fn new(
        gpu: &GpuApp,
        [field, lights]: local_lights::Bindings<'_>,
        shore: &GpuBuffer,
        software: bool,
    ) -> Result<Self, String> {
        use distributed_game_three::{three_rs_wasm::material::MeshStandardMaterial, wgpu};
        let wind = GpuBuffer::zeroed(
            gpu.renderer(),
            (48 + size_of::<close_plants::Mask>()) as u64,
            BufferAccess::Uniform,
        )
        .map_err(|err| err.to_string())?;
        let uprooted = GpuBuffer::zeroed(
            gpu.renderer(),
            close_plants::BYTES as u64,
            BufferAccess::Read,
        )
        .map_err(|err| err.to_string())?;
        let maps = crate::textures::plants()
            .upload(
                gpu,
                &crate::textures::BOTANICAL,
                wgpu::AddressMode::ClampToEdge,
            )
            .map_err(|err| err.to_string())?;
        // Keep plant silhouettes, swaying and the uprooted-plant mask
        // identical. Software adapters can skip per-leaf transmission.
        let shader = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            include_str!("render/climate.wgsl"),
            water::SHORE_SHADER.replace("@binding(1)", "@binding(2)"),
            include_str!("render/stone.wgsl"),
            include_str!("render/leaf.wgsl"),
            include_str!("render/pond_plants.wgsl"),
            include_str!("render/seaweed.wgsl"),
            include_str!("render/shell.wgsl"),
            if software {
                ""
            } else {
                concat!(
                    include_str!("render/sunlight.wgsl"),
                    "\n",
                    include_str!("render/leaflight.wgsl")
                )
            },
            include_str!("cover.wgsl")
        );
        let surface = local_lights::profile(4, include_str!("render/tissue.wgsl"));
        let program = ShaderProgram::with_surface_texture_types(
            gpu.renderer(),
            &shader,
            if software {
                distributed_game_three::three_rs_wasm::shader::DEFAULT_SURFACE
            } else {
                &surface
            },
            room_air(software),
            &[field, &wind, shore, &uprooted, lights],
            &[(&maps.view, &maps.sampler)],
            &[wgpu::TextureViewDimension::D2Array],
            &[wgpu::TextureSampleType::Float { filterable: true }],
        )
        .await
        .map_err(|err| err.to_string())?;
        let mut leaves = MeshStandardMaterial::default();
        leaves.properties.vertex_colors = true;
        leaves.properties.fog = false;
        leaves.properties.side = Side::Double;
        leaves.properties.alpha_to_coverage = true;
        leaves.properties.vertex_program = Some(Arc::new(program));
        leaves.energy_conservation = true;
        Ok(Self {
            preset: None,
            contact: [0.; 4],
            velocity: [0.; 2],
            previous: None,
            wind,
            substitutions: [[0; 4]; close_plants::ROWS],
            uprooted,
            time: 0.,
            material: Arc::new(Material::Standard(leaves)),
        })
    }

    fn player(&mut self, position: Vector3, entity: &Drawn, dt_ms: f64) {
        let room = f64::from(ROOM_SIZE);
        let world = [
            f64::from(entity.rx) * room + f64::from(entity.x),
            -f64::from(entity.ry) * room - f64::from(entity.y),
        ];
        let last = self.previous.replace(world).unwrap_or(world);
        let dt = dt_ms.clamp(1., 100.) * 0.001;
        for i in 0..2 {
            let v = (world[i] - last[i]) / dt;
            // Drop teleport impulses. Continuous movement produces a short wake.
            let speed = if v.abs() < 35. { v as f32 } else { 0. };
            self.velocity[i] += (speed - self.velocity[i]) * (1. - (-18. * dt as f32).exp());
        }
        self.contact = [
            position.x as f32,
            position.y as f32,
            position.z as f32,
            0.65,
        ];
    }

    fn advance(
        &mut self,
        gpu: &GpuApp,
        dt_ms: f64,
        wind: f32,
        air: &distributed_game_world::weather::Atmosphere,
        season: f32,
    ) -> Result<(), String> {
        self.time += dt_ms.min(100.) as f32 * 0.002;
        let values = [
            self.time,
            0.07 + 0.26 * wind,
            air.frost,
            air.wetness,
            self.contact[0],
            self.contact[1],
            self.contact[2],
            self.contact[3],
            self.velocity[0],
            self.velocity[1],
            season,
            air.rain,
        ];
        let mut bytes = [0; 48 + size_of::<close_plants::Mask>()];
        for (v, dst) in values.iter().zip(bytes.as_chunks_mut::<4>().0) {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        for (v, dst) in self
            .substitutions
            .as_flattened()
            .iter()
            .zip(bytes[48..].as_chunks_mut::<4>().0)
        {
            dst.copy_from_slice(&v.to_le_bytes());
        }
        self.contact[3] = 0.;
        self.wind
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|err| err.to_string())
    }
}

struct RoomChunk {
    floor: Option<Object3D>,
    basin: Option<Object3D>,
    original: Option<RoomTerrain>,
    cuts: game_sim::mobpit::earth::Excavation,
    dry: game_sim::mobpit::earth::DryCuts,
    targets: Vec<Object3D>,
    living: life::RoomLife,
    waterfall: Option<cascade::RoomCascade>,
    foundry: Option<foundry::Foundry>,
    reef: Option<reef::RoomReef>,
    ruin: Option<ruin::Ruin>,
    /// What is left of the guardians that fell here.
    fallen: Vec<guardians::Rubble>,
    city: crate::architecture::city::State,
    // Probe surveys and the camera check roofs at different heights on the
    // same block. Profiles are immutable. Deck damage is queried separately.
    buildings: Vec<city::Building>,
    city_grid: Option<Object3D>,
    props: Option<traffic::props::Props>,
    parking: game_sim::mobpit::street::Parking,
    residents: Vec<crate::traffic::neighbours::Person>,
    incidents: Vec<game_sim::mobpit::street::incident::Incident>,
    refresh: bool,
    context: PitRoomContext,
    layout: PitRoomLayout,
    coast: Option<Coast>,
    settlement: Option<crate::architecture::SettlementPlan>,
    landscape: Option<Object3D>,
    /// How far what stands here has come in since it was built.
    risen: f32,
    /// How much of itself the room shows (`present` in climate.wgsl).
    present: f32,
    surface: Option<crate::hydrology::Water>,
    static_surfaces: Vec<clip::Surface>,
    vents: Vec<magma::Cut>,
    /// Light from a black hole, a crystal hollow or the lamps of the temple.
    beacons: Vec<fire::Beacon>,
    structure: Option<excavation::Masonry>,
    tree_cover: Option<tree_cover::TreeCover>,
    avalanche: Option<crate::fissure::Avalanche>,
    placements: Vec<Root>,
    cover_cut: bool,
    beds: seabed::Beds,
    fields: habitat::FieldPlan,
    tilth: Option<Object3D>,
    grass: habitat::grass::Survey,
    foreground: foreground::Foreground,
    drip_sites: Vec<crate::drip_sites::Leaf>,
    plant_revision: u32,
    placement_authored: Option<bool>,
    planting: Option<&'static str>,
    // The latest prepared detail can be one frame ahead of the GPU. Last, how
    // often stones had fallen on the plants.
    foliage: Option<(Detail, Season, u32)>,
    pending_cover: Option<Arc<foreground::Prepared>>,
    saved_cover: [std::sync::Weak<foreground::Prepared>; 5],
    cover: Option<clip::Surface>,
    root: Object3D,
    terrain: RoomTerrain,
    lods: Vec<props::Prop>,
}

// The plain grid renderer can batch every box of a street into one draw.
fn grid_buildings(
    gpu: &mut GpuApp,
    root: Object3D,
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    damage: &city::Damage,
    material: &Arc<Material>,
) -> Result<Option<Object3D>, String> {
    let mesh = crate::architecture::city::boxes(ctx, &layout.city, damage);
    if mesh.positions.is_empty() {
        return Ok(None);
    }
    let uv = vec![0.; mesh.positions.len() / 3 * 2];
    let mut geometry = mesh_from(mesh.positions, uv, mesh.indices)?;
    set_colors(&mut geometry, mesh.colors)?;
    gpu.spawn_with_material(
        root,
        Arc::new(geometry),
        Arc::clone(material),
        Default::default(),
    )
    .map(Some)
    .map_err(|e| e.to_string())
}

impl RoomChunk {
    /// The walls of the building that a place is in, how high it is under what is
    /// left of its decks, and the floor and the ceiling of the storey there.
    fn shelter(&self, at: Vector3) -> Option<excavation::Walls> {
        for b in &self.buildings {
            let [x, y] = b.local(at.x as f32, -at.z as f32);
            if x.abs() >= b.width || y.abs() >= b.depth {
                continue;
            }
            let covered = |&level: &u8| b.covered(&self.city.damage, level);
            let stands = |&level: &u8| level == 0 || b.floor(level) < at.y as f32 - 0.6;
            let level = (0..=b.floors).rev().find(stands)?;
            let ceiling = (level..=b.floors).find(covered)?;
            let top = (level..=b.floors).rev().find(covered)?;
            let [x0, y0] = b.point(-b.width, -b.depth);
            let [x1, y1] = b.point(b.width, b.depth);
            return Some([
                [x0.min(x1), -y0.max(y1), x0.max(x1), -y0.min(y1)],
                [b.floor(top + 1), 1., b.floor(level), -b.floor(ceiling + 1)],
            ]);
        }
        None
    }

    /// Lighting follows the geometry selected for this submission. Preserve
    /// the independent shelter test for the camera, footsteps and traffic.
    fn lighting_shelter(&self, at: Vector3) -> Option<excavation::Walls> {
        crate::grounding::city_light_volume(
            &self.buildings,
            graphics::Graphics::visible_damage(self),
            [at.x as f32, -at.z as f32, at.y as f32],
        )
    }

    fn set_drip_sites(&mut self, sites: Vec<crate::drip_sites::Leaf>) {
        if self.drip_sites != sites {
            self.drip_sites = sites;
            self.plant_revision = self.plant_revision.wrapping_add(1);
        }
    }

    fn clip_roots(&mut self, gpu: &mut GpuApp, plants: &Vegetation) -> Result<(), String> {
        let sites = self.foreground.excavate(gpu, plants, &self.cuts)?;
        self.set_drip_sites(sites);
        Ok(())
    }

    fn ensure_settlement(&mut self) {
        let authored = self.living.authored;
        if self
            .settlement
            .as_ref()
            .is_none_or(|plan| plan.authored != authored)
        {
            let plan = crate::architecture::settlement_plan(
                &self.context,
                &self.layout,
                self.original.as_ref().unwrap_or(&self.terrain),
                &self.living.sites,
                authored,
            );
            if let Some(ruin) = &mut self.ruin {
                ruin.give_way(plan.preview.map(|i| {
                    let o = &self.layout.obstacles[i];
                    [-o.r, o.r].map(|r| [o.x + r, o.y + r])
                }));
            }
            self.settlement = Some(plan);
        }
        if let Some(plan) = &mut self.settlement {
            plan.city.clone_from(&self.city);
            if !self.layout.city.is_empty() {
                plan.cuts.clone_from(&self.cuts);
            }
        }
    }

    // A city has one masonry draw. Replacing it after a hit also renews
    // its rain cover and lamps. Keep the rest of the streamed tile alive.
    fn build_structure(
        &mut self,
        gpu: &mut GpuApp,
        env: &mut Environment,
        group: Object3D,
    ) -> Result<(), String> {
        self.ensure_settlement();
        let plan = self.settlement.as_ref().expect("surveyed settlement");
        let (mut masonry, tree_cover) = env.room(gpu, group, self, plan)?;
        if let Some(old) = self.structure.take() {
            // Only city blocks take this path.
            debug_assert!(!self.layout.city.is_empty());
            if let Some(trees) = self.tree_cover.take() {
                gpu.dispose(trees.surface.node).map_err(|e| e.to_string())?;
            }
            if let Some((center, half)) = crate::architecture::city::probes::changed(
                (self.context.x, self.context.y),
                &self.layout.city,
                &old.damage,
                &masonry.damage,
            ) {
                gpu.invalidate_temporal_region(center, half);
            }
            // Loose soil is separate from the block and its detail level.
            masonry.fragments = old.fragments;
            for node in old.nodes() {
                gpu.dispose(node).map_err(|e| e.to_string())?;
            }
        }
        self.structure = Some(masonry);
        self.tree_cover = tree_cover;
        Ok(())
    }

    /// On what somebody stands there whose feet are so high: a stone that is no more than
    /// a step above them, or the ground.
    fn footing(&self, x: f32, y: f32, feet: f32) -> Option<f32> {
        let step = feet + game_sim::mobpit::STONE_STEP;
        let stone = self.ruin.as_ref().and_then(|r| r.tread([x, y], step));
        let bed = self.living.support(&self.terrain, x, y);
        stone.into_iter().chain(bed).reduce(f32::max)
    }

    /// How high what lies there lies, by x and y.
    fn ground(&self) -> impl Fn(f32, f32) -> f32 + Copy + '_ {
        |x, y| {
            let support = self.living.support(&self.terrain, x, y);
            support.unwrap_or_else(|| sample_height(&self.terrain, x, y))
        }
    }

    /// On what a thing lies that fell: the ground, or ice that carries it.
    fn bearing(&self, seconds: f64) -> impl Fn(f32, f32) -> f32 + Copy + '_ {
        use game_sim::mobpit::living;
        move |x, y| {
            let bed = self.ground()(x, y);
            let ice = life::ice_solid(self, [x, y], seconds);
            living::ice_support(bed, self.stage([x, y]), ice).unwrap_or(bed)
        }
    }

    // A second ring keeps the high-detail environment resident a little
    // beyond the fog. Chunk roots, terrain and gameplay remain on the 5×5.
    fn update_landscape(
        &mut self,
        gpu: &mut GpuApp,
        env: &mut Environment,
        demand: Demand,
        dt: f32,
        budget: &mut StreamBudget,
    ) -> Result<(), String> {
        self.living.authored = env.style.is_some();
        let distance = demand.now;
        // Speculation can use spare streaming budget up to the existing
        // retirement limit. It does not move the fog or the fade boundary.
        let requested = distance.min(demand.ahead);
        let city = !self.layout.city.is_empty();
        let reach = if city { CITY_REACH } else { HABITAT_REACH };
        let retire = reach + 14.;
        if city {
            // Keep furniture and the deep window reveals through a handoff.
            // The outer ring needs only the street elevations and rooftops.
            let winter = env.cycle.plant_season() == Season::Winter;
            if self.city.update(distance, winter) {
                self.refresh |= self.landscape.is_some();
            }
            if self.refresh && distance <= retire && budget.admit(distance < 7.) {
                if let Some(group) = self.landscape {
                    self.build_structure(gpu, env, group)?;
                    self.refresh = false;
                }
            }
        }
        if distance > retire || (self.refresh && !budget.busy) {
            self.refresh = false;
            self.waterfall = None;
            self.foundry = None;
            self.reef = None;
            self.tree_cover = None;
            if let Some(group) = self.landscape.take() {
                budget.busy = true;
                gpu.dispose(group).map_err(|e| e.to_string())?;
                self.vents.clear();
                self.beacons.clear();
                self.structure = None;
            }
            if distance > retire {
                self.surface = None;
                (self.risen, self.present) = (0., 0.);
                return Ok(());
            }
            budget.busy = false;
        }
        // A new shoreline changes the connected draw. Upload it separately
        // from the room's stonework while the tile is still behind fog.
        // Some(empty) marks a surveyed dry tile so it never needs a retry.
        if self.surface.is_none()
            && requested <= HABITAT_REACH + 5.
            && budget.admit(distance <= HABITAT_REACH)
        {
            let bed = self.dry.water_bed(&self.terrain);
            env.water.register(&self.context, &bed);
            self.surface = Some(crate::hydrology::build_with_shore(
                &self.context,
                &bed,
                !self.dry.pools().is_empty(),
            ));
        }
        if self.landscape.is_none()
            && requested <= reach + 5.
            && budget.admit(distance <= HABITAT_REACH)
        {
            let group = gpu.insert_group();
            gpu.scene_mut()
                .add(self.root, group)
                .map_err(|e| e.to_string())?;
            self.build_structure(gpu, env, group)?;
            self.vents = env.magma.room(gpu, group, &self.context, &self.layout)?;
            self.beacons = temple::Temple::beacons(&self.context);
            self.beacons.extend(
                env.star
                    .room(gpu, group, &self.context, &self.layout, &self.terrain)?
                    .or_else(|| fire::Beacon::hollow(&self.context, &self.layout, &self.terrain)),
            );
            env.temple.portal(gpu, group, &self.context)?;
            env.grotto
                .room(gpu, group, &self.context, &self.layout, &self.terrain)?;
            env.looks.room(gpu, group, &self.context)?;
            self.reef = Some(env.reef.room(
                gpu,
                group,
                &self.context,
                &self.layout,
                self.original.as_ref().unwrap_or(&self.terrain),
                &env.cover,
            )?);
            self.foundry = foundry::Foundry::new(
                gpu,
                group,
                self,
                Arc::clone(&env.finishes.current),
                &env.foundry_fx,
            )?;
            self.waterfall = Some(env.cascades.room(
                gpu,
                group,
                &self.context,
                self.living.sites.fall,
                &self.terrain,
            )?);
            self.landscape = Some(group);
            if !self.cuts.is_empty() {
                self.refresh_supports(gpu, env)?;
            }
        }
        if let Some(trees) = &mut self.tree_cover {
            let season = env.cycle.plant_season();
            if trees.needs_update(&self.living.scars, season) && budget.admit(distance < 7.) {
                trees.update(
                    gpu,
                    &self.context,
                    &self.living.scars,
                    season,
                    &mut env.rain,
                )?;
            }
        }
        if let (Some(group), Some(walls)) = (self.landscape, &mut self.structure) {
            let ruin = self.ruin.as_ref();
            if !city
                && walls.drifts.show(gpu, ruin, &self.cuts, env.air.frost)?
                && budget.admit(distance < 7.)
            {
                let ground = (&self.context, &self.terrain, &self.cuts);
                walls.drifts.lay(gpu, group, &env.snow, ruin, ground)?;
            }
        }
        self.risen = match self.landscape {
            _ if distance < 20. => 1.,
            // One that is built anew comes in once more.
            None => 0.,
            Some(_) if budget.cold => 1.,
            Some(_) => (self.risen + dt / 1.2).min(1.),
        };
        self.present = self.risen * room_window::kept(distance, retire) as f32;
        Ok(())
    }

    /// Lay the dug earth of the fields on the ground, in its material.
    fn till(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        if let Some(old) = self.tilth.take() {
            gpu.dispose(old).map_err(|e| e.to_string())?;
        }
        let bed = self.original.as_ref().unwrap_or(&self.terrain);
        let tilth = self.fields.tilth(bed, |[x, y]| self.cuts.disturbed(x, y));
        let (Some(coast), Some(floor)) = (&self.coast, self.floor) else {
            return Ok(());
        };
        if tilth.indices.is_empty() {
            return Ok(());
        }
        let around = habitat::coastal_samples(&self.context, &self.layout, &tilth.positions, coast);
        let mut colors = Vec::with_capacity(tilth.pigments.len() * 4);
        let mut straw = Vec::with_capacity(tilth.pigments.len() * 2);
        for ([r, g, b, own], (ground, stand, dune)) in tilth.pigments.into_iter().zip(around) {
            colors.extend(std::array::from_fn::<_, 3, _>(|i| {
                ground[i] + ([r, g, b][i] - ground[i]) * own
            }));
            colors.push(1. - dune * (1. - own));
            straw.extend(stand.map(|v| v * (1. - own)));
        }
        let uv = vec![0.; straw.len()];
        let mut mesh = attribute_mesh(tilth.positions, uv, tilth.indices)?;
        for (name, values, size) in [
            ("normal", tilth.normals, 3),
            ("color", colors, 4),
            ("uv2", straw, 2),
        ] {
            mesh.set_attribute(
                name,
                Attribute::F32(
                    BufferAttribute::new(values, size, false).map_err(|e| e.to_string())?,
                ),
            );
        }
        water::set_ground_phase(&mut mesh, &self.context)?;
        let ground = match &gpu.scene().get(floor).map_err(|e| e.to_string())?.kind {
            NodeKind::Mesh(mesh) => Arc::clone(&mesh.materials[0]),
            _ => return Err("expected the ground of a room".into()),
        };
        let handle = gpu
            .spawn_with_material(self.root, Arc::new(mesh), ground, Default::default())
            .map_err(|e| e.to_string())?;
        let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
        node.name = "Tilth".into();
        node.receive_shadow = true;
        self.tilth = Some(handle);
        Ok(())
    }

    fn update_cover(
        &mut self,
        gpu: &mut GpuApp,
        vegetation: &Vegetation,
        meshes: &mut MeshCache,
        eye: Vector3,
        season: Season,
        budget: &mut StreamBudget,
    ) -> Result<(), String> {
        // Keep the same roots, with hysteresis around each level of detail.
        // Only populate rooms intersecting the visible ring.
        let dx = (eye.x.abs() - f64::from(HALF)).max(0.);
        let dz = (eye.z.abs() - f64::from(HALF)).max(0.);
        let distance = dx.hypot(dz);
        let previous = self.foliage.map(|(d, ..)| d);
        let detail = if distance < 7. || (previous == Some(Detail::Near) && distance < 11.) {
            Detail::Near
        } else if distance < 19. || (previous == Some(Detail::Mid) && distance < 24.) {
            Detail::Mid
        } else if distance < 37. || (previous.is_some() && distance < 44.) {
            Detail::Far
        } else {
            if let Some(old) = self.cover.take() {
                gpu.dispose(old.node).map_err(|e| e.to_string())?;
            }
            if self.foliage.take().is_some() {
                self.beds.clear(gpu)?;
            }
            self.pending_cover = None;
            self.foreground.clear(gpu)?;
            self.set_drip_sites(Vec::new());
            return Ok(());
        };
        let growth = self.living.cover_due() && self.pending_cover.is_none();
        let replant = self.planting != vegetation.preset
            || self.placement_authored != Some(self.living.authored);
        let heaps = self.ruin.as_ref().map_or(0, |r| r.heaps);
        let ready =
            !growth && !replant && !self.cover_cut && self.foliage == Some((detail, season, heaps));
        if ready && self.pending_cover.is_none() {
            return Ok(());
        }
        if !budget.admit(self.cover.is_none() && distance < 11.) {
            return Ok(());
        }
        // Only a change of viewing distance may reuse another detail.
        // Replanting, fire, seasonal growth and falling masonry affect all
        // versions of the room, including ones that are off screen.
        if replant
            || self.cover_cut
            || self.living.cover_changed()
            || self
                .foliage
                .is_none_or(|(_, was, rubble)| was != season || rubble != heaps)
        {
            self.saved_cover = Default::default();
        }
        let saved = self.saved_cover[detail as usize].upgrade();
        if !ready && saved.is_some() {
            self.foliage = Some((detail, season, heaps));
            self.pending_cover = saved;
        } else if !ready {
            // A turn or a season/preset change invalidates an unshown mesh.
            self.pending_cover = None;
            self.living.preparing_cover();
            if replant {
                self.ensure_settlement();
                let sites = self.living.sites;
                let roads = &self.settlement.as_ref().expect("surveyed settlement").roads;
                let ledges = sites.ledge().collect::<Vec<_>>();
                // Keep seeds, parcels and routes where they were planted.
                // Clip disturbed furrows and crowns when building the cover.
                self.fields = habitat::FieldPlan::survey(
                    &self.context,
                    &self.layout,
                    self.original.as_ref().unwrap_or(&self.terrain),
                    &sites,
                    roads,
                    vegetation.preset,
                );
                if let (Some(plan), Some(coast)) = (&self.settlement, &self.coast) {
                    self.grass = habitat::grass::Survey::new(
                        &self.context,
                        &self.layout,
                        self.original.as_ref().unwrap_or(&self.terrain),
                        plan,
                        &sites,
                        &self.fields,
                        coast,
                    );
                }
                let surrounding = if habitat::field_profile(vegetation.preset).is_some() {
                    None
                } else {
                    vegetation.preset
                };
                self.placements = habitat::plants_with_garden(
                    &self.context,
                    &self.layout,
                    self.original.as_ref().unwrap_or(&self.terrain),
                    surrounding,
                    sites.garden,
                );
                self.placements.retain(|r| {
                    let (x, y) = (r.position[0], r.position[2]);
                    if self.fields.contains([x, y], 0.45)
                        || self.waterfall.as_ref().is_some_and(|w| w.churns([x, y]))
                    {
                        return false;
                    }
                    let dry = -crate::hydrology::water_depth(r.position[1]);
                    if game_sim::grid::unit(r.seed)
                        < 1.05 * game_sim::mobpit::wonders::sand(&self.context, [x, y], dry)
                    {
                        return false;
                    }
                    if surrounding.is_none()
                        && r.strand.is_none()
                        && r.pebble.is_none()
                        && !r.species.info().aquatic()
                    {
                        if let Some(coast) = &self.coast {
                            let salt = coast.exposure([x, y]);
                            let h = -crate::hydrology::water_depth(r.position[1]);
                            let bare = ((0.52 - h) / 0.31).clamp(0., 1.);
                            if game_sim::grid::unit(r.seed) < 0.96 * salt * bare {
                                return false;
                            }
                        }
                    }
                    let radius = habitat::breadth(r);
                    let crown = [
                        [x, y],
                        [x - radius, y],
                        [x + radius, y],
                        [x, y - radius],
                        [x, y + radius],
                    ];
                    !crown.into_iter().any(|p| roads.covers(p))
                        && !ledges.iter().any(|(center, solid, _)| {
                            (x - center[0]).hypot(y - center[1]) < solid + radius
                        })
                        && !sites
                            .smithy
                            .is_some_and(|p| (x - p[0]).hypot(y - p[1]) < 1.6)
                        && !self
                            .ruin
                            .as_ref()
                            .is_some_and(|wall| wall.covers([x, y], radius))
                        && !sites
                            .tree
                            .is_some_and(|p| (x - p[0]).hypot(y - p[1]) < 0.52)
                });
                self.planting = vegetation.preset;
                self.placement_authored = Some(self.living.authored);
                self.till(gpu)?;
            }
            let fell = self.foliage.map_or(0, |(.., was)| was) != heaps;
            if fell || replant && (heaps > 0 || !self.cuts.is_empty()) {
                self.mow();
            }
            if let Some(wall) = &self.ruin {
                // No stone that falls beside a tree fells it.
                let free = |r: &Root| {
                    r.height > 1.5
                        || !wall.buries([r.position[0], r.position[2]], habitat::breadth(r))
                };
                self.placements.retain(free);
                self.fields.retain(free);
            }
            self.cover_cut = false;
            self.foliage = Some((detail, season, heaps));
            let mut roots = self.placements.clone();
            self.beds.survey(gpu, &mut roots)?;
            let PitRoomContext { seed, x, y } = self.context;
            let level = game_sim::mobpit::upland::upland(seed, (x, y)).level();
            roots.retain_mut(|root| {
                self.living.apply(
                    root,
                    season,
                    // Woodland spreads over level country only.
                    self.layout.biome == 2 && vegetation.preset.is_none() && level,
                );
                !habitat::withered(root)
            });
            let (mut batch, mut catalogue) = habitat::grow_cover(&roots, detail, &self.context);
            self.fields.append(
                &mut batch,
                self.original.as_ref().unwrap_or(&self.terrain),
                detail,
                season,
                &self.living.scars,
                &mut catalogue,
            );
            if let Some(coast) = &self.coast {
                let ctx = &self.context;
                let seed = game_sim::grid::mix(ctx.seed, 0x5ea11, ctx.x, ctx.y);
                let roads = &self.settlement.as_ref().expect("surveyed settlement").roads;
                let mut exposed_bank = |[x, z]: [f32; 2]| {
                    if habitat::reserved(&self.layout, x, z)
                        || self.cuts.disturbed(x, z)
                        || roads.covers([x, z])
                        || self.fields.contains([x, z], 0.3)
                    {
                        return None;
                    }
                    self.terrain.surface(x, z)
                };
                coast.append_wrack(
                    &mut batch,
                    seed,
                    game_sim::mobpit::drainage::BASIN.level(),
                    detail,
                    &mut exposed_bank,
                );
                coast.append_outcrops(
                    &mut batch,
                    seed ^ 0x3ea89,
                    game_sim::mobpit::drainage::BASIN.level(),
                    self.layout.biome,
                    detail,
                    self.layout.obstacles.iter().map(|o| {
                        (
                            [o.x, o.y],
                            o.r,
                            game_sim::mobpit::drainage::foundation_apron(
                                ctx.seed,
                                (ctx.x, ctx.y),
                                [o.x, o.y],
                            ),
                        )
                    }),
                    exposed_bank,
                );
            }
            if let (Some(site), Some(ruin)) = (self.living.sites.ruin, &self.ruin) {
                habitat::append_hedges(
                    &mut batch,
                    ruin.hedges(site.what),
                    &self.terrain,
                    detail,
                    &self.living.scars,
                );
            }
            if let Some(p) = self.living.sites.tree {
                let bed = self.original.as_ref().unwrap_or(&self.terrain);
                let mut tree = habitat::bearing_tree(&self.context, bed, p);
                tree.state.fruit = self.living.crops[3];
                self.living.apply(&mut tree, season, false);
                batch.append(tree_cover::figs(&tree, detail));
            }
            if let Some(garden) = &self.living.sites.garden {
                habitat::append_garden(
                    &mut batch,
                    garden,
                    &self.terrain,
                    detail,
                    season,
                    std::array::from_fn(|i| self.living.crops[i]),
                    self.living.plantings,
                    self.living.cutaway,
                    &self.living.scars,
                );
            }
            if matches!(detail, Detail::Near | Detail::Mid) {
                crate::climbers::append(
                    &mut batch,
                    &self.context,
                    &self.layout,
                    &self.terrain,
                    detail,
                    season,
                    self.living.age,
                    self.living.humidity,
                    &self.living.scars,
                );
            }
            if !batch.indices.is_empty() {
                let prepared = Arc::new(foreground::Prepared::new(batch, catalogue, detail)?);
                self.saved_cover[detail as usize] =
                    meshes.remember(&prepared, mesh_bytes(&prepared.geometry));
                self.pending_cover = Some(prepared);
                // Keep the current plants until the full-detail upload can
                // use its own frame. Always fill a bare tile immediately.
                if detail == Detail::Near && self.cover.is_some() && !budget.cold {
                    return Ok(());
                }
            }
        }
        if let Some(old) = self.cover.take() {
            gpu.dispose(old.node).map_err(|e| e.to_string())?;
        }
        self.foreground.clear(gpu)?;
        let Some(prepared) = self.pending_cover.take() else {
            self.set_drip_sites(Vec::new());
            return Ok(());
        };
        self.cover = Some(foreground::spawn(
            gpu,
            self.root,
            Arc::clone(&prepared.geometry),
            vegetation,
        )?);
        self.foreground
            .install(prepared.catalogue.clone(), prepared.sites.clone());
        self.clip_roots(gpu, vegetation)?;

        Ok(())
    }
}

fn apply_pose(mesh: &mut Mesh, pose: &[[f32; 4]]) {
    let uniforms = &mut Arc::make_mut(&mut mesh.materials[0])
        .properties_mut()
        .vertex_uniforms;
    uniforms[..pose.len()].copy_from_slice(pose);
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Appearance {
    kind: ActorKind,
    mine: bool,
    tier: u8,
    color: u32,
    model: Option<usize>,
}

struct Body {
    bird: Option<raptor::Bird>,
    walker: Option<quadruped::Walker>,
    avatar: Option<avatar::Avatar>,
    firearm: replica::Replica,
    root: Object3D,
    visual: Object3D,
    blade: Option<Object3D>,
    swing: Option<Object3D>,
    strike: crate::strike::Strike,
    tele: Option<(Object3D, Option<Object3D>)>,
    bar: Option<(Object3D, Object3D)>,
    ring: Option<Object3D>,
    appearance: Option<Appearance>,
    seen: bool,
    hp_shown: f64,
    cutaway: f32,
    motion: crate::pose::Motion,
    lod_level: Option<usize>,
    /// A guardian that fell apart: its stones are in its room now.
    fell: bool,
    /// A confirmed arena knockout has already animated this raider's fall.
    down_in_fight: bool,
    slam: Option<SlamArea>,
    raider: crate::raider::Raider,
}

// setFocus rebases the scene before the next sync. Cull and project using
// the room offset that belonged to the camera when the frame was drawn.
struct PresentedView {
    projection: Matrix4,
    offset: Vector3,
}

impl PresentedView {
    fn local(&self, x: f64, up: f64, y: f64) -> Vector3 {
        self.offset + Vector3::new(x, up, -y)
    }
}

struct Inner {
    rays: denoise::Controls,
    clock: life::Clock,
    street: traffic::Street,
    vessels: Vec<surf::VesselFrame>,
    player_velocity: [f32; 2],
    diving: f64,
    /// Extra orbit pitch that keeps the camera out of the ground.
    boom_raise: f64,
    /// How far the hero has come under a roof, from 0 to 1.
    roofed: f64,
    /// Share of the orbit distance that the rock of a cave leaves it.
    boom_scale: f64,
    flight_camera: crate::flight_camera::Follow,
    dive_boom: Option<[f64; 3]>,
    gpu: GpuApp,
    camera: Object3D,
    presented: Option<PresentedView>,
    box_geom: Arc<BufferGeometry>,
    // The four open sides determine all the wall and post positions.
    grid_walls: HashMap<u8, Arc<BufferGeometry>>,
    sphere_geom: Arc<BufferGeometry>,
    grid_props: Option<props::Batches>,
    capsule_geom: Arc<BufferGeometry>,
    grid: Option<water::Grid>,
    environment: Option<Environment>,
    airfield: Option<flight::World>,
    sky: Sky,
    rock: Arc<Material>,
    training: Option<Training>,
    fog_program: Arc<ShaderProgram>,
    particles: particles::Particles,
    avatar_program: avatar::Programs,
    /// Not on software WebGPU, and not on the grid.
    closeups: Option<closeup::Closeups>,
    flock: raptor::Flock,
    pet_signals: companion_cues::Ribbons,
    pet_models: companion_models::Models,
    herd: quadruped::Herd,
    fauna: fauna::Fauna,
    pet_camera: Option<Portrait>,
    speaker: Option<Vector3>,
    pair: Option<portrait::Pair>,
    pet_warmup: Option<Object3D>,
    avatar_warmup: Option<Object3D>,
    tint: u32,
    interest_geom: Arc<BufferGeometry>,
    mob_round: [[Arc<BufferGeometry>; 3]; 2],
    lod: bool,
    lod_counts: [usize; 3],
    geometry_tier: u8,
    graphics: graphics::Graphics,
    room_builds: u32,
    shake: Vector3,
    /// In how many seconds a blow of the hero lands on something solid, and how
    /// hard it feels.
    knock: Option<(f64, f64)>,
    /// How much the ground shakes under the hero from what fell, and what of that
    /// was not felt yet.
    tremor: [f64; 2],
    effects: HashMap<String, Effect>,
    effect_pool: EffectPool,
    overlays: HashMap<(u32, u8), Arc<Material>>,
    lit_overlays: HashMap<(u32, u8), Arc<Material>>,
    /// What somebody who builds would put up.
    ghost: Option<camp::Ghost>,
    beam_geom: Arc<BufferGeometry>,
    spark_geom: Arc<BufferGeometry>,
    materials: HashMap<u32, Arc<Material>>,
    rooms: HashMap<(i32, i32), RoomChunk>,
    /// The last news of the walls around, for rooms that are built later.
    news: HashMap<(i32, i32), ruin::News>,
    told: game_sim::mobpit::ruin::PiecesReport,
    // Replay can alternate between two rooms on every Delta. Keep one
    // preview separate from pit_step's authority cache.
    ahead: Option<(PitRoomContext, game_sim::mobpit::RoomMovement)>,
    pending_rooms: Vec<(i32, i32)>,
    room_demand: Vec<Demand>,
    terrain_cache: TerrainCache,
    room_meshes: MeshCache,
    bodies: HashMap<String, Body>,
    fights: fight::Fights,
    avatars: Option<Rc<avatar::Models>>,
    /// Whether nobody was seen yet with these models.
    avatars_due: bool,
    focus: Option<(u32, i32, i32)>,
    follow: Vector3,
    snap_follow: bool,
    local_dead: bool,
    framing: Framing,
    orbit_yaw: f64,
    orbit_pitch: f64,
    distance: f64,
    orbit_pending: Vector3,
    first_person: bool,
    arms: firearms::Arms,
    rack: replica::Rack,
    look_yaw: f64,
    look_pitch: f64,
    dragging: Option<(i32, i32, i32)>,
    frames: u32,
}

/// What a shader that is lit knows of the rooms, caves and lamps around it.
fn around(climate: Option<&local_lights::Bindings<'_>>) -> String {
    match climate {
        Some(_) => [
            include_str!("render/climate.wgsl"),
            &local_lights::surface(1, include_str!("render/air.wgsl")),
        ]
        .join("\n"),
        None => include_str!("render/homeless.wgsl").into(),
    }
}

/// The adapter is known only once WebGPU has configured the canvas.
struct Presentation {
    software: Option<js_sys::Function>,
    /// None selects native temporal sampling on hardware and MSAA on software.
    temporal: Option<TemporalMode>,
    tiered: bool,
}

impl Inner {
    async fn mount(
        canvas: HtmlCanvasElement,
        habitats: bool,
        practice: u8,
        airfield: bool,
        guardians: Option<js_sys::Promise>,
        presentation: Presentation,
    ) -> Result<(Self, bool), String> {
        let mut lighting = distributed_game_three::LightingConfig::outdoor();
        lighting.sky = 0xffffff;
        lighting.ground = 0x000000;
        lighting.hemi_intensity = 0.65;
        lighting.sun_color = 0xffffff;
        lighting.sun_intensity = 0.6;
        lighting.sun_position = if matches!(practice, 1 | 2) {
            let [west, south] = crate::training::light::SLOPE;
            distributed_game_three::Vec3::new((-west).into(), 1., south.into())
        } else {
            distributed_game_three::Vec3::new(20.0, 50.0, 15.0)
        };
        let config = RendererConfig {
            fov: 0.8_f64.to_degrees(),
            samples: 4,
            photographic: habitats,
            srgb: false,
            lighting,
            orbit_distance: 20.0,
            ..RendererConfig::default()
        };
        let Presentation {
            software: detector,
            temporal: sampling,
            tiered,
        } = presentation;
        let mut software = false;
        let mut temporal = TemporalMode::Off;
        // Bound initial targets on high-density displays, including Grid.
        // Run the SDK detector after configuration but before the first
        // offscreen pass. This also handles a change of device on recovery.
        let mut gpu = GpuApp::mount_with_sampling(canvas, config, Some(2_304_000), || {
            software = detector
                .and_then(|f| f.call0(&JsValue::UNDEFINED).ok())
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            temporal = sampling.unwrap_or(if software {
                TemporalMode::Off
            } else {
                TemporalMode::Native
            });
            (software, temporal)
        })
        .await
        .map_err(|err| err.to_string())?;
        if tiered && habitats && !software && !airfield {
            gpu.set_cinematic_exposure(Some(1.));
        }
        if !habitats && !airfield && !software {
            gpu.set_pixel_limit(None);
        }
        let (particles, fog_program) =
            futures_util::try_join!(particles::Particles::new(&gpu), async {
                gpu.compile_output_shader(if gpu.cinematic() {
                    PALETTE_OUTPUT
                } else {
                    RADIAL_FOG
                })
                .await
                .map(Arc::new)
                .map_err(|e| e.to_string())
            })?;
        let mut rock = MeshPhongMaterial::default();
        rock.properties.vertex_colors = true;
        // The grid needs radial fog. In Habitats, replicas use the standard
        // Phong depth pass so a held weapon can cast and receive shadows.
        if !habitats {
            rock.properties.vertex_program = Some(Arc::clone(&fog_program));
        }
        rock.specular = Color::BLACK;
        let training = if matches!(practice, 1 | 2) {
            let room = if practice == 1 {
                yard::ROOM
            } else {
                yard::RANGE
            };
            Some(Training::new(&gpu, room).await?)
        } else {
            None
        };
        let camera = gpu.camera_node();
        let hemi = gpu.hemi_node();
        let sun = gpu.sun_node();
        let _ = (hemi, sun);

        let mut box_geometry =
            distributed_game_three::three_rs_wasm::geometry::BoxGeometry::build(1.0, 1.0, 1.0)
                .map_err(|err| err.to_string())?;
        if training.is_some() {
            let count = box_geometry.vertex_count();
            set_colors(&mut box_geometry, vec![1.; count * 3])?;
        }
        box_geometry
            .compute_bounding_sphere()
            .map_err(|err| err.to_string())?;
        let box_geom = Arc::new(box_geometry);
        let sphere_geom = sphere_geometry(12)?;

        let capsule_geom = Arc::new(capsule()?);
        let field = if airfield {
            Some(flight::World::new(&mut gpu).await?)
        } else {
            None
        };
        let (grid, environment) = if airfield {
            (None, None)
        } else if habitats {
            (
                None,
                Some(Environment::new(&mut gpu, guardians, software).await?),
            )
        } else {
            (Some(water::Grid::new(&gpu).await?), None)
        };
        let inputs = environment.as_ref().map(|e| [&e.field, e.local.buffer()]);
        let climate = inputs.as_ref();
        let surroundings = around(climate);
        let (avatar_program, flock, herd, pet_signals) = futures_util::try_join!(
            avatar::Programs::new(
                &gpu,
                habitats || airfield,
                habitats,
                &surroundings,
                climate.map_or(&[], |inputs| inputs.as_slice()),
                None
            ),
            raptor::Flock::new(&gpu, climate),
            quadruped::Herd::new(&gpu, climate),
            companion_cues::Ribbons::new(&gpu),
        )?;
        let closeups = match climate {
            Some(buffers) if !software => {
                Some(closeup::Closeups::new(&mut gpu, &surroundings, buffers).await?)
            }
            _ => None,
        };
        if temporal != TemporalMode::Off {
            temporal::motion_shaders(
                &mut gpu,
                &avatar_program,
                closeups.as_ref(),
                &flock,
                &herd,
                environment.as_ref(),
            )
            .await?;
        }
        let interest_geom = Arc::new(ring(0.998, 1.0, 96)?);
        let mob_round = [round_levels(0.8, 0.0, 2.0)?, round_levels(1.2, 0.48, 2.8)?];
        let mut inner = Self {
            rays: Default::default(),
            gpu,
            camera,
            presented: None,
            box_geom,
            grid_walls: HashMap::new(),
            sphere_geom,
            grid_props: None,
            capsule_geom,
            grid,
            environment,
            airfield: field,
            sky: Sky::default(),
            rock: Arc::new(Material::Phong(rock)),
            training,
            fog_program,
            particles,
            avatar_program,
            closeups,
            flock,
            herd,
            fauna: Default::default(),
            pet_signals,
            pet_models: Default::default(),
            pet_camera: None,
            speaker: None,
            pair: None,
            pet_warmup: None,
            avatar_warmup: None,
            tint: 0,
            interest_geom,
            mob_round,
            lod: true,
            lod_counts: [0; 3],
            geometry_tier: 2,
            graphics: graphics::Graphics::new(None, habitats),
            room_builds: 0,
            shake: Vector3::ZERO,
            knock: None,
            tremor: [0.; 2],
            effects: HashMap::new(),
            effect_pool: EffectPool::default(),
            overlays: HashMap::new(),
            lit_overlays: HashMap::new(),
            ghost: None,
            beam_geom: Arc::new(cylinder(1.0, 1.0, 1.0, 6)?),
            spark_geom: Arc::new(disc(1.0, 0.0, std::f64::consts::TAU)?),
            materials: HashMap::new(),
            clock: life::Clock::default(),
            vessels: Vec::new(),
            player_velocity: [0.; 2],
            diving: 0.,
            boom_raise: 0.,
            roofed: 0.,
            boom_scale: 1.,
            flight_camera: Default::default(),
            street: Default::default(),
            dive_boom: None,
            news: HashMap::new(),
            told: Default::default(),
            ahead: None,
            rooms: HashMap::new(),
            pending_rooms: Vec::new(),
            room_demand: Vec::with_capacity(room_window::MAX_ROOMS),
            terrain_cache: TerrainCache::default(),
            room_meshes: MeshCache::new(48 * 1024 * 1024),
            bodies: HashMap::new(),
            fights: fight::Fights::default(),
            avatars: None,
            avatars_due: false,
            focus: None,
            follow: Vector3::ZERO,
            snap_follow: habitats || airfield,
            local_dead: false,
            framing: Framing::new(if habitats {
                Preset::Exploration
            } else {
                Preset::Custom
            }),
            // Camera sits south of the player, looking toward +game y.
            orbit_yaw: 0.0,
            orbit_pitch: if airfield {
                0.151
            } else if habitats {
                Preset::Exploration.orbit()[0]
            } else {
                std::f64::consts::FRAC_PI_2 - 0.95
            },
            distance: if airfield {
                6.96
            } else if habitats {
                Preset::Exploration.orbit()[1]
            } else {
                20.0
            },
            orbit_pending: Vector3::ZERO,
            first_person: false,
            arms: Default::default(),
            rack: Default::default(),
            look_yaw: std::f64::consts::FRAC_PI_2,
            look_pitch: 0.0,
            dragging: None,
            frames: 0,
        };
        if !habitats {
            inner.grid_props = Some(props::Batches::new(&mut inner)?);
        }
        Ok((inner, software))
    }

    fn world(&self, x: f64, up: f64, y: f64) -> Vector3 {
        let (_, rx, ry) = self.focus.unwrap_or((0, 0, 0));
        Vector3::new(
            x - rx as f64 * ROOM_SIZE as f64,
            up,
            -(y - ry as f64 * ROOM_SIZE as f64),
        )
    }

    /// The level way from there to the closest player.
    fn way_to_player(&self, from: Vector3) -> Vector3 {
        let scene = self.gpu.scene();
        (self.bodies.values())
            .filter(|b| (b.appearance).is_some_and(|a| a.kind == ActorKind::Player))
            .filter_map(|b| Some(scene.get(b.root).ok()?.position - from))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
            .map_or(Vector3::ZERO, |way| way.with_y(0.).normalize_or_zero())
    }

    fn set_focus(&mut self, seed: u32, x: i32, y: i32) -> Result<(), String> {
        if self.focus == Some((seed, x, y)) {
            return Ok(());
        }
        self.rays.reset();
        self.fauna.hide(self.gpu.scene_mut())?;
        if self
            .focus
            .is_some_and(|(s, a, b)| seed != s || a.abs_diff(x) > 1 || b.abs_diff(y) > 1)
        {
            self.gpu.reset_temporal();
            self.graphics.clear();
        }
        if let Some(field) = &mut self.airfield {
            field.build(&mut self.gpu, seed)?;
            self.focus = Some((seed, x, y));
            return Ok(());
        }
        self.gpu
            .set_temporal_origin(distributed_game_three::Vec3::new(
                f64::from(x) * f64::from(ROOM_SIZE),
                0.,
                -f64::from(y) * f64::from(ROOM_SIZE),
            ));
        self.ahead = None;
        let old = self.focus;
        // Adjacent rooms share one continuous phase. Distant warps can
        // alias the bounded wave lattice, so discard their local trail.
        if old.is_some_and(|(s, a, b)| seed != s || a.abs_diff(x) > 1 || b.abs_diff(y) > 1) {
            self.snap_follow = self.environment.is_some();
            self.dive_boom = None;
            if let Some(grid) = &mut self.grid {
                grid.clear();
            }
        }
        if old.is_none_or(|(was, _, _)| seed != was) {
            if let Some(env) = &mut self.environment {
                env.set_seed(&self.gpu, seed)?;
            }
        }
        if let Some((_, ox, oy)) = old {
            let offset = Vector3::new(
                (ox - x) as f64 * ROOM_SIZE as f64,
                0.0,
                (y - oy) as f64 * ROOM_SIZE as f64,
            );
            self.follow += offset;
            if self.snap_follow {
                self.street.headlights.clear();
                self.sync_effects("[]")?;
            } else {
                self.rebase_lights(offset)?;
            }
            // A fallen fighter keeps its final mount until corpse expiry.
            for body in self.bodies.values().filter(|b| b.down_in_fight) {
                self.gpu
                    .scene_mut()
                    .get_mut(body.root)
                    .map_err(|err| err.to_string())?
                    .position += offset;
            }
            // Actor sync selects rigs from the previous eye before this
            // frame places the camera. Rebase that eye along with the
            // target so a crossing cannot discard and reload nearby rigs.
            if !self.snap_follow {
                self.gpu
                    .scene_mut()
                    .get_mut(self.camera)
                    .map_err(|err| err.to_string())?
                    .position += offset;
            }
        }
        if let Some(env) = &mut self.environment {
            env.grass.rebase(old.and_then(|(s, a, b)| {
                (s == seed && a.abs_diff(x) <= 1 && b.abs_diff(y) <= 1)
                    .then(|| [(a - x) as f32 * ROOM_SIZE, (y - b) as f32 * ROOM_SIZE])
            }));
        }
        if old.is_some_and(|(s, _, _)| s != seed) {
            self.news.clear();
        }
        self.focus = Some((seed, x, y));
        self.news
            .retain(|(a, b), _| a.abs_diff(x) <= 3 && b.abs_diff(y) <= 3);
        let RoomWindow {
            wanted,
            mut immediate,
            mut pending,
        } = RoomWindow::plan(old, (seed, x, y), |room| self.rooms.contains_key(&room));
        // Grid fog can reach the far rim in clear weather. Its simpler
        // materials and geometry stay complete as they do on WebGL.
        if self.environment.is_none() {
            immediate.append(&mut pending);
        }
        self.pending_rooms = pending;
        if let Some(env) = &mut self.environment {
            env.water.shore.retain_residents(&wanted);
        }
        let stale: Vec<(i32, i32)> = self
            .rooms
            .keys()
            .copied()
            .filter(|room| {
                !wanted.contains(room) || old.is_some_and(|(previous, _, _)| seed != previous)
            })
            .collect();
        let crossing =
            old.is_some_and(|(s, a, b)| s == seed && a.abs_diff(x).max(b.abs_diff(y)) == 1);
        for room in stale {
            if let Some(chunk) = self.rooms.remove(&room) {
                self.graphics.room_changed(room.0, room.1);
                // Cache the original bed only. A returning room reapplies
                // the current cuts and must never excavate the same layer twice.
                if crossing {
                    self.terrain_cache.remember(
                        (seed, room.0, room.1),
                        chunk.original.unwrap_or(chunk.terrain),
                    );
                }
                self.gpu
                    .scene_mut()
                    .dispose(chunk.root)
                    .map_err(|err| err.to_string())?;
            }
        }
        for (rx, ry) in immediate {
            let chunk = self.build_room(seed, rx, ry)?;
            self.rooms.insert((rx, ry), chunk);
            self.graphics.room_changed(rx, ry);
        }
        for (&pos, chunk) in &self.rooms {
            Self::place_room(&mut self.gpu, chunk.root, (x, y), pos)?;
        }
        Ok(())
    }

    fn place_room(
        gpu: &mut GpuApp,
        root: Object3D,
        (x, y): (i32, i32),
        (rx, ry): (i32, i32),
    ) -> Result<(), String> {
        gpu.scene_mut()
            .get_mut(root)
            .map_err(|err| err.to_string())?
            .position = Vector3::new(
            f64::from(rx - x) * f64::from(ROOM_SIZE),
            0.0,
            f64::from(y - ry) * f64::from(ROOM_SIZE),
        );
        Ok(())
    }

    fn stones(&mut self) -> ruin::Looks {
        match &self.environment {
            Some(environment) => environment.stones.clone(),
            None => [0x9c8a70, 0x9fb8b4, 0x9c8a70].map(|color| self.material(color)),
        }
    }

    /// Read the watched room's collisions without evicting the authority's.
    fn road_ahead(&mut self, target: PitRoomContext) -> Option<&game_sim::mobpit::RoomMovement> {
        let key = (target.x, target.y);
        let room = self.rooms.get(&key).filter(|r| r.context == target)?;
        let fresh = self.ahead.as_ref().is_none_or(|(ctx, _)| *ctx != target);
        if fresh {
            self.ahead = Some((target, game_sim::mobpit::RoomMovement::new(target)));
        }
        let (_, road) = self.ahead.as_mut()?;
        // Movement can be replayed between the survey and the GPU upload.
        // Never replace newer terrain or water levels with a stale mesh.
        road.sync_observed_ground(&room.cuts, room.dry.pools());
        // Install parking on the correct bed. Later reports update
        // this same road in observe_pieces.
        if let Some(news) = self.news.get(&key).filter(|_| fresh) {
            road.tell(&news.report(target.seed));
        }
        Some(road)
    }

    /// Show how the walls of some rooms are now. Returns what the hero
    /// collides with, where that changed.
    fn observe_pieces(
        &mut self,
        news: Vec<ruin::News>,
    ) -> Result<Option<game_sim::mobpit::ruin::PiecesReport>, String> {
        let stones = self.stones();
        let mut changed = None;
        for news in news {
            let at = (news.rx, news.ry);
            // Where the hero is in the frame of that room.
            let [x, y] = [at.0, at.1].map(|v| f64::from(v) * f64::from(ROOM_SIZE));
            let hero = self.follow - self.world(x, 0., y);
            let hero = [hero.x, -hero.z, hero.y].map(|v| v as f32);
            if let Some((ctx, road)) = &mut self.ahead {
                if at == (ctx.x, ctx.y) {
                    road.tell(&news.report(ctx.seed));
                }
            }
            if let Some(room) = self.rooms.get_mut(&at) {
                if room.ruin.is_none() && !news.built.is_empty() {
                    room.ruin = Some(ruin::Ruin::bare());
                }
                let mut blows = if let Some(wall) = &mut room.ruin {
                    wall.show(&mut self.gpu, room.root, &stones, &news)?
                } else {
                    Vec::new()
                };
                if !room.layout.city.is_empty()
                    || !room.parking.0.is_empty()
                    || !news.parking.is_empty()
                {
                    room.parking =
                        game_sim::mobpit::street::Parking::read(&room.context, &news.parking);
                }
                if !room.layout.city.is_empty() && room.city.damage.bytes() != news.city {
                    let damage = city::Damage::read(&news.city);
                    let old = &room.city.damage;
                    let rebuild =
                        !old.same_structure(&damage) || !city_lights(old).eq(city_lights(&damage));
                    if rebuild && self.news.contains_key(&at) {
                        blows.extend(ruin::city_blows(&room.context, &room.city.damage, &damage));
                    }
                    if let Some(env) = &mut self.environment {
                        env.landmarks
                            .heed_street(&mut self.gpu, &room.context, &damage)?;
                    }
                    room.city.damage = damage;
                    // Resident probes see the same masonry as the camera.
                    // Rain::sync_roofs invalidates them when the new mesh
                    // arrives. A door leaf alone never changes this survey.
                    if rebuild && room.structure.is_none() {
                        self.graphics.room_changed(at.0, at.1);
                    }
                    if rebuild && self.environment.is_none() {
                        if let Some(old) = room.city_grid.take() {
                            self.gpu.dispose(old).map_err(|e| e.to_string())?;
                        }
                        room.city_grid = grid_buildings(
                            &mut self.gpu,
                            room.root,
                            &room.context,
                            &room.layout,
                            &room.city.damage,
                            &self.rock,
                        )?;
                    } else if rebuild {
                        room.refresh |= room.landscape.is_some();
                    }
                }
                for blow in &blows {
                    let [east, north, up] = blow.at.map(f64::from);
                    self.gpu.invalidate_temporal_region(
                        distributed_game_three::Vec3::new(x + east, up, -y - north),
                        distributed_game_three::Vec3::splat(f64::from(blow.size).max(1.)),
                    );
                }
                let felt = blows.iter().map(|b| b.felt(hero)).fold(0., f64::max);
                let more = (felt - self.tremor[0]).max(0.);
                self.tremor = self.tremor.map(|v| v + more);
                if let Some(env) = &mut self.environment {
                    let ground = |x, y| sample_height(&room.terrain, x, y);
                    env.dust
                        .raise(&mut self.gpu, room.root, &blows, env.time, ground)?;
                    if let (Some(wall), Some(site)) = (&room.ruin, room.living.sites.ruin) {
                        let left = wall.left(site.area());
                        env.landmarks.heed(&mut self.gpu, &room.context, left)?;
                    }
                }
                if self.focus.is_some_and(|(_, x, y)| (x, y) == at) {
                    let report = news.report(room.context.seed);
                    if self.told != report {
                        self.told.clone_from(&report);
                        game_sim::mobpit::tell_pieces(&report);
                        changed = Some(report);
                    }
                }
            }
            // The next rooms may not be watched, but this one knows of the walls to them.
            let wall = self.rooms.get(&at).and_then(|room| room.ruin.as_ref());
            let beyond = wall.map(|wall| wall.beyond.clone()).unwrap_or_default();
            for ((side, left), (_, (dx, dy))) in beyond.iter().enumerate().zip(DOORWAYS) {
                let next = (at.0.wrapping_add(dx), at.1.wrapping_add(dy));
                let next = self.rooms.get_mut(&next);
                if let Some(next) = next.and_then(|room| room.ruin.as_mut()) {
                    next.hear(side ^ 1, left);
                }
            }
            self.news.insert(at, news);
        }
        Ok(changed)
    }

    fn training_mesh(&mut self, root: Object3D, room: (i32, i32)) -> Result<Vec<Object3D>, String> {
        let material = self
            .training
            .as_ref()
            .map_or(&self.rock, |t| &t.ground)
            .clone();
        // The room root flips north to -Z. Bake that reflection into the
        // vertices and cancel it on the mesh so the pipeline winding agrees
        // with a player's weapon. Positions on the parent stay in room units.
        let base = Pose {
            scale: Vector3::new(1., 1., -1.),
            ..Pose::default()
        };
        let geometry =
            |mut m: distributed_game_world::architecture::Mesh| -> Result<Arc<BufferGeometry>, String> {
                let uv = crate::training::surface_uv(&m);
                for p in m.positions.as_chunks_mut::<3>().0 {
                    p[2] = -p[2];
                }
                for face in m.indices.as_chunks_mut::<3>().0 {
                    face.swap(1, 2);
                }
                let mut geo = mesh_from(m.positions, uv, m.indices)?;
                set_colors(&mut geo, m.colors)?;
                Ok(Arc::new(geo))
            };
        self.spawn_material(
            root,
            geometry(crate::training::build(room, self.training.is_some()))?,
            Arc::clone(&material),
            base,
        )?;
        let mut targets = Vec::new();
        if room == yard::RANGE {
            let fixed = geometry(crate::training::target(false))?;
            let moving = geometry(crate::training::target(true))?;
            for i in 0..range::TARGETS {
                let target = range::target(i);
                let [x, y, z] = target.feet(0.);
                let shape = if target.moving() { &moving } else { &fixed };
                let pose = Pose {
                    position: Vector3::new(x.into(), z.into(), y.into()),
                    ..base
                };
                targets.push(self.spawn_material(
                    root,
                    Arc::clone(shape),
                    Arc::clone(&material),
                    pose,
                )?);
            }
        }
        Ok(targets)
    }

    fn build_room(&mut self, seed: u32, x: i32, y: i32) -> Result<RoomChunk, String> {
        let ctx = PitRoomContext { seed, x, y };
        let layout = pit_room(&ctx);
        let ground = self
            .terrain_cache
            .take((seed, x, y))
            .unwrap_or_else(|| terrain(&ctx));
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
        let coast = self
            .environment
            .as_ref()
            .map(|_| game_sim::mobpit::drainage::coast(seed, (x, y)));
        let mut static_surfaces = Vec::with_capacity(2);
        let cuts = game_sim::mobpit::earth::Excavation::default();
        let biome = BIOMES
            .get(usize::from(layout.biome))
            .copied()
            .unwrap_or(0x8a8f99);
        let material = if let Some(environment) = &self.environment {
            Arc::clone(&environment.ground)
        } else {
            let mut material = MeshPhongMaterial::default();
            material.properties.color = scaled_color(biome, 0.42);
            material.properties.vertex_colors = true;
            material.properties.map = self.grid.as_ref().map(|grid| Arc::clone(&grid.texture));
            material.properties.vertex_program = Some(Arc::clone(&self.fog_program));
            material.specular = Color::BLACK;
            Arc::new(Material::Phong(material))
        };
        let mut floor_node = None;
        let mut basin = None;
        let training = yard::practice((x, y));
        let mut targets = Vec::new();
        let temple = game_sim::mobpit::portal::temple((x, y));
        if training {
            targets = self.training_mesh(root, (x, y))?;
        } else if let Some(env) = self.environment.as_ref().filter(|_| temple) {
            env.temple.halls(&mut self.gpu, root, &ctx)?;
        } else {
            let mut floor = mesh_from_terrain(
                &ground,
                coast.as_ref().map(|c| (&ctx, &layout, c)),
                &cuts,
                &Default::default(),
            )?;
            if self.environment.is_some() {
                water::set_ground_phase(&mut floor, &ctx)?;
            }
            let floor = Arc::new(floor);
            let ground_node =
                self.spawn_material(root, Arc::clone(&floor), material, Pose::default())?;
            static_surfaces.push(clip::Surface::new(ground_node, &floor));
            floor_node = Some(ground_node);
            let node = self
                .gpu
                .scene_mut()
                .get_mut(ground_node)
                .map_err(|e| e.to_string())?;
            if self.environment.is_some() {
                node.name = "Terrain".into();
            } else {
                // Grid has no shadow pass. The clipped strips already
                // reject off-screen geometry before the renderer uploads it.
                node.frustum_culled = false;
            }
            node.receive_shadow = self.environment.is_some();
            node.cast_shadow = node.receive_shadow && terrain_casts_shadow(&ctx, &cuts);
        }
        if let Some(grid) = self
            .grid
            .as_ref()
            .filter(|_| !training && self.environment.is_none())
        {
            let sheet = crate::hydrology::build_surface(&ctx, &ground, false);
            if !sheet.indices.is_empty() {
                let geometry = Arc::new(clipped_mesh(sheet.positions, sheet.uvs, sheet.indices)?);
                let material = Arc::clone(&grid.surface);
                let handle =
                    self.spawn_material(root, Arc::clone(&geometry), material, Pose::default())?;
                static_surfaces.push(clip::Surface::sheet(handle, &geometry, Vector3::ZERO));
                let node = self
                    .gpu
                    .scene_mut()
                    .get_mut(handle)
                    .map_err(|err| err.to_string())?;
                node.render_order = -2;
                node.name = "Basin".into();
                // The flat bounds above use the water level. The geometry's
                // original Y coordinates carry depth, not world height.
                node.frustum_culled = false;
                basin = Some(handle);
            }
        }

        let fenced = boundary::fenced(&ctx, layout.open);
        let open = layout.open;
        // As what is built of pieces: `Inner::stones`.
        let wall_color = 0x9c8a70;
        if !training && self.environment.is_none() {
            // Walls of stones are drawn with what else is built of pieces.
            let bare = open | fenced;
            let walls = match self.grid_walls.entry(bare) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(Arc::new(grid_walls(&self.box_geom, bare)?))
                }
            };
            let geometry = Arc::clone(walls);
            self.spawn(root, geometry, wall_color, Pose::default())?;
        }
        let sealed = yard::sealed((x, y));
        if !training && sealed != 0 {
            for (bit, (dx, dy)) in game_sim::mobpit::DOORWAYS {
                if sealed & bit == 0 {
                    continue;
                }
                let edge = f64::from(HALF) + 0.24;
                let height = sample_height(&ground, dx as f32 * HALF, dy as f32 * HALF);
                // Close the opening that would otherwise invite a handoff
                // into a separate practice site, including over the water.
                self.block(
                    root,
                    scale_hex(biome, 0.55),
                    Pose {
                        position: Vector3::new(
                            f64::from(dx) * edge,
                            f64::from(height),
                            f64::from(dy) * edge,
                        ),
                        scale: if dx == 0 {
                            Vector3::new(5.1, 8., 0.48)
                        } else {
                            Vector3::new(0.48, 8., 5.1)
                        },
                        ..Default::default()
                    },
                )?;
            }
        }
        for side in [-1.0, 1.0].into_iter().filter(|_| !training) {
            let open_across = open & (if side > 0.0 { 4 } else { 8 }) != 0;
            let open_along = open & (if side > 0.0 { 1 } else { 2 }) != 0;
            if self.environment.is_none()
                && sealed & (if side > 0. { 4 } else { 8 }) == 0
                && !open_across
                && sample_height(&ground, 0., side as f32 * HALF) >= 0.
            {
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
            if self.environment.is_none()
                && sealed & (if side > 0. { 1 } else { 2 }) == 0
                && !open_along
                && sample_height(&ground, side as f32 * HALF, 0.) >= 0.
            {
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

        let recipes = game_sim::mobpit::roads::settlement_recipes(&ctx, &layout, &ground);
        let village = game_sim::mobpit::village::sites(&layout, &recipes, &ground);
        let mut lods = Vec::new();
        if self.environment.is_none() {
            // What is built of pieces is drawn as such in the grid as well.
            let whole = layout.obstacles.iter().zip(&village);
            for (obstacle, _) in whole.filter(|(_, site)| site.is_none()) {
                let base = sample_height(&ground, obstacle.x, obstacle.y) as f64;
                let r = obstacle.r as f64;
                let (shape, height, scale) = match obstacle.look {
                    1 => (
                        props::Shape::Boulder,
                        r * 0.55,
                        Vector3::new(r * 2.0, r * 1.3, r * 2.0),
                    ),
                    2 => (
                        props::Shape::Tree,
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
                        props::Shape::Column,
                        1.2,
                        Vector3::new(r * 2.0, 1.0, r * 2.0),
                    ),
                };
                lods.push(props::Prop {
                    shape,
                    local: Vector3::new(obstacle.x as f64, base + height, -f64::from(obstacle.y)),
                    scale,
                    level: 0,
                });
            }
        }
        // These faces belong to the permanent terrain, including when
        // vegetation and temple detail are streamed out of a distant room.
        if !layout.holes.is_empty() {
            let mut cut = distributed_game_world::architecture::Mesh::default();
            let hot = crate::architecture::line_trenches(&mut cut, &ctx, &layout, &ground);
            let (geometry, material) = if let Some(env) = &self.environment {
                let uv = crate::architecture::facade_uv(&cut);
                let tags = crate::architecture::finish_codes(&cut, layout.biome, &hot);
                let mut geometry = mesh_from(cut.positions, uv, cut.indices)?;
                set_stone_colors(&mut geometry, &cut.colors, tags)?;
                (geometry, env.finishes.rock())
            } else {
                let uv = vec![0.; cut.positions.len() / 3 * 2];
                let mut geometry = mesh_from(cut.positions, uv, cut.indices)?;
                set_colors(&mut geometry, cut.colors)?;
                (geometry, Arc::clone(&self.rock))
            };
            let node = self.spawn_material(root, Arc::new(geometry), material, Pose::default())?;
            let node = self
                .gpu
                .scene_mut()
                .get_mut(node)
                .map_err(|e| e.to_string())?;
            node.name = "Rock cut".into();
            node.receive_shadow = self.environment.is_some();
        }
        let mut city = crate::architecture::city::State::default();
        if let Some(news) = self.news.get(&(x, y)) {
            city.damage = city::Damage::read(&news.city);
            if let Some(env) = &mut self.environment {
                env.landmarks
                    .heed_street(&mut self.gpu, &ctx, &city.damage)?;
            }
        }
        let mut city_grid = None;
        if self.environment.is_none() {
            city_grid =
                grid_buildings(&mut self.gpu, root, &ctx, &layout, &city.damage, &self.rock)?;
            // Podiums and steps are built of pieces.
            for stone in layout.platforms.iter().filter(|p| p.height <= 0.) {
                let [width, depth] = [stone.x1 - stone.x0, stone.y1 - stone.y0].map(f64::from);
                let [x, y] = [stone.x0 + stone.x1, stone.y0 + stone.y1].map(|v| f64::from(v) * 0.5);
                self.block(
                    root,
                    0x8c7f6a,
                    Pose {
                        position: Vector3::new(x, -2., y),
                        scale: Vector3::new(width, 4., depth),
                        ..Pose::default()
                    },
                )?;
            }
        }
        let living = life::RoomLife::new(&ctx, &layout, &ground);
        let level = |x, y| Some(ground.surface(x, y)?.0);
        let (plan, walls) =
            game_sim::mobpit::ruin::all(&ctx, &layout, &living.sites, &village, fenced, level);
        let mut ruin = None;
        if let Some(plan) = plan {
            let mut overgrowth = overgrowth::Overgrowth::default();
            let ground = |x, y| level(x, y).unwrap_or(0.);
            let key = game_sim::grid::mix(ctx.seed, 77, x, y);
            // The seats of the building come first.
            let site = living.sites.ruin;
            let alone = site.and_then(|s| s.plan(game_sim::mobpit::ruin::key(&ctx), level));
            let habit = site.and_then(|s| overgrowth::habit(s.what));
            if let (Some(habit), Some(alone)) = (habit, alone) {
                overgrowth.grow(habit, &alone, 0, key, ground);
            }
            for (side, seats) in walls.iter().map(|side| &side.walls).enumerate() {
                let key = game_sim::grid::hash32(key ^ (side as u32 + 1));
                if let (false, Some(habit)) =
                    (seats.is_empty(), overgrowth::on_wall(layout.biome, key))
                {
                    let wall = plan.only(seats.clone());
                    overgrowth.grow(habit, &wall, seats.start, key, ground);
                }
            }
            // Steps and podiums are between the walls and their gates.
            let mut first = walls[3].walls.end;
            let steps = usize::from(first)..usize::from(walls[0].gate.start);
            let steps = &plan.seats[steps];
            for steps in steps.chunk_by(|a, b| a.frame == b.frame) {
                let seats = first..first + steps.len() as u16;
                let key = game_sim::grid::hash32(key ^ u32::from(first) << 3);
                let alone = plan.only(seats.clone());
                overgrowth.grow(overgrowth::STEPS, &alone, first, key, ground);
                first = seats.end;
            }
            let mut both = Some(plan.clone());
            let others = boundary::others(&ctx, fenced, &mut both);
            let both = (both.expect("there is one"), others);
            ruin = Some(ruin::Ruin::new((plan, walls), both, overgrowth));
        }
        let news = self.news.get(&(x, y));
        if ruin.is_none() && news.is_some_and(|news| !news.built.is_empty()) {
            ruin = Some(ruin::Ruin::bare());
        }
        if let Some(wall) = &mut ruin {
            let stones = self.stones();
            if let Some(news) = self.news.get(&(x, y)) {
                wall.show(&mut self.gpu, root, &stones, news)?;
                if let (Some(env), Some(site)) = (&mut self.environment, living.sites.ruin) {
                    let left = wall.left(site.area());
                    env.landmarks.heed(&mut self.gpu, &ctx, left)?;
                }
            }
            for (side, (_, (dx, dy))) in DOORWAYS.into_iter().enumerate() {
                let next = self.rooms.get(&(x.wrapping_add(dx), y.wrapping_add(dy)));
                if let Some(next) = next.and_then(|room| room.ruin.as_ref()) {
                    wall.hear(side, &next.beyond[side ^ 1]);
                }
            }
        }
        self.room_builds = self.room_builds.saturating_add(1);
        Ok(RoomChunk {
            floor: floor_node,
            basin,
            original: None,
            cuts,
            dry: Default::default(),
            targets,
            coast,
            living,
            ruin,
            fallen: Vec::new(),
            city,
            city_grid,
            waterfall: None,
            foundry: None,
            reef: None,
            refresh: false,
            context: ctx,
            landscape: None,
            risen: 0.,
            present: 0.,
            surface: None,
            static_surfaces,
            vents: Vec::new(),
            beacons: Vec::new(),
            structure: None,
            tree_cover: None,
            avalanche: crate::fissure::Avalanche::new(&ctx, &layout, &ground),
            parking: game_sim::mobpit::street::Parking::read(
                &ctx,
                self.news.get(&(x, y)).map_or(&[], |n| n.parking.as_slice()),
            ),
            incidents: Vec::new(),
            props: None,
            buildings: if layout.city.is_empty() {
                Vec::new()
            } else {
                city::buildings(ctx.seed, (ctx.x, ctx.y))
            },
            residents: if layout.city.is_empty() {
                Vec::new()
            } else {
                crate::traffic::neighbours::population(&ctx)
            },
            layout,
            settlement: None,
            placements: Vec::new(),
            cover_cut: false,
            beds: seabed::Beds::default(),
            fields: habitat::FieldPlan::default(),
            tilth: None,
            grass: habitat::grass::Survey::default(),
            foreground: foreground::Foreground::default(),
            drip_sites: Vec::new(),
            plant_revision: 0,
            placement_authored: None,
            planting: None,
            foliage: None,
            pending_cover: None,
            saved_cover: Default::default(),
            cover: None,
            root,
            terrain: ground,
            lods,
        })
    }

    fn sync(&mut self, json: &str, elapsed_ms: f64) -> Result<(), String> {
        let mut drawn: Vec<Drawn> = serde_json::from_str(json).map_err(|err| err.to_string())?;
        if let Some(site) = self.training.as_mut() {
            if !drawn.iter().any(|e| e.warden.is_some()) {
                site.hide(&self.gpu)?;
            }
        }
        self.street_frame(&mut drawn, elapsed_ms)?;
        self.pet_camera = None;
        self.pair = None;
        self.speaker = None;
        if let Some(field) = &mut self.airfield {
            if let Some(yaw) = field.sync(&mut drawn, elapsed_ms) {
                self.face_pilot_door(yaw);
            }
        }
        self.vessels.clear();
        if let Some(env) = &mut self.environment {
            env.water.begin_contacts(elapsed_ms);
            env.grass.begin();
            env.tracks
                .begin(self.focus.map_or(0, |f| f.0), (elapsed_ms * 0.001) as f32);
            env.companions = Default::default();
            env.footfalls.begin((elapsed_ms * 0.001) as f32);
        }
        self.player_velocity = [0.; 2];
        if let Some((left, _)) = &mut self.knock {
            *left -= elapsed_ms * 0.001;
        }
        self.tremor[0] = (self.tremor[0] - elapsed_ms * 0.001).max(0.);
        // Use the resident map itself for mark and sweep. Cloning every
        // network id into a second hash table is costly in a crowded room.
        for body in self.bodies.values_mut() {
            body.seen = false;
        }
        if let Some(closeups) = &self.closeups {
            let camera = self.gpu.camera_node();
            let scene = self.gpu.scene_mut();
            let eye = scene.get(camera).map_err(|e| e.to_string())?.position;
            let most = closeups.most(self.graphics.chosen, self.geometry_tier);
            closeups.choose(scene, &mut self.bodies, &self.avatar_program, most, eye)?;
        }
        for mut entity in drawn {
            if entity.mine && entity.kind == ActorKind::Player {
                if self.local_dead && !entity.dead {
                    self.gpu.reset_temporal();
                    self.graphics.reset_eye();
                }
                self.local_dead = entity.dead;
                self.flight_camera.track(
                    entity.travel,
                    entity.airborne && !entity.dead,
                    f64::from(entity.z),
                    elapsed_ms,
                );
            }
            // An authority handoff changes network IDs, but the controlled
            // avatar and its footfall and material state remain continuous.
            if self.environment.is_some() && entity.mine && entity.kind == ActorKind::Player {
                self.clock.travel = entity.travel & game_sim::mobpit::living::MODE;
                self.clock.feet = [entity.x, entity.y, entity.z];
                self.clock.airborne = entity.airborne;
                self.clock.contact = entity.ambient;
                self.player_velocity = [entity.vx, entity.vy];
                entity.k.clear();
                entity.k.push_str("controlled");
            }
            if matches!(entity.kind, ActorKind::Other | ActorKind::Aircraft) {
                continue;
            }
            if let Some(binding) = &entity.fight {
                self.fights.bind(binding, &entity);
            }
            self.upsert(entity, elapsed_ms)?;
        }
        self.fights.draw(
            &mut self.gpu,
            &mut self.bodies,
            self.environment
                .as_mut()
                .map(|env| (self.street.people.as_slice(), &mut env.contacts)),
            elapsed_ms,
            self.clock.reduced,
        )?;
        for (_, body) in self.bodies.extract_if(|_, body| !body.seen) {
            self.gpu
                .scene_mut()
                .dispose(body.root)
                .map_err(|err| err.to_string())?;
        }
        Ok(())
    }

    fn upsert(&mut self, mut entity: Drawn, elapsed_ms: f64) -> Result<(), String> {
        // Keep animation easing bounded independently of gait timing.
        let dt_ms = elapsed_ms.clamp(0., 50.);
        let mob = entity.kind == ActorKind::Mob;
        let ghost = entity.kind == ActorKind::Ghost;
        // A raider is a mob to the room and a person to look at.
        let person = !ghost && (!mob || entity.raider.is_some());
        if let Some(seed) = entity.raider.filter(|_| mob) {
            let (look, gear) = game_sim::vesper::raider(seed);
            (entity.look, entity.gear, entity.avatar) = (Some(look), Some(gear), (look & 1) as u8);
        }
        let creature = mob && !person;
        let detailed = self.environment.is_some() && !ghost;
        let color = if !creature {
            0
        } else if detailed {
            mob_color(entity.tier)
        } else {
            mix_hex(mob_color(entity.tier), self.tint)
        };
        let model = usize::from(entity.avatar == 1);
        let warden = entity.warden.is_some() && self.training.is_some();
        let hide = entity.mine && self.first_person && entity.pilot.is_none();
        // A solo first-person drill needs a camera anchor, never a skin.
        // An orbit view changes the appearance key and builds the real rig.
        let anchor = person && hide && self.training.is_some();
        let appearance = Some(Appearance {
            kind: entity.kind,
            mine: entity.mine,
            tier: entity.tier,
            color,
            model: (person && !warden && !anchor).then_some(model),
        });
        let rebuild = self
            .bodies
            .get(&entity.k)
            .is_none_or(|body| body.appearance != appearance);
        let height = if creature {
            mob_height(entity.tier)
        } else {
            1.8
        };
        if rebuild {
            if let Some(previous) = self.bodies.remove(&entity.k) {
                self.gpu
                    .scene_mut()
                    .dispose(previous.root)
                    .map_err(|err| err.to_string())?;
            }
            // Human players use their own wardrobe. The yard's local
            // training unit uses an articulated target on the same body.
            let models = if person && !warden && !anchor {
                Some(
                    self.avatars
                        .as_ref()
                        .ok_or("Vesper characters are not installed")?,
                )
            } else {
                None
            };
            let root = self.gpu.scene_mut().insert(NodeKind::Group);
            self.gpu.track_motion(root);
            let (visual, avatar) = if anchor {
                let group = self.gpu.scene_mut().insert(NodeKind::Group);
                self.gpu
                    .scene_mut()
                    .add(root, group)
                    .map_err(|err| err.to_string())?;
                (group, None)
            } else if let Some(site) = self.training.as_mut().filter(|_| warden) {
                let (shell, material) = site.warden()?;
                let id = self.spawn_material(root, shell, material, Pose::default())?;
                (id, None)
            } else if let Some(models) = models {
                let shadows = detailed || self.airfield.is_some();
                let scene = self.gpu.scene_mut();
                if std::mem::take(&mut self.avatars_due) {
                    // Whoever comes into view later is to be whole at once. So with the first
                    // of them, behind the page that covers the arrival, ask for the programs
                    // of all that the two characters can wear.
                    let group = scene.insert(NodeKind::Group);
                    models.swatches(scene, group, shadows, &self.avatar_program)?;
                    if let Some(closeups) = &self.closeups {
                        models.swatches(scene, group, shadows, &closeups.programs)?;
                    }
                    self.avatar_warmup = Some(group);
                }
                let avatar = models.spawn(scene, root, model, shadows, &self.avatar_program)?;
                (avatar.mount, Some(avatar))
            } else {
                let (geometry, material, scale) = if ghost {
                    let mut mat = MeshBasicMaterial::default();
                    mat.properties.color = palette(0xa3c4d6);
                    mat.properties.opacity = 0.16;
                    mat.properties.depth_write = false;
                    mat.properties.transparent = true;
                    mat.properties.wireframe = true;
                    mat.properties.vertex_program = Some(Arc::clone(&self.fog_program));
                    (
                        Arc::clone(&self.capsule_geom),
                        Arc::new(Material::Basic(mat)),
                        Vector3::ONE,
                    )
                } else if let Some(env) = &mut self.environment {
                    (
                        Arc::clone(&env.guardian(entity.tier, 0).shape),
                        Arc::clone(&env.idols[0]),
                        Vector3::ONE,
                    )
                } else if entity.tier >= 3 {
                    (
                        Arc::clone(&self.mob_round[usize::from(entity.tier == 4)][0]),
                        self.material(color),
                        Vector3::ONE,
                    )
                } else {
                    let diameter = mob_radius(entity.tier) * 2.;
                    (
                        Arc::clone(&self.box_geom),
                        self.material(color),
                        Vector3::new(diameter, height, diameter),
                    )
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
                (mesh, None)
            };
            // Third-person equipment is part of Vesper's outfit. Only
            // the local camera needs a separate first-person sword.
            let blade = if entity.mine && person && self.airfield.is_none() {
                let (geometry, material, pose) = if let Some(env) = &self.environment {
                    (
                        Arc::clone(&env.view_sword),
                        Arc::clone(&env.armor),
                        Pose::default(),
                    )
                } else {
                    (
                        Arc::clone(&self.box_geom),
                        self.material(0xe8eef7),
                        Pose {
                            scale: Vector3::new(1.6, 0.08, 0.14),
                            ..Pose::default()
                        },
                    )
                };
                Some(self.spawn_material(root, geometry, material, pose)?)
            } else {
                None
            };
            let swing = if entity.kind == ActorKind::Player && self.airfield.is_none() {
                let swing_mat = match &self.environment {
                    Some(env) => Arc::clone(&env.stroke),
                    None => self.lit_overlay(0x4da3ff, 0.3),
                };
                let swing = self.spawn_material(
                    root,
                    Arc::clone(&self.spark_geom),
                    swing_mat,
                    Pose::default(),
                )?;
                Some(swing)
            } else {
                None
            };
            let tele = if mob && detailed {
                let mat = Arc::clone(&self.environment.as_ref().expect("habitat renderer").warning);
                let warning =
                    self.spawn_material(root, Arc::clone(&self.spark_geom), mat, Pose::default())?;
                self.gpu
                    .scene_mut()
                    .get_mut(warning)
                    .map_err(|e| e.to_string())?
                    .render_order = 2;
                Some((warning, None))
            } else if mob {
                let geom = Arc::new(disc(1.0, 0.0, std::f64::consts::TAU)?);
                let outline_mat = self.lit_overlay(0xff3b3b, 0.25);
                let fill_mat = self.lit_overlay(0xff3b3b, 0.45);
                let outline =
                    self.spawn_material(root, Arc::clone(&geom), outline_mat, Pose::default())?;
                let fill = self.spawn_material(root, geom, fill_mat, Pose::default())?;
                Some((outline, Some(fill)))
            } else {
                None
            };
            let bar = if ghost || self.airfield.is_some() || entity.kind == ActorKind::Resident {
                None
            } else {
                let group = self.gpu.scene_mut().insert(NodeKind::Group);
                self.gpu
                    .scene_mut()
                    .add(root, group)
                    .map_err(|err| err.to_string())?;
                let (back_mat, fill_mat) = if let Some(t) = &self.training {
                    (t.track.clone(), t.health.clone())
                } else {
                    (
                        self.material(0x1b1b1b),
                        self.lit_overlay(if mob { 0xe04848 } else { 0x4caf50 }, 1.0),
                    )
                };
                self.spawn_material(
                    group,
                    Arc::clone(&self.box_geom),
                    back_mat,
                    Pose {
                        scale: Vector3::new(1.2, 0.14, 0.02),
                        ..Pose::default()
                    },
                )?;
                let fill = self.spawn_material(
                    group,
                    Arc::clone(&self.box_geom),
                    fill_mat,
                    Pose::default(),
                )?;
                Some((group, fill))
            };
            let ring = if entity.mine && !ghost && self.airfield.is_none() {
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
                    avatar,
                    bird: None,
                    firearm: Default::default(),
                    walker: None,
                    root,
                    visual,
                    blade,
                    swing,
                    tele,
                    bar,
                    ring,
                    appearance,
                    seen: true,
                    motion: crate::pose::Motion::new(&entity.k, entity.hp as f32),
                    hp_shown: entity.hp / 100.0,
                    cutaway: 0.,
                    lod_level: (creature && (detailed || entity.tier >= 3)).then_some(0),
                    fell: false,
                    down_in_fight: false,
                    slam: None,
                    raider: crate::raider::Raider::default(),
                    strike: crate::strike::Strike::default(),
                },
            );
        }
        // The same support height drives immersion, ice, platforms and hit
        // capsules on the authority. A terrain sample can be metres below it.
        let base = f64::from(entity.z);
        let rotation = Quaternion::from_rotation_y(entity.face as f64);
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
        // A blow comes from the closest player.
        let struck = (self.bodies.get(&entity.k))
            .filter(|b| creature && detailed && b.motion.hp > entity.hp as f32)
            .map(|_| self.way_to_player(position));
        let portrait = !self.first_person && entity.portrait();
        let reveal = if portrait && entity.pet >= game_sim::mobpit::companion::DOG {
            Portrait::owner(self.distance / self.full_orbit())
        } else {
            1.
        };
        let body = self
            .bodies
            .get_mut(&entity.k)
            .ok_or_else(|| format!("missing body {}", entity.k))?;
        let driving = game_sim::mobpit::street::Drive(entity.drive).kind();
        body.seen = true;
        // A downed pedestrian can outlast the contact animation. Keep the
        // settled pose until recovery instead of playing a second fall.
        if body.down_in_fight && entity.dead {
            return Ok(());
        }
        body.down_in_fight = false;
        if mob && person {
            let shown = body.raider.drive(
                crate::raider::Seen {
                    at: [
                        entity.rx as f32 * ROOM_SIZE + entity.x,
                        entity.ry as f32 * ROOM_SIZE + entity.y,
                    ],
                    winding: entity.state == 2,
                    tele: entity.tele,
                },
                (dt_ms * 0.001) as f32,
            );
            [entity.vx, entity.vy] = shown.velocity;
            (entity.swing, entity.combo) = (shown.swing, shown.combo);
        }
        // Distance limits companion detail, never a player's identity.
        let near = entity.mine
            || lod_level(
                if body.bird.is_some() || body.walker.is_some() {
                    1
                } else {
                    2
                },
                eye.distance(position),
                self.lod,
            ) < 2;
        let held = crate::firearms::carry::Carry::read(entity.arms, entity.ammo).filter(|_| {
            !mob && !ghost && !entity.dead && driving.is_none() && entity.reach.is_none()
        });
        let sword = driving.is_none()
            && entity.reach.is_none()
            && held.is_none()
            && !(hide && self.arms.frame.slot != 0)
            && Kit(entity.gear.unwrap_or_default()).has(SWORD);
        body.firearm
            .animate(held.filter(|_| !hide && reveal > 0.5), dt_ms / 1000.);
        if let (Some(site), Some(gait)) = (self.training.as_mut(), entity.warden) {
            site.pose(
                &self.gpu,
                crate::training::warden::Step {
                    at: [entity.x, entity.y],
                    facing: entity.face,
                    gait,
                    carry: body.firearm.carry.unwrap_or_default(),
                    hp: entity.hp as f32,
                    dt: dt_ms as f32 / 1000.,
                    reduced: self.clock.reduced
                        || self.arms.frame.reduced
                        || self.arms.frame.no_flash,
                },
            )?;
        }
        if let Some(avatar) = &mut body.avatar {
            avatar.carry(body.firearm.carry);
            avatar.visible = !hide;
        }
        let effects_distance = position.distance(self.follow);
        let posed_tracks = detailed
            && effects_distance < 24.
            && body.avatar.as_ref().is_some_and(|avatar| avatar.visible);
        let show_dust = !self.clock.reduced && effects_distance < 12.;
        let mut vessel = None;
        if detailed {
            if let (Some(env), Some(room)) = (
                &mut self.environment,
                self.rooms.get(&(entity.rx, entity.ry)),
            ) {
                if entity.travel & game_sim::mobpit::living::MODE == game_sim::mobpit::living::BOAT
                    && !entity.dead
                {
                    // Use the same current as prediction. A drifting boat
                    // moving with the river makes almost no breaking wake.
                    let water = game_sim::mobpit::living::WaterContact::decode(entity.ambient);
                    vessel = Some(surf::VesselFrame {
                        rider: body.root,
                        mesh: body.visual,
                        rowing: crate::pose::Rowing::default(),
                        controlled: entity.mine,
                        position,
                        heading: -entity.face,
                        velocity: [entity.vx - water.velocity[0], water.velocity[1] - entity.vy],
                    });
                } else {
                    env.water
                        .actor(room, &entity, base as f32, position.distance(self.follow));
                }
                if entity.mine && !entity.dead {
                    env.cover.player(position, &entity, dt_ms);
                }
                env.grass.actor(&entity, position, room);
                if !posed_tracks {
                    let air = env.surface_air(position);
                    if let Some(step) =
                        env.tracks
                            .actor(&entity, room, &air, tracks::Gait::Distance)
                    {
                        step.apply(env, &mut self.gpu, room, &entity, position, show_dust)?;
                    }
                }
            }
        } else if entity.mine {
            if let (Some(grid), Some(room)) =
                (&mut self.grid, self.rooms.get(&(entity.rx, entity.ry)))
            {
                grid.player(room, &entity);
            }
        }
        let root = self
            .gpu
            .scene_mut()
            .get_mut(body.root)
            .map_err(|err| err.to_string())?;
        root.position = position;
        root.quaternion = entity.tilt.unwrap_or(Quaternion::IDENTITY);
        if entity.speaking && person && !entity.dead && !hide {
            self.speaker = Some(position + Vector3::Y * EYE);
        }
        root.visible = true;
        let mesh = self
            .gpu
            .scene_mut()
            .get_mut(body.visual)
            .map_err(|err| err.to_string())?;
        let gone = creature && entity.dead;
        mesh.visible = !hide && !gone && reveal > 0.;
        if warden {
            mesh.quaternion =
                Quaternion::from_rotation_y(entity.face as f64 + std::f64::consts::FRAC_PI_2);
        } else if !person {
            mesh.cast_shadow = detailed;
            mesh.receive_shadow = detailed;
            mesh.quaternion = rotation;
        }
        let animation = if detailed || (person && !warden) {
            let mut pose = body.motion.sample(
                crate::pose::Sample {
                    travel: entity.travel & game_sim::mobpit::living::MODE,
                    rowing_speed: vessel.map_or(0., |v| v.velocity[0].hypot(v.velocity[1])),
                    reduced_motion: self.clock.reduced,
                    water: self
                        .rooms
                        .get(&(entity.rx, entity.ry))
                        .map_or(-0.48, |r| r.stage_at_feet([entity.x, entity.y], entity.z)),
                    room: [entity.rx, entity.ry],
                    local: [entity.x, entity.y],
                    feet: base as f32,
                    height: height as f32,
                    tier: if creature { entity.tier } else { 0 },
                    mob: creature,
                    swing: entity.swing,
                    charge: if creature && entity.state == 2 {
                        (entity.tele as f32 / 255.).clamp(0., 1.)
                    } else {
                        0.
                    },
                    airborne: entity.airborne,
                    dead: entity.dead,
                    held: entity.held,
                    hp: entity.hp as f32,
                },
                dt_ms,
            );
            // A negative diameter enables an eye cutaway for other actors.
            // In first person a nearby enemy is the target, never an obstacle.
            if entity.mine && self.first_person && entity.pilot.is_some() {
                // The pilot's own hands and lap remain visible. Only cut the
                // skin around the eyes in the colour pass, preserving shadows.
                pose[3][3] = 0.16;
            } else if portrait {
                // Keep the shoulder beneath a perched bird. Its close camera
                // only cuts away geometry right against the lens.
                pose[3][3] = if entity.pet < game_sim::mobpit::companion::DOG {
                    -0.5
                } else {
                    reveal - 2.
                };
            } else if !entity.mine && (!mob || !self.first_person) {
                pose[3][3] = if creature {
                    -2. * mob_radius(entity.tier) as f32
                } else {
                    // Release a foreground silhouette over several frames
                    // when the lock changes or the camera turns quickly.
                    body.cutaway = entity.cutaway.max(body.cutaway - dt_ms as f32 * 0.006);
                    -1. - body.cutaway
                };
            }
            if detailed && creature {
                if let NodeKind::Mesh(m) = &mut mesh.kind {
                    apply_pose(m, &pose);
                }
            }
            Some(pose)
        } else {
            None
        };
        if let (Some(mut boat), Some(pose)) = (vessel, animation) {
            boat.rowing = crate::pose::Rowing {
                phase: pose[5][2],
                effort: pose[5][3],
            };
            self.vessels.push(boat);
        }
        if creature {
            let tele = if entity.state == 2 {
                1.0 + 0.15 * entity.tele / 255.0
            } else {
                1.0
            };
            if detailed {
                mesh.scale = Vector3::splat(tele);
                let previous = body.lod_level.unwrap_or(0);
                let far = eye.distance(position);
                // The closest level is fine enough to put one's nose to it.
                let level = lod_level(previous, 2. * far, self.lod);
                body.lod_level = Some(level);
                mesh.cast_shadow = far < 45.;
                if let (Some(env), NodeKind::Mesh(m)) = (&self.environment, &mut mesh.kind) {
                    if level != previous {
                        m.geometry = Arc::clone(&env.guardian(entity.tier, level).shape);
                    }
                    // Only what is closer than the player can stand in the way.
                    let open = !self.first_person
                        && far < eye.distance(self.follow) + 2. * mob_radius(entity.tier);
                    let look = &env.idols[usize::from(open)].properties().vertex_program;
                    Arc::make_mut(&mut m.materials[0])
                        .properties_mut()
                        .vertex_program
                        .clone_from(look);
                }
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
        if let (Some(env), Some(room), Some(pose)) = (
            (self.environment.as_mut()).filter(|_| creature),
            self.rooms.get_mut(&(entity.rx, entity.ry)),
            animation,
        ) {
            let ground = room.ground();
            let dust = |at, size, normal, blade| ruin::Blow {
                at,
                size,
                normal,
                of: ruin::Hit::Guardian(entity.tier),
                blade,
                after: 0.,
                weight: 0.,
            };
            let mut blows = Vec::new();
            let way = struck.unwrap_or_default();
            let [x, y, z, tall] = [entity.x, entity.y, entity.z, height as f32];
            if struck.is_some() {
                let [out, aside] = [way.x as f32, -way.z as f32];
                let r = mob_radius(entity.tier) as f32;
                let at = [x + r * out, y + r * aside, z + 0.6 * tall];
                let size = (0.1 + 0.05 * tall) * if entity.dead { 2.5 } else { 1. };
                blows.push(dust(at, size, [out, aside, 0.3], true));
            }
            // One sees how heavy a giant is by its steps, where there is dust.
            let dry = env.air.wetness.max(env.air.snow) < 0.2;
            let landed = (body.motion.landed)
                .filter(|_| dry && entity.tier >= 4 && base - f64::from(ground(x, y)) < 0.3);
            if let Some(side) = landed {
                let (s, c) = entity.face.sin_cos();
                let [along, aside] = [0.16 * tall, 0.13 * tall * side];
                let at = [x + along * c + aside * s, y + along * s - aside * c, z];
                blows.push(ruin::Blow {
                    of: ruin::Hit::Piece(Substance::Sandstone),
                    ..dust(at, 0.55, [0., 0., 1.], false)
                });
            }
            if !self.clock.reduced {
                env.dust
                    .raise(&mut self.gpu, room.root, &blows, env.time, ground)?;
            }
            if entity.dead && !body.fell {
                body.fell = true;
                let last = guardians::Last {
                    at: Vector3::new(entity.x.into(), base, -f64::from(entity.y)),
                    turn: rotation,
                    push: (-1.1 * way + 0.5 * Vector3::Y).as_vec3(),
                    pose,
                };
                let statue = env.guardian(entity.tier, body.lod_level.unwrap_or(0));
                let mut rubble =
                    guardians::Rubble::new(&mut self.gpu, room.root, &env.idols[0], statue, last)?;
                if self.clock.reduced {
                    let ground = room.bearing(self.clock.seconds);
                    rubble.advance(&mut self.gpu, 8., ground, |x, y| room.stage([x, y]))?;
                }
                room.fallen.push(rubble);
                if let Some(old) = room.fallen.iter_mut().rev().nth(8) {
                    old.yields();
                }
            }
        }
        // A strike that begins ends at the first solid thing in its way. It is
        // where the authority breaks it.
        let begins = !mob && !entity.held && animation.is_some_and(|pose| pose[1][2] == 0.);
        let at = (entity.rx, entity.ry);
        let room = self.rooms.get(&at).filter(|_| begins);
        let mut solid = None;
        if let (Some(room), Some((seed, ..))) = (room, self.focus.filter(|f| (f.1, f.2) == at)) {
            let strike = game_sim::mobpit::ruin::Strike {
                at: [entity.x, entity.y, entity.z],
                face: entity.face,
                pitch: hide.then_some(self.look_pitch as f32),
                cut: entity.combo,
                sword,
            };
            let context = PitRoomContext {
                seed,
                x: at.0,
                y: at.1,
            };
            if let Some(landing) = game_sim::mobpit::strike_lands(context, strike) {
                let [x, y, z] = landing.hit.point;
                let tree = room
                    .living
                    .sites
                    .tree
                    .is_some_and(|t| (x - t[0]).hypot(y - t[1]) < 0.4);
                let of = room.ruin.as_ref().and_then(|r| r.substance([x, y, z]));
                let of = of.unwrap_or(if tree {
                    Substance::Oak
                } else {
                    Substance::Granite
                });
                let wood = of.is_wood();
                let after = crate::melee::lands(entity.combo, sword);
                body.motion.met = true;
                if entity.mine {
                    self.knock = Some((after, if sword && !wood { 0.24 } else { 0.16 }));
                }
                if let Some(env) = self.environment.as_mut().filter(|_| !self.clock.reduced) {
                    let blow = ruin::Blow {
                        at: [x, y, z],
                        size: 0.12,
                        normal: landing.hit.normal,
                        of: ruin::Hit::Piece(of),
                        blade: sword,
                        after: after as f32,
                        weight: 0.,
                    };
                    let ground = |x, y| sample_height(&room.terrain, x, y);
                    let now = env.time;
                    env.dust
                        .raise(&mut self.gpu, room.root, &[blow], now, ground)?;
                }
                let world = |[x, y, z]: [f32; 3]| Vector3::new(x.into(), z.into(), -f64::from(y));
                let corner = Vector3::new(at.0.into(), 0., -f64::from(at.1)) * f64::from(ROOM_SIZE);
                solid = Some(crate::melee::Solid {
                    at: corner + world([x, y, z]),
                    normal: world(landing.hit.normal),
                    wood,
                });
            }
        }
        // Pose the ground pet first so the hand reaches the exact
        // position of its head this frame. The raptor needs the
        // opposite order because its feet sit on the shoulder.
        let contact = self.herd.sync(
            &mut self.gpu,
            &self.pet_signals,
            body,
            &entity,
            quadruped::Frame {
                models: &mut self.pet_models,
                rain: self.environment.as_ref().map_or(0., |env| env.air.rain),
                rooms: &self.rooms,
                eye: eye - position,
                visible: near && !ghost,
                dt: dt_ms * 0.001,
                reduced: self.clock.reduced,
            },
        )?;
        if let (Some(avatar), Some(pose)) = (body.avatar.as_mut().filter(|a| a.visible), animation)
        {
            let rooms = &self.rooms;
            avatar.update(
                self.gpu.scene_mut(),
                &pose,
                avatar::Tick {
                    entity: &entity,
                    contact,
                    distance: body.motion.distance,
                    camera_distance: if self.lod { eye.distance(position) } else { 0. },
                    wind: self.environment.as_ref().map_or(Vector3::ZERO, |env| {
                        let breeze = env.cycle.weather.wind();
                        let span = f64::from(ROOM_SIZE);
                        let cover = env.rain.cover_at([
                            f64::from(entity.rx) * span + f64::from(entity.x),
                            base + 1.2,
                            -f64::from(entity.ry) * span - f64::from(entity.y),
                        ]);
                        Vector3::new(breeze.x, 0., breeze.y) * (0.57 - 0.54 * f64::from(cover))
                    }),
                    dt: elapsed_ms.clamp(0., 100.) * 0.001,
                    reduced: self.clock.reduced,
                    solid,
                    viewer: None,
                },
                |dx, dy| {
                    let [x, y] = [entity.x + dx as f32, entity.y + dy as f32];
                    let [rx, ry] = [x, y].map(|v| (v / ROOM_SIZE).round() as i32);
                    let room = rooms.get(&(entity.rx + rx, entity.ry + ry))?;
                    let height = room.footing(
                        x - rx as f32 * ROOM_SIZE,
                        y - ry as f32 * ROOM_SIZE,
                        base as f32,
                    )?;
                    let offset = f64::from(height) - base;
                    // Unsupported ledges and overhead platforms are not steps.
                    (offset.abs() < 0.26).then_some(offset)
                },
            )?;
            if let Some(bank) = self
                .fights
                .bank()
                .filter(|_| entity.stumble > 0 || entity.knockdown > 0)
            {
                avatar.street_fall(self.gpu.scene_mut(), bank, &entity, self.clock.reduced)?;
            }
            if let Some(env) = &mut self.environment {
                // The paired director places both rigs after the second
                // actor arrives. Its feet will replace the capsule then.
                let paired = entity.fight.is_some() && !entity.street_free;
                let slot = if paired {
                    None
                } else {
                    let identity = crate::traffic::ground::identity(&entity.k);
                    self.street.people.iter().position(|&key| key == identity)
                };
                let landed = if posed_tracks && !paired {
                    avatar.landed()
                } else {
                    None
                };
                let tilt = entity.tilt.unwrap_or(Quaternion::IDENTITY);
                let soles = if slot.is_some() || landed.is_some() {
                    Some(
                        avatar
                            .soles(self.gpu.scene(), body.root)?
                            .map(|foot| foot.map(|p| tilt * p)),
                    )
                } else {
                    None
                };
                if let (Some(slot), Some(soles)) = (slot, soles) {
                    let world = soles.map(|foot| foot.map(|point| position + point));
                    crate::traffic::ground::soles(&mut env.contacts, slot, world);
                }
                if posed_tracks {
                    if let Some(room) = self.rooms.get(&(entity.rx, entity.ry)) {
                        let shoe = landed.and_then(|index| {
                            let [heel, toe] = soles?[index].map(|p| {
                                [
                                    entity.x + p.x as f32,
                                    entity.y - p.z as f32,
                                    entity.z + p.y as f32,
                                ]
                            });
                            crate::ground_steps::Shoe::from_pivots(heel, toe, index == 0)
                        });
                        let gait = if landed.is_some() && shoe.is_none() {
                            tracks::Gait::Distance
                        } else {
                            tracks::Gait::Posed(shoe)
                        };
                        let air = env.surface_air(position);
                        if let Some(step) = env.tracks.actor(&entity, room, &air, gait) {
                            step.apply(env, &mut self.gpu, room, &entity, position, show_dust)?;
                        }
                    }
                }
            }
            if let Some(orbit) = entity.pet_view.filter(|_| {
                entity.mine
                    && !portrait
                    && !self.first_person
                    && !self.clock.reduced
                    && entity.companion() != 0
                    && game_sim::mobpit::companion::greeting(entity.pet_status) != 0
            }) {
                let (amount, stature) = avatar.greeting();
                self.pair = (amount > 0.).then(|| {
                    portrait::Pair::new(
                        position,
                        entity.face.into(),
                        entity.companion(),
                        contact.map(|p| p[0]),
                        amount,
                        stature,
                        orbit,
                    )
                });
            }
        }
        let home = self.rooms.get(&(entity.rx, entity.ry));
        let home = home.and_then(|room| room.ruin.as_ref());
        self.flock.sync(
            &mut self.gpu,
            &self.pet_signals,
            body,
            &entity,
            (near && !ghost).then_some(raptor::Frame {
                models: &mut self.pet_models,
                eye: eye - position,
                owner: Vector3::new(
                    f64::from(entity.rx) * f64::from(ROOM_SIZE) + f64::from(entity.x),
                    position.y,
                    -f64::from(entity.ry) * f64::from(ROOM_SIZE) - f64::from(entity.y),
                ),
                dt: dt_ms * 0.001,
                reduced: self.clock.reduced,
            }),
            |to| {
                let [x, y] = [entity.x + to.x as f32, entity.y - to.z as f32];
                home.is_some_and(|ruin| ruin.shelters([x, y, (position.y + to.y) as f32]))
            },
        )?;
        if let Some(bird) = body.bird.as_ref().filter(|_| portrait) {
            self.pet_camera = Some(bird.portrait(&self.gpu, position)?);
        }
        if let Some(walker) = &body.walker {
            if portrait {
                self.pet_camera = Some(walker.portrait(position));
            }
            if let Some(env) = &mut self.environment {
                let (pet, at) = walker.contact(&entity, position);
                if let Some(room) = self.rooms.get(&(pet.rx, pet.ry)) {
                    if !pet.airborne {
                        env.water.actor(room, &pet, pet.z, at.distance(self.follow));
                    }
                    if pet.travel == game_sim::mobpit::living::FOOT {
                        // Keep the sightline while the cat is in the air,
                        // without pressing stems or leaving a trail.
                        walker.shade(
                            &mut env.companions,
                            at,
                            at.distance(eye),
                            entity.mine,
                            portrait || self.pair.is_some() && entity.mine,
                        );
                        if !pet.airborne {
                            env.grass.actor(&pet, at, room);
                            walker.footfalls(entity.mine, &pet, at, &self.rooms, env);
                            if entity.mine || at.distance(eye) < 12. {
                                for drop in walker.droplets() {
                                    env.water.shed(room, &pet, entity.mine, drop);
                                }
                            }
                        }
                    }
                }
            }
        }
        let face = entity.face as f64;
        let heading = body
            .avatar
            .as_ref()
            .filter(|a| a.visible)
            .map_or(face, avatar::Avatar::heading);
        body.firearm.place(
            self.gpu.scene_mut(),
            &mut self.rack,
            body.root,
            heading,
            self.training.as_ref().map_or(&self.rock, |t| &t.replica),
            detailed,
        )?;
        if let Some(blade) = body.blade {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(blade)
                .map_err(|err| err.to_string())?;
            node.visible = hide && sword && !entity.dead;
            if node.visible {
                if let Some(mut pose) = animation.filter(|_| detailed) {
                    let diving = entity.travel & game_sim::mobpit::living::MODE
                        == game_sim::mobpit::living::DIVE;
                    // Keep both hands on the oars, or swimming, until a swing.
                    node.visible = !(diving || vessel.is_some()) || pose[1][2] >= 0.;
                    let pivot = Vector3::new(0., EYE - 0.88 * self.diving, 0.);
                    pose[5][1] = self.diving as f32;
                    node.quaternion = Quaternion::from_rotation_y(self.look_yaw)
                        * Quaternion::from_rotation_z(self.look_pitch);
                    node.position = pivot - node.quaternion * pivot;
                    node.frustum_culled = false;
                    if let NodeKind::Mesh(m) = &mut node.kind {
                        apply_pose(m, &pose);
                    }
                } else {
                    let sweep = if entity.swing > 0 {
                        ((6.0 - entity.swing as f64) / 6.0) * 2.0 * std::f64::consts::PI / 3.0
                            - std::f64::consts::PI / 3.0
                    } else {
                        -std::f64::consts::PI / 2.5
                    };
                    let a = face + sweep;
                    node.position = Vector3::new(a.cos() * 0.8, 1.0, -a.sin() * 0.8);
                    node.quaternion = Quaternion::from_rotation_y(a);
                }
            }
        }
        if let Some(swing) = body.swing {
            let node = self
                .gpu
                .scene_mut()
                .get_mut(swing)
                .map_err(|err| err.to_string())?;
            node.visible = entity.swing > 0 && !entity.dead;
            if node.visible {
                let context = PitRoomContext {
                    seed: self.focus.map(|f| f.0).unwrap_or(0),
                    x: entity.rx,
                    y: entity.ry,
                };
                if let Some((positions, indices)) = body.strike.update(
                    &context,
                    [entity.x, entity.y, entity.z],
                    entity.face,
                    |owner, p| {
                        self.rooms
                            .get(&(owner.x, owner.y))
                            .map_or(game_sim::mobpit::drainage::BASIN.level(), |r| {
                                r.stage_at_feet(p, entity.z)
                            })
                    },
                ) {
                    if let NodeKind::Mesh(mesh) = &mut node.kind {
                        let uvs = crate::strike::uvs();
                        mesh.geometry = Arc::new(mesh_from(positions, uvs, indices)?);
                    }
                }
                if let NodeKind::Mesh(mesh) = &mut node.kind {
                    Arc::make_mut(&mut mesh.materials[0])
                        .properties_mut()
                        .vertex_uniforms[0][0] = entity.swing as f32 / 6.;
                }
                let [x, y] = body.strike.origin();
                node.position = Vector3::new((x - entity.x) as f64, -base, (entity.y - y) as f64);
            }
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
            for handle in std::iter::once(outline).chain(fill) {
                self.gpu
                    .scene_mut()
                    .get_mut(handle)
                    .map_err(|err| err.to_string())?
                    .visible = winding;
            }
            if winding {
                let cracks = self
                    .rooms
                    .get(&(entity.rx, entity.ry))
                    .map_or(0, |r| r.living.cracks);
                let changed = body
                    .slam
                    .as_ref()
                    .is_none_or(|area| !area.matches(&patch, base, cracks));
                if changed {
                    let contacts = crate::warning::survey(
                        &patch,
                        entity.z,
                        height as f32,
                        self.clock.seconds,
                        |owner, p| {
                            self.rooms
                                .get(&(owner.x, owner.y))
                                .map_or((game_sim::mobpit::drainage::BASIN.level(), false), |r| {
                                    (r.stage_at_feet(p, entity.z), r.living.broken(p))
                                })
                        },
                    );
                    let area = SlamArea {
                        contacts,
                        cracks,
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
                        if let Some(fill) = fill {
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
                        } else if let NodeKind::Mesh(mesh) = &mut self
                            .gpu
                            .scene_mut()
                            .get_mut(outline)
                            .map_err(|e| e.to_string())?
                            .kind
                        {
                            Arc::make_mut(&mut mesh.materials[0])
                                .properties_mut()
                                .vertex_uniforms[0][0] = progress as f32;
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
            node.position.y = if mob { height + 0.31 } else { 2.05 };
            if self.training.is_some() {
                let distance = (position + Vector3::Y * node.position.y).distance(eye);
                let vfov = if self.arms.frame.slot == 0 {
                    1.2
                } else {
                    f64::from(self.arms.frame.fov)
                };
                let ratio = (distance * (vfov * 0.5).tan() * 0.17).clamp(0.02, 0.72);
                node.scale = Vector3::new(ratio, 0.51 * ratio, ratio);
            } else if detailed {
                // Bound close-up bars in screen space as a mob approaches
                // the first-person camera. Keep their scale in the distance.
                let to_bar = position + Vector3::new(0., node.position.y, 0.) - eye;
                let ratio = (to_bar.length() * if self.first_person { 0.112 } else { 0.092 })
                    .clamp(0.04, 1.);
                node.scale = Vector3::new(ratio, ratio * 0.70, ratio);
            }
            // A fallen raider has no health left to show.
            node.visible = !hide
                && entity.fight.is_none()
                && (self.training.is_none()
                    || (!entity.dead
                        && target < 0.999
                        && crate::training::light::visible(
                            (entity.rx, entity.ry),
                            [eye.x as f32, -eye.z as f32, eye.y as f32],
                            [entity.x, entity.y, entity.z + 1.29],
                        )))
                && !(detailed && entity.mine)
                && !(mob && entity.dead)
                && (!detailed || !mob || target < 0.999);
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
            node.visible = entity.interest > 0.0 && !portrait;
            node.scale = Vector3::splat(entity.interest);
            node.position.y = 0.03 - base;
        }
        Ok(())
    }

    fn sync_effects(&mut self, json: &str) -> Result<(), String> {
        if self.effects.is_empty() && json == "[]" {
            return Ok(());
        }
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
        // Share the strongest nearby flash across the scene. Avoid one
        // light pass per fragment or changing the pipeline on ignition.
        let mut best = 0.;
        let mut impact = [[0.; 4]; 2];
        for row in rows {
            let Some(first) = row.points.first() else {
                continue;
            };
            let kind = row.kind();
            let key = if let Some(look) = &row.look {
                // One retained slot for the whole growth of a smoke cloud
                // (and the entire flight of a canister or a rocket).
                (row.color, look.kind as u64, 0)
            } else {
                (row.color, row.radius.to_bits(), row.born.to_bits())
            };
            let opacity = opacity_step(row.opacity);
            let origin = self.world(first[0], first[2], first[1]);
            let mut effect = match self.effects.remove(&row.id) {
                Some(effect) if effect.slot.kind == kind => effect,
                previous => {
                    if let Some(effect) = previous {
                        self.release_effect(effect.slot)?;
                    }
                    Effect {
                        lamp: None,
                        slot: self.take_effect(kind)?,
                        key: None,
                        opacity,
                    }
                }
            };
            // A rocket turns as it falls, and its trail grows. A new material
            // would take until the next frame to be drawn, so they keep theirs.
            let moves = row.look.as_ref().is_some_and(|l| {
                matches!(l.kind, particles::Kind::Rocket | particles::Kind::Trail)
            });
            let known = effect.key == Some(key);
            if moves || !known {
                self.configure_effect(&mut effect.slot, &row, opacity, known)?;
            }
            if !known {
                // Only the birth of an impact can disturb the water. Rebases
                // and changes in an existing disc's opacity are presentation.
                if kind == EffectKind::Spark
                    && effect.key.is_none()
                    && row
                        .look
                        .as_ref()
                        .is_none_or(|l| l.kind == particles::Kind::Fragments)
                {
                    let rx = (first[0] / f64::from(ROOM_SIZE)).round() as i32;
                    let ry = (first[1] / f64::from(ROOM_SIZE)).round() as i32;
                    if let (Some(env), Some(room)) =
                        (&mut self.environment, self.rooms.get(&(rx, ry)))
                    {
                        let x = (first[0] - f64::from(rx) * f64::from(ROOM_SIZE)) as f32;
                        let y = (first[1] - f64::from(ry) * f64::from(ROOM_SIZE)) as f32;
                        let level = room.stage_at_feet([x, y], first[2] as f32);
                        if let Some(bed) = room
                            .living
                            .support(&room.terrain, x, y)
                            .filter(|h| *h < level && first[2] <= f64::from(level) + 0.14)
                        {
                            env.water.impact(&room.context, x, y, bed, level, 1.65);
                        }
                    }
                }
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
            if let Some(look) = &row.look {
                if let Some(light) = look.light(origin, row.radius) {
                    let score = f64::from(light[0][3]) * row.radius.powi(2)
                        / (4. + (origin - self.follow).length_squared());
                    if score > best {
                        best = score;
                        impact = light;
                    }
                }
                for &mesh in &effect.slot.meshes {
                    let node = self
                        .gpu
                        .scene_mut()
                        .get_mut(mesh)
                        .map_err(|err| err.to_string())?;
                    if node.visible {
                        look.update(node, row.radius);
                    }
                }
            }
            self.gpu
                .scene_mut()
                .get_mut(effect.slot.root)
                .map_err(|err| err.to_string())?
                .position = origin;
            effect.lamp = local_lights::burst(&row, origin);
            self.effects.insert(row.id, effect);
        }
        if let Some(env) = self.environment.as_mut() {
            env.impact = impact;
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
        known: bool,
    ) -> Result<(), String> {
        let material = if let Some(look) = &row.look {
            self.particles.material(row, look)
        } else if slot.kind == EffectKind::Marker {
            self.lit_overlay(row.color, 1.0)
        } else {
            self.overlay_material(row.color, opacity)
        };
        let geometry = match slot.kind {
            EffectKind::Beam if row.look.is_some() => Arc::clone(&self.particles.ribbon),
            EffectKind::Beam => Arc::clone(&self.beam_geom),
            EffectKind::Spark
                if row
                    .look
                    .as_ref()
                    .is_some_and(|l| l.kind == particles::Kind::Fragments) =>
            {
                Arc::clone(&self.particles.fragments)
            }
            EffectKind::Spark
                if row
                    .look
                    .as_ref()
                    .is_some_and(|l| l.kind == particles::Kind::Rocket) =>
            {
                Arc::clone(&self.particles.rocket)
            }
            EffectKind::Spark => Arc::clone(&self.spark_geom),
            EffectKind::Marker
                if row.look.as_ref().is_some_and(|l| {
                    matches!(l.kind, particles::Kind::Cloud | particles::Kind::Blast)
                }) =>
            {
                Arc::clone(&self.particles.volume)
            }
            EffectKind::Marker
                if row
                    .look
                    .as_ref()
                    .is_some_and(|l| l.kind == particles::Kind::Canister) =>
            {
                Arc::clone(&self.particles.canister)
            }
            EffectKind::Marker => Arc::clone(&self.sphere_geom),
        };
        let (mut poses, mut reach) = (Vec::new(), Vec::new());
        if slot.kind == EffectKind::Beam {
            let first = row.points[0];
            let local = |point: [f64; 3]| {
                Vector3::new(
                    point[0] - first[0],
                    point[2] - first[2],
                    first[1] - point[1],
                )
            };
            let legs = row.points.windows(2).map(|p| (local(p[0]), local(p[1])));
            let whole: f64 = legs.clone().map(|(a, b)| a.distance(b)).sum();
            let mut gone = 0.;
            for (a, b) in legs {
                let length = a.distance(b);
                if length < 0.0001 {
                    continue;
                }
                // The shader of a look makes its own width.
                let width = if row.look.is_some() { 1. } else { row.radius };
                poses.push((
                    (a + b) / 2.0,
                    Vector3::new(width, length, width),
                    Quaternion::from_rotation_arc(Vector3::Y, (b - a) / length),
                ));
                reach.push([gone / whole, length / whole]);
                gone += length;
            }
        } else {
            let (position, rotation) = if let Some(n) = row.normal {
                let normal = Vector3::new(n[0], n[2], -n[1]).normalize_or_zero();
                if normal.length_squared() > 0.0 {
                    (
                        normal * (if row.look.is_some() { 0.006 } else { 0.02 }),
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
            let dressed = known && node.visible;
            node.visible = i < poses.len();
            if let Some(&(position, scale, rotation)) = poses.get(i) {
                node.position = position;
                node.scale = scale;
                node.quaternion = rotation;
                if let NodeKind::Mesh(mesh) = &mut node.kind {
                    if !dressed {
                        // A recycled spark slot may hold a disc or a dart bundle.
                        mesh.geometry = Arc::clone(&geometry);
                        mesh.materials[0] = Arc::clone(&material);
                    }
                    if let (Some(_), Some(leg)) = (&row.look, reach.get(i)) {
                        particles::lay(&mut mesh.materials[0], *leg);
                    }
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
        self.clock.advance(dt_ms);
        let diving = if self.clock.travel == game_sim::mobpit::living::DIVE {
            1.
        } else {
            0.
        };
        self.diving += (diving - self.diving) * (1. - (-dt_ms / 165.).exp());
        self.advance_orbit(dt_ms);
        self.resize()?;
        if self.airfield.is_some() {
            return self.draw_airfield(dt_ms);
        }
        let target = self.place_camera(dt_ms)?;
        let forecast = Forecast::new(
            [self.follow.x, -self.follow.z],
            self.player_velocity.map(f64::from),
            0.75,
            f64::from(HALF),
        );
        if let Some((_, x, y)) = self.focus {
            self.pending_rooms.sort_unstable_by(|&a, &b| {
                let demand = |at| Demand::new(forecast, (x, y), at);
                demand(b).priority(&demand(a))
            });
        }
        // Sample the player first. Limit the new outer row to one terrain
        // mesh and its GPU uploads per frame, even at a diagonal crossing.
        if let (Some((seed, x, y)), Some((rx, ry))) = (self.focus, self.pending_rooms.pop()) {
            let chunk = self.build_room(seed, rx, ry)?;
            Self::place_room(&mut self.gpu, chunk.root, (x, y), (rx, ry))?;
            self.rooms.insert((rx, ry), chunk);
            self.graphics.room_changed(rx, ry);
        }
        let stones = self.stones();
        let camera = clip::View::new(&self.gpu)?;
        let eye = camera.eye;
        self.frame_lens(dt_ms, &camera, target);
        for room in self.rooms.values_mut() {
            let root = self
                .gpu
                .scene()
                .get(room.root)
                .map_err(|e| e.to_string())?
                .position;
            for surface in room
                .static_surfaces
                .iter()
                .chain(room.structure.iter().flat_map(|m| m.surfaces()))
                .chain(room.tree_cover.iter().map(|trees| &trees.surface))
                .chain(room.ruin.iter().flat_map(ruin::Ruin::surfaces))
            {
                surface.trim(&mut self.gpu, &camera.frustum, root)?;
            }
            if let Some(wall) = &mut room.ruin {
                let mut eye = eye - root;
                eye.z = -eye.z;
                let env = self.environment.as_ref();
                let plants = env.map(|env| (&env.cover, env.cycle.plant_season()));
                let ground = |x, y| sample_height(&room.terrain, x, y);
                // Nobody arrives before the building in their room is there as a
                // whole. On foot that was done rooms ahead.
                let here =
                    Some((room.context.x, room.context.y)) == self.focus.map(|(_, x, y)| (x, y));
                loop {
                    wall.mend(
                        &mut self.gpu,
                        room.root,
                        (&stones, &mut self.room_meshes),
                        plants,
                        eye,
                        ground,
                    )?;
                    if !here || wall.built() {
                        break;
                    }
                }
                if let Some(env) = env {
                    let flames = &env.fire.material;
                    wall.kindle(&mut self.gpu, room.root, &room.context, flames)?;
                }
            }
            if let Some(env) = &mut self.environment {
                let mut fallen = std::mem::take(&mut room.fallen);
                for rubble in &mut fallen {
                    let dt = (dt_ms * 0.001).clamp(0., 0.1) as f32;
                    let (ground, water) =
                        (room.bearing(self.clock.seconds), |x, y| room.stage([x, y]));
                    let (dust, splashes) = rubble.advance(&mut self.gpu, dt, ground, water)?;
                    for guardians::Splash { at, strength } in splashes {
                        let [x, y, level] = at;
                        let bed = ground(x, y);
                        (env.water).impact(&room.context, x, y, bed, level, strength);
                    }
                    env.dust
                        .raise(&mut self.gpu, room.root, &dust, env.time, ground)?;
                }
                fallen.retain(|rubble| !rubble.gone());
                room.fallen = fallen;
            }
        }
        self.update_lods((dt_ms * 0.001).clamp(0., 0.1) as f32, &camera, forecast)?;
        if let Some(grid) = &mut self.grid {
            grid.advance(&self.gpu, dt_ms, self.sky, &self.rooms)?;
        }
        // Occluders compare their depth with the subject. Pet orbits
        // scale with the animal, so the player orbit can be metres
        // behind the subject, especially for a close portrait of a cat.
        let (subject_distance, portrait_span) = if self.first_person {
            (0., 0.)
        } else if self.pair.is_some() {
            let distance = eye.distance(target);
            (distance, distance)
        } else if let Some(pet) = self.pet_camera {
            let distance = eye.distance(target);
            (distance, distance.min(pet.full))
        } else {
            (self.distance * self.boom_scale, 0.)
        };
        if let Some(env) = &mut self.environment {
            let world_origin = self.focus.map_or(Vector3::ZERO, |(_, x, y)| {
                Vector3::new(
                    f64::from(x) * f64::from(ROOM_SIZE),
                    0.,
                    -f64::from(y) * f64::from(ROOM_SIZE),
                )
            });
            env.dust.settle(&mut self.gpu, env.time);
            if let Some(origin) = self.focus {
                let current = self.rooms.get(&(origin.1, origin.2));
                let column = self.clock.submerged(&self.rooms, origin, eye);
                env.set_underwater(column);
                env.below = game_sim::mobpit::portal::temple((origin.1, origin.2));
                env.set_storm(
                    current
                        .filter(|_| !env.below)
                        .and_then(|r| self.clock.storm(r, self.follow, &self.rooms)),
                    current.map(|r| r.context),
                );
                env.cold = if self.clock.mode == 1 {
                    current.map_or(0., |r| {
                        game_sim::mobpit::living::cold(
                            origin.0,
                            game_sim::mobpit::living::world(
                                &r.context,
                                [self.follow.x as f32, -self.follow.z as f32],
                            ),
                            self.clock.seconds,
                        )
                    })
                } else {
                    0.
                };
            }
            let year = self
                .focus
                .filter(|_| self.clock.seasonal)
                .map(|(seed, _, _)| game_sim::mobpit::living::year(seed, self.clock.seconds));
            env.update_sky(dt_ms, world_origin + self.follow, year);
            if let Some(origin) = self.focus {
                let current = self.rooms.get(&(origin.1, origin.2));
                if let Some(room) = current {
                    let at = game_sim::mobpit::living::world(
                        &room.context,
                        [self.follow.x as f32, -self.follow.z as f32],
                    );
                    env.wonder = [
                        game_sim::mobpit::wonders::aurora(origin.0, at),
                        game_sim::mobpit::wonders::plankton(origin.0, at),
                        self.follow.x as f32,
                        self.follow.z as f32,
                    ];
                    env.caves = caves_around(&room.context);
                    env.wood.follow(&mut self.gpu, &room.context)?;
                    env.vista.follow(
                        &mut self.gpu,
                        &room.context,
                        &camera,
                        self.lod.then_some(self.geometry_tier),
                    )?;
                    let season = env.cycle.weather.clock.season;
                    env.grove.follow(&mut self.gpu, &room.context, season)?;
                    env.landmarks.follow(&mut self.gpu, &room.context)?;
                    env.looks.advance(
                        &mut self.gpu,
                        &room.context,
                        self.follow,
                        (dt_ms * 0.001).clamp(0., 0.1) as f32,
                        self.clock.reduced,
                    )?;
                }
                env.local.town = self
                    .rooms
                    .values()
                    .any(|r| r.structure.as_ref().is_some_and(|m| !m.lamps.is_empty()));
                let mut lighting: environment::House = [[0.; 4]; _];
                env.shelter = None;
                let shop = self.rooms.get_mut(&(origin.1, origin.2)).and_then(|room| {
                    let walls = room.lighting_shelter(self.follow)?;
                    Some((
                        walls,
                        room.structure.as_mut()?.light(walls, &room.buildings),
                    ))
                });
                // Where the light of the sun comes from, as `Cycle::apply` has it, in a room.
                let sun = env.cycle.sun.sun;
                let sun = [sun.x, -sun.z, sun.y].map(|v| v as f32);
                if let Some((walls, light)) = shop {
                    lighting[..2].copy_from_slice(&walls);
                    lighting[3] = walls[0];
                    lighting[crate::grounding::HOUSE_HEADER..].copy_from_slice(light);
                } else if let Some((ruin, hall, walls, room)) = self
                    .rooms
                    .iter_mut()
                    .filter_map(|(&(x, y), room)| {
                        let away = [x - origin.1, origin.2 - y].map(|v| v as f32 * ROOM_SIZE);
                        let ruin = room.ruin.as_mut()?;
                        let (hall, walls) = ruin.hall(away)?;
                        Some((ruin, hall, walls, ((x, y), away)))
                    })
                    .min_by_key(|(_, _, [[x0, z0, x1, z1], ..], _)| {
                        let x = 0.5 * f64::from(x0 + x1) - self.follow.x;
                        let z = 0.5 * f64::from(z0 + z1) - self.follow.z;
                        x.hypot(z) as u32
                    })
                {
                    env.shelter = Some(room);
                    let lit = env.fire.source.state.lit;
                    let light = walls.into_iter().chain(ruin.daylight(hall, sun, lit));
                    lighting.iter_mut().zip(light).for_each(|(to, v)| *to = v);
                }
                env.set_house(&self.gpu, &lighting)?;
                if self
                    .rooms
                    .values()
                    .any(|r| game_sim::mobpit::wonders::living_stone(&r.context))
                {
                    env.finishes
                        .growth
                        .advance(&self.gpu, self.clock.seconds as f32)?;
                }
            }
            let boss_distance = self
                .focus
                .and_then(|(_, x, y)| self.rooms.get(&(x, y)))
                .map_or(6, |room| room.layout.boss_distance);
            env.advance(
                &mut self.gpu,
                dt_ms,
                &mut self.sky,
                boss_distance,
                subject_distance as f32,
                portrait_span as f32,
                world_origin,
                self.follow,
            )?;
            env.wildfire.advance(
                &mut self.gpu,
                &mut self.rooms,
                self.follow,
                world_origin,
                &self.clock,
                (dt_ms * 0.001).clamp(0., 0.1) as f32,
            )?;
            for room in self.rooms.values() {
                let Some(wall) = &room.ruin else { continue };
                let root = self.gpu.scene().get(room.root);
                let root = root.map_err(|e| e.to_string())?.position;
                let [x, z] = [root.x as f32, root.z as f32];
                for [lo, hi] in &wall.rubble {
                    env.grass
                        .lies([[x + lo[0], z - hi[1]], [x + hi[0], z - lo[1]]]);
                }
            }
            env.grass.advance(
                &mut self.gpu,
                &camera,
                &mut self.rooms,
                self.follow,
                (dt_ms * 0.001).clamp(0., 0.1) as f32,
                self.clock.reduced,
            )?;
            let exposure = env.exposure();
            env.fire.advance(
                &mut self.gpu,
                &self.rooms,
                self.follow,
                &env.cycle,
                exposure,
                &env.wildfire,
            )?;
            // A damage packet can follow actor sync, and a second block
            // may still be waiting for its mesh. Resolve both lighting
            // paths against the geometry selected by update_lods.
            let beams = if env.local.evening > 0. {
                self.street.beams(&self.rooms, self.focus)
            } else {
                &[]
            };
            let lamps = local_lights::lamps(&self.rooms, self.focus, beams);
            // Bolts remain visible for aiming with reduced motion. Avoid
            // flashing the whole street when they appear.
            let combat = self.effects.values().filter_map(|effect| effect.lamp);
            let dynamic = env
                .fire
                .spill()
                .chain(combat.filter(|_| !self.clock.reduced));
            let visible = env.local.update(&self.gpu, &camera, lamps, dynamic)?;
            env.lantern.show(&mut self.gpu, visible)?;
            env.rain
                .sync_roofs(&self.rooms, |(x, y)| self.graphics.room_changed(x, y));
            self.graphics.update(
                &mut self.gpu,
                graphics::ProbeScene {
                    env,
                    rooms: &self.rooms,
                    focus: self.focus,
                    eye: camera.eye,
                    subject: self.follow,
                    origin: world_origin,
                    beams,
                    paused: dt_ms <= 0.,
                    dt: (dt_ms * 0.001) as f32,
                    reduced: self.clock.reduced,
                },
            );
            env.magma.advance(
                &mut self.gpu,
                env.time,
                dt_ms as f32 * 0.001,
                exposure,
                &mut self.rooms,
            )?;
            if let Some(origin) = self.focus {
                // The camera column was resolved against the current uploaded
                // wave frame by Environment::advance. The underside and
                // skiff probes use that same frame before rendering.
                env.water.sync_surface(
                    &mut self.gpu,
                    &self.rooms,
                    origin,
                    env.camera_water_depth(eye) > 0.,
                )?;
                let visual = env.water.visual_surface();
                env.surf.advance(
                    &mut self.gpu,
                    &self.rooms,
                    origin,
                    &camera,
                    self.follow,
                    self.clock.seconds,
                    &visual,
                    (dt_ms * 0.001) as f32,
                    self.clock.reduced,
                    &self.vessels,
                )?;
                for impact in env.surf.impacts() {
                    if let Some(room) = self.rooms.get(&impact.room) {
                        env.water.impact(
                            &room.context,
                            impact.x,
                            impact.y,
                            impact.bed,
                            room.stage([impact.x, impact.y]),
                            impact.strength,
                        );
                    }
                }
            }
            env.water
                .sync_contacts(&mut self.gpu, &env.surf.hulls, &camera.frustum)?;
            if env.below {
                env.rain.hide(&mut self.gpu)?;
            } else {
                env.rain.advance(
                    &mut self.gpu,
                    &env.cycle,
                    &self.rooms,
                    eye,
                    self.follow,
                    (dt_ms * 0.001).clamp(0., 0.1) as f32,
                )?;
            }
        }
        for body in self.bodies.values() {
            if let Some((bar, _)) = body.bar {
                self.gpu
                    .scene_mut()
                    .look_at(bar, eye)
                    .map_err(|err| err.to_string())?;
            }
        }
        let sky = self.sky;
        let fog_color = if self.gpu.cinematic() {
            Color(sky.color.0.map(display_radiance))
        } else {
            sky.color
        };
        self.gpu.scene_mut().background = fog_color;
        let offset = if self.first_person { 0. } else { self.distance };
        let near = sky.clear_m + offset;
        let far = near + sky.fade_m;
        self.gpu.scene_mut().fog = Some(Fog::Linear {
            color: fog_color,
            near,
            far,
        });
        if let Some(env) = &mut self.environment {
            env.cycle.apply(&mut self.gpu, sky.light)?;
            if env.below {
                temple::Temple::light(&mut self.gpu)?;
                env.haze = temple::REACH;
            } else {
                let block = self
                    .focus
                    .and_then(|(seed, x, y)| city::block(seed, (x, y)));
                let reach = room_window::visibility(block, self.follow.x, -self.follow.z);
                env.haze = [near, far, far.min(offset + reach)];
            }
            if let Some(shade) = &env.shade {
                shade.follow(&mut self.gpu, &camera)?;
            }
            // Use this frame's final light direction, including the temple
            // and the night key. Leave moving debris to three-rs.
            let sun = camera.sun(&self.gpu)?;
            // Keep the residents' rigs and gait current, even behind the
            // camera. Skip the whole mesh hierarchy only when neither the
            // resident nor its shadow can contribute to this picture.
            let mut bounds = room_window::SkinBudget::default();
            for body in self.bodies.values_mut() {
                if !body
                    .appearance
                    .is_some_and(|a| a.kind == ActorKind::Resident)
                {
                    if let Some(avatar) = body.avatar.as_mut().filter(|a| a.visible) {
                        avatar.cull_parts(self.gpu.scene_mut(), &mut bounds)?;
                    }
                    continue;
                }
                let root = self
                    .gpu
                    .scene_mut()
                    .get_mut(body.root)
                    .map_err(|e| e.to_string())?;
                // Positions are at the feet. Allow room for a tumble, a
                // passenger leaning out and clothing around the full rig.
                let reach = Vector3::splat(3.);
                let (min, max) = (root.position - reach, root.position + reach);
                root.visible =
                    camera.frustum.intersects_box(Box3 { min, max }) || sun.reaches_view(min, max);
                if let Some(avatar) = body.avatar.as_mut().filter(|a| a.visible && root.visible) {
                    avatar.cull_parts(self.gpu.scene_mut(), &mut bounds)?;
                }
            }
            for room in self.rooms.values() {
                let holes = camera.holes(offset * self.boom_scale, room.present < 1.);
                let root = self
                    .gpu
                    .scene()
                    .get(room.root)
                    .map_err(|e| e.to_string())?
                    .position;
                for surface in room
                    .structure
                    .iter()
                    .flat_map(|m| m.surfaces())
                    .chain(room.ruin.iter().flat_map(ruin::Ruin::surfaces))
                {
                    surface.shadow(&mut self.gpu, &sun, root)?;
                }
                if let Some(trees) = &room.tree_cover {
                    trees.surface.canopy_shadow(&mut self.gpu, &sun, root)?;
                }
                for surface in room.ruin.iter().flat_map(ruin::Ruin::surfaces) {
                    surface.arrange(&mut self.gpu, &holes, root, [&env.solid, &env.stones[0]])?;
                }
                if let Some(front) = room.structure.as_ref().and_then(|m| m.works.as_ref()) {
                    front.arrange_front(
                        &mut self.gpu,
                        &camera.holes(subject_distance, room.present < 1.),
                        root,
                        [&env.solid_front, &env.fronts[ruin::SOLID]],
                    )?;
                }
                room.screen_ground(&mut self.gpu, env, root, eye)?;
                for surface in room
                    .cover
                    .iter()
                    .chain(&room.foreground.crowns)
                    .chain(room.beds.surfaces())
                    .chain(room.reef.iter().filter_map(reef::RoomReef::surface))
                    .chain(room.ruin.iter().flat_map(ruin::Ruin::plants))
                {
                    surface.trim_plants(&mut self.gpu, &camera, root, env.haze[2])?;
                }
            }
        } else {
            let hemi = self.gpu.hemi_node();
            let sun = self.gpu.sun_node();
            if let NodeKind::Light(Light::Hemisphere {
                sky: color,
                intensity,
                ..
            }) = &mut self
                .gpu
                .scene_mut()
                .get_mut(hemi)
                .map_err(|e| e.to_string())?
                .kind
            {
                *color = sky.tint;
                *intensity = std::f64::consts::PI * 0.65 * sky.light;
            }
            if let NodeKind::Light(Light::Directional {
                color, intensity, ..
            }) = &mut self
                .gpu
                .scene_mut()
                .get_mut(sun)
                .map_err(|e| e.to_string())?
                .kind
            {
                *color = sky.tint;
                *intensity = std::f64::consts::PI * 0.6 * sky.light;
            }
        }
        let warmup = if let Some(env) = &mut self.environment {
            // A car parked outside the district may be the next visit's
            // starting point. Prepare the route there as well as in town.
            if env.road_due
                && (self.street.current.id() != 0
                    || self
                        .rooms
                        .values()
                        .any(|r| !r.layout.city.is_empty() || !r.parking.0.is_empty()))
            {
                env.prepare_road(&mut self.gpu, &self.avatar_program)?;
            }
            env.probes.advance(&mut self.gpu)?;
            None
        } else {
            self.training.as_mut().and_then(|site| site.warmup.take())
        };
        if let Some(env) = &self.environment {
            use denoise::ReflectionRoute;
            let route = self.gpu.shot().map_or(ReflectionRoute::Disabled, |shot| {
                if shot.has(distributed_game_three::film::Pass::Reflection) {
                    ReflectionRoute::Transport
                } else if shot.film.tier.is_none()
                    && shot.film.inspect == distributed_game_three::film::Inspection::Final
                {
                    ReflectionRoute::Standalone
                } else {
                    ReflectionRoute::Disabled
                }
            });
            self.rays
                .update(env.cycle.sun.sun, env.house(), self.first_person, route);
        }
        if let Some(closeups) = &self.closeups {
            closeups.draw(&mut self.gpu, &self.bodies, &camera)?;
        }
        let output = if self.environment.is_some() {
            CanvasOutput::Retained
        } else {
            CanvasOutput::Direct
        };
        let result = if self.first_person
            && self.arms.frame.kit().is_some()
            && self.street.current.id() == 0
        {
            let practice = self
                .focus
                .map(|(_, x, y)| (x, y))
                .filter(|&xy| yard::practice(xy));
            self.arms.present(
                &mut self.gpu,
                self.camera,
                sky.light,
                self.roofed,
                practice,
                output,
            )
        } else {
            self.gpu
                .present_resized(output)
                .map_err(|err| err.to_string())
        };
        self.gpu.scene_mut().shadow_auto_update = true;
        let probes = [warmup, self.pet_warmup.take(), self.avatar_warmup.take()];
        for group in probes.into_iter().flatten() {
            self.gpu.dispose(group).map_err(|err| err.to_string())?;
        }
        if let Some(env) = &mut self.environment {
            env.probes.retire(&mut self.gpu)?;
        }
        result?;
        self.record_presentation(camera.projection);
        Ok(())
    }

    fn record_presentation(&mut self, projection: Matrix4) {
        self.presented = Some(PresentedView {
            projection,
            offset: self.world(0., 0., 0.),
        });
        self.frames = self.gpu.frames();
    }

    fn update_lods(
        &mut self,
        dt: f32,
        camera: &clip::View,
        forecast: Forecast,
    ) -> Result<(), String> {
        let eye = camera.eye;
        self.lod_counts = [0; 3];
        let swimmer = if matches!(
            self.clock.travel,
            game_sim::mobpit::living::SWIM | game_sim::mobpit::living::DIVE
        ) {
            self.bodies
                .get("controlled")
                .and_then(|b| self.gpu.scene().get(b.root).ok().map(|n| n.position))
        } else {
            None
        };
        let mut budget = StreamBudget {
            cold: self.environment.is_some()
                && self.rooms.values().all(|room| room.landscape.is_none()),
            busy: false,
        };
        if let Some(env) = &mut self.environment {
            env.present = Default::default();
            let focus = self.focus.map_or((0, 0), |(_, x, y)| (x, y));
            self.room_demand.clear();
            self.room_demand.extend(
                self.rooms
                    .keys()
                    .map(|&room| Demand::new(forecast, focus, room)),
            );
            self.room_demand.sort_unstable_by(Demand::priority);
            for &demand in &self.room_demand {
                let Some(room) = self.rooms.get_mut(&demand.room) else {
                    continue;
                };
                let root = self
                    .gpu
                    .scene()
                    .get(room.root)
                    .map_err(|err| err.to_string())?
                    .position;
                room.living.tick(&room.context, &self.clock);
                room.update_landscape(&mut self.gpu, env, demand, dt, &mut budget)?;
                let away = self.focus.map_or([-1; 2], |(_, x, y)| {
                    [room.context.x - x + 2, room.context.y - y + 2]
                });
                if away.iter().all(|v| (0..5).contains(v)) {
                    env.present.as_flattened_mut()[(away[0] + 5 * away[1]) as usize] = room.present;
                }
                if room.surface.is_some() {
                    env.water.shore.observe(
                        &room.context,
                        room.living.field,
                        room.living.cracks,
                        self.clock.seconds,
                        &room.dry,
                    );
                }
                if let Some(reef) = &mut room.reef {
                    let local = eye - root;
                    let distance = (local.x.abs() - f64::from(HALF))
                        .max(0.)
                        .hypot((local.z.abs() - f64::from(HALF)).max(0.))
                        as f32;
                    reef.advance(
                        &mut self.gpu,
                        self.clock.seconds,
                        room.living.field,
                        distance,
                        (
                            &room.layout,
                            room.original.as_ref().unwrap_or(&room.terrain),
                        ),
                        reef::Presence {
                            room_origin: root,
                            swimmer,
                            vessels: &self.vessels,
                        },
                        &mut budget,
                    )?;
                }
                if let Some(foundry) = &mut room.foundry {
                    foundry.update(&mut self.gpu, room.living.forge, dt)?;
                }
                if let Some(waterfall) = &mut room.waterfall {
                    let life = &room.living;
                    waterfall.advance(
                        &mut self.gpu,
                        &room.terrain,
                        &room.dry,
                        self.clock.seconds,
                        life.field,
                        life.cracks,
                    )?;
                }
                if let Some(trees) = &mut room.tree_cover {
                    let mut wind = [0_f32; 2];
                    let breeze = env.cycle.weather.wind();
                    let ctx = room.context;
                    let still = self.clock.reduced;
                    let snow = |at| if still { 0. } else { env.snow_at(&ctx, at) };
                    trees.shed(dt, &ctx, breeze.length() as f32, snow);
                    if !self.clock.reduced {
                        let scale = 0.038 / (1. + 0.05 * breeze.length());
                        wind = [(scale * breeze.x) as f32, (scale * breeze.y) as f32];
                    }
                    trees.bend(&mut self.gpu, wind, env.time * 1.76)?;
                }
                let season = env.cycle.plant_season();
                room.update_cover(
                    &mut self.gpu,
                    &env.cover,
                    &mut self.room_meshes,
                    eye - root,
                    season,
                    &mut budget,
                )?;
            }
            // Give resident rooms priority over distant foundation surveys.
            // Only the active room can request an authored preview.
            if !budget.busy && !budget.cold {
                if let Some((_, x, y)) = self.focus {
                    budget.busy =
                        life::advance_home_search(&mut self.rooms, (x, y), env.style.is_some());
                }
            }
            // Close inspection uses spare streaming frames after whole
            // rooms, reefs and authoritative cover have been admitted.
            env.cover.substitutions.fill([0; 4]);
            let heading = self
                .first_person
                .then(|| [self.look_yaw.cos() as f32, self.look_yaw.sin() as f32]);
            for room in self.rooms.values_mut() {
                if room.foreground.is_empty() {
                    continue;
                }
                let root = self
                    .gpu
                    .scene()
                    .get(room.root)
                    .map_err(|e| e.to_string())?
                    .position;
                let local = |p: Vector3| {
                    let v = (p - root).as_vec3();
                    [v.x, v.y, -v.z]
                };
                let view = close_plants::View {
                    heading,
                    eye: local(eye),
                    player: local(self.follow),
                };
                if let Some(sites) = room.foreground.update(
                    &mut self.gpu,
                    room.root,
                    &mut env.cover,
                    view,
                    &mut budget,
                )? {
                    room.set_drip_sites(sites);
                }
            }
            seabed::advance(
                &mut self.gpu,
                &mut self.rooms,
                &env.cover,
                (eye, self.follow),
                &mut budget,
            )?;
            cascade::advect_fragments(
                &mut self.gpu,
                &mut self.rooms,
                self.clock.seconds,
                self.clock.reduced,
            )?;
        } else if let Some(props) = &mut self.grid_props {
            props.update(
                &mut self.gpu,
                camera,
                &mut self.rooms,
                self.lod.then_some(self.geometry_tier),
                &mut self.lod_counts,
            )?;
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

    fn on_foot_framing(&self) -> bool {
        self.framing.preset != Preset::Custom
            && self.environment.is_some()
            && !self.first_person
            && self.street.current.id() == 0
            && matches!(
                self.clock.travel,
                game_sim::mobpit::living::FOOT | game_sim::mobpit::living::ICE
            )
            && self.diving < 0.1
            && !self.flight_camera.active()
            && self.pair.is_none()
            && self.pet_camera.is_none()
    }

    /// Collision against the surviving masonry of the current and streamed
    /// neighboring rooms. World coordinates are rebased with the follow rig.
    fn shoulder_walls(&self, from: Vector3, delta: Vector3) -> f64 {
        let Some((_, rx, ry)) = self.focus else {
            return 1.;
        };
        let size = f64::from(ROOM_SIZE);
        let mut limit: f64 = 1.;
        for (&(x, y), room) in &self.rooms {
            let center = Vector3::new(f64::from(x - rx) * size, 0., f64::from(ry - y) * size);
            let local = from - center;
            if local.x.abs() > size * 0.5 + delta.x.abs() + 1.
                || local.z.abs() > size * 0.5 + delta.z.abs() + 1.
            {
                continue;
            }
            for wall in &room.layout.city {
                if !room.city.damage.stands(wall.member) {
                    continue;
                }
                let min = Vector3::new(wall.x0.into(), wall.base.into(), -f64::from(wall.y1));
                let max = Vector3::new(wall.x1.into(), wall.top.into(), -f64::from(wall.y0));
                limit = limit.min(crate::cinematic_camera::box_clearance(
                    local, delta, min, max,
                ));
            }
        }
        limit
    }

    fn shoulder_limit(&self, target: Vector3, shift: Vector3, offset: Vector3) -> f64 {
        let centered = self.shoulder_walls(target, offset);
        let direct = self.shoulder_walls(target, shift);
        // A shifted boom can intersect a jamb even when the shoulder itself
        // clears it. Try progressively smaller shifts before moving the eye in.
        [1., 0.75, 0.5, 0.25, 0.]
            .into_iter()
            .map(|fraction| fraction * direct)
            .find(|&scale| {
                let shifted = target + shift * scale;
                self.shoulder_walls(shifted, offset) + 0.01 >= centered
                    && !matches!(self.ground(shifted.x, shifted.z), Some((ground, Some(roof)))
                        if shifted.y < ground + 0.3 || shifted.y > roof - 0.3)
            })
            .unwrap_or(0.)
    }

    fn place_camera(&mut self, dt_ms: f64) -> Result<Vector3, String> {
        let frame = self.arms.frame;
        let armed = self.first_person && self.street.current.id() == 0 && frame.kit().is_some();
        let (width, height) = self.gpu.size();
        let aspect = f64::from(width) / f64::from(height).max(1.);
        let walking = self.on_foot_framing();
        if let NodeKind::Camera(Camera::Perspective(camera)) = &mut self
            .gpu
            .scene_mut()
            .get_mut(self.camera)
            .map_err(|err| err.to_string())?
            .kind
        {
            camera.aspect = aspect;
            camera.fov = if armed {
                f64::from(frame.fov.clamp(0.04, 2.5))
            } else if self.first_person {
                1.2_f64
            } else if self.environment.is_some() {
                0.93 + if self.clock.reduced || walking {
                    0.
                } else {
                    self.street.widen
                }
            } else {
                0.8_f64
            }
            .to_degrees();
        }
        // Keep the tunnel fitter's waist-height reference on excavated ground.
        let gallery = self
            .focus
            .and_then(|(_, x, y)| self.rooms.get(&(x, y)))
            .is_some_and(|room| room.cuts.has_gallery());
        // Under a roof the camera sinks and looks along the hall, not down on it.
        let under = matches!(self.ground(self.follow.x, self.follow.z), Some((_, Some(roof))) if roof > self.follow.y);
        let step = 1. - (-dt_ms / 700.).exp();
        self.roofed += (f64::from(under) - self.roofed) * step;
        let framed = walking && !gallery;
        let ground_aim = self.framing.ground_aim(
            framed && self.speaker.is_none(),
            self.fights.ground_aim(),
            self.orbit_pitch + self.orbit_pending.y,
            dt_ms,
            self.clock.reduced,
        );
        let walk_weight = if framed { 1. - self.roofed } else { 0. };
        let target = if let Some(pet) = self.pet_camera {
            pet.target(self.distance / self.full_orbit())
        } else if self.first_person {
            self.follow
        } else {
            let height = if self.environment.is_some() {
                self.follow.y - 0.45 - self.diving * 0.36
                    + self.roofed * 1.25
                    + self.street.lift()
                    + (self.framing.height - 0.75) * walk_weight
            } else {
                0.0
            };
            let player = Vector3::new(
                self.follow.x,
                self.flight_camera.height(height),
                self.follow.z,
            );
            self.pair.map_or(player, |pair| pair.target(player))
        };
        if self.first_person {
            self.dive_boom = None;
            let (height, lean) = if armed {
                (f64::from(frame.height), f64::from(frame.lean))
            } else {
                (EYE, 0.)
            };
            let eye = target
                + self.street.eye()
                + Vector3::new(
                    self.look_yaw.sin() * lean,
                    height - 1.2 - self.diving * 0.88,
                    self.look_yaw.cos() * lean,
                );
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
            // A horizontal diver needs room for a complete silhouette.
            // If a rising bank obstructs the orbit, use a clear submerged
            // angle before shortening the boom or rising above the water.
            let distance = self.distance + (self.distance.min(8.5) - self.distance) * self.roofed;
            let distance = distance + (distance.min(4.4) - distance) * self.diving;
            let distance = self.pet_camera.map_or(distance, |pet| {
                pet.distance(distance / self.full_orbit(), aspect)
            });
            let level = self.orbit_pitch - 0.24 * self.roofed;
            let pitch = level + (0.25 - level) * self.diving;
            let nominal = [self.orbit_yaw, pitch, distance];
            let [yaw, pitch, distance] = self.pair.map_or(nominal, |pair| {
                let fov = if self.environment.is_some() {
                    0.93
                } else {
                    0.8
                };
                pair.view(
                    aspect,
                    fov,
                    nominal,
                    [self.orbit_yaw, self.orbit_pitch, self.distance],
                )
            });
            let horizontal = distance * pitch.cos();
            let mut offset = Vector3::new(
                horizontal * yaw.sin(),
                distance * pitch.sin(),
                horizontal * yaw.cos(),
            );
            let mut aim = target;
            if self.diving > 0.1 {
                if let Some((_, rx, ry)) = self.focus {
                    let pose = dive_camera::boom(
                        [target.x, target.y, target.z],
                        [offset.x, offset.y, offset.z],
                        self.dive_boom,
                        dt_ms,
                        self.diving > 0.8,
                        |[x, z]| {
                            let [dx, dy] = [x, -z].map(|v| ((v + 20.) / 40.).floor() as i32);
                            let room = self.rooms.get(&(rx + dx, ry + dy))?;
                            let local = [x as f32 - dx as f32 * 40., -z as f32 - dy as f32 * 40.];
                            let bed = room.living.support(&room.terrain, local[0], local[1])?;
                            let level = room.stage(local);
                            Some((f64::from(bed), f64::from(level)))
                        },
                    );
                    self.dive_boom = Some(pose);
                    offset = Vector3::new(pose[0], pose[1], pose[2]);
                }
            } else {
                self.dive_boom = None;
                let shoulder = framed && self.framing.shoulder * walk_weight > 1e-4;
                if shoulder {
                    self.framing
                        .anticipate(self.player_velocity, dt_ms, self.clock.reduced);
                    let shift = self.framing.shift(yaw) * walk_weight;
                    let limit = self.shoulder_limit(target, shift, offset);
                    aim += shift * self.framing.clear(limit, dt_ms, self.clock.reduced);
                } else {
                    self.framing.reset_motion();
                }
                offset = self.clear_boom(aim, offset, dt_ms, shoulder);
                if let Some(room) = self.focus.and_then(|(_, x, y)| self.rooms.get(&(x, y))) {
                    if let Some(view) = game_sim::mobpit::earth::camera::fit(
                        &room.terrain,
                        &room.cuts,
                        [target.x, target.y, target.z],
                        [offset.x, offset.y, offset.z],
                        aspect,
                    ) {
                        offset = Vector3::from_array(view.boom);
                        aim += Vector3::from_array(view.shift);
                    }
                }
            }
            self.gpu
                .scene_mut()
                .get_mut(self.camera)
                .map_err(|err| err.to_string())?
                .position = aim + offset;
            self.gpu
                .scene_mut()
                .look_at(self.camera, aim - Vector3::Y * ground_aim)
                .map_err(|err| err.to_string())?;
        }
        let camera = self
            .gpu
            .scene_mut()
            .get_mut(self.camera)
            .map_err(|err| err.to_string())?;
        camera.position += camera.quaternion * Vector3::new(self.shake.x, self.shake.y, 0.0);
        camera.quaternion *= Quaternion::from_rotation_z(
            self.shake.z - if armed { f64::from(frame.roll) } else { 0. },
        );
        Ok(target)
    }

    /// Height of the ground under a point of the render frame, and of the roof
    /// over it in a cave.
    fn ground(&self, x: f64, z: f64) -> Option<(f64, Option<f64>)> {
        let (seed, rx, ry) = self.focus?;
        let size = f64::from(ROOM_SIZE);
        let cell = |v: f64| ((v + 0.5 * size) / size).floor();
        let (dx, dy) = (cell(x), cell(-z));
        let key = (rx + dx as i32, ry + dy as i32);
        let [x, y] = [x - dx * size, -z - dy * size].map(|v| v as f32);
        let room = self.rooms.get(&key)?;
        let ground = if self.pet_camera.is_some() || self.pair.is_some() {
            // A low orbit can pass through a ramp and see the underside
            // of the very surface supporting the animal.
            room.living.support(&room.terrain, x, y)?
        } else {
            room.terrain.surface(x, y)?.0
        };
        let upland = game_sim::mobpit::upland::upland(seed, key);
        let roof = upland.roof(x, y).map(f64::from);
        Some((f64::from(ground), roof))
    }

    /// Raise the camera over ground that would come between it and the hero.
    /// In a cave, draw it in between the floor and the roof instead.
    fn clear_boom(
        &mut self,
        target: Vector3,
        offset: Vector3,
        dt_ms: f64,
        shoulder: bool,
    ) -> Vector3 {
        const SAMPLES: u32 = 20;
        let settled = |now: f64, to: f64, out_of_the_way: bool| {
            let time = if out_of_the_way { 90. } else { 600. };
            now + (to - now) * (1. - (-dt_ms / time).exp())
        };
        let flat = offset.x.hypot(offset.z);
        let length = offset.length();
        let (clearance, radius) = if self.pet_camera.is_some() || self.pair.is_some() {
            (0.2, 0.36)
        } else {
            (0.7, 1.)
        };
        let mut slope = f64::NEG_INFINITY;
        for i in 1..=SAMPLES {
            let t = f64::from(i) / f64::from(SAMPLES);
            if let Some((ground, None)) =
                self.ground(target.x + offset.x * t, target.z + offset.z * t)
            {
                slope = slope.max((ground + clearance - target.y) / (flat * t).max(radius));
            }
        }
        let pitch = offset.y.atan2(flat);
        let turned = |raise: f64| {
            let (up, along) = (pitch + raise).sin_cos();
            let scale = length * along / flat.max(1e-6);
            Vector3::new(offset.x * scale, length * up, offset.z * scale)
        };
        // How much of the boom is free of rock.
        let clear = |offset: Vector3| {
            (1..=SAMPLES)
                .map(|i| f64::from(i) / f64::from(SAMPLES))
                .take_while(|&t| {
                    let at = target + offset * t;
                    !matches!(self.ground(at.x, at.z), Some((ground, Some(roof)))
                        if at.y < ground + 0.45 || at.y > roof - 0.45)
                })
                .last()
                .unwrap_or(0.)
        };
        // Backed against a wall under a roof, rather look down from above.
        const TURN: f64 = 0.12;
        let raise = (slope.atan() - pitch).clamp(0., (1.35 - pitch).max(0.));
        let raise = (0..12)
            .map(|i| f64::from(i) * TURN)
            .take_while(|more| *more == 0. || pitch + raise + more < 1.4)
            .map(|more| {
                (
                    raise + more,
                    length * clear(turned(raise + more)) - 6. * more,
                )
            })
            .reduce(|best, next| if next.1 > best.1 { next } else { best })
            .map_or(raise, |best| best.0);
        let raise = settled(self.boom_raise, raise, raise > self.boom_raise);
        let offset = if raise > 1e-3 { turned(raise) } else { offset };
        let mut scale = clear(offset).max(1.3 / length).min(1.);
        if let Some(room) = self.focus.and_then(|(_, x, y)| self.rooms.get(&(x, y))) {
            if room.shelter(target).is_some() {
                // Stay under the ceiling in a shop. Very tight corners and
                // railings are handled by the sight cutaway in masonry.wgsl.
                scale = scale.min((3.95 / length).min(1.));
                for p in &room.layout.city {
                    if p.base <= target.y as f32
                        || p.top - p.base > 0.25
                        || !room.city.damage.stands(p.member)
                    {
                        continue;
                    }
                    if offset.y > 0. {
                        let t = (f64::from(p.base) - target.y - 0.26) / offset.y;
                        if t > scale {
                            continue;
                        }
                        let at = target + offset * t;
                        if (p.x0..=p.x1).contains(&(at.x as f32))
                            && (p.y0..=p.y1).contains(&(-at.z as f32))
                        {
                            scale = scale.min(t.max(1.65 / length).min(1.));
                        }
                    }
                }
            }
        }
        // An orbit beside a vehicle can cross the opposite facade.
        // Pull the lens inside immediately, then release it gradually.
        let street = self.street_clearance(target, offset);
        let street = if shoulder {
            street.min(self.shoulder_walls(target, offset))
        } else {
            street
        };
        let street = street.max(1.21 / length);
        scale = scale.min(street);
        self.boom_raise = raise;
        self.boom_scale = settled(
            self.boom_scale,
            scale,
            scale < self.boom_scale || self.street.current.id() != 0,
        )
        .min(street);
        offset * self.boom_scale
    }

    fn forward(&self) -> (f64, f64) {
        if self.first_person {
            let x = self.look_yaw.cos();
            let y = self.look_yaw.sin();
            let length = x.hypot(y).max(1e-6);
            (x / length, y / length)
        } else if let Some(offset) = self.dive_boom {
            // Movement and aiming follow the resolved camera rather than
            // the obstructed nominal orbit.
            let length = offset[0].hypot(offset[2]).max(1e-6);
            (-offset[0] / length, offset[2] / length)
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
            // Shots follow a mountain's slope instead of running into it.
            let mountain = self.focus.is_some_and(|(seed, rx, ry)| {
                let upland = game_sim::mobpit::upland::upland(seed, (rx, ry));
                !upland.level() && !upland.enclosed()
            });
            let rise = |reach: f64| {
                let at = self.follow + Vector3::new(x, 0., -y) * reach;
                Some(self.ground(at.x, at.z)?.0 - self.ground(self.follow.x, self.follow.z)?.0)
            };
            let pitch = match rise(7.) {
                Some(rise) if mountain => (rise / 7.).atan().clamp(-0.7, 0.7),
                _ => 0.,
            };
            (y.atan2(x), pitch)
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
            self.gpu.reset_temporal();
            self.graphics.reset_eye();
            self.orbit_pending = Vector3::ZERO;
        }
        self.first_person = first;
    }

    fn look(&mut self, dx: f64, dy: f64) {
        if self.street.current.id() != 0 && dx.abs() + dy.abs() > 0.01 {
            self.street.manual = 1.2;
        }
        if self.first_person {
            // An input holds no more than half a turn: past that, shots would
            // leave in another direction than one looks.
            self.look_yaw = within_a_turn(self.look_yaw - dx * 0.0025);
            self.look_pitch = (self.look_pitch - dy * 0.0025).clamp(-1.3, 1.3);
        } else {
            if dy != 0. {
                self.framing.moving_orbit = false;
            }
            self.orbit_yaw -= dx * 0.005;
            self.orbit_pitch =
                (self.orbit_pitch + dy * 0.005).clamp(std::f64::consts::FRAC_PI_2 - 1.45, 1.55);
        }
    }

    // Babylon's ArcRotate pointer sensitivity is 1/1000 rad/pixel with
    // a 0.9 inertia factor at 60Hz. Keep the outstanding displacement in
    // world units so the same gesture feels the same at 60 or 120Hz.
    fn drag(&mut self, dx: f64, dy: f64) {
        if self.street.current.id() != 0 {
            self.street.manual = 1.7;
        }
        if dy != 0. {
            self.framing.moving_orbit = false;
        }
        self.orbit_pending.x -= dx * 0.01;
        self.orbit_pending.y += dy * 0.01;
    }

    // Keep the arena's shared orbit limits. In Habitats let the player
    // move down to the height of the canopy while retaining the full avatar.
    fn full_orbit(&self) -> f64 {
        if self.environment.is_some() || self.airfield.is_some() {
            2.85
        } else {
            6.0
        }
    }

    fn min_orbit(&self) -> f64 {
        let radius = self.full_orbit();
        if self.pet_camera.is_some() {
            return radius * Portrait::CLOSE;
        }
        if self.environment.is_some()
            && self.street.current.id() == 0
            && self.framing.close_zoom(self.distance)
        {
            return crate::cinematic_camera::EXPLORATION_MIN_RADIUS;
        }
        radius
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
        let wanted = (self.orbit_pending.z - impulse / 0.1)
            .clamp(self.min_orbit() - self.distance, 60.0 - self.distance);
        if self.street.current.id() == 0 {
            self.framing.manual_zoom(wanted - self.orbit_pending.z);
        }
        self.orbit_pending.z = wanted;
    }

    fn advance_orbit(&mut self, dt_ms: f64) {
        if self.first_person {
            return;
        }
        if self.on_foot_framing() {
            self.framing.advance(
                &mut self.orbit_pitch,
                &mut self.distance,
                self.player_velocity,
                dt_ms,
                self.clock.reduced,
            );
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
        self.distance = (self.distance + step.z).clamp(self.min_orbit(), 60.0);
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

fn project_point(matrix: &Matrix4, point: Vector3) -> Option<Vector3> {
    let clip = *matrix * point.extend(1.);
    if clip.w <= 0. {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    ((0. ..=1.).contains(&ndc.z) && ndc.x.abs() <= 1.05 && ndc.y.abs() <= 1.05).then_some(ndc)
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
    lamp: Option<distributed_game_three::cluster::LocalLight>,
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
    look: Option<particles::Look>,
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

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum ActorKind {
    Aircraft,
    Player,
    Resident,
    Companion,
    Mob,
    Ghost,
    #[default]
    #[serde(other)]
    Other,
}

impl Drawn {
    fn companion(&self) -> u8 {
        if !self.dead && self.drive == 0 && self.kind == ActorKind::Player {
            self.pet
        } else {
            0
        }
    }

    fn portrait(&self) -> bool {
        use game_sim::mobpit::companion::{GOAT, HAWK};
        self.mine && self.pet_focus && (HAWK..=GOAT).contains(&self.companion())
    }
}

#[derive(Default, Deserialize)]
struct Drawn {
    #[serde(default)]
    speaking: bool,
    /// A line that they start to say in this frame.
    #[serde(default)]
    say: Option<String>,
    /// Gait phase and stride in metres, set only by the local yard drill.
    #[serde(default)]
    warden: Option<[f32; 2]>,
    #[serde(default)]
    flight: [u32; 4],
    #[serde(default)]
    destination: Option<[f32; 4]>,
    #[serde(default)]
    slot: u8,
    #[serde(skip)]
    pilot: Option<flight::Ride>,
    k: String,
    kind: ActorKind,
    /// One-based slot on the active block's ordinary pedestrian route.
    #[serde(default)]
    walker: u16,
    /// A focused character can walk sideways while looking at someone.
    #[serde(default)]
    street_facing: bool,
    /// Local camera subject. It carries no authority over the crowd.
    #[serde(default)]
    street_target: u16,
    #[serde(skip)]
    cutaway: f32,
    /// An unarmed fighter keeps their hands up while circling.
    #[serde(default)]
    street_ready: bool,
    /// A pedestrian's windup does not capture the player's movement.
    #[serde(default)]
    street_free: bool,
    /// Tick of a pedestrian catching a fall after a whip.
    #[serde(default)]
    stumble: u8,
    #[serde(default)]
    knockdown: u8,
    #[serde(default)]
    fight: Option<fight::Binding>,
    #[serde(default)]
    avatar: u8,
    #[serde(default)]
    pet: u8,
    #[serde(default)]
    pet_coat: u8,
    #[serde(default)]
    pet_charm: u8,
    #[serde(default)]
    pet_status: u32,
    #[serde(default)]
    pet_offset: u32,
    #[serde(default)]
    pet_focus: bool,
    #[serde(default)]
    pet_view: Option<[f64; 3]>,
    #[serde(default)]
    pet_level: u16,
    #[serde(default)]
    look: Option<u32>,
    #[serde(default)]
    gear: Option<u32>,
    /// A mob that is a person: the seed of its look and kit.
    #[serde(default)]
    raider: Option<u32>,
    #[serde(default)]
    arms: u32,
    #[serde(default)]
    ammo: u32,
    #[serde(default)]
    physique: u32,
    #[serde(default)]
    condition: u32,
    #[serde(default)]
    wear: u32,
    rx: i32,
    ry: i32,
    x: f32,
    y: f32,
    #[serde(default)]
    z: f32,
    #[serde(default)]
    travel: u8,
    #[serde(default)]
    drive: u32,
    #[serde(default)]
    pending_exit: u8,
    #[serde(default)]
    stretched: bool,
    #[serde(default)]
    dents: u32,
    #[serde(default)]
    throttle: f32,
    #[serde(default)]
    hand: bool,
    #[serde(skip)]
    ride: crate::traffic::Ride,
    #[serde(default)]
    approach: u16,
    #[serde(skip)]
    passage: Option<crate::traffic::boarding::Passage>,
    #[serde(default)]
    pulling: u16,
    #[serde(default)]
    locals: u8,
    #[serde(skip)]
    reach: Option<crate::traffic::boarding::Reach>,
    #[serde(skip)]
    tilt: Option<Quaternion>,
    /// Local presentation context for synthetic sidewalk pedestrians.
    #[serde(skip)]
    sidewalk: Option<crate::sidewalk::Cue>,
    #[serde(default)]
    tumble: f32,
    #[serde(default)]
    ambient: u32,
    #[serde(default)]
    vx: f32,
    #[serde(default)]
    vy: f32,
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
    combo: u8,
    #[serde(default)]
    defense: u8,
    #[serde(default)]
    dash: u8,
    #[serde(default)]
    shot: u8,
    #[serde(default)]
    vz: f32,
    #[serde(default)]
    airborne: bool,
    #[serde(default)]
    held: bool,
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

/// Decode authored display-palette values. Extend the transfer linearly
/// above reference white so bright emitters retain their available range.
fn display_radiance(value: f64) -> f64 {
    let c = value.max(0.);
    if c > 1. {
        1. + (c - 1.) * (2.4 / 1.055)
    } else if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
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

/// The caves in reach of the hero's room, nearest first.
fn caves_around(ctx: &PitRoomContext) -> environment::Caves {
    if game_sim::mobpit::portal::temple((ctx.x, ctx.y)) {
        // The temple has no end: see `underground` in climate.wgsl.
        let mut caves = environment::Caves::default();
        caves[0][2] = 2.;
        return caves;
    }
    let upland = |x, y| game_sim::mobpit::upland::upland(ctx.seed, (ctx.x + x, ctx.y + y));
    let mut near: Vec<(i32, i32)> = (-2..=2)
        .flat_map(|y| (-2..=2).map(move |x| (x, y)))
        .filter(|&(x, y)| upland(x, y).cave().is_some())
        .collect();
    near.sort_by_key(|(x, y)| x * x + y * y);
    let mut caves = environment::Caves::default();
    for ((x, y), slot) in near.into_iter().zip(caves.as_chunks_mut::<2>().0) {
        let at = |v: i32| v as f32 * ROOM_SIZE;
        slot[0] = [at(x), at(-y), 1., 0.];
        slot[1] = upland(x, y).cave().map_or([0.; 4], |cave| cave.plane);
    }
    caves
}

/// The end of a material's shader: things go over into what is behind them as their
/// room goes out of sight, and bright ones stay within what a frame can hold. This mixes
/// in the haze as well, so the material asks for no `fog`.
const AIR: &str = concat!(
    include_str!("render/air.wgsl"),
    "fn transform_output(c:vec4<f32>)->vec4<f32>{let seen=of_room(c); return vec4(held(seen.rgb),seen.a);}"
);

fn room_air(software: bool) -> &'static str {
    if software {
        include_str!("render/compact/air.wgsl")
    } else {
        AIR
    }
}

// The simple GPU materials without Climate (effects, replicas and cues)
// use the same display-palette transition as climate.wgsl. The renderer's
// fog is already linear, so recover the material colour before decoding.
const PALETTE_OUTPUT: &str = r#"
fn transform_output(value:vec4<f32>)->vec4<f32> {
    let fog=select(0.,smoothstep(u.fog_params.y,u.fog_params.z,-fragment_surface.view_position.z),u.fog_params.x==1.);
    if fog>=.99999 {return vec4(u.fog_color.rgb,value.a);}
    let c=max((value.rgb-u.fog_color.rgb*fog)/(1.-fog),vec3(0.));
    let unit=min(c,vec3(1.));
    let linear=select(unit/12.92,pow((unit+.055)/1.055,vec3(2.4)),unit>vec3(.04045))
        +max(c-1.,vec3(0.))*(2.4/1.055);
    return vec4(mix(linear,u.fog_color.rgb,fog),value.a);
}
"#;

async fn palette_shader(
    gpu: &GpuApp,
    source: &str,
    buffers: &[&GpuBuffer],
) -> Result<ShaderProgram, distributed_game_three::three_rs_wasm::Error> {
    if gpu.cinematic() {
        ShaderProgram::with_surface(
            gpu.renderer(),
            source,
            distributed_game_three::three_rs_wasm::shader::DEFAULT_SURFACE,
            PALETTE_OUTPUT,
            buffers,
            &[],
        )
        .await
    } else {
        ShaderProgram::new(gpu.renderer(), source, buffers).await
    }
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
    // Major lines repeat every five metres. Rasterize one exact period
    // when it lands on a pixel boundary, then copy the rows and bands.
    let repeats = if lines >= 5 && lines.is_multiple_of(5) && SIZE.is_multiple_of(lines / 5) {
        lines / 5
    } else {
        1
    };
    let period = SIZE / repeats;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..period {
        let row = rgba.len();
        let (v, vc) = stripe(y);
        for x in 0..period {
            let (h, hc) = stripe(x);
            for c in 0..3 {
                let sample = (255.0 * (1.0 - h) + hc[c] as f64 * h) * (1.0 - v) + vc[c] as f64 * v;
                rgba.push(sample.round() as u8);
            }
            rgba.push(255);
        }
        let end = rgba.len();
        for _ in 1..repeats {
            rgba.extend_from_within(row..end);
        }
    }
    let band = rgba.len();
    for _ in 1..repeats {
        rgba.extend_from_within(..band);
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
    contacts: Vec<crate::warning::Contact>,
    cracks: u64,
    base: f64,
    progress: f64,
}

impl SlamArea {
    fn matches(&self, patch: &FloorPatch, base: f64, cracks: u64) -> bool {
        self.patch.seed == patch.seed
            && self.cracks == cracks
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
        let at = |r, k| f64::from(self.contacts[index(r, k) as usize].z);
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
        let radius = self.patch.radius.max(0.001);
        crate::warning::clip_faces(&vertices, &mut indices);
        let uvs = vertices
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|[x, _, y]| [x / radius, y / radius])
            .collect();
        let mut geometry = mesh_from(vertices, uvs, indices)?;
        let coverage = self
            .contacts
            .iter()
            .flat_map(|p| [if p.reachable { 1. } else { 0. }; 3])
            .collect();
        set_colors(&mut geometry, coverage)?;
        Ok(geometry)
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
    terrain.surface(x, y).map_or(0., |(height, _)| height)
}

// three-rs-wasm keys geometry by vertex-color use. Shadow draws always
// disable it, so carry pigment and the finish in the unused tangent to
// share one buffer. Keep w below the backend's normal-map threshold
// (abs(w) > 0.5) so painted stone still uses derivative tangents.
// See stone_surface in masonry.wgsl.
fn set_stone_colors(
    mesh: &mut BufferGeometry,
    colors: &[f32],
    layers: impl IntoIterator<Item = u8>,
) -> Result<(), String> {
    let codes = layers.into_iter().map(|tag| (f32::from(tag) + 1.) / 1024.);
    set_packed_colors(mesh, true, colors, codes)
}

// Companions have no tangent-space normal map. Keep their pigment
// available to fibre_base without a second upload for the shadow.
fn set_fibre_colors(mesh: &mut BufferGeometry, colors: &[f32]) -> Result<(), String> {
    set_packed_colors(
        mesh,
        true,
        colors,
        std::iter::repeat_n(0., colors.len() / 3),
    )
}

/// The renderer uploads RGB as four floats. Opaque batches reuse the spare
/// channel for a constant per-face material index. Bias it by one to keep
/// the product of base alpha and vertex alpha reversible in custom shaders.
fn set_layer_colors(
    mesh: &mut BufferGeometry,
    colors: &[f32],
    layers: impl IntoIterator<Item = impl Into<u32>>,
) -> Result<(), String> {
    let codes = layers.into_iter().map(|tag| tag.into() as f32 + 1.);
    set_packed_colors(mesh, false, colors, codes)
}

fn set_packed_colors(
    mesh: &mut BufferGeometry,
    shadow_payload: bool,
    colors: &[f32],
    mut codes: impl Iterator<Item = f32>,
) -> Result<(), String> {
    let count = colors.len() / 3;
    let mut packed = Vec::with_capacity(count * 4);
    for &[r, g, b] in colors.as_chunks::<3>().0 {
        let code = codes.next().ok_or("Missing surface role")?;
        packed.extend([r, g, b, code]);
    }
    if codes.next().is_some() || !colors.len().is_multiple_of(3) {
        return Err("Inconsistent material attributes".into());
    }
    if shadow_payload {
        return distributed_game_three::gpu::set_shadow_payload(mesh, packed)
            .map_err(|e| e.to_string());
    }
    mesh.set_attribute(
        "color",
        Attribute::F32(BufferAttribute::new(packed, 4, false).map_err(|e| e.to_string())?),
    );
    Ok(())
}

fn set_colors(mesh: &mut BufferGeometry, colors: Vec<f32>) -> Result<(), String> {
    mesh.set_attribute(
        "color",
        Attribute::F32(BufferAttribute::new(colors, 3, false).map_err(|err| err.to_string())?),
    );
    Ok(())
}

// A crater rim can shade its floor and anyone inside it, even on a plain.
// Keep untouched level rooms out of the sun's depth pass.
fn terrain_casts_shadow(ctx: &PitRoomContext, cuts: &game_sim::mobpit::earth::Excavation) -> bool {
    !cuts.is_empty() || !game_sim::mobpit::upland::upland(ctx.seed, (ctx.x, ctx.y)).level()
}

fn mesh_from_terrain(
    terrain: &RoomTerrain,
    habitat: Option<(&PitRoomContext, &PitRoomLayout, &Coast)>,
    cuts: &game_sim::mobpit::earth::Excavation,
    dry: &game_sim::mobpit::earth::DryCuts,
) -> Result<BufferGeometry, String> {
    let mut mesh = visible_terrain(terrain);
    if let Some((ctx, layout, _)) = habitat {
        let upland = game_sim::mobpit::upland::upland(ctx.seed, (ctx.x, ctx.y));
        let points = mesh.positions.as_chunks_mut::<3>().0.iter_mut();
        for ([x, height, y], uv) in points.zip(mesh.uvs.as_chunks_mut::<2>().0) {
            *height -= strata::sunk(&upland, *x, *y);
            *uv = strata::code(strata::rock(&upland, layout.biome, *x, *y));
        }
        if upland.cave().is_some() {
            // The skin of the cave lies there instead.
            let at = mesh.positions.as_chunks::<3>().0;
            let inside = |i: u32| {
                let [x, _, y] = at[i as usize];
                x.abs().max(y.abs()) <= crate::architecture::cavity::EDGE
            };
            let faces = mesh.indices.as_chunks::<3>().0.iter();
            mesh.indices = faces
                .filter(|face| !face.iter().all(|&i| inside(i)))
                .flatten()
                .copied()
                .collect();
        }
    }
    if mesh.indices.is_empty() {
        return mesh_from(
            vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0],
            vec![0.0; 6],
            vec![0, 2, 1],
        );
    }
    let roofs = cuts.roofs(&terrain.heights);
    let mut surface = habitat.map(|(ctx, layout, coast)| {
        let cover = crate::terrain_mesh::roof_cover(&roofs);
        let samples = habitat::coastal_samples(ctx, layout, &mesh.positions, coast);
        let vertices = mesh.positions.as_chunks::<3>().0;
        let mut colors = Vec::with_capacity(4 * vertices.len());
        let mut turf = Vec::with_capacity(2 * vertices.len());
        for (i, (&[x, _, y], (rgb, stand, dune))) in vertices.iter().zip(samples).enumerate() {
            // Opaque floor. The fourth colour channel carries salinity over
            // one, or loose sand under it.
            colors.extend(rgb);
            let salt = coast.exposure([x, y]);
            colors.push(if dune > salt { 1. - dune } else { 1. + salt });
            // Negative straw is reserved for exposed soil. Its magnitude
            // carries the thickness lost, interpolated on the collision faces.
            let depth = cuts.vertex_depth(x, y);
            turf.extend(if depth > 0. {
                let shade = cover.get(i).copied().unwrap_or_default();
                [
                    -depth,
                    if dry.contains([x, y]) || shade > 0. {
                        -1. - shade
                    } else {
                        0.
                    },
                ]
            } else {
                stand
            });
        }
        (colors, turf)
    });
    let mut grid_colors: Option<Vec<f32>> = habitat.is_none().then(|| {
        mesh.positions
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[x, _, y]| {
                let t = (cuts.vertex_depth(x, y) * 2.).min(1.);
                [1. - 0.18 * t, 1. - 0.56 * t, 1. - 0.72 * t]
            })
            .collect()
    });
    for vertex in mesh.append_roofs(&roofs) {
        if let Some((colors, turf)) = &mut surface {
            let start = 4 * vertex.source;
            colors.extend_from_within(start..start + 4);
            // Use the same dry and fully covered values as the tunnel bed.
            turf.extend([-vertex.depth, if vertex.sheltered { -2. } else { -1. }]);
        }
        if let Some(colors) = &mut grid_colors {
            let t = (vertex.depth * 2.).min(1.);
            colors.extend([1. - 0.18 * t, 1. - 0.56 * t, 1. - 0.72 * t]);
        }
    }
    let mut geometry = if habitat.is_some() {
        attribute_mesh(mesh.positions, mesh.uvs, mesh.indices)?
    } else {
        clipped_mesh(mesh.positions, mesh.uvs, mesh.indices)?
    };
    if let Some(colors) = grid_colors {
        set_colors(&mut geometry, colors)?;
    }
    geometry.set_attribute(
        "normal",
        Attribute::F32(BufferAttribute::new(mesh.normals, 3, false).map_err(|e| e.to_string())?),
    );
    if let Some((colors, turf)) = surface {
        geometry.set_attribute(
            "color",
            Attribute::F32(BufferAttribute::new(colors, 4, false).map_err(|e| e.to_string())?),
        );
        geometry.set_attribute(
            "uv2",
            Attribute::F32(BufferAttribute::new(turf, 2, false).map_err(|e| e.to_string())?),
        );
    }
    Ok(geometry)
}

/// Bake the solid, untextured wall pieces into one draw per room. Keep the
/// unit box's separate face vertices for hard edges, and the room transform
/// on the parent so the same geometry survives camera rebases.
fn grid_walls(unit: &BufferGeometry, open: u8) -> Result<BufferGeometry, String> {
    let pieces = wall_pieces(open);
    let vertices = unit.positions().map_err(|err| err.to_string())?;
    let faces = unit.get_index().ok_or("expected an indexed unit box")?;
    let count = vertices.len() * pieces.len();
    let mut positions = Vec::with_capacity(count * 3);
    let mut indices = Vec::with_capacity(faces.len() * pieces.len());
    let base = f64::from(game_sim::mobpit::drainage::BASIN.level());
    let height = f64::from(WALL_HEIGHT) - base;
    for piece in pieces {
        let offset = (positions.len() / 3) as u32;
        let center = Vector3::new(piece.x, base + height * 0.5, piece.y);
        let scale = Vector3::new(piece.width, height, piece.depth);
        for &vertex in &vertices {
            positions.extend((center + scale * vertex).as_vec3().to_array());
        }
        indices.extend(faces.iter().map(|&i| offset + i));
    }
    mesh_from(positions, vec![0.; count * 2], indices)
}

fn mesh_from(
    positions: Vec<f32>,
    uvs: Vec<f32>,
    indices: Vec<u32>,
) -> Result<BufferGeometry, String> {
    let mut geometry = attribute_mesh(positions, uvs, indices)?;
    geometry
        .compute_vertex_normals()
        .map_err(|err| err.to_string())?;
    Ok(geometry)
}

/// Payload of the indexed, all-f32 wall and vegetation meshes.
fn mesh_bytes(geometry: &BufferGeometry) -> usize {
    let attributes: usize = geometry
        .attributes
        .values()
        .map(|attr| match attr {
            Attribute::F32(a) => std::mem::size_of_val(a.array()),
            _ => unreachable!("expected float mesh attributes"),
        })
        .sum();
    attributes
        + geometry
            .index
            .as_ref()
            .map_or(0, |indices| std::mem::size_of_val(indices.as_slice()))
}

/// The water shaders compute normals from their waves. Keep the uploaded
/// attributes to the ones actually consumed by each vertex program.
fn attribute_mesh(
    positions: Vec<f32>,
    uvs: Vec<f32>,
    indices: Vec<u32>,
) -> Result<BufferGeometry, String> {
    use distributed_game_three::three_rs_wasm::math::{Box3, Sphere};
    // These meshes have plain, unmorphed XYZ positions. Compute the same
    // sphere directly from the packed slice. The generic attribute path
    // materializes two temporary vectors of double-precision positions.
    let points = positions
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[x, y, z]| Vector3::new(f64::from(x), f64::from(y), f64::from(z)));
    let center = Box3::from_points(points.clone()).center();
    let radius = points
        .map(|p| p.distance_squared(center))
        .fold(0., f64::max)
        .sqrt();
    let mut geometry = clipped_mesh(positions, uvs, indices)?;
    geometry.bounding_sphere = Some(Sphere { center, radius });
    Ok(geometry)
}

// Meshes clipped exclusively by Surface use their actual strip bounds,
// including shader displacement. They don't need a second sphere scan.
fn clipped_mesh(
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
