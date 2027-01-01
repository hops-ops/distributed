//! WebGPU canvas, `three-rs-wasm` scene and frame loop.
//!
//! Browser geometry handles are not `Send`; the scene API still takes
//! `Arc`, matching `three-rs-wasm`'s wasm allowance.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use three_rs_wasm::attribute::BufferAttribute;
use three_rs_wasm::camera::{Camera, PerspectiveCamera};
use three_rs_wasm::geometry::{Attribute, BoxGeometry, BufferGeometry, SphereGeometry};
use three_rs_wasm::material::{Material, MeshStandardMaterial};
use three_rs_wasm::math::{Color, Quaternion, Vector3};
use three_rs_wasm::render_target::{RenderTarget, RenderTargetOptions};
use three_rs_wasm::renderer::Renderer;
use three_rs_wasm::scene::{Light, Mesh, NodeKind, Object3D, Scene};
use three_rs_wasm::shader::ShaderProgram;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, PointerEvent, WheelEvent};

use crate::camera::CameraRig;
use crate::config::RendererConfig;
use crate::input::OrbitInput;
use crate::material::MaterialDesc;
use crate::math::Vec3;
use crate::mesh::MeshData;
use crate::scene::Transform;
use crate::THREE_RS_REV;

mod optics;
pub use optics::PreparedTransport;
mod photo;
mod temporal;

/// Stage tags for GPU timers. With no listener the render loop stays in Wasm.
#[derive(Default)]
struct PassLabels(Option<js_sys::Function>);

impl PassLabels {
    fn mark(&self, name: &str) {
        if let Some(report) = &self.0 {
            let _ = report.call1(&JsValue::UNDEFINED, &JsValue::from_str(name));
        }
    }
}
pub mod visibility;

/// GPU / scene failure as a string the page can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuError(pub String);

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GpuError {}

impl From<String> for GpuError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

/// Handle into the live `three-rs-wasm` scene.
pub type GpuNode = Object3D;

/// Pose used when spawning a mesh. Yaw is around three-rs Y.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// Translation.
    pub position: Vec3,
    /// Scale.
    pub scale: Vec3,
    /// Yaw radians.
    pub yaw: f64,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            scale: Vec3::ONE,
            yaw: 0.0,
        }
    }
}

impl From<Transform> for Pose {
    fn from(transform: Transform) -> Self {
        Self {
            position: transform.position,
            scale: transform.scale,
            yaw: 0.0,
        }
    }
}

/// Whether a frame needs to sample earlier draws from the same scene.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CanvasOutput {
    /// Resolve straight into the canvas. Only for single-pass scenes.
    Direct,
    /// Preserve color and depth across viewport snapshots and transmission passes.
    Retained,
}

/// Optional half-resolution reflection samples, aligned to even scene pixels.
/// The transport reconstructs them together with its sky and probe fallback.
pub struct ReflectionFrame<'a> {
    /// Denoised (or explicitly raw) scene-linear radiance.
    pub radiance: &'a wgpu::Texture,
    /// Current unfiltered radiance with screen-hit confidence in alpha.
    pub raw: &'a wgpu::Texture,
    /// World-space normal and linear depth of each receiving surface.
    pub surface: &'a wgpu::Texture,
}

/// Optional lighting pass on resolved HDR colour and scene depth, before
/// exposure and bloom. The matrix is the camera's world transform.
pub trait PhotoPass {
    /// Offset of the drawn depth sample in UV space, relative to the
    /// unjittered camera passed to `apply`. Zero for non-temporal draws.
    fn set_depth_jitter(&mut self, _offset: [f32; 2]) {}

    /// When supplied, transport samples these rays instead of tracing its own.
    fn reflection_frame(&self) -> Option<ReflectionFrame<'_>> {
        None
    }

    /// # Errors
    ///
    /// Return a GPU error if the frame cannot be processed.
    fn apply(
        &mut self,
        renderer: &Renderer,
        frame: &RenderTarget,
        camera: &PerspectiveCamera,
        world: three_rs_wasm::math::Matrix4,
    ) -> Result<(), GpuError>;
}

/// Mounted WebGPU renderer. Games keep one of these for the page lifetime.
pub struct GpuApp {
    canvas: HtmlCanvasElement,
    max_pixels: Option<u32>,
    display_override: Option<([u32; 2], f64)>,
    css_size: (f64, f64),
    renderer: Rc<Renderer>,
    surface: wgpu::Surface<'static>,
    configuration: wgpu::SurfaceConfiguration,
    target: RenderTarget,
    photo: Option<photo::Photo>,
    cinematic_exposure: Option<f32>,
    lighting_pass: Option<Box<dyn PhotoPass>>,
    shot: crate::film::Shot,
    transport: Option<optics::Transport>,
    labels: PassLabels,
    temporal: Option<temporal::Temporal>,
    temporal_display: Option<RenderTarget>,
    retained_frame: bool,
    scene: Scene,
    camera_node: Object3D,
    box_geom: Arc<BufferGeometry>,
    sphere_geom: Arc<BufferGeometry>,
    materials: HashMap<u32, Arc<Material>>,
    camera: CameraRig,
    input: OrbitInput,
    follow: Vec3,
    frames: u32,
    hemi: Object3D,
    sun: Object3D,
    device: String,
}

// A different shadow size or layer count can replace the atlas during
// either a world draw or an auxiliary draw. Cached material bind groups
// can otherwise keep several obsolete depth arrays alive per scene.
fn render_scene(
    renderer: &Renderer,
    scene: &mut Scene,
    camera: GpuNode,
    target: &RenderTarget,
) -> Result<(), GpuError> {
    let previous = renderer.shadow_atlas();
    let result = renderer.render(scene, camera, target);
    // three-rs submits its passes before returning. Already submitted work
    // can finish safely. A pass without casters keeps the current atlas.
    if let Some(old) = previous.filter(|old| renderer.shadow_atlas().as_ref() != Some(old)) {
        old.destroy();
    }
    result.map_err(|err| GpuError(err.to_string()))
}

impl GpuApp {
    /// Open a WebGPU device on `canvas` and an empty scene. Fails when the
    /// browser has no WebGPU adapter (`three-rs-wasm` has no WebGL2 fallback).
    ///
    /// # Errors
    ///
    /// [`GpuError`] naming the adapter, surface or shader failure.
    pub async fn mount(
        canvas: HtmlCanvasElement,
        config: RendererConfig,
    ) -> Result<Self, GpuError> {
        Self::mount_with_pixel_limit(canvas, config, None).await
    }

    /// Mount with an optional backing pixel ceiling. CSS dimensions, input
    /// coordinates and camera projection still span the full visible canvas.
    ///
    /// # Errors
    ///
    /// See [`Self::mount`].
    pub async fn mount_with_pixel_limit(
        canvas: HtmlCanvasElement,
        config: RendererConfig,
        max_pixels: Option<u32>,
    ) -> Result<Self, GpuError> {
        Self::mount_adaptive(canvas, config, max_pixels, || false).await
    }

    /// Like [`Self::mount_with_pixel_limit`]. The callback runs once, after
    /// the canvas knows its actual device. Return true to use a local exposure
    /// and glow filter instead of building a multi-resolution photo pyramid.
    /// Other settings, including the depth and sample count, are preserved.
    ///
    /// # Errors
    ///
    /// See [`Self::mount`].
    pub async fn mount_adaptive(
        canvas: HtmlCanvasElement,
        config: RendererConfig,
        max_pixels: Option<u32>,
        compact_photo: impl FnOnce() -> bool,
    ) -> Result<Self, GpuError> {
        let mode = config.temporal;
        Self::mount_with_sampling(canvas, config, max_pixels, || (compact_photo(), mode)).await
    }

    /// Select compact photography and temporal sampling on the actual device,
    /// after configuring the canvas but before allocating scene attachments.
    /// The returned sampling mode overrides [`RendererConfig::temporal`].
    ///
    /// # Errors
    ///
    /// See [`Self::mount`].
    pub async fn mount_with_sampling(
        canvas: HtmlCanvasElement,
        mut config: RendererConfig,
        max_pixels: Option<u32>,
        sampling: impl FnOnce() -> (bool, crate::TemporalMode),
    ) -> Result<Self, GpuError> {
        config.validate().map_err(|err| GpuError(err.to_string()))?;
        console_error_panic_hook::set_once();
        let (css_size, (width, height)) = canvas_size(&canvas, max_pixels);
        canvas.set_width(width);
        canvas.set_height(height);
        let renderer = Renderer::new().await.map_err(|err| {
            GpuError(format!(
                "WebGPU adapter unavailable ({err}). three-rs-wasm has no WebGL2 fallback"
            ))
        })?;
        let device = adapter_label(&renderer.adapter);
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..Default::default()
        });
        // Both canvas interfaces expose the same width and height setters.
        // A transferred canvas has no DOM layout or pointer capture.
        let surface_target = match canvas.dyn_ref::<web_sys::OffscreenCanvas>() {
            Some(target) => wgpu::SurfaceTarget::OffscreenCanvas(target.clone()),
            None => wgpu::SurfaceTarget::Canvas(canvas.clone()),
        };
        let surface = instance
            .create_surface(surface_target)
            .map_err(|err| GpuError(err.to_string()))?;
        let mut configuration = surface
            .get_default_config(&renderer.adapter, width, height)
            .ok_or_else(|| GpuError("WebGPU canvas surface is unavailable".to_owned()))?;
        configuration.usage |= wgpu::TextureUsages::COPY_DST;
        let shown_format = if config.srgb {
            configuration.view_formats = vec![configuration.format.add_srgb_suffix()];
            configuration.format.add_srgb_suffix()
        } else {
            configuration.format
        };
        surface.configure(&renderer.device, &configuration);
        let (compact, mode) = sampling();
        config.temporal = mode;
        let temporal = config.temporal != crate::TemporalMode::Off;
        let [scene_width, scene_height] = config.temporal.scene_size([width, height]);
        let mut target = RenderTarget::with_options(
            &renderer.device,
            scene_width,
            scene_height,
            RenderTargetOptions {
                samples: if temporal { 1 } else { config.samples.max(1) },
                format: if config.photographic || temporal {
                    photo::FORMAT
                } else {
                    shown_format
                },
                // The sRGB view format encodes once. Encoding in the shader as
                // well would bake sRGB into an sRGB target.
                encode_srgb: false,
                ..Default::default()
            },
        )
        .map_err(|err| GpuError(err.to_string()))?;
        target.set_canvas(true);
        let photo = if config.photographic {
            Some(photo::Photo::new(&renderer, &target, shown_format, temporal, compact).await?)
        } else {
            None
        };

        let temporal_display = if temporal && !config.photographic {
            Some(
                RenderTarget::with_options(
                    &renderer.device,
                    width,
                    height,
                    RenderTargetOptions {
                        format: shown_format,
                        depth_buffer: false,
                        ..Default::default()
                    },
                )
                .map_err(|err| GpuError(err.to_string()))?,
            )
        } else {
            None
        };
        let temporal = if temporal {
            Some(temporal::Temporal::new(&renderer, &target, config.temporal, shown_format).await?)
        } else {
            None
        };

        let mut scene = Scene::new();
        scene.background = Color::from_hex(config.background);
        let camera_node = scene.insert(NodeKind::Camera(Camera::Perspective(PerspectiveCamera {
            aspect: (width as f64) / (height as f64),
            fov: config.fov,
            near: config.near,
            far: config.far,
            ..Default::default()
        })));
        let lighting = config.lighting;
        let hemi = scene.insert(NodeKind::Light(Light::Hemisphere {
            sky: Color::from_hex(lighting.sky),
            ground: Color::from_hex(lighting.ground),
            intensity: lighting.hemi_intensity,
        }));
        scene
            .get_mut(hemi)
            .map_err(|err| GpuError(err.to_string()))?
            .position = Vector3::Y;
        let sun = scene.insert(NodeKind::Light(Light::Directional {
            color: Color::from_hex(lighting.sun_color),
            intensity: lighting.sun_intensity,
            target: to_three(lighting.sun_target),
        }));
        scene
            .get_mut(sun)
            .map_err(|err| GpuError(err.to_string()))?
            .position = to_three(lighting.sun_position);

        let box_geom =
            Arc::new(BoxGeometry::build(1.0, 1.0, 1.0).map_err(|err| GpuError(err.to_string()))?);
        let sphere_geom =
            Arc::new(SphereGeometry::build(0.5, 12, 8).map_err(|err| GpuError(err.to_string()))?);

        let camera = CameraRig::from_config(&config);
        let follow = camera.follow();
        Ok(Self {
            canvas,
            max_pixels,
            display_override: None,
            css_size,
            renderer: Rc::new(renderer),
            surface,
            configuration,
            target,
            photo,
            cinematic_exposure: None,
            lighting_pass: None,
            transport: None,
            shot: crate::film::Film::default().compile_for_adapter(temporal.is_some(), compact),
            labels: PassLabels::default(),
            temporal,
            temporal_display,
            scene,
            camera_node,
            box_geom,
            sphere_geom,
            materials: HashMap::new(),
            camera,
            input: OrbitInput::new(),
            follow,
            frames: 0,
            retained_frame: false,
            hemi,
            sun,
            device,
        })
    }

    /// Camera rig.
    #[must_use]
    pub fn camera(&self) -> &CameraRig {
        &self.camera
    }

    /// Mutable camera rig.
    pub fn camera_mut(&mut self) -> &mut CameraRig {
        &mut self.camera
    }

    /// Orbit drag state.
    pub fn input_mut(&mut self) -> &mut OrbitInput {
        &mut self.input
    }

    /// Follow point in three-rs Y-up.
    pub fn set_follow(&mut self, follow: Vec3) {
        self.follow = follow;
        self.camera.set_follow(follow);
    }

    /// Label groups of GPU passes for an optional asynchronous profiler.
    /// Called synchronously during a draw. The callback must not re-enter the scene.
    pub fn set_pass_listener(&mut self, report: Option<js_sys::Function>) {
        self.labels = PassLabels(report);
    }

    /// Frames presented so far.
    #[must_use]
    pub fn frames(&self) -> u32 {
        self.frames
    }

    /// Adapter backend, name and device type recorded at mount.
    #[must_use]
    pub fn device_info(&self) -> &str {
        &self.device
    }

    /// HUD line naming the pin, the adapter and the frame counter.
    #[must_use]
    pub fn info(&self) -> String {
        format!(
            "three-rs-wasm {THREE_RS_REV} · wgpu 26 {} (vendor depthSlice patch not applied) · frame {}",
            self.device, self.frames
        )
    }

    /// Insert an empty group at the scene root.
    pub fn insert_group(&mut self) -> GpuNode {
        self.scene.insert(NodeKind::Group)
    }

    /// Name a node.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn set_name(&mut self, node: GpuNode, name: impl Into<String>) -> Result<(), GpuError> {
        self.scene
            .get_mut(node)
            .map_err(|err| GpuError(err.to_string()))?
            .name = name.into();
        Ok(())
    }

    /// Set position.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn set_position(&mut self, node: GpuNode, position: Vec3) -> Result<(), GpuError> {
        self.scene
            .get_mut(node)
            .map_err(|err| GpuError(err.to_string()))?
            .position = to_three(position);
        Ok(())
    }

    /// Set scale.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn set_scale(&mut self, node: GpuNode, scale: Vec3) -> Result<(), GpuError> {
        self.scene
            .get_mut(node)
            .map_err(|err| GpuError(err.to_string()))?
            .scale = to_three(scale);
        Ok(())
    }

    /// Yaw around three-rs Y.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn set_yaw(&mut self, node: GpuNode, yaw: f64) -> Result<(), GpuError> {
        self.scene
            .get_mut(node)
            .map_err(|err| GpuError(err.to_string()))?
            .quaternion = Quaternion::from_rotation_y(yaw);
        Ok(())
    }

    /// Show or hide a node.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn set_visible(&mut self, node: GpuNode, visible: bool) -> Result<(), GpuError> {
        self.scene
            .get_mut(node)
            .map_err(|err| GpuError(err.to_string()))?
            .visible = visible;
        Ok(())
    }

    /// Parent `child` under `parent`.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when a handle is stale or parenting would cycle.
    pub fn add(&mut self, parent: GpuNode, child: GpuNode) -> Result<(), GpuError> {
        self.scene
            .add(parent, child)
            .map_err(|err| GpuError(err.to_string()))
    }

    /// Dispose a node and its descendants.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn dispose(&mut self, node: GpuNode) -> Result<(), GpuError> {
        self.scene
            .dispose(node)
            .map_err(|err| GpuError(err.to_string()))
    }

    /// Unit box, tinted `color`.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the parent handle is stale.
    pub fn spawn_box(
        &mut self,
        parent: GpuNode,
        color: u32,
        pose: Pose,
    ) -> Result<GpuNode, GpuError> {
        self.spawn(parent, Arc::clone(&self.box_geom), color, pose)
    }

    /// Unit-diameter sphere, tinted `color`.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the parent handle is stale.
    pub fn spawn_sphere(
        &mut self,
        parent: GpuNode,
        color: u32,
        pose: Pose,
    ) -> Result<GpuNode, GpuError> {
        self.spawn(parent, Arc::clone(&self.sphere_geom), color, pose)
    }

    /// Upload `mesh` and parent it under `parent`.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when geometry upload or parenting fails.
    pub fn spawn_mesh(
        &mut self,
        parent: GpuNode,
        mesh: &MeshData,
        color: u32,
        pose: Pose,
    ) -> Result<GpuNode, GpuError> {
        let geometry = Arc::new(buffer_from_mesh(mesh)?);
        self.spawn(parent, geometry, color, pose)
    }

    /// Live scene.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// Mutable live scene.
    pub fn scene_mut(&mut self) -> &mut Scene {
        &mut self.scene
    }

    /// three-rs renderer (device, adapter, blit). Its shadow atlas belongs
    /// to the app. Reacquire it after a draw that can replace the atlas.
    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// Canvas this app mounted.
    pub fn canvas(&self) -> &HtmlCanvasElement {
        &self.canvas
    }

    /// Perspective camera node.
    #[must_use]
    pub fn camera_node(&self) -> Object3D {
        self.camera_node
    }

    /// Hemisphere light node.
    #[must_use]
    pub fn hemi_node(&self) -> Object3D {
        self.hemi
    }

    /// Directional sun node.
    #[must_use]
    pub fn sun_node(&self) -> Object3D {
        self.sun
    }

    /// Current drawing-buffer size.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.configuration.width, self.configuration.height)
    }

    /// Canvas size in CSS pixels at the last resize check. Overlay projection
    /// can reuse it without forcing layout after every DOM write.
    #[must_use]
    pub fn css_size(&self) -> (f64, f64) {
        self.css_size
    }

    /// Colour format of the finished picture, which a pass of
    /// [`Self::present_with`] draws on.
    #[must_use]
    pub fn target_format(&self) -> wgpu::TextureFormat {
        self.drawn().texture.format()
    }

    /// Sample count of the original scene depth. Temporal modes use one
    /// sample per input pixel, even when the display is larger.
    #[must_use]
    pub fn depth_samples(&self) -> u32 {
        self.target.options.samples
    }

    /// Compile a custom output shader against this device.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the shader fails to compile.
    pub async fn compile_output_shader(&self, source: &str) -> Result<ShaderProgram, GpuError> {
        ShaderProgram::with_output(&self.renderer, source)
            .await
            .map_err(|err| GpuError(err.to_string()))
    }

    /// Upload indexed mesh data.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when attributes or normals cannot be built.
    pub fn upload_mesh(&self, mesh: &MeshData) -> Result<BufferGeometry, GpuError> {
        buffer_from_mesh(mesh)
    }

    /// Parent a mesh with an explicit material.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the parent handle is stale.
    pub fn spawn_with_material(
        &mut self,
        parent: GpuNode,
        geometry: Arc<BufferGeometry>,
        material: Arc<Material>,
        pose: Pose,
    ) -> Result<GpuNode, GpuError> {
        let handle = self
            .scene
            .insert(NodeKind::Mesh(Mesh::new(geometry, material)));
        self.scene
            .add(parent, handle)
            .map_err(|err| GpuError(err.to_string()))?;
        let node = self
            .scene
            .get_mut(handle)
            .map_err(|err| GpuError(err.to_string()))?;
        node.position = to_three(pose.position);
        node.scale = to_three(pose.scale);
        node.quaternion = Quaternion::from_rotation_y(pose.yaw);
        Ok(handle)
    }

    /// Aim `node` at `target`.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the handle is stale.
    pub fn look_at(&mut self, node: GpuNode, target: Vec3) -> Result<(), GpuError> {
        self.scene
            .look_at(node, to_three(target))
            .map_err(|err| GpuError(err.to_string()))
    }

    /// Adjust the backing resolution on the next resize or present.
    /// Pass `None` to follow the full display density again.
    pub fn set_pixel_limit(&mut self, max_pixels: Option<u32>) {
        self.max_pixels = max_pixels;
    }

    /// Render for a specific logical size and device pixel ratio, for
    /// example when replaying a view on a different monitor. The pixel
    /// limit still applies. Pass `None` to resume following the canvas.
    pub fn set_display_override(&mut self, display: Option<([u32; 2], f64)>) {
        self.display_override = display;
    }

    /// Match the drawing buffer to the canvas or overridden display size.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the target cannot be resized.
    pub fn resize_to_canvas(&mut self) -> Result<(), GpuError> {
        self.resize()
    }

    /// Resize if needed, draw the current camera and present. The caller
    /// places the camera first.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the device rejects the frame.
    pub fn present(&mut self) -> Result<(), GpuError> {
        self.present_with(|_, _| {})
    }

    /// Present with an optional pass over the finished picture, the developed one
    /// of a photographic app. The callback runs before the display blit, on the
    /// same device and queue.
    /// This lets a game composite a cockpit or a view weapon with independent
    /// depth without putting foreground geometry in world-space culling.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the device rejects the frame.
    pub fn present_with(
        &mut self,
        pass: impl FnOnce(&Renderer, &RenderTarget),
    ) -> Result<(), GpuError> {
        self.resize()?;
        self.present_resized_with(pass)
    }

    /// Render the scene into an auxiliary target with the specified camera.
    /// Neither the surface nor the presentation counter is touched.
    ///
    /// # Errors
    ///
    /// [`GpuError`] for a stale camera or a device error.
    pub fn render_to(&mut self, camera: GpuNode, target: &RenderTarget) -> Result<(), GpuError> {
        render_scene(&self.renderer, &mut self.scene, camera, target)
    }

    /// Read the last composited frame, preserving the game camera and passes.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the target cannot be copied.
    pub fn read_presented(&self) -> Result<PendingReadback, GpuError> {
        begin_target_copy(&self.renderer, self.drawn())
    }

    /// Resize if needed, place the camera, draw and present.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the device rejects the frame.
    pub fn render(&mut self) -> Result<(), GpuError> {
        self.resize()?;
        self.place_camera()?;
        self.present_resized(CanvasOutput::Retained)
    }

    /// Draw the current camera and copy the offscreen colour target to CPU
    /// pixels. Canvas screenshots can stay blank when the swapchain does not
    /// present; this reads the rendered target instead.
    ///
    /// The first eight bytes are width and height, little-endian, then
    /// tightly packed RGBA8.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the target cannot be copied or mapped.
    pub fn begin_readback(&mut self) -> Result<PendingReadback, GpuError> {
        self.resize()?;
        self.place_camera()?;
        self.retained_frame = false;
        self.begin_presented_readback()
    }

    /// Capture the presented view for games that place their own camera.
    /// Copy a retained colour target as-is. A direct resolve used the
    /// canvas, so replay that view into the owned target without changing
    /// the camera or advancing the scene.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the draw or copy fails.
    pub fn begin_presented_readback(&mut self) -> Result<PendingReadback, GpuError> {
        if !self.retained_frame {
            self.target.restore_color();
            self.draw(false)?;
        }
        begin_target_copy(&self.renderer, self.drawn())
    }

    /// Install or remove a lighting pass for photographic frames.
    pub fn set_photo_pass(&mut self, pass: Option<Box<dyn PhotoPass>>) {
        self.lighting_pass = pass;
    }

    /// Select the scene-linear cinematic finish and its current eye gain.
    /// Scene materials write linear radiance to the photographic target.
    /// The composed scene fills the canvas and develops to opaque RGBA.
    /// `None` retains the original display-palette finish.
    pub fn set_cinematic_exposure(&mut self, gain: Option<f32>) {
        self.cinematic_exposure = gain.filter(|_| self.photo.is_some());
    }

    /// Whether the scene is authored for a single scene-linear display transform.
    pub fn cinematic(&self) -> bool {
        self.cinematic_exposure.is_some()
    }

    fn draw(&mut self, present: bool) -> Result<(), GpuError> {
        let size = [self.target.width, self.target.height];
        let output = [self.configuration.width, self.configuration.height];
        // An inspection can retire the previous sample's HDR input. Only
        // preview motion when the current draw also produces its vectors.
        let sample_temporal = present && self.shot.film.inspect == crate::film::Inspection::Final;
        let sample = self
            .temporal
            .as_ref()
            .filter(|_| sample_temporal)
            .map(|pass| pass.jitter(&mut self.scene, self.camera_node, size))
            .transpose()?;
        self.labels.mark("World");
        let draw = render_scene(
            &self.renderer,
            &mut self.scene,
            self.camera_node,
            &self.target,
        );
        if let Some(sample) = &sample {
            sample.restore(&mut self.scene, self.camera_node)?;
        }
        draw?;
        let camera = self
            .scene
            .get(self.camera_node)
            .map_err(|err| GpuError(err.to_string()))?;
        let depth_jitter = sample
            .as_ref()
            .map_or([0.; 2], temporal::Sample::depth_uv_offset);
        if let (Some(pass), Some(_), NodeKind::Camera(Camera::Perspective(lens))) =
            (&mut self.lighting_pass, &self.photo, &camera.kind)
        {
            self.labels.mark("Rays");
            pass.set_depth_jitter(depth_jitter);
            pass.apply(&self.renderer, &self.target, lens, camera.matrix_world)?;
        }
        let early_contacts = self.shot.early_contacts()
            && (sample.is_some() || self.shot.has(crate::film::Pass::Surface));
        let exposure = if let NodeKind::Camera(Camera::Perspective(camera)) = &camera.kind {
            Some(photo::Exposure {
                renderer: &self.renderer,
                shot: &self.shot,
                camera,
                fog: self.scene.fog.as_ref(),
                labels: &self.labels,
                scene: &self.target,
                depth_jitter,
                cinematic_exposure: self.cinematic_exposure,
                early_contacts,
            })
        } else {
            None
        };
        if let (Some(photo), Some(view)) = (&mut self.photo, &exposure) {
            photo.stages.prepare(&mut photo.pool, view, output)?;
        }
        if let (Some(pass), Some(photo), NodeKind::Camera(Camera::Perspective(lens))) =
            (&mut self.transport, &self.photo, &camera.kind)
        {
            pass.compose(optics::View {
                renderer: &self.renderer,
                scene: &self.scene,
                lens,
                jitter: depth_jitter,
                early_contacts,
                external: self
                    .lighting_pass
                    .as_ref()
                    .and_then(|pass| pass.reflection_frame()),
                camera: self.camera_node,
                sun: self.sun,
                target: &self.target,
                pool: &photo.pool,
                shot: &self.shot,
                labels: &self.labels,
            })?;
        }
        let photo = self.photo.as_mut().map(|p| (&p.pool, &mut p.stages));
        let radiance = match photo {
            Some((pool, _)) if self.shot.has(crate::film::Pass::Surface) || early_contacts => {
                pool.get(&self.shot, crate::film::Image::Illuminated)
            }
            _ => &self.target,
        };
        let (frame, coverage) = match (&mut self.temporal, sample) {
            (Some(pass), Some(sample)) => {
                self.labels.mark("Temporal");
                let (resolved, mask) = pass.resolve(
                    &self.renderer,
                    (&self.scene, self.camera_node),
                    sample,
                    radiance,
                    &self.target,
                    output,
                )?;
                (resolved, Some(mask))
            }
            (Some(pass), None) => {
                let still = pass.still(&self.renderer, radiance, output)?;
                (still.unwrap_or(radiance), None)
            }
            (None, _) => (radiance, None),
        };
        if let (Some((pool, stages)), Some(view)) = (photo, &exposure) {
            stages.take(pool, view, frame, coverage)?;
        } else if let Some(display) = &mut self.temporal_display {
            display
                .set_size(&self.renderer.device, output[0], output[1])
                .map_err(|err| GpuError(err.to_string()))?;
            self.renderer
                .blit(frame, &display.view, display.texture.format());
        }
        if let Some(pass) = self.temporal.as_ref().filter(|_| sample_temporal) {
            pass.preview(&self.renderer, self.drawn())?;
        }
        Ok(())
    }

    fn drawn(&self) -> &RenderTarget {
        self.photo
            .as_ref()
            .map(|p| &p.stages.done)
            .or(self.temporal_display.as_ref())
            .unwrap_or(&self.target)
    }

    /// Present after the caller has run [`Self::resize_to_canvas`] and placed
    /// the camera. Avoid a second synchronous layout read in the same frame.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when acquiring the canvas or drawing the scene fails.
    pub fn present_resized(&mut self, output: CanvasOutput) -> Result<(), GpuError> {
        self.draw_and_blit(output, |_| {})
    }

    /// Composite a foreground pass into a retained frame after resizing.
    ///
    /// # Errors
    ///
    /// Returns a GPU error if the canvas or scene cannot be rendered.
    pub fn present_resized_with(
        &mut self,
        pass: impl FnOnce(&Renderer, &RenderTarget),
    ) -> Result<(), GpuError> {
        self.draw_and_blit(CanvasOutput::Retained, |gpu| {
            pass(&gpu.renderer, gpu.drawn());
        })
    }

    /// Composite a motion effect after the temporal resolve. The callback
    /// receives the display target, the original scene target with depth,
    /// and the UV offset to add before indexing that depth at its own size.
    /// Skip diagnostic images and the first frame of a new temporal history.
    /// With MSAA the caller determines whether the previous view is usable.
    ///
    /// # Errors
    ///
    /// Returns a GPU error if the canvas or scene cannot be rendered.
    pub fn present_resized_with_motion(
        &mut self,
        pass: impl FnOnce(&Renderer, &RenderTarget, &RenderTarget, [f32; 2]),
    ) -> Result<(), GpuError> {
        self.draw_and_blit(CanvasOutput::Retained, |gpu| {
            if gpu.shot.film.inspect != crate::film::Inspection::Final {
                return;
            }
            let offset = match &gpu.temporal {
                Some(temporal) => {
                    let Some(offset) = temporal.motion_depth_offset() else {
                        return;
                    };
                    offset
                }
                None => [0.; 2],
            };
            pass(&gpu.renderer, gpu.drawn(), &gpu.target, offset);
        })
    }

    fn draw_and_blit(
        &mut self,
        output: CanvasOutput,
        pass: impl FnOnce(&Self),
    ) -> Result<(), GpuError> {
        let frame = self
            .surface
            .get_current_texture()
            .map_err(|err| GpuError(err.to_string()))?;
        // three-rs keys its viewport snapshot, including the depth pipeline,
        // by source texture. Keep that texture stable for refractive scenes.
        // A photo is developed from the whole frame and its depth.
        let once = output == CanvasOutput::Direct;
        let direct = once
            && self.photo.is_none()
            && self.temporal.is_none()
            && self.target.alias_color(&frame.texture).is_ok();
        self.target.options.store_multisampled_color_buffer = !once;
        self.target.options.store_multisampled_depth_buffer = !direct;
        self.retained_frame = false;
        let result = self.draw(true);
        // Restore even on error, before dropping the acquired canvas texture.
        self.target.restore_color();
        self.target.options.store_multisampled_color_buffer = true;
        self.target.options.store_multisampled_depth_buffer = true;
        if result.is_err() {
            if let Some(pass) = &mut self.temporal {
                pass.failed();
            }
        }
        result?;
        if !direct {
            self.labels.mark("Foreground");
            pass(self);
            // Both targets use the same format (or its sRGB view). The scene
            // already produced display values, so no output shader is needed.
            let mut encoder = self
                .renderer
                .device
                .create_command_encoder(&Default::default());
            let drawn = &self.drawn().texture;
            encoder.copy_texture_to_texture(
                drawn.as_image_copy(),
                frame.texture.as_image_copy(),
                drawn.size(),
            );
            self.renderer.queue.submit([encoder.finish()]);
            self.retained_frame = true;
        }
        frame.present();
        if let Some(pass) = self
            .temporal
            .as_mut()
            .filter(|_| self.shot.film.inspect == crate::film::Inspection::Final)
        {
            pass.presented();
        }
        self.frames = self.frames.wrapping_add(1);
        Ok(())
    }

    fn spawn(
        &mut self,
        parent: GpuNode,
        geometry: Arc<BufferGeometry>,
        color: u32,
        pose: Pose,
    ) -> Result<GpuNode, GpuError> {
        let material = self.material(color);
        let handle = self
            .scene
            .insert(NodeKind::Mesh(Mesh::new(geometry, material)));
        self.scene
            .add(parent, handle)
            .map_err(|err| GpuError(err.to_string()))?;
        let node = self
            .scene
            .get_mut(handle)
            .map_err(|err| GpuError(err.to_string()))?;
        node.position = to_three(pose.position);
        node.scale = to_three(pose.scale);
        node.quaternion = Quaternion::from_rotation_y(pose.yaw);
        Ok(handle)
    }

    fn material(&mut self, hex: u32) -> Arc<Material> {
        if let Some(found) = self.materials.get(&hex) {
            return Arc::clone(found);
        }
        let desc = MaterialDesc::matte(hex);
        let mut standard = MeshStandardMaterial::default();
        standard.properties.color = Color::from_hex(desc.color);
        standard.roughness = desc.roughness;
        standard.metalness = desc.metalness;
        let material = Arc::new(Material::Standard(standard));
        self.materials.insert(hex, Arc::clone(&material));
        material
    }

    fn resize(&mut self) -> Result<(), GpuError> {
        let (css_size, (width, height)) = match self.display_override {
            Some((css, ratio)) => (
                css.map(f64::from).into(),
                crate::config::canvas_size(css, ratio, self.max_pixels).into(),
            ),
            None => canvas_size(&self.canvas, self.max_pixels),
        };
        self.css_size = css_size;
        if width == self.configuration.width && height == self.configuration.height {
            return Ok(());
        }
        self.canvas.set_width(width);
        self.canvas.set_height(height);
        self.retained_frame = false;
        let output = [width, height];
        let [scene_width, scene_height] = self
            .temporal
            .as_ref()
            .map_or(output, |pass| pass.scene_size(output));
        self.target
            .set_size(&self.renderer.device, scene_width, scene_height)
            .map_err(|err| GpuError(err.to_string()))?;
        self.configuration.width = width;
        self.configuration.height = height;
        self.surface
            .configure(&self.renderer.device, &self.configuration);
        Ok(())
    }

    fn place_camera(&mut self) -> Result<(), GpuError> {
        let (width, height) = (self.configuration.width, self.configuration.height);
        if let NodeKind::Camera(Camera::Perspective(camera)) = &mut self
            .scene
            .get_mut(self.camera_node)
            .map_err(|err| GpuError(err.to_string()))?
            .kind
        {
            camera.aspect = (width as f64) / (height as f64).max(1.0);
        }
        self.camera.set_follow(self.follow);
        let (eye, target) = self.camera.eye_and_target();
        self.scene
            .get_mut(self.camera_node)
            .map_err(|err| GpuError(err.to_string()))?
            .position = to_three(eye);
        self.scene
            .look_at(self.camera_node, to_three(target))
            .map_err(|err| GpuError(err.to_string()))?;
        Ok(())
    }
}

/// Orbit listeners owned by the caller. Dropping the guard removes the
/// canvas callbacks and releases the [`GpuApp`] they captured.
pub struct OrbitListeners(
    #[expect(dead_code, reason = "held so CanvasListeners drops with the guard")] CanvasListeners,
);

/// Pointer and wheel callbacks owned by the caller. Dropping the guard
/// removes the canvas listeners so a remount sees one response per gesture.
pub struct CanvasListeners {
    canvas: HtmlCanvasElement,
    down: Closure<dyn FnMut(PointerEvent)>,
    pointer_move: Closure<dyn FnMut(PointerEvent)>,
    up: Closure<dyn FnMut(PointerEvent)>,
    wheel: Closure<dyn FnMut(WheelEvent)>,
}

impl Drop for CanvasListeners {
    fn drop(&mut self) {
        let _ = self
            .canvas
            .remove_event_listener_with_callback("pointerdown", self.down.as_ref().unchecked_ref());
        let _ = self.canvas.remove_event_listener_with_callback(
            "pointermove",
            self.pointer_move.as_ref().unchecked_ref(),
        );
        let _ = self
            .canvas
            .remove_event_listener_with_callback("pointerup", self.up.as_ref().unchecked_ref());
        let _ = self
            .canvas
            .remove_event_listener_with_callback("pointercancel", self.up.as_ref().unchecked_ref());
        let _ = self
            .canvas
            .remove_event_listener_with_callback("wheel", self.wheel.as_ref().unchecked_ref());
    }
}

/// Attach pointer and wheel callbacks. Keep the returned guard for as long
/// as the canvas should drive the scene.
///
/// # Errors
///
/// [`GpuError`] when the canvas rejects a listener.
pub fn listen_canvas(
    canvas: &HtmlCanvasElement,
    on_down: impl FnMut(PointerEvent) + 'static,
    on_move: impl FnMut(PointerEvent) + 'static,
    on_up: impl FnMut(PointerEvent) + 'static,
    on_wheel: impl FnMut(WheelEvent) + 'static,
) -> Result<CanvasListeners, GpuError> {
    let listeners = CanvasListeners {
        canvas: canvas.clone(),
        down: Closure::wrap(Box::new(on_down) as Box<dyn FnMut(PointerEvent)>),
        pointer_move: Closure::wrap(Box::new(on_move) as Box<dyn FnMut(PointerEvent)>),
        up: Closure::wrap(Box::new(on_up) as Box<dyn FnMut(PointerEvent)>),
        wheel: Closure::wrap(Box::new(on_wheel) as Box<dyn FnMut(WheelEvent)>),
    };
    canvas
        .add_event_listener_with_callback("pointerdown", listeners.down.as_ref().unchecked_ref())
        .map_err(|err| GpuError(format!("{err:?}")))?;
    canvas
        .add_event_listener_with_callback(
            "pointermove",
            listeners.pointer_move.as_ref().unchecked_ref(),
        )
        .map_err(|err| GpuError(format!("{err:?}")))?;
    canvas
        .add_event_listener_with_callback("pointerup", listeners.up.as_ref().unchecked_ref())
        .map_err(|err| GpuError(format!("{err:?}")))?;
    canvas
        .add_event_listener_with_callback("pointercancel", listeners.up.as_ref().unchecked_ref())
        .map_err(|err| GpuError(format!("{err:?}")))?;
    let options = web_sys::AddEventListenerOptions::new();
    options.set_passive(false);
    canvas
        .add_event_listener_with_callback_and_add_event_listener_options(
            "wheel",
            listeners.wheel.as_ref().unchecked_ref(),
            &options,
        )
        .map_err(|err| GpuError(format!("{err:?}")))?;
    Ok(listeners)
}

/// Attach orbit, drag and wheel listeners. Keep the returned guard for as
/// long as the canvas should drive `app`.
///
/// # Errors
///
/// [`GpuError`] when the canvas rejects a listener.
pub fn listen_orbit(
    canvas: &HtmlCanvasElement,
    app: &Rc<RefCell<GpuApp>>,
) -> Result<OrbitListeners, GpuError> {
    let drag_state = Rc::clone(app);
    let drag_canvas = canvas.clone();
    let move_state = Rc::clone(app);
    let up_state = Rc::clone(app);
    let wheel_state = Rc::clone(app);
    let inner = listen_canvas(
        canvas,
        move |event: PointerEvent| {
            if event.button() != 0 {
                return;
            }
            let Ok(mut state) = drag_state.try_borrow_mut() else {
                return;
            };
            let camera = state.camera.clone();
            state.input.pointer_down(
                &camera,
                event.pointer_id(),
                event.client_x(),
                event.client_y(),
            );
            if state.input.dragging() {
                let _ = drag_canvas.set_pointer_capture(event.pointer_id());
            }
        },
        move |event: PointerEvent| {
            let Ok(mut state) = move_state.try_borrow_mut() else {
                return;
            };
            if let Some((dx, dy)) =
                state
                    .input
                    .pointer_move(event.pointer_id(), event.client_x(), event.client_y())
            {
                state.camera.look(dx, dy);
            }
        },
        move |event: PointerEvent| {
            let Ok(mut state) = up_state.try_borrow_mut() else {
                return;
            };
            state.input.pointer_up(event.pointer_id());
        },
        move |event: WheelEvent| {
            event.prevent_default();
            let Ok(mut state) = wheel_state.try_borrow_mut() else {
                return;
            };
            state.camera.zoom(event.delta_y());
        },
    )?;
    Ok(OrbitListeners(inner))
}

/// In-flight colour-target copy. [`Self::finish`] maps the buffer after the
/// [`GpuApp`] borrow is released.
pub struct PendingReadback {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    stride: u32,
    format: wgpu::TextureFormat,
}

impl PendingReadback {
    /// Wait for the GPU map and return width, height and RGBA8 bytes.
    ///
    /// # Errors
    ///
    /// [`GpuError`] when the map fails or times out.
    pub async fn finish(self) -> Result<Vec<u8>, GpuError> {
        // Mapping waits for previous GPU uses of this buffer, including the
        // copy above. Waiting for the whole queue first adds a round trip.
        let window = web_sys::window();
        let worker = js_sys::global()
            .dyn_into::<web_sys::WorkerGlobalScope>()
            .ok();
        let mut timer = None;
        let ready = js_sys::Promise::new(&mut |resolve, reject| {
            timer = if let Some(w) = &window {
                w.set_timeout_with_callback_and_timeout_and_arguments_0(&reject, 2_000)
                    .ok()
            } else {
                worker.as_ref().and_then(|w| {
                    w.set_timeout_with_callback_and_timeout_and_arguments_0(&reject, 2_000)
                        .ok()
                })
            };
            self.buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = match result {
                        Ok(()) => resolve.call0(&JsValue::UNDEFINED),
                        Err(err) => {
                            reject.call1(&JsValue::UNDEFINED, &JsValue::from_str(&err.to_string()))
                        }
                    };
                });
        });
        let result = wasm_bindgen_futures::JsFuture::from(ready).await;
        if let (Some(w), Some(handle)) = (window, timer) {
            w.clear_timeout_with_handle(handle);
        } else if let (Some(w), Some(handle)) = (worker, timer) {
            w.clear_timeout_with_handle(handle);
        }
        result.map_err(|err| {
            let reason = err.as_string().unwrap_or_else(|| "timed out".into());
            GpuError(format!("readback map failed ({:?}): {reason}", self.format))
        })?;
        let slice = self.buffer.slice(..);
        let mapped = slice.get_mapped_range();
        let width = self.width as usize * 4;
        let mut pixels = Vec::with_capacity(width * self.height as usize + 8);
        pixels.extend_from_slice(&self.width.to_le_bytes());
        pixels.extend_from_slice(&self.height.to_le_bytes());
        let bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        for row in mapped.chunks_exact(self.stride as usize) {
            pixels.extend_from_slice(&row[..width]);
        }
        if bgra {
            for texel in pixels[8..].as_chunks_mut::<4>().0 {
                texel.swap(0, 2);
            }
        }
        drop(mapped);
        self.buffer.unmap();
        Ok(pixels)
    }
}

fn begin_target_copy(
    renderer: &Renderer,
    target: &three_rs_wasm::render_target::RenderTarget,
) -> Result<PendingReadback, GpuError> {
    let width = target.width;
    let height = target.height;
    let format = target.texture.format();
    let stride = (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
        * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("distributed_game_three readback"),
        size: u64::from(stride) * u64::from(height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = renderer
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("distributed_game_three readback"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    renderer.queue.submit([encoder.finish()]);
    Ok(PendingReadback {
        buffer,
        width,
        height,
        stride,
        format,
    })
}

fn adapter_label(adapter: &wgpu::Adapter) -> String {
    let info = adapter.get_info();
    format!(
        "{:?} · {} · {:?}",
        info.backend, info.name, info.device_type
    )
}

fn canvas_size(canvas: &HtmlCanvasElement, max_pixels: Option<u32>) -> ((f64, f64), (u32, u32)) {
    let ratio = web_sys::window()
        .map(|window| window.device_pixel_ratio())
        .unwrap_or(1.0);
    let (width, height) = match canvas.dyn_ref::<web_sys::OffscreenCanvas>() {
        Some(target) => (target.width() as i32, target.height() as i32),
        None => (canvas.client_width(), canvas.client_height()),
    };
    let pixels = crate::config::canvas_size(
        [width.max(1) as u32, height.max(1) as u32],
        ratio,
        max_pixels,
    );
    ((f64::from(width), f64::from(height)), pixels.into())
}

fn to_three(v: Vec3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

fn buffer_from_mesh(mesh: &MeshData) -> Result<BufferGeometry, GpuError> {
    // positions/uvs/indices are cloned into three-rs attributes.
    let mut geometry = BufferGeometry::default();
    geometry.set_attribute(
        "position",
        Attribute::F32(
            BufferAttribute::new(mesh.positions.clone(), 3, false)
                .map_err(|err| GpuError(err.to_string()))?,
        ),
    );
    geometry.set_attribute(
        "uv",
        Attribute::F32(
            BufferAttribute::new(mesh.uvs.clone(), 2, false)
                .map_err(|err| GpuError(err.to_string()))?,
        ),
    );
    geometry.set_index(Some(mesh.indices.clone()));
    geometry
        .compute_vertex_normals()
        .map_err(|err| GpuError(err.to_string()))?;
    geometry
        .compute_bounding_sphere()
        .map_err(|err| GpuError(err.to_string()))?;
    Ok(geometry)
}

/// WGSL companion to [`set_shadow_payload`]. Include in a custom surface
/// program and call `shadow_payload(s)` to recover the local four floats.
pub const SHADOW_PAYLOAD_WGSL: &str = r#"
fn shadow_payload(s:VertexOut)->vec4<f32> {
    let world=(vec4(s.tangent.xyz,0.)*u.view).xyz;
    return vec4((vec4(world,0.)*u.normal).xyz,s.tangent.w);
}
"#;

/// Store four custom floats per position in the **unused** tangent slot.
/// Share the same geometry handle with the depth pass and leave vertex colors
/// disabled in the surface material. This keeps both passes on one three-rs
/// geometry cache entry. Replaces any previous tangent data. Use only for
/// rigid transforms and custom shaders that don't need authored tangents.
/// With derivative normal mapping, keep the fourth component within ±0.5.
pub fn set_shadow_payload(mesh: &mut BufferGeometry, data: Vec<f32>) -> Result<(), GpuError> {
    let positions = mesh
        .get_attribute("position")
        .ok_or_else(|| GpuError("shadow payload needs positions".into()))?;
    if data.len() != positions.count() * 4 {
        return Err(GpuError(
            "expected four shadow payload floats per position".into(),
        ));
    }
    let attr = BufferAttribute::new(data, 4, false).map_err(|e| GpuError(e.to_string()))?;
    mesh.set_attribute("tangent", Attribute::F32(attr));
    Ok(())
}
