//! One submission for extraction, the separable pyramid and reconstruction.
//! Reference levels follow the pinned three-rs-wasm bloom. The compact path
//! filters before decimating and reconstructs the tightest band separately.
use super::{flat, GpuError, RenderTarget, Renderer, FORMAT};
use crate::render::quality::Tier;
use wgpu::util::DeviceExt;

#[path = "glow/filter.rs"]
mod filter;
use filter::{half, Kernel, Size, LEVELS};

pub(super) struct Glow {
    sampler: wgpu::Sampler,
    extract: wgpu::RenderPipeline,
    reference: Profile,
    compact: Profile,
    pyramid: Option<Pyramid>,
}

struct Profile {
    compact: bool,
    blur: [wgpu::RenderPipeline; LEVELS],
    combine: wgpu::RenderPipeline,
}

struct Pyramid {
    compact: bool,
    // The final composite can overwrite the initial bright pass.
    bright: RenderTarget,
    filters: Vec<(RenderTarget, wgpu::BindGroup)>,
    combine: wgpu::BindGroup,
    inputs: Vec<(wgpu::Texture, wgpu::BindGroup)>,
}

impl Drop for Pyramid {
    fn drop(&mut self) {
        // Develop may still cache a binding to the last output.
        self.bright.texture.destroy();
        for (image, _) in &self.filters {
            image.texture.destroy();
        }
    }
}

fn bind<'a>(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    sampler: &wgpu::Sampler,
    images: impl IntoIterator<Item = &'a RenderTarget>,
    kernel: Option<&Kernel>,
) -> wgpu::BindGroup {
    use wgpu::{BindGroupEntry as Entry, BindingResource as Resource};
    let uniform = kernel.map(|table| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Bloom filter"),
            contents: bytemuck::bytes_of(table),
            usage: wgpu::BufferUsages::UNIFORM,
        })
    });
    let mut entries = vec![Entry {
        binding: 0,
        resource: Resource::Sampler(sampler),
    }];
    entries.extend(images.into_iter().enumerate().map(|(i, image)| Entry {
        binding: i as u32 + 1,
        resource: Resource::TextureView(&image.view),
    }));
    if let Some(buffer) = &uniform {
        entries.push(Entry {
            binding: 6,
            resource: buffer.as_entire_binding(),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Bloom inputs"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn draw(
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::RenderPipeline,
    inputs: &wgpu::BindGroup,
    target: &RenderTarget,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Bloom"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &target.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations::default(),
        })],
        ..Default::default()
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, inputs, &[]);
    pass.draw(0..3, 0..1);
}

impl Glow {
    pub async fn new(renderer: &Renderer) -> Result<Self, GpuError> {
        let device = &renderer.device;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Bloom"),
            source: wgpu::ShaderSource::Wgsl(filter::SHADER.into()),
        });
        let pipeline = |entry, constants: &[(&str, f64)]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("screen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants,
                        ..Default::default()
                    },
                    targets: &[Some(FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        // Specialize the pair count so even the full-size reference path can
        // unroll its hot loops. Both axes share each pipeline.
        let profile = |compact| Profile {
            compact,
            blur: std::array::from_fn(|level| {
                pipeline(
                    "blur",
                    &[
                        ("PAIRS", filter::pairs(level, compact) as f64),
                        ("COMPACT", f64::from(compact)),
                    ],
                )
            }),
            combine: pipeline(if compact { "reconstruct" } else { "reference" }, &[]),
        };
        let glow = Self {
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Bloom"),
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            extract: pipeline("extract", &[]),
            reference: profile(false),
            compact: profile(true),
            pyramid: None,
        };
        if let Some(error) = device.pop_error_scope().await {
            return Err(GpuError(error.to_string()));
        }
        Ok(glow)
    }

    fn allocate(
        &self,
        renderer: &Renderer,
        profile: &Profile,
        size: Size,
    ) -> Result<Pyramid, GpuError> {
        let device = &renderer.device;
        let bright = flat(renderer, size, FORMAT)?;
        let mut filters = Vec::with_capacity(2 * LEVELS);
        for (index, step) in filter::pyramid(size, profile.compact).enumerate() {
            let source = filters.last().map_or(&bright, |(image, _)| image);
            let group = bind(
                device,
                &profile.blur[index / 2],
                &self.sampler,
                [source],
                Some(&step.kernel),
            );
            filters.push((flat(renderer, step.size, FORMAT)?, group));
        }
        let levels = filters.iter().skip(1).step_by(2).map(|(image, _)| image);
        let combine = bind(device, &profile.combine, &self.sampler, levels, None);
        Ok(Pyramid {
            compact: profile.compact,
            bright,
            filters,
            combine,
            inputs: Vec::with_capacity(2),
        })
    }

    pub fn release(&mut self) {
        self.pyramid = None;
    }

    pub fn render(
        &mut self,
        renderer: &Renderer,
        frame: &RenderTarget,
        tier: Option<Tier>,
    ) -> Result<wgpu::Texture, GpuError> {
        let size = half([frame.width, frame.height]);
        let profile = if matches!(tier, Some(Tier::High | Tier::Medium)) {
            &self.compact
        } else {
            &self.reference
        };
        if self.pyramid.as_ref().is_none_or(|p| {
            p.compact != profile.compact || [p.bright.width, p.bright.height] != size
        }) {
            self.pyramid = Some(self.allocate(renderer, profile, size)?);
        }
        let p = self
            .pyramid
            .as_mut()
            .ok_or_else(|| GpuError("Bloom unavailable".into()))?;
        let device = &renderer.device;
        // Cache both images of a temporal ping-pong. A steady frame makes
        // no new uniform buffers, uploads, texture views or bind groups.
        let input = p
            .inputs
            .iter()
            .position(|(image, _)| *image == frame.texture)
            .unwrap_or_else(|| {
                if p.inputs.len() == 2 {
                    p.inputs.remove(0);
                }
                let group = bind(device, &self.extract, &self.sampler, [frame], None);
                p.inputs.push((frame.texture.clone(), group));
                p.inputs.len() - 1
            });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Bloom"),
        });
        draw(&mut encoder, &self.extract, &p.inputs[input].1, &p.bright);
        for (index, (image, group)) in p.filters.iter().enumerate() {
            draw(&mut encoder, &profile.blur[index / 2], group, image);
        }
        draw(&mut encoder, &profile.combine, &p.combine, &p.bright);
        renderer.queue.submit([encoder.finish()]);
        Ok(p.bright.texture.clone())
    }
}
