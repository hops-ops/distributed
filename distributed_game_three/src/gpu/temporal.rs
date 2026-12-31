//! One presented view owns a jitter sequence, motion vectors and resolve.
//!
//! A three-rs custom WGSL shader has only one colour output at our pin.
//! Reconstruct the static scene's velocity from depth in one fullscreen pass,
//! then draw only moving geometry into the velocity attachment. The resulting
//! RGBA16F pair and the original depth feed the native or upscaling resolve.

mod geometry;
mod objects;
mod resolve;

use super::{
    photo, to_three, Camera, GpuApp, GpuError, GpuNode, NodeKind, RenderTarget,
    RenderTargetOptions, Renderer, Scene, Vector3,
};
use crate::temporal::{
    history::{History, View},
    Lens,
};
use crate::{TemporalMode, TemporalStats, Vec3};
use three_rs_wasm::camera::PerspectiveCamera;
use three_rs_wasm::math::Matrix4;
use three_rs_wasm::postprocessing::Effect;

fn from_three(v: Vector3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

fn error(e: three_rs_wasm::Error) -> GpuError {
    GpuError(e.to_string())
}

impl GpuApp {
    /// Apply a presentation-only shutter and selective focus after temporal
    /// reconstruction. MSAA and motion-vector inspection bypass this pass.
    pub fn set_temporal_lens(&mut self, lens: Lens) {
        if let Some(pass) = &mut self.temporal {
            pass.lens = lens;
        }
    }

    /// Counters for the most recent presentation. Auxiliary cameras and
    /// retained-frame reads never advance the temporal sequence.
    #[must_use]
    pub fn temporal_stats(&self) -> TemporalStats {
        // Inspections can resize the scene without advancing history. Keep
        // the last sample's dimensions in History for its resize check.
        let history = self
            .temporal
            .as_ref()
            .map_or_else(TemporalStats::default, |pass| pass.history.stats);
        TemporalStats {
            scene: [self.target.width, self.target.height],
            output: [self.configuration.width, self.configuration.height],
            ..history
        }
    }

    /// Preview motion vectors on the canvas while keeping the temporal
    /// history clean. Has no effect when temporal sampling is disabled.
    pub fn set_motion_debug(&mut self, enabled: bool) {
        if let Some(pass) = &mut self.temporal {
            pass.debug = enabled;
        }
    }

    /// Forget the previous view on a camera cut, world replacement or respawn.
    pub fn reset_temporal(&mut self) {
        if let Some(pass) = &mut self.temporal {
            pass.history.invalidate();
        }
    }

    /// Set the absolute Y-up position represented by the scene's local zero.
    /// This preserves reprojection through a floating-origin rebase.
    pub fn set_temporal_origin(&mut self, origin: Vec3) {
        if let Some(pass) = &mut self.temporal {
            pass.origin = to_three(origin);
        }
    }

    /// Reject history in and behind an edited box for the next presentation.
    /// Surfaces in front of the box keep their previous samples.
    /// Supply its centre in absolute Y-up coordinates and positive half-extents.
    /// Numerous simultaneous edits fall back to restarting the whole view.
    pub fn invalidate_temporal_region(&mut self, center: Vec3, half: Vec3) {
        if let Some(pass) = &mut self.temporal {
            if pass.edits.len() < MAX_EDITS {
                pass.edits.push((to_three(center), to_three(half)));
            } else {
                pass.history.invalidate();
            }
        }
    }
}

const MAX_EDITS: usize = 8;
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraMotion {
    // Prefix shared with ResolveView in temporal/resolve.wgsl.
    current_from_previous: [f32; 16],
    depth_offset: [f32; 4],
    lens: [f32; 4],
    inverse_clip: [f32; 4],
    previous_from_clip: [f32; 16],
    local_from_clip: [f32; 16],
    sample_info: [f32; 4],
    edits: [[[f32; 4]; 2]; MAX_EDITS],
}

pub(super) struct Sample {
    projection: Matrix4,
    depth_offset: [f32; 2],
    saved: Option<Matrix4>,
}

fn camera_mut(scene: &mut Scene, id: GpuNode) -> Result<&mut PerspectiveCamera, GpuError> {
    match &mut scene.get_mut(id).map_err(error)?.kind {
        NodeKind::Camera(Camera::Perspective(camera)) => Ok(camera),
        _ => Err(GpuError(
            "Temporal sampling requires a perspective camera".into(),
        )),
    }
}

impl Sample {
    /// Add this to display UVs to sample the current scene depth. Subtract
    /// it when reconstructing a camera ray from jittered scene coordinates.
    pub fn depth_uv_offset(&self) -> [f32; 2] {
        self.depth_offset
    }

    /// Never leave the camera jittered for picking, HUD projection, scopes
    /// or the next render, even if the scene draw returned an error.
    pub fn restore(&self, scene: &mut Scene, id: GpuNode) -> Result<(), GpuError> {
        camera_mut(scene, id)?.projection_override = self.saved;
        Ok(())
    }
}

struct Pending {
    view: View,
    stats: TemporalStats,
    clip: Matrix4,
    offset: [f32; 2],
}

// The resolve searches a depth neighbourhood for velocity. On finely
// detailed ground behind an actor that search alone can accept the actor's
// colour. Keep two bytes per scene pixel to identify newly exposed surfaces.
struct Coverage {
    mask: RenderTarget,
    bindings: wgpu::BindGroup,
}

const MASK: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

fn motion_formats() -> [Option<wgpu::ColorTargetState>; 2] {
    [Some(photo::FORMAT.into()), Some(MASK.into())]
}

pub(super) struct Temporal {
    mode: TemporalMode,
    history: History,
    origin: Vector3,
    edits: Vec<(Vector3, Vector3)>,
    previous_clip: Matrix4,
    previous_offset: [f32; 2],
    pending: Option<Pending>,
    phase: u32,
    lens: Lens,
    resolver: resolve::Resolver,
    input: RenderTarget,
    motion: wgpu::RenderPipeline,
    objects: objects::Objects,
    camera: wgpu::Buffer,
    coverage: [Coverage; 2],
    inspect: Effect,
    nearest: wgpu::Sampler,
    debug: bool,
    still: Option<Effect>,
    still_target: Option<RenderTarget>,
}

fn coverage(
    renderer: &Renderer,
    pipeline: &wgpu::RenderPipeline,
    camera: &wgpu::Buffer,
    input: &RenderTarget,
    sampler: &wgpu::Sampler,
) -> Result<[Coverage; 2], GpuError> {
    let depth = input
        .depth_view
        .as_ref()
        .ok_or_else(|| GpuError("Missing temporal depth".into()))?;
    let make = || {
        let mask = photo::flat(renderer, [input.width, input.height], MASK)?;
        let bindings = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Temporal scene depth and camera"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: camera.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&mask.view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
        Ok::<_, GpuError>(Coverage { mask, bindings })
    };
    Ok([make()?, make()?])
}

impl Temporal {
    pub async fn new(
        renderer: &Renderer,
        scene: &RenderTarget,
        mode: TemporalMode,
        shown: wgpu::TextureFormat,
    ) -> Result<Self, GpuError> {
        let device = &renderer.device;
        let resolver = resolve::Resolver::new(device, mode).await?;
        // Share scene colour and depth. Only the second attachment belongs
        // to this pass. Rebind colour if an earlier pass replaces radiance.
        let mut input = RenderTarget::with_options(
            device,
            scene.width,
            scene.height,
            RenderTargetOptions {
                format: photo::FORMAT,
                count: 2,
                ..Default::default()
            },
        )
        .map_err(error)?;
        input.set_texture(0, scene.texture.clone()).map_err(error)?;
        input
            .set_depth_texture(
                scene
                    .depth_texture()
                    .ok_or_else(|| GpuError("Missing scene depth".into()))?
                    .clone(),
            )
            .map_err(error)?;
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Temporal camera"),
            size: size_of::<CameraMotion>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Temporal view"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Temporal camera motion"),
            bind_group_layouts: &[&view_layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Temporal camera motion"),
            source: wgpu::ShaderSource::Wgsl(include_str!("temporal.wgsl").into()),
        });
        let motion = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Temporal camera motion"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("screen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("camera_motion"),
                compilation_options: Default::default(),
                targets: &motion_formats(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        if let Some(e) = device.pop_error_scope().await {
            return Err(GpuError(e.to_string()));
        }
        let nearest = device.create_sampler(&Default::default());
        let coverage = coverage(renderer, &motion, &camera, &input, &nearest)?;
        let inspect = Effect::with_textures(
            renderer,
            shown,
            include_str!("temporal/inspect.wgsl"),
            &[(&input.views[1], &nearest)],
        )
        .await
        .map_err(error)?;
        let still = if mode == TemporalMode::Upscale {
            Some(
                Effect::new(
                    renderer,
                    photo::FORMAT,
                    "fn effect(uv: vec2<f32>) -> vec4<f32> {
                    return textureSampleLevel(input_texture, input_sampler, uv, 0.);
                }",
                )
                .await
                .map_err(error)?,
            )
        } else {
            None
        };
        let mut history = History::default();
        history.stats.mode = mode;
        Ok(Self {
            mode,
            history,
            previous_clip: Matrix4::IDENTITY,
            previous_offset: [0.; 2],
            origin: Vector3::ZERO,
            edits: Vec::new(),
            pending: None,
            phase: 0,
            lens: Lens::default(),
            resolver,
            input,
            motion,
            objects: objects::Objects::new(device, &view_layout).await?,
            camera,
            coverage,
            inspect,
            nearest,
            debug: false,
            still,
            still_target: None,
        })
    }

    pub fn scene_size(&self, output: [u32; 2]) -> [u32; 2] {
        self.mode.scene_size(output)
    }

    /// A fresh readback draws an unjittered still without consuming a
    /// sample, rewriting the last-presented poses, or touching TAA history.
    pub fn still(
        &mut self,
        renderer: &Renderer,
        scene: &RenderTarget,
        output: [u32; 2],
    ) -> Result<Option<&RenderTarget>, GpuError> {
        let Some(still) = &self.still else {
            return Ok(None);
        };
        // An upscaled inspection can run for an entire recording. Keep
        // one display-size image until the next temporal resolve.
        if self
            .still_target
            .as_ref()
            .is_none_or(|t| [t.width, t.height] != output)
        {
            let next = photo::flat(renderer, output, photo::FORMAT)?;
            if let Some(old) = self.still_target.replace(next) {
                old.dispose();
            }
        }
        let target = self.still_target.as_ref().expect("still target prepared");
        still.apply(renderer, scene, None, target).map_err(error)?;
        Ok(Some(target))
    }

    pub fn preview(&self, renderer: &Renderer, display: &RenderTarget) -> Result<(), GpuError> {
        if self.debug {
            self.inspect
                .apply(renderer, &self.input, None, display)
                .map_err(error)?;
        }
        Ok(())
    }

    pub fn jitter(
        &self,
        scene: &mut Scene,
        id: GpuNode,
        size: [u32; 2],
    ) -> Result<Sample, GpuError> {
        let camera = camera_mut(scene, id)?;
        let projection = camera.projection_matrix().map_err(error)?;
        let [x, y] = crate::temporal::jitter(self.phase);
        let u = -x / f64::from(size[0]);
        let v = -y / f64::from(size[1]);
        let jittered = Matrix4::from_translation(Vector3::new(2. * u, -2. * v, 0.)) * projection;
        Ok(Sample {
            projection,
            depth_offset: [u as f32, v as f32],
            saved: camera.projection_override.replace(jittered),
        })
    }

    pub fn resolve(
        &mut self,
        renderer: &Renderer,
        source: (&Scene, GpuNode),
        sample: Sample,
        radiance: &RenderTarget,
        depth: &RenderTarget,
        output: [u32; 2],
    ) -> Result<(&RenderTarget, &RenderTarget), GpuError> {
        if let Some(still) = self.still_target.take() {
            still.dispose();
        }
        let (Camera::Perspective(camera), local_world) =
            source.0.camera(source.1).map_err(error)?
        else {
            return Err(GpuError(
                "Temporal sampling requires a perspective camera".into(),
            ));
        };
        let world = Matrix4::from_translation(self.origin) * local_world;
        let view = View {
            eye: from_three(world.w_axis.truncate()),
            forward: from_three(-world.z_axis.truncate().normalize()),
            up: from_three(world.y_axis.truncate().normalize()),
            fov: camera.fov,
        };
        // Quality changes can exchange raw, contact-shaded and fully lit
        // sources without changing dimensions. TAAU otherwise retains the
        // old illumination. Restart the resolve and pose tables together.
        let new_depth = self.input.depth_texture() != depth.depth_texture();
        let replaced = new_depth || self.input.texture != radiance.texture;
        if replaced {
            self.history.invalidate();
        }
        let restart = self.history.restart(view, output);
        let device = &renderer.device;
        if new_depth {
            self.input
                .set_size(device, depth.width, depth.height)
                .map_err(error)?;
            self.input
                .set_depth_texture(
                    depth
                        .depth_texture()
                        .ok_or_else(|| GpuError("Missing scene depth".into()))?
                        .clone(),
                )
                .map_err(error)?;
            self.coverage = coverage(
                renderer,
                &self.motion,
                &self.camera,
                &self.input,
                &self.nearest,
            )?;
            self.inspect
                .set_textures(renderer, &[(&self.input.views[1], &self.nearest)])
                .map_err(error)?;
        }
        if self.input.texture != radiance.texture {
            self.input
                .set_texture(0, radiance.texture.clone())
                .map_err(error)?;
        }
        self.resolver
            .prepare(renderer, &self.camera, &self.input, output, replaced)?;
        let [u, v] = sample.depth_uv_offset();
        let previous_from_clip = self.previous_clip * world * sample.projection.inverse();
        let lens = self.lens.parameters(restart, output[1]);
        let mut params = CameraMotion {
            current_from_previous: previous_from_clip.inverse().as_mat4().to_cols_array(),
            depth_offset: [u, v, self.previous_offset[0], self.previous_offset[1]],
            lens,
            inverse_clip: [
                camera.near.recip() as f32,
                camera.far.recip() as f32,
                0.,
                0.,
            ],
            previous_from_clip: previous_from_clip.as_mat4().to_cols_array(),
            local_from_clip: (local_world * sample.projection.inverse())
                .as_mat4()
                .to_cols_array(),
            sample_info: [
                2. * u,
                -2. * v,
                f32::from(!restart),
                self.edits.len() as f32,
            ],
            edits: Default::default(),
        };
        for (region, &(center, half)) in params.edits.iter_mut().zip(&self.edits) {
            let p = center - self.origin;
            *region = [p - half, p + half].map(|v| v.as_vec3().extend(0.).to_array());
        }
        renderer
            .queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(&params));
        let mut stats = TemporalStats {
            mode: self.mode,
            scene: [depth.width, depth.height],
            output,
            invalidations: self.edits.len() as u32,
            ..Default::default()
        };
        self.objects.prepare(
            renderer,
            source,
            sample.projection * local_world.inverse(),
            self.origin,
            restart,
            &mut stats,
        )?;
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Temporal motion"),
                color_attachments: &[&self.input.views[1], &self.coverage[1].mask.view].map(
                    |view| {
                        Some(wgpu::RenderPassColorAttachment {
                            view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Store,
                            },
                        })
                    },
                ),
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.motion);
            pass.set_bind_group(0, &self.coverage[0].bindings, &[]);
            pass.draw(0..3, 0..1);
            self.objects.draw(&mut pass);
        }
        let apply_lens = !self.debug && (lens[0] > 0. || lens[2] > 0.);
        let resolved = self
            .resolver
            .record(&mut encoder, &self.input, apply_lens)?;
        renderer.queue.submit([encoder.finish()]);
        self.pending = Some(Pending {
            view,
            stats,
            clip: sample.projection * world.inverse(),
            offset: sample.depth_uv_offset(),
        });
        Ok((resolved, &self.coverage[1].mask))
    }

    /// Only a completed resolve with a continuous camera can feed a
    /// motion effect. Keep the debug image in the original vector colours.
    pub(super) fn motion_depth_offset(&self) -> Option<[f32; 2]> {
        let frame = self.pending.as_ref()?;
        (!self.debug && !self.history.restart(frame.view, frame.stats.output))
            .then_some(frame.offset)
    }

    pub fn presented(&mut self) {
        if let Some(frame) = self.pending.take() {
            self.history.presented(frame.view, frame.stats);
            self.objects.presented();
            self.resolver.presented();
            self.phase = self.phase.wrapping_add(1);
            self.coverage.swap(0, 1);
            self.previous_clip = frame.clip;
            self.previous_offset = frame.offset;
            self.edits.clear();
        }
    }

    pub fn failed(&mut self) {
        if self.pending.take().is_some() {
            self.history.invalidate();
        }
    }
}
