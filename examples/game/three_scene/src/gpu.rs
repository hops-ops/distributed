//! wasm-bindgen mount for the representative scene.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use distributed_game_three::gpu::{listen_orbit, Character, GpuApp, OrbitListeners, Pose};
use distributed_game_three::{RendererConfig, ShadowSettings, Vec3, FOX_GLB, FOX_METRE_SCALE};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::layout::{connected_floors, outside_walls, ramp, WALL_HEIGHT};

/// Mounted representative scene.
#[wasm_bindgen]
pub struct SceneApp {
    app: Rc<RefCell<GpuApp>>,
    listeners: RefCell<Option<OrbitListeners>>,
    foxes: RefCell<Vec<Character>>,
    frames: Cell<u32>,
    shadows: Cell<bool>,
    held: Cell<bool>,
}

#[wasm_bindgen]
impl SceneApp {
    /// Open WebGPU on `canvas` and build the representative scene.
    ///
    /// `count` is the number of animated Foxes (default 1). `shadows`
    /// turns the sun shadow atlas on (default true).
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or mesh failure.
    pub async fn mount(
        canvas: HtmlCanvasElement,
        count: Option<u32>,
        shadows: Option<bool>,
    ) -> Result<SceneApp, JsValue> {
        console_error_panic_hook::set_once();
        let count = count.unwrap_or(1).clamp(1, 100);
        let shadows = shadows.unwrap_or(true);
        let mut config = RendererConfig::default();
        config.lighting.sun_intensity = 1.55;
        config.lighting.hemi_intensity = 0.95;
        config.lighting.sky = 0xd7e4f2;
        config.lighting.ground = 0xb7c4a4;
        config.background = 0x8eacc4;
        config.orbit_distance = 6.5;
        let mut gpu = GpuApp::mount(canvas.clone(), config)
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        if shadows {
            gpu.enable_shadows(ShadowSettings {
                extent: 18.0,
                far: 80.0,
                bias: -0.00025,
                normal_bias: 0.015,
                ..ShadowSettings::character()
            })
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        } else {
            gpu.disable_shadows()
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
        }
        let root = gpu.insert_group();
        for floor in connected_floors() {
            let node = gpu
                .spawn_mesh(root, &floor.mesh(), 0xe4dcc4, Pose::default())
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            gpu.set_shadows(node, false, true)
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
        }
        let ramp = gpu
            .spawn_mesh(root, &ramp().mesh(), 0xc4a46a, Pose::default())
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.set_shadows(ramp, true, true)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        for (x, y, size_x, size_y) in outside_walls() {
            let wall = gpu
                .spawn_box(
                    root,
                    0x8d7a62,
                    Pose {
                        position: Vec3::new(
                            f64::from(x),
                            f64::from(WALL_HEIGHT) * 0.5,
                            f64::from(y),
                        ),
                        scale: Vec3::new(
                            f64::from(size_x),
                            f64::from(WALL_HEIGHT),
                            f64::from(size_y),
                        ),
                        yaw: 0.0,
                    },
                )
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            gpu.set_shadows(wall, true, true)
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
        }
        let mut foxes = Vec::with_capacity(count as usize);
        let cols = (count as f64).sqrt().ceil() as u32;
        for i in 0..count {
            let col = i % cols;
            let row = i / cols;
            let x = 8.0 + (f64::from(col) - f64::from(cols.saturating_sub(1)) * 0.5) * 1.8;
            let z = 4.0 + (f64::from(row) - f64::from(cols.saturating_sub(1)) * 0.5) * 1.6;
            let mut fox = gpu
                .spawn_character(
                    root,
                    FOX_GLB,
                    Pose {
                        position: Vec3::new(x, 0.0, z),
                        scale: Vec3::new(FOX_METRE_SCALE, FOX_METRE_SCALE, FOX_METRE_SCALE),
                        yaw: 0.7,
                    },
                    shadows,
                )
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            fox.play("Walk")
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            foxes.push(fox);
        }
        gpu.set_follow(Vec3::new(8.0, 0.7, 4.0));
        gpu.camera_mut().set_babylon_orbit(-0.55, 1.05, 5.4);
        let app = Rc::new(RefCell::new(gpu));
        let listeners =
            listen_orbit(&canvas, &app).map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(Self {
            app,
            listeners: RefCell::new(Some(listeners)),
            foxes: RefCell::new(foxes),
            frames: Cell::new(0),
            shadows: Cell::new(shadows),
            held: Cell::new(false),
        })
    }

    /// Freeze every Fox on `clip` at `time` seconds so two captures share a pose.
    ///
    /// # Errors
    ///
    /// A string when the clip is missing or the mixer rejects the sample.
    #[wasm_bindgen(js_name = holdPose)]
    pub fn hold_pose(&self, clip: &str, time: f64) -> Result<(), JsValue> {
        let mut gpu = self.app.borrow_mut();
        for fox in self.foxes.borrow_mut().iter_mut() {
            fox.play(clip)
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            fox.update(&mut gpu, time.max(0.0))
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
        }
        self.held.set(true);
        gpu.render()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Drop listeners so a remount sees one orbit response per gesture.
    pub fn dispose(&self) {
        self.listeners.borrow_mut().take();
    }

    /// Advance every fox and present one frame.
    ///
    /// # Errors
    ///
    /// A string when the device rejects the frame.
    pub fn render(&self, dt_ms: f64) -> Result<(), JsValue> {
        let mut gpu = self.app.borrow_mut();
        if !self.held.get() {
            self.frames.set(self.frames.get().wrapping_add(1));
            let t = f64::from(self.frames.get()) * dt_ms.max(1.0) / 1000.0;
            let cycle = (t * 0.35).sin() * 0.5 + 0.5;
            let dt = dt_ms.max(1.0) / 1000.0;
            for fox in self.foxes.borrow_mut().iter_mut() {
                fox.crossfade("Walk", "Run", cycle)
                    .map_err(|err| JsValue::from_str(&err.to_string()))?;
                fox.update(&mut gpu, dt)
                    .map_err(|err| JsValue::from_str(&err.to_string()))?;
            }
        }
        gpu.render()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Babylon alpha/beta/radius.
    #[wasm_bindgen(js_name = cameraState)]
    pub fn camera_state(&self) -> Vec<f64> {
        let (alpha, beta, radius) = self.app.borrow().camera().babylon_orbit();
        vec![alpha, beta, radius]
    }

    /// Pin Babylon alpha/beta/radius.
    #[wasm_bindgen(js_name = setCamera)]
    pub fn set_camera(&self, alpha: f64, beta: f64, radius: f64) {
        self.app
            .borrow_mut()
            .camera_mut()
            .set_babylon_orbit(alpha, beta, radius);
    }

    /// Adapter backend, name and frame counter.
    pub fn info(&self) -> String {
        self.app.borrow().info()
    }

    /// Adapter backend, name and device type.
    #[wasm_bindgen(js_name = adapterName)]
    pub fn adapter_name(&self) -> String {
        self.app.borrow().device_info().to_owned()
    }

    /// Whether the sun shadow atlas is on.
    #[wasm_bindgen(js_name = shadowsEnabled)]
    pub fn shadows_enabled(&self) -> bool {
        self.shadows.get()
    }

    /// Offscreen RGBA8 of the last camera, even when the canvas stays blank.
    ///
    /// # Errors
    ///
    /// A string when the target cannot be copied.
    pub async fn readback(&self) -> Result<Vec<u8>, JsValue> {
        let pending = self
            .app
            .borrow_mut()
            .begin_readback()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        pending
            .finish()
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }
}
