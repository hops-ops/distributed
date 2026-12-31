//! The two HDR targets exchange roles only after presentation. The depth
//! buffer belongs to the scene, so only depth needs a copy between frames.

use super::{photo, GpuError, RenderTarget, Renderer, TemporalMode};

struct Color {
    target: RenderTarget,
    read: wgpu::BindGroup,
    lens: wgpu::BindGroup,
}

struct Images {
    colors: [Color; 2],
    previous_depth: wgpu::Texture,
}

impl Images {
    fn dispose(self) {
        self.previous_depth.destroy();
        for color in self.colors {
            color.target.dispose();
        }
    }
}

pub(super) struct Resolver {
    pipeline: wgpu::RenderPipeline,
    lens: wgpu::RenderPipeline,
    linear: wgpu::Sampler,
    images: Option<Images>,
}

impl Resolver {
    pub async fn new(device: &wgpu::Device, mode: TemporalMode) -> Result<Self, GpuError> {
        let source = if mode == TemporalMode::Upscale {
            concat!("const UPSCALE = true;\n", include_str!("resolve.wgsl"))
        } else {
            concat!("const UPSCALE = false;\n", include_str!("resolve.wgsl"))
        };
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Temporal color reconstruction"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = |label, entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(photo::FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let lens = pipeline("Temporal lens", "photograph");
        let pipeline = pipeline("TRAA resolve", "resolve");
        if let Some(e) = device.pop_error_scope().await {
            return Err(GpuError(e.to_string()));
        }
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            pipeline,
            lens,
            linear,
            images: None,
        })
    }

    /// Rebind on a change of scene color or depth, even at the same size.
    pub fn prepare(
        &mut self,
        renderer: &Renderer,
        camera: &wgpu::Buffer,
        input: &RenderTarget,
        output: [u32; 2],
        replaced: bool,
    ) -> Result<(), GpuError> {
        let reusable = self.images.as_mut().filter(|images| {
            let color = &images.colors[0].target;
            let depth = &images.previous_depth;
            [color.width, color.height] == output
                && [depth.width(), depth.height()] == [input.width, input.height]
        });
        if !replaced && reusable.is_some() {
            return Ok(());
        }
        let depth = input
            .depth_view
            .as_ref()
            .ok_or_else(|| GpuError("Missing temporal depth".into()))?;
        let device = &renderer.device;
        let layout = self.pipeline.get_bind_group_layout(0);
        let lens_layout = self.lens.get_bind_group_layout(0);
        let bind = |target: &RenderTarget, old_depth: &wgpu::TextureView| {
            use wgpu::BindingResource::{Sampler, TextureView};
            let resources = [
                camera.as_entire_binding(),
                TextureView(&input.view),
                TextureView(depth),
                TextureView(&input.views[1]),
                TextureView(&target.view),
                TextureView(old_depth),
                Sampler(&self.linear),
            ];
            let entry = |i: usize| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: resources[i].clone(),
            };
            let read = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Temporal color history"),
                layout: &layout,
                entries: &std::array::from_fn::<_, 7, _>(entry),
            });
            let lens = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Resolved color, depth and velocity"),
                layout: &lens_layout,
                entries: &[0, 2, 3, 4, 6].map(entry),
            });
            (read, lens)
        };
        // A lighting change invalidates the samples but leaves their storage
        // usable. Both ping-pong groups reference the old scene input.
        if let Some(images) = reusable {
            let old_depth = images.previous_depth.create_view(&Default::default());
            for color in &mut images.colors {
                (color.read, color.lens) = bind(&color.target, &old_depth);
            }
            return Ok(());
        }
        let previous_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Last temporal depth"),
            size: wgpu::Extent3d {
                width: input.width,
                height: input.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let old_depth = previous_depth.create_view(&Default::default());
        let make = || {
            let target = photo::flat(renderer, output, photo::FORMAT)?;
            let (read, lens) = bind(&target, &old_depth);
            Ok::<_, GpuError>(Color { target, read, lens })
        };
        let images = Images {
            colors: [make()?, make()?],
            previous_depth,
        };
        if let Some(old) = self.images.replace(images) {
            old.dispose();
        }
        Ok(())
    }

    pub fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        input: &RenderTarget,
        apply_lens: bool,
    ) -> Result<&RenderTarget, GpuError> {
        let images = self.images.as_ref().expect("prepared temporal targets");
        let [old, next] = &images.colors;
        let mut draw = |label,
                        pipeline: &wgpu::RenderPipeline,
                        group: &wgpu::BindGroup,
                        target: &RenderTarget| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        draw("TRAA resolve", &self.pipeline, &old.read, &next.target);
        // After reconstruction the previous color is dead. Reuse it only
        // for presentation. The clean next target becomes history on swap,
        // and a failed presentation always invalidates both histories.
        let output = if apply_lens {
            draw("Temporal lens", &self.lens, &next.lens, &old.target);
            &old.target
        } else {
            &next.target
        };
        let depth = input
            .depth_texture()
            .ok_or_else(|| GpuError("Missing temporal depth".into()))?;
        encoder.copy_texture_to_texture(
            depth.as_image_copy(),
            images.previous_depth.as_image_copy(),
            images.previous_depth.size(),
        );
        Ok(output)
    }

    pub fn presented(&mut self) {
        if let Some(images) = &mut self.images {
            images.colors.swap(0, 1);
        }
    }
}
