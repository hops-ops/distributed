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
    fox: RefCell<Character>,
    frames: Cell<u32>,
}

#[wasm_bindgen]
impl SceneApp {
    /// Open WebGPU on `canvas` and build the representative scene.
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or mesh failure.
    pub async fn mount(canvas: HtmlCanvasElement) -> Result<SceneApp, JsValue> {
        console_error_panic_hook::set_once();
        let mut config = RendererConfig::default();
        config.lighting.sun_intensity = 1.6;
        config.lighting.hemi_intensity = 0.85;
        config.background = 0x1a2228;
        let mut gpu = GpuApp::mount(canvas.clone(), config)
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.enable_shadows(ShadowSettings {
            extent: 24.0,
            far: 120.0,
            ..ShadowSettings::character()
        })
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let root = gpu.insert_group();
        for floor in connected_floors() {
            let node = gpu
                .spawn_mesh(root, &floor.mesh(), 0x8a9a78, Pose::default())
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            gpu.set_shadows(node, false, true)
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
        }
        let ramp = gpu
            .spawn_mesh(root, &ramp().mesh(), 0x8a6a3a, Pose::default())
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.set_shadows(ramp, true, true)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        for (x, y, size_x, size_y) in outside_walls() {
            let wall = gpu
                .spawn_box(
                    root,
                    0x6b5a48,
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
        let mut fox = gpu
            .spawn_character(
                root,
                FOX_GLB,
                Pose {
                    position: Vec3::new(8.0, 0.0, 4.0),
                    scale: Vec3::new(FOX_METRE_SCALE, FOX_METRE_SCALE, FOX_METRE_SCALE),
                    yaw: 0.9,
                },
                true,
            )
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        fox.play("Walk")
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.set_follow(Vec3::new(8.0, 0.55, 4.0));
        gpu.camera_mut().set_babylon_orbit(-0.7, 0.92, 9.0);
        let app = Rc::new(RefCell::new(gpu));
        let listeners =
            listen_orbit(&canvas, &app).map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(Self {
            app,
            listeners: RefCell::new(Some(listeners)),
            fox: RefCell::new(fox),
            frames: Cell::new(0),
        })
    }

    /// Drop listeners so a remount sees one orbit response per gesture.
    pub fn dispose(&self) {
        self.listeners.borrow_mut().take();
    }

    /// Advance the fox and present one frame.
    ///
    /// # Errors
    ///
    /// A string when the device rejects the frame.
    pub fn render(&self, dt_ms: f64) -> Result<(), JsValue> {
        let mut gpu = self.app.borrow_mut();
        self.frames.set(self.frames.get().wrapping_add(1));
        let t = f64::from(self.frames.get()) * dt_ms.max(1.0) / 1000.0;
        let cycle = (t * 0.35).sin() * 0.5 + 0.5;
        let mut fox = self.fox.borrow_mut();
        fox.crossfade("Walk", "Run", cycle)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        fox.update(&mut gpu, dt_ms.max(1.0) / 1000.0)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        let yaw = 0.9 + t * 0.45;
        gpu.set_position(
            fox.root(),
            Vec3::new(8.0 + yaw.cos() * 1.4, 0.0, 4.0 + yaw.sin() * 1.1),
        )
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.set_yaw(fox.root(), yaw + std::f64::consts::FRAC_PI_2)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.set_follow(Vec3::new(8.0, 0.55, 4.0));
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

    /// Offscreen RGBA8 of the last camera, even when the canvas stays blank.
    ///
    /// # Errors
    ///
    /// A string when the target cannot be copied.
    pub async fn readback(&self) -> Result<Vec<u8>, JsValue> {
        // Copy first so the RefCell borrow is not held across the GPU map.
        // The async map still needs `&mut GpuApp`; pause is the caller's job
        // if a frame is in flight. SceneApp methods take `&self`.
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
