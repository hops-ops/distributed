//! A single, depth-aware shutter pass on the airfield's WebGPU device.
//! The previous projection is the only per-frame history. Reusing the
//! current colour avoids trails from disocclusions and network corrections.
use super::*;
use distributed_game_three::three_rs_wasm::{render_target::RenderTarget, renderer::Renderer};
use distributed_game_three::wgpu;

struct Source {
    depth: wgpu::Texture,
    copy: wgpu::Texture,
    bindings: wgpu::BindGroup,
}

struct Previous {
    projection: Matrix4,
    eye: V,
    size: (u32, u32),
    cockpit: bool,
    rear: bool,
    slot: u8,
}

pub(super) struct Shutter {
    previous: Option<Previous>,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    exposure: wgpu::Buffer,
    source: Option<Source>,
}

type Uniforms = [[f32; 4]; 10];

impl Shutter {
    pub fn new(gpu: &GpuApp) -> Self {
        let device = &gpu.renderer().device;
        let label = Some("Kestrel shutter");
        // Both forms load index zero: the first MSAA sample or the base
        // mip level of a temporal scene. Compile only this mount's format.
        let shader = include_str!("shutter.wgsl");
        let source = if gpu.depth_samples() == 1 {
            shader
                .replace("texture_depth_multisampled_2d", "texture_depth_2d")
                .into()
        } else {
            shader.into()
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(source),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("screen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("expose"),
                targets: &[Some(gpu.target_format().into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let exposure = device.create_buffer(&wgpu::BufferDescriptor {
            label,
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            previous: None,
            pipeline,
            sampler,
            exposure,
            source: None,
        }
    }

    fn prepare(
        &mut self,
        camera: &clip::View,
        size: (u32, u32),
        seat: Option<Sample>,
        view: camera::View,
        ms: f64,
    ) -> Option<Uniforms> {
        let Some(seat) =
            seat.filter(|s| view.blur && !view.reduced && s.pilot.phase == Phase::Running)
        else {
            self.previous = None;
            self.source = None;
            return None;
        };
        let old = self.previous.replace(Previous {
            projection: camera.projection,
            eye: camera.eye,
            size,
            cockpit: view.first,
            rear: view.rear,
            slot: seat.pilot.slot,
        })?;
        if old.size != size {
            // Retire the previous depth binding and full-size copy even
            // if a slow or stopped aircraft never needs another exposure.
            self.source = None;
            return None;
        }
        let speed = seat.velocity.length();
        let rotor = kind(seat.pilot.slot) == Kind::Helicopter;
        let amount = if rotor {
            ramp(5., 32., speed)
        } else {
            ramp(10., 56., speed)
        };
        // An abrupt turn or roll is also a cut for an MSAA view,
        // which has no temporal history to signal the discontinuity.
        let up = |projection: Matrix4| projection.row(1).truncate().normalize();
        if amount < 0.015
            || old.cockpit != view.first
            || old.rear != view.rear
            || old.slot != seat.pilot.slot
            || old.eye.distance(camera.eye) > 8.
            || old.projection.row(3).truncate().dot(camera.ahead) < 0.8
            || up(old.projection).dot(up(camera.projection)) < 0.8
            || !(1.0..=85.).contains(&ms)
        {
            return None;
        }
        let inverse = camera.projection.inverse();
        let aircraft = Matrix4::from_rotation_translation(seat.ride().rotation, seat.at);
        let ray = camera.projection * seat.velocity.extend(0.);
        let center = if ray.w > speed * 0.42 {
            (ray.x / ray.w * 0.5, -ray.y / ray.w * 0.5)
        } else {
            (0., 0.)
        };
        let mut data = [[0.; 4]; 10];
        data[..4].copy_from_slice(&(old.projection * inverse).as_mat4().to_cols_array_2d());
        data[4..8].copy_from_slice(&(aircraft.inverse() * inverse).as_mat4().to_cols_array_2d());
        data[8] = [
            (amount * (21. / ms).min(3.5)) as f32,
            amount as f32,
            (0.5 + center.0.clamp(-0.16, 0.16)) as f32,
            (0.5 + center.1.clamp(-0.16, 0.16)) as f32,
        ];
        Some(data)
    }

    fn draw(
        &mut self,
        renderer: &Renderer,
        target: &RenderTarget,
        scene: &RenderTarget,
        data: Uniforms,
    ) {
        let (Some(depth), Some(view)) = (scene.depth_texture(), scene.depth_view.as_ref()) else {
            return;
        };
        let device = &renderer.device;
        let size = target.texture.size();
        if self
            .source
            .as_ref()
            .is_none_or(|s| s.depth != *depth || s.copy.size() != size)
        {
            let copy = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Kestrel scene colour"),
                size,
                format: target.texture.format(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let color = copy.create_view(&Default::default());
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Kestrel colour and depth"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.exposure.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.source = Some(Source {
                depth: depth.clone(),
                copy,
                bindings,
            });
        }
        let Some(source) = &self.source else {
            return;
        };
        renderer
            .queue
            .write_buffer(&self.exposure, 0, bytemuck::cast_slice(&data));
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(
            target.texture.as_image_copy(),
            source.copy.as_image_copy(),
            size,
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Kestrel shutter"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &source.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
    }

    pub fn present(
        &mut self,
        gpu: &mut GpuApp,
        camera: &clip::View,
        seat: Option<Sample>,
        view: camera::View,
        ms: f64,
    ) -> Result<(), String> {
        let result = if let Some(mut data) = self.prepare(camera, gpu.size(), seat, view, ms) {
            gpu.present_resized_with_motion(|renderer, target, scene, offset| {
                data[9][..2].copy_from_slice(&offset);
                self.draw(renderer, target, scene, data);
            })
        } else {
            gpu.present_resized(CanvasOutput::Retained)
        };
        if result.is_err() {
            // The candidate projection never reached the display.
            self.previous = None;
        }
        result.map_err(error)
    }
}
