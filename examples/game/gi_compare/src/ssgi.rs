//! Screen-space GI pass used by the comparison page.
//!
//! Algorithm settings follow `gallery/src/browser/ssgi.rs` in three-rs-wasm
//! at [`crate::THREE_RS_REV`]: two slices, eight steps, temporal blend.
//! The gallery shaders are three.js r187 generated WGSL bound to a custom
//! MRT. This module keeps the same gather and rewrites the bindings so the
//! library renderer can supply colour, depth and a normal prepass.

use three_rs_wasm::renderer::Renderer;

const GI_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    inv_proj: [f32; 16],
    proj: [f32; 16],
    view: [f32; 16],
    texel: [f32; 2],
    near: f32,
    far: f32,
    frame: u32,
    radius: f32,
    intensity: f32,
    pad: [f32; 2],
}

/// Beauty, depth, normals and camera matrices for one SSGI resolve.
pub struct SsgiInputs<'a> {
    /// Lit colour.
    pub beauty: &'a wgpu::TextureView,
    /// Beauty depth.
    pub depth: &'a wgpu::TextureView,
    /// View-space normals packed as `n * 0.5 + 0.5`.
    pub normals: &'a wgpu::TextureView,
    /// Inverse projection, column-major.
    pub inv_proj: [f32; 16],
    /// Projection, column-major.
    pub proj: [f32; 16],
    /// View matrix, column-major.
    pub view: [f32; 16],
}

/// Offscreen targets and pipelines for one canvas size.
pub struct Ssgi {
    width: u32,
    height: u32,
    camera_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    nearest: wgpu::Sampler,
    gi: [wgpu::Texture; 2],
    gi_view: [wgpu::TextureView; 2],
    _composite: wgpu::Texture,
    composite_view: wgpu::TextureView,
    ssgi_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    present_pipeline: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    frame: u32,
    history: usize,
}

impl Ssgi {
    /// Allocate targets for `width` × `height`.
    pub fn new(renderer: &Renderer, width: u32, height: u32, canvas: wgpu::TextureFormat) -> Self {
        let device = &renderer.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gi_compare ssgi"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ssgi.wgsl").into()),
        });
        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gi_compare ssgi camera"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let gi0 = color_target(device, width, height, GI_FORMAT, "ssgi gi 0");
        let gi1 = color_target(device, width, height, GI_FORMAT, "ssgi gi 1");
        let (_composite, composite_view) = color_target(
            device,
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            "ssgi composite",
        );

        let ssgi_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssgi gather"),
            entries: &[
                uniform_entry(0),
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
                sampled(2),
                sampled(3),
                sampled(4),
                sampler_entry(5, wgpu::SamplerBindingType::Filtering),
            ],
        });
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssgi composite"),
            entries: &[
                uniform_entry(0),
                sampled(1),
                sampled(2),
                sampler_entry(3, wgpu::SamplerBindingType::Filtering),
            ],
        });
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssgi blit"),
            entries: &[
                sampled(0),
                sampler_entry(1, wgpu::SamplerBindingType::Filtering),
            ],
        });

        let ssgi_pipeline = pipeline(
            device,
            &shader,
            "fs_ssgi",
            GI_FORMAT,
            &ssgi_layout,
            "ssgi gather",
        );
        let composite_pipeline = pipeline(
            device,
            &shader,
            "fs_composite",
            wgpu::TextureFormat::Rgba8Unorm,
            &composite_layout,
            "ssgi composite",
        );
        let blit_pipeline = pipeline(
            device,
            &shader,
            "fs_blit",
            wgpu::TextureFormat::Rgba8Unorm,
            &blit_layout,
            "ssgi blit",
        );
        let present_pipeline = pipeline(
            device,
            &shader,
            "fs_blit",
            canvas,
            &blit_layout,
            "ssgi present",
        );

        Self {
            width,
            height,
            camera_buf,
            sampler,
            nearest,
            gi: [gi0.0, gi1.0],
            gi_view: [gi0.1, gi1.1],
            _composite,
            composite_view,
            ssgi_pipeline,
            composite_pipeline,
            blit_pipeline,
            present_pipeline,
            blit_layout,
            frame: 0,
            history: 0,
        }
    }

    /// Bytes held by the SSGI targets, excluding the beauty pass.
    pub fn memory_bytes(&self) -> u64 {
        let px = u64::from(self.width) * u64::from(self.height);
        // two rgba16f GI histories and the composite target
        px * (8 + 8 + 4)
    }

    /// Gather GI from beauty colour, depth and normals, then composite.
    pub fn resolve(&mut self, renderer: &Renderer, inputs: SsgiInputs<'_>) {
        let next = 1 - self.history;
        let uniform = CameraUniform {
            inv_proj: inputs.inv_proj,
            proj: inputs.proj,
            view: inputs.view,
            texel: [1.0 / self.width as f32, 1.0 / self.height as f32],
            near: 0.08,
            far: 40.0,
            frame: self.frame,
            radius: 1.0,
            intensity: 1.15,
            pad: [0.0; 2],
        };
        renderer
            .queue
            .write_buffer(&self.camera_buf, 0, bytemuck::bytes_of(&uniform));

        let gather_layout = self.ssgi_pipeline.get_bind_group_layout(0);
        let gather = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ssgi gather"),
                layout: &gather_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.camera_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(inputs.depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(inputs.normals),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(inputs.beauty),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&self.gi_view[self.history]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        let composite_layout = self.composite_pipeline.get_bind_group_layout(0);
        let composite = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ssgi composite"),
                layout: &composite_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.camera_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(inputs.beauty),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&self.gi_view[next]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });

        let mut encoder = renderer
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gi_compare ssgi"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ssgi gather"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.gi_view[next],
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.ssgi_pipeline);
            pass.set_bind_group(0, &gather, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ssgi composite"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.composite_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.composite_pipeline);
            pass.set_bind_group(0, &composite, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
        self.history = next;
        self.frame = self.frame.wrapping_add(1);
        let _ = (&self.gi, &self.nearest);
    }

    /// Draw `source` into the composite target so every mode presents the same way.
    pub fn blit(&self, renderer: &Renderer, source: &wgpu::TextureView) {
        self.blit_to(renderer, source, &self.composite_view);
    }

    /// Draw `source` into `dest`, including the canvas view.
    pub fn blit_to(
        &self,
        renderer: &Renderer,
        source: &wgpu::TextureView,
        dest: &wgpu::TextureView,
    ) {
        let bind = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ssgi blit"),
                layout: &self.blit_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        let mut encoder = renderer
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gi_compare blit"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gi_compare blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dest,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
    }

    /// Draw the composite onto the canvas.
    pub fn present(&self, renderer: &Renderer, dest: &wgpu::TextureView) {
        let bind = renderer
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("ssgi present"),
                layout: &self.blit_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&self.composite_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        let mut encoder = renderer
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gi_compare present"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gi_compare present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dest,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.present_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
    }

    /// Composite colour view.
    pub fn composite_view(&self) -> &wgpu::TextureView {
        &self.composite_view
    }
}

fn color_target(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sampled(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32, ty: wgpu::SamplerBindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(ty),
        count: None,
    }
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    entry: &str,
    format: wgpu::TextureFormat,
    layout: &wgpu::BindGroupLayout,
    label: &str,
) -> wgpu::RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}
