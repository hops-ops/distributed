//! wasm-bindgen mount for the representative scene.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use distributed_game_three::gpu::{listen_orbit, GpuApp, GpuNode, OrbitListeners, Pose};
use distributed_game_three::{
    film::{Atmosphere, Film},
    render::quality::Tier,
    LightingConfig, RendererConfig, TemporalMode, Vec3,
};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::layout::{connected_floors, outside_walls, ramp, WALL_HEIGHT};

fn shade(gpu: &mut GpuApp, handle: GpuNode, casts: bool) -> Result<(), JsValue> {
    let mesh = gpu
        .scene_mut()
        .get_mut(handle)
        .map_err(|err| JsValue::from_str(&err.to_string()))?;
    mesh.receive_shadow = true;
    mesh.cast_shadow = casts;
    Ok(())
}

fn marker_position(t: f64) -> Vec3 {
    // Cross the join between tiles while keeping clear of the ramp.
    Vec3::new(9.5 + t.sin() * 3.8, 0.6, 4.0 + t.cos() * 2.1)
}

/// Mounted representative scene.
#[wasm_bindgen]
pub struct SceneApp {
    app: Rc<RefCell<GpuApp>>,
    listeners: RefCell<Option<OrbitListeners>>,
    marker: GpuNode,
    seconds: Cell<f64>,
}

#[wasm_bindgen]
impl SceneApp {
    /// Open WebGPU on `canvas` and build the representative scene.
    /// A quality tier enables photographic lighting. Temporal sampling
    /// works independently, including on the ordinary scene colour.
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or mesh failure.
    pub async fn mount(
        canvas: HtmlCanvasElement,
        quality: Option<String>,
        temporal: Option<String>,
    ) -> Result<SceneApp, JsValue> {
        console_error_panic_hook::set_once();
        let tier = quality
            .as_deref()
            .map(str::parse::<Tier>)
            .transpose()
            .map_err(JsValue::from_str)?;
        let config = RendererConfig {
            background: 0x152029,
            orbit_yaw: 2.72,
            orbit_pitch: 0.79,
            orbit_distance: 18.5,
            lighting: LightingConfig {
                sun_target: Vec3::new(8., 0., 4.),
                sun_position: Vec3::new(-6., 19., 17.),
                sun_intensity: 2.6,
                hemi_intensity: 1.4,
                ..Default::default()
            },
            photographic: tier.is_some(),
            samples: if tier.is_some() { 4 } else { 1 },
            temporal: temporal
                .as_deref()
                .unwrap_or("off")
                .parse::<TemporalMode>()
                .map_err(JsValue::from_str)?,
            ..Default::default()
        };
        let mut gpu = GpuApp::mount(canvas.clone(), config)
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        if let Some(level) = tier {
            let film = Film {
                tier,
                ..Default::default()
            };
            if level == Tier::Low {
                gpu.set_film(film);
            } else {
                gpu.enable_transport(film)
                    .await
                    .map_err(|err| JsValue::from_str(&err.to_string()))?;
                gpu.set_atmosphere(Atmosphere {
                    wetness: 0.65,
                    ..Default::default()
                });
            }
        }
        let sunlight = gpu.sun_node();
        let sun = gpu
            .scene_mut()
            .get_mut(sunlight)
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        sun.cast_shadow = true;
        sun.shadow.extent = 12.;
        sun.shadow.map_size = Some(1024);
        sun.shadow.far = 64.;
        sun.shadow.normal_bias = 0.015;
        sun.shadow.bias = -0.00045;

        let root = gpu.insert_group();
        for (floor, color) in connected_floors().into_iter().zip([0x57ab8a, 0x499b80]) {
            let tile = gpu
                .spawn_mesh(root, &floor.mesh(), color, Pose::default())
                .map_err(|err| JsValue::from_str(&err.to_string()))?;
            shade(&mut gpu, tile, false)?;
        }
        let slope = gpu
            .spawn_mesh(root, &ramp().mesh(), 0xffb451, Pose::default())
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        shade(&mut gpu, slope, true)?;
        for (x, y, size_x, size_y) in outside_walls() {
            let wall = gpu
                .spawn_box(
                    root,
                    0x8fa5b5,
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
            shade(&mut gpu, wall, true)?;
        }
        let marker = gpu
            .spawn_sphere(
                root,
                0xff5b2d,
                Pose {
                    position: marker_position(0.),
                    scale: Vec3::new(1.2, 1.2, 1.2),
                    yaw: 0.0,
                },
            )
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        shade(&mut gpu, marker, true)?;
        // Only the marker moves. Static walls and floors use camera motion.
        gpu.track_motion(marker);
        gpu.set_follow(Vec3::new(8.0, 1.2, 4.0));
        let app = Rc::new(RefCell::new(gpu));
        let listeners =
            listen_orbit(&canvas, &app).map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(Self {
            app,
            listeners: RefCell::new(Some(listeners)),
            marker,
            seconds: Cell::new(0.),
        })
    }

    /// Drop listeners so a remount sees one orbit response per gesture.
    pub fn dispose(&self) {
        self.listeners.borrow_mut().take();
    }

    /// Advance the marker and present one frame.
    ///
    /// # Errors
    ///
    /// A string when the device rejects the frame.
    pub fn render(&self, dt_ms: f64) -> Result<(), JsValue> {
        let mut gpu = self.app.borrow_mut();
        // Integrate the delta so a single slow frame cannot teleport
        // the marker and contaminate all subsequent motion samples.
        let t = self.seconds.get() + dt_ms.clamp(0., 100.) / 1000.;
        gpu.set_position(self.marker, marker_position(t))
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        gpu.render()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        self.seconds.set(t);
        Ok(())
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

    /// Scene size, output size, photographic stage count, history length,
    /// and the number of moving meshes matched to the previous picture.
    #[wasm_bindgen(js_name = frameStats)]
    pub fn frame_stats(&self) -> Vec<u32> {
        let gpu = self.app.borrow();
        let stats = gpu.temporal_stats();
        let stages = gpu.shot().map_or(0, |shot| shot.plan.steps().len() as u32);
        vec![
            stats.scene[0],
            stats.scene[1],
            stats.output[0],
            stats.output[1],
            stages,
            stats.samples,
            stats.matches,
        ]
    }

    /// Retained RGBA8 of the last frame without advancing the marker or history.
    ///
    /// # Errors
    ///
    /// A string when the target cannot be copied.
    pub async fn readback(&self) -> Result<Vec<u8>, JsValue> {
        // Do not hold the RefCell borrow across an asynchronous GPU map.
        let pending = self
            .app
            .borrow()
            .read_presented()
            .map_err(|err| JsValue::from_str(&err.to_string()))?;
        pending
            .finish()
            .await
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }
}
