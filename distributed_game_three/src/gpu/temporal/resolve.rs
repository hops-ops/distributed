//! The two HDR targets exchange roles only after presentation. The depth
//! buffer belongs to the scene, so only depth needs a copy between frames.

use super::{photo, GpuError, RenderTarget, Renderer, TemporalMode};

struct Color {
    target: RenderTarget,
    read: wgpu::BindGroup,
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
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("TRAA resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("resolve"),
                compilation_options: Default::default(),
                targets: &[Some(photo::FORMAT.into())],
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
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            pipeline,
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
        if !replaced
            && self.images.as_ref().is_some_and(|images| {
                let current = &images.colors[0].target;
                [current.width, current.height] == output
            })
        {
            return Ok(());
        }
        let depth = input
            .depth_view
            .as_ref()
            .ok_or_else(|| GpuError("Missing temporal depth".into()))?;
        let device = &renderer.device;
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
        let layout = self.pipeline.get_bind_group_layout(0);
        let make = || {
            use wgpu::BindingResource::{Sampler, TextureView};
            let target = photo::flat(renderer, output, photo::FORMAT)?;
            let resources = [
                camera.as_entire_binding(),
                TextureView(&input.view),
                TextureView(depth),
                TextureView(&input.views[1]),
                TextureView(&target.view),
                TextureView(&old_depth),
                Sampler(&self.linear),
            ];
            let read = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Temporal color history"),
                layout: &layout,
                entries: &std::array::from_fn::<_, 7, _>(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: resources[i].clone(),
                }),
            });
            Ok::<_, GpuError>(Color { target, read })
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
    ) -> Result<&RenderTarget, GpuError> {
        let images = self.images.as_ref().expect("prepared temporal targets");
        let [old, next] = &images.colors;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("TRAA resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &next.target.view,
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &old.read, &[]);
            pass.draw(0..3, 0..1);
        }
        let depth = input
            .depth_texture()
            .ok_or_else(|| GpuError("Missing temporal depth".into()))?;
        encoder.copy_texture_to_texture(
            depth.as_image_copy(),
            images.previous_depth.as_image_copy(),
            images.previous_depth.size(),
        );
        Ok(&next.target)
    }

    pub fn presented(&mut self) {
        if let Some(images) = &mut self.images {
            images.colors.swap(0, 1);
        }
    }
}
