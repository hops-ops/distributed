//! WebGPU comparison app: one room, one camera, three lighting modes.

use std::sync::Arc;

use three_rs_wasm::camera::{Camera, PerspectiveCamera};
use three_rs_wasm::geometry::{BoxGeometry, BufferGeometry};
use three_rs_wasm::light_probe_grid::{self, BakeOptions, GridBaker, LightProbeGrid};
use three_rs_wasm::material::{Material, MeshNormalMaterial, MeshStandardMaterial};
use three_rs_wasm::math::{Color, Matrix4, Vector3};
use three_rs_wasm::render_target::{RenderTarget, RenderTargetOptions};
use three_rs_wasm::renderer::Renderer;
use three_rs_wasm::scene::{Light, Mesh, NodeKind, Object3D, Scene};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::path;
use crate::room::{self, BoxPrim};
use crate::ssgi::Ssgi;
use crate::{GiMode, THREE_RS_REV};

/// Mounted comparison page.
#[wasm_bindgen]
pub struct CompareApp {
    renderer: Renderer,
    surface: wgpu::Surface<'static>,
    configuration: wgpu::SurfaceConfiguration,
    beauty: RenderTarget,
    normals: RenderTarget,
    scene: Scene,
    camera: Object3D,
    light: Object3D,
    mover: Object3D,
    grid: Object3D,
    baker: GridBaker,
    meshes: Vec<(Object3D, Arc<Material>)>,
    normal_material: Arc<Material>,
    ssgi: Ssgi,
    mode: GiMode,
    time: f32,
    playing: bool,
    frozen: Option<(&'static str, [f32; 3], [f32; 3])>,
    bake_ms: f64,
    last_bake_intensity: f32,
    frames: u32,
    cpu_ms: f64,
    gpu_ms: f64,
    adapter: String,
    adapter_kind: String,
    probe_bytes: u64,
}

#[wasm_bindgen]
impl CompareApp {
    /// Open WebGPU on `canvas` and build the comparison room.
    ///
    /// # Errors
    ///
    /// A string naming the adapter, surface or bake failure.
    pub async fn mount(canvas: HtmlCanvasElement) -> Result<CompareApp, JsValue> {
        console_error_panic_hook::set_once();
        set_gallery_ui();
        let (width, height) = canvas_pixels(&canvas);
        canvas.set_width(width);
        canvas.set_height(height);

        let renderer = Renderer::new()
            .await
            .map_err(|err| js_err(err.to_string()))?;
        let info = renderer.adapter.get_info();
        let adapter = if info.name.is_empty() {
            format!("{:?}", info.backend)
        } else {
            format!("{} · {:?}", info.name, info.backend)
        };
        let adapter_kind = format!("{:?}", info.device_type);

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..Default::default()
        });
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|err| js_err(err.to_string()))?;
        let mut configuration = surface
            .get_default_config(&renderer.adapter, width, height)
            .ok_or_else(|| js_err("WebGPU canvas surface is unavailable"))?;
        configuration.view_formats = vec![configuration.format.add_srgb_suffix()];
        configuration.usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST;
        surface.configure(&renderer.device, &configuration);

        let beauty = RenderTarget::with_options(
            &renderer.device,
            width,
            height,
            RenderTargetOptions {
                format: configuration.format,
                encode_srgb: true,
                samples: 1,
                ..Default::default()
            },
        )
        .map_err(|err| js_err(err.to_string()))?;
        let normals = RenderTarget::with_options(
            &renderer.device,
            width,
            height,
            RenderTargetOptions {
                format: wgpu::TextureFormat::Rgba8Unorm,
                encode_srgb: false,
                samples: 1,
                ..Default::default()
            },
        )
        .map_err(|err| js_err(err.to_string()))?;

        let mut scene = Scene::new();
        scene.background = Color::from_hex(0x121014);
        scene.shadow_map_size = 1024;
        let camera = scene.insert(NodeKind::Camera(Camera::Perspective(PerspectiveCamera {
            aspect: f64::from(width) / f64::from(height),
            fov: 55.0,
            near: 0.08,
            far: 40.0,
            ..Default::default()
        })));

        let hemi = scene.insert(NodeKind::Light(Light::Hemisphere {
            sky: Color::from_hex(0x8ea0b8),
            ground: Color::from_hex(0x2a221c),
            intensity: 0.18,
        }));
        scene
            .get_mut(hemi)
            .map_err(|err| js_err(err.to_string()))?
            .position = Vector3::Y;

        let light = scene.insert(NodeKind::Light(Light::Point {
            color: Color::from_hex(0xffd2a1),
            intensity: 28.0,
            distance: 18.0,
            decay: 2.0,
        }));
        {
            let node = scene
                .get_mut(light)
                .map_err(|err| js_err(err.to_string()))?;
            node.position = Vector3::new(-1.6, 2.55, 0.4);
            node.cast_shadow = true;
            node.shadow.map_size = Some(1024);
            node.shadow.near = 0.2;
            node.shadow.far = 16.0;
        }

        let mut meshes = Vec::new();
        for prim in room::architecture() {
            meshes.push(spawn_box(&mut scene, &renderer, prim)?);
        }
        let mover_prim = BoxPrim {
            center: [0.0, 0.35, 1.15],
            size: [0.7, 0.7, 0.7],
            color: 0xe07a2f,
            shadow: true,
        };
        let (mover, mover_mat) = spawn_box(&mut scene, &renderer, mover_prim)?;
        meshes.push((mover, mover_mat));

        let mut grid_desc = LightProbeGrid::new(8.4, 3.4, 6.4, Some([7, 4, 6]));
        grid_desc.intensity = 1.0;
        let grid = scene.insert(NodeKind::LightProbeGrid(Box::new(grid_desc)));
        scene
            .get_mut(grid)
            .map_err(|err| js_err(err.to_string()))?
            .position = Vector3::new(0.1, 1.6, 0.0);
        scene
            .get_mut(grid)
            .map_err(|err| js_err(err.to_string()))?
            .visible = false;

        let baker = GridBaker::new(&renderer);
        let ssgi = Ssgi::new(&renderer, width, height, configuration.format);
        let normal_material = Arc::new(Material::Normal(MeshNormalMaterial {
            properties: Default::default(),
        }));

        Ok(Self {
            renderer,
            surface,
            configuration,
            beauty,
            normals,
            scene,
            camera,
            light,
            mover,
            grid,
            baker,
            meshes,
            normal_material,
            ssgi,
            mode: GiMode::Baseline,
            time: 0.0,
            playing: true,
            frozen: None,
            bake_ms: 0.0,
            last_bake_intensity: 0.0,
            frames: 0,
            cpu_ms: 0.0,
            gpu_ms: 0.0,
            adapter,
            adapter_kind,
            probe_bytes: 0,
        })
    }

    /// Advance the shared clock, camera and lights, then draw.
    ///
    /// # Errors
    ///
    /// A string when the device rejects the frame.
    pub fn render(&mut self, dt_ms: f64) -> Result<(), JsValue> {
        let start = now_ms();
        if self.playing && self.frozen.is_none() {
            self.time += (dt_ms.max(0.0) as f32) / 1000.0;
        }
        self.apply_scene()?;
        self.draw_frame()?;
        self.cpu_ms = now_ms() - start;
        self.frames = self.frames.wrapping_add(1);
        Ok(())
    }

    /// Switch lighting. Probe mode bakes on the first entry and when asked.
    ///
    /// # Errors
    ///
    /// A string when the bake fails.
    #[wasm_bindgen(js_name = setMode)]
    pub fn set_mode(&mut self, name: &str) -> Result<(), JsValue> {
        let mode = GiMode::parse(name).ok_or_else(|| js_err(format!("unknown mode {name}")))?;
        self.mode = mode;
        let visible = mode == GiMode::Probes;
        self.scene
            .get_mut(self.grid)
            .map_err(|err| js_err(err.to_string()))?
            .visible = visible;
        if mode == GiMode::Probes && self.bake_ms == 0.0 {
            self.bake()?;
        }
        Ok(())
    }

    /// Rebake the probe grid at the current light.
    ///
    /// # Errors
    ///
    /// A string when the bake fails.
    pub fn bake(&mut self) -> Result<(), JsValue> {
        let start = now_ms();
        self.scene
            .get_mut(self.grid)
            .map_err(|err| js_err(err.to_string()))?
            .visible = true;
        light_probe_grid::bake(
            &mut self.baker,
            &self.renderer,
            &mut self.scene,
            self.grid,
            BakeOptions {
                cubemap_size: 8,
                near: 0.08,
                far: 16.0,
                bounces: 2,
                ..Default::default()
            },
        )
        .map_err(|err| js_err(err.to_string()))?;
        self.scene
            .get_mut(self.grid)
            .map_err(|err| js_err(err.to_string()))?
            .visible = self.mode == GiMode::Probes;
        self.bake_ms = now_ms() - start;
        self.last_bake_intensity = room::light_pose(self.time).2;
        self.probe_bytes = probe_atlas_bytes(7, 4, 6);
        Ok(())
    }

    /// Hold a named viewpoint. Empty name resumes the path.
    #[wasm_bindgen(js_name = setViewpoint)]
    pub fn set_viewpoint(&mut self, name: &str) {
        if name.is_empty() {
            self.frozen = None;
            return;
        }
        if let Some(view) = path::named(name) {
            self.frozen = Some((view.name, view.eye, view.target));
        }
    }

    /// Play or pause the camera path and the moving light.
    #[wasm_bindgen(js_name = setPlaying)]
    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    /// JSON status for the HUD and the benchmark script.
    pub fn status(&self) -> String {
        let software = matches!(self.adapter_kind.as_str(), "Cpu" | "Other")
            || self.adapter.to_lowercase().contains("swiftshader")
            || self.adapter.to_lowercase().contains("llvmpipe");
        format!(
            "{{\"mode\":\"{}\",\"adapter\":\"{}\",\"deviceType\":\"{}\",\"software\":{},\"cpuMs\":{:.3},\"gpuMs\":{:.3},\"bakeMs\":{:.3},\"frames\":{},\"memoryBytes\":{},\"probeBytes\":{},\"ssgiBytes\":{},\"threeRs\":\"{}\",\"time\":{:.3},\"playing\":{}}}",
            self.mode.as_str(),
            escape(&self.adapter),
            self.adapter_kind,
            software,
            self.cpu_ms,
            self.gpu_ms,
            self.bake_ms,
            self.frames,
            self.memory_bytes(),
            self.probe_bytes,
            self.ssgi.memory_bytes(),
            THREE_RS_REV,
            self.time,
            self.playing
        )
    }

    /// Record a GPU completion sample from the page, in milliseconds.
    #[wasm_bindgen(js_name = setGpuMs)]
    pub fn set_gpu_ms(&mut self, gpu_ms: f64) {
        self.gpu_ms = gpu_ms;
    }

    /// Read the last presented colour target. Headless canvas screenshots can
    /// stay blank when the swapchain does not show; this reads the rendered
    /// texture instead. The first eight bytes are width and height.
    ///
    /// # Errors
    ///
    /// A string when the target cannot be copied or mapped.
    pub async fn readback(&mut self) -> Result<Vec<u8>, JsValue> {
        self.draw_frame()?;
        if self.mode == GiMode::Ssgi {
            self.ssgi.blit_to(
                &self.renderer,
                self.ssgi.composite_view(),
                &self.beauty.view,
            );
        }
        let reader = three_rs_wasm::readback::RgbaReadback::new(
            &self.renderer,
            self.beauty.width,
            self.beauty.height,
        )
        .map_err(|err| js_err(err.to_string()))?;
        reader
            .begin(&self.renderer, &self.beauty, 0)
            .map_err(|err| js_err(err.to_string()))?;
        for _ in 0..200 {
            if let Some(result) = reader.take() {
                let mut pixels = result.map_err(|err| js_err(err.to_string()))?;
                let mut out = Vec::with_capacity(pixels.len() + 8);
                out.extend_from_slice(&self.beauty.width.to_le_bytes());
                out.extend_from_slice(&self.beauty.height.to_le_bytes());
                out.append(&mut pixels);
                return Ok(out);
            }
            wait_ms(16).await;
        }
        Err(js_err("readback timed out"))
    }
}

impl CompareApp {
    fn apply_scene(&mut self) -> Result<(), JsValue> {
        let (eye, target) = if let Some((_, eye, target)) = self.frozen {
            (eye, target)
        } else {
            path::sample(self.time)
        };
        {
            let node = self
                .scene
                .get_mut(self.camera)
                .map_err(|err| js_err(err.to_string()))?;
            node.position = Vector3::new(f64::from(eye[0]), f64::from(eye[1]), f64::from(eye[2]));
        }
        self.scene
            .look_at(
                self.camera,
                Vector3::new(
                    f64::from(target[0]),
                    f64::from(target[1]),
                    f64::from(target[2]),
                ),
            )
            .map_err(|err| js_err(err.to_string()))?;

        let (pos, color, intensity) = room::light_pose(self.time);
        {
            let node = self
                .scene
                .get_mut(self.light)
                .map_err(|err| js_err(err.to_string()))?;
            node.position = Vector3::new(f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2]));
            if let NodeKind::Light(Light::Point {
                color: light_color,
                intensity: light_intensity,
                ..
            }) = &mut node.kind
            {
                *light_color = Color::linear(
                    f64::from(color[0]),
                    f64::from(color[1]),
                    f64::from(color[2]),
                );
                *light_intensity = f64::from(intensity);
            }
        }
        let (mpos, msize) = room::mover_pose(self.time);
        {
            let node = self
                .scene
                .get_mut(self.mover)
                .map_err(|err| js_err(err.to_string()))?;
            node.position =
                Vector3::new(f64::from(mpos[0]), f64::from(mpos[1]), f64::from(mpos[2]));
            node.scale = Vector3::new(
                f64::from(msize[0]),
                f64::from(msize[1]),
                f64::from(msize[2]),
            );
        }
        if self.mode == GiMode::Probes
            && (intensity - self.last_bake_intensity).abs() > 8.0
            && self.frames.is_multiple_of(45)
        {
            self.bake()?;
        }
        Ok(())
    }

    fn draw_frame(&mut self) -> Result<(), JsValue> {
        let frame = self
            .surface
            .get_current_texture()
            .map_err(|err| js_err(err.to_string()))?;
        if self.mode != GiMode::Ssgi && self.beauty.alias_color(&frame.texture).is_ok() {
            let drawn = self
                .renderer
                .render(&mut self.scene, self.camera, &self.beauty)
                .map_err(|err| js_err(err.to_string()));
            self.beauty.restore_color();
            drawn?;
            frame.present();
            return Ok(());
        }
        self.beauty.restore_color();
        self.renderer
            .render(&mut self.scene, self.camera, &self.beauty)
            .map_err(|err| js_err(err.to_string()))?;

        if self.mode == GiMode::Ssgi {
            self.draw_normals()?;
            let cameras = self.camera_matrices()?;
            let depth = self
                .beauty
                .depth_view
                .as_ref()
                .ok_or_else(|| js_err("beauty target has no depth"))?;
            self.ssgi.resolve(
                &self.renderer,
                crate::ssgi::SsgiInputs {
                    beauty: &self.beauty.view,
                    depth,
                    normals: &self.normals.view,
                    inv_proj: cameras.inv_proj,
                    proj: cameras.proj,
                    view: cameras.view,
                },
            );
        } else {
            self.ssgi.blit(&self.renderer, &self.beauty.view);
        }

        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.configuration.format.add_srgb_suffix()),
            ..Default::default()
        });
        self.ssgi.present(&self.renderer, &view);
        frame.present();
        Ok(())
    }

    fn draw_normals(&mut self) -> Result<(), JsValue> {
        for (node, _) in &self.meshes {
            if let NodeKind::Mesh(mesh) = &mut self
                .scene
                .get_mut(*node)
                .map_err(|err| js_err(err.to_string()))?
                .kind
            {
                mesh.materials = vec![Arc::clone(&self.normal_material)];
            }
        }
        let result = self
            .renderer
            .render(&mut self.scene, self.camera, &self.normals)
            .map_err(|err| js_err(err.to_string()));
        for (node, material) in &self.meshes {
            if let NodeKind::Mesh(mesh) = &mut self
                .scene
                .get_mut(*node)
                .map_err(|err| js_err(err.to_string()))?
                .kind
            {
                mesh.materials = vec![Arc::clone(material)];
            }
        }
        result
    }

    fn camera_matrices(&mut self) -> Result<CameraMatrices, JsValue> {
        self.scene.update().map_err(|err| js_err(err.to_string()))?;
        let node = self
            .scene
            .get(self.camera)
            .map_err(|err| js_err(err.to_string()))?;
        let proj = match &node.kind {
            NodeKind::Camera(camera) => camera
                .projection_matrix()
                .map_err(|err| js_err(err.to_string()))?,
            _ => return Err(js_err("camera node")),
        };
        let view = node.matrix_world.inverse();
        let inv_proj = proj.inverse();
        Ok(CameraMatrices {
            inv_proj: mat4(inv_proj),
            proj: mat4(proj),
            view: mat4(view),
        })
    }

    fn memory_bytes(&self) -> u64 {
        let px = u64::from(self.configuration.width) * u64::from(self.configuration.height);
        let beauty = px * (4 + 4);
        beauty + self.ssgi.memory_bytes() + self.probe_bytes
    }
}

struct CameraMatrices {
    inv_proj: [f32; 16],
    proj: [f32; 16],
    view: [f32; 16],
}

fn spawn_box(
    scene: &mut Scene,
    _renderer: &Renderer,
    prim: BoxPrim,
) -> Result<(Object3D, Arc<Material>), JsValue> {
    let geometry = Arc::new(
        BoxGeometry::build(
            f64::from(prim.size[0]),
            f64::from(prim.size[1]),
            f64::from(prim.size[2]),
        )
        .map_err(|err| js_err(err.to_string()))?,
    );
    let mut standard = MeshStandardMaterial::default();
    standard.properties.color = Color::from_hex(prim.color);
    standard.roughness = 0.92;
    standard.metalness = 0.0;
    let material = Arc::new(Material::Standard(standard));
    let node = scene.insert(NodeKind::Mesh(Mesh::new(
        Arc::clone(&geometry) as Arc<BufferGeometry>,
        Arc::clone(&material),
    )));
    {
        let object = scene.get_mut(node).map_err(|err| js_err(err.to_string()))?;
        object.position = Vector3::new(
            f64::from(prim.center[0]),
            f64::from(prim.center[1]),
            f64::from(prim.center[2]),
        );
        object.cast_shadow = prim.shadow;
        object.receive_shadow = prim.shadow;
    }
    Ok((node, material))
}

async fn wait_ms(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

fn canvas_pixels(canvas: &HtmlCanvasElement) -> (u32, u32) {
    let width = canvas.client_width().max(1) as u32;
    let height = canvas.client_height().max(1) as u32;
    (width.min(1600), height.min(900))
}

fn probe_atlas_bytes(nx: u32, ny: u32, nz: u32) -> u64 {
    // RGBA16F, seven SH slices, one padding texel around each axis.
    u64::from(nx) * u64::from(ny) * u64::from(7 * (nz + 2)) * 8
}

fn mat4(m: Matrix4) -> [f32; 16] {
    m.to_cols_array().map(|v| v as f32)
}

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|perf| perf.now())
        .unwrap_or(0.0)
}

fn set_gallery_ui() {
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(&window, &"galleryUi".into(), &JsValue::TRUE);
    }
}

fn js_err(message: impl Into<String>) -> JsValue {
    JsValue::from_str(&message.into())
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}
