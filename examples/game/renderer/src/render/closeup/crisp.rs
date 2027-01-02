//! Sharpens the figures close to the eye in the finished picture (crisp.wgsl). Only a pit with a
//! temporal pass needs it.
use super::super::{clip, GpuApp, Vector3};
use distributed_game_three::three_rs_wasm::{render_target::RenderTarget, renderer::Renderer};
use distributed_game_three::wgpu;

/// So many of the closest figures.
const MOST: usize = 6;
/// All of it up to the first distance in metres, and nothing from the second: a face there is a
/// few pixels wide, and its hair would flicker.
const FAR: [f64; 2] = [4., 9.];
/// With this a face has about as much fine detail as in a creator that moves. With more the
/// short hairs of a beard become a grid of pixels.
const GAIN: f64 = 1.2;
/// How far a figure reaches around its feet: beside them, and below and above, in metres.
const WIDE: f64 = 0.9;
const TALL: [f64; 2] = [-0.3, 2.3];

/// The corners and the depths of crisp.wgsl.
type Figure = [[f32; 4]; 2];

/// Where a figure with its feet there is in the picture, if it is close enough.
fn around(feet: Vector3, camera: &clip::View) -> Option<Figure> {
    let away = camera.eye.distance(feet);
    let near = ((FAR[1] - away) / (FAR[1] - FAR[0])).clamp(0., 1.);
    if near == 0. {
        return None;
    }
    let (mut low, mut high) = ([1_f64; 2], [0_f64; 2]);
    for i in 0..8 {
        let side = |bit: usize| if i >> bit & 1 == 0 { -WIDE } else { WIDE };
        let corner = feet + Vector3::new(side(0), TALL[i >> 2], side(1));
        let at = camera.projection * corner.extend(1.);
        // Beside the eye, a figure can be anywhere.
        let uv = if at.w > 0.1 {
            [0.5 + 0.5 * at.x / at.w, 0.5 - 0.5 * at.y / at.w].map(|v| [v, v])
        } else {
            [[0., 1.]; 2]
        };
        for (axis, [least, most]) in uv.into_iter().enumerate() {
            low[axis] = low[axis].min(least).max(0.);
            high[axis] = high[axis].max(most).min(1.);
        }
    }
    if low[0] >= high[0] || low[1] >= high[1] {
        return None;
    }
    let ahead = (feet - camera.eye).dot(camera.ahead);
    let depth = |away: f64| {
        let at = camera.projection * (camera.eye + camera.ahead * away.max(0.11)).extend(1.);
        at.z / at.w
    };
    let [a, b] = [ahead - WIDE - 0.3, ahead + WIDE + 0.3].map(depth);
    Some([
        [low[0], low[1], high[0], high[1]].map(|v| v as f32),
        [a.min(b), a.max(b), GAIN * near, near].map(|v| v as f32),
    ])
}

struct Source {
    depth: wgpu::Texture,
    copy: wgpu::Texture,
    /// The picture that the last frame showed.
    before: wgpu::Texture,
    bindings: wgpu::BindGroup,
}

pub(super) struct Crisp {
    pipeline: wgpu::RenderPipeline,
    figures: wgpu::Buffer,
    source: Option<Source>,
    /// Whether the last frame had figures to sharpen.
    pub shown: bool,
}

impl Crisp {
    /// None without a temporal pass.
    pub fn new(gpu: &GpuApp) -> Option<Self> {
        if gpu.depth_samples() > 1 {
            return None;
        }
        let device = &gpu.renderer().device;
        let label = Some("Crisp figures");
        let shader = include_str!("crisp.wgsl").replace("MOST", &MOST.to_string());
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(shader.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("around"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("sharpen"),
                targets: &[Some(gpu.target_format().into())],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let figures = device.create_buffer(&wgpu::BufferDescriptor {
            label,
            size: (16 + MOST * std::mem::size_of::<Figure>()) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Some(Self {
            pipeline,
            figures,
            source: None,
            shown: false,
        })
    }

    /// Draw the scene and show it, with the figures at these places sharper. The closest come
    /// first.
    pub fn present(
        &mut self,
        gpu: &mut GpuApp,
        feet: &[Vector3],
        camera: &clip::View,
    ) -> Result<(), String> {
        let close = feet.iter().filter_map(|&feet| around(feet, camera));
        let mut close: Vec<_> = close.take(MOST).collect();
        // Where one stands in front of another, the closer one is drawn last.
        close.reverse();
        let before = std::mem::replace(&mut self.shown, !close.is_empty());
        gpu.present_resized_with_motion(|renderer, target, scene, offset| {
            if !close.is_empty() {
                self.draw(renderer, target, scene, offset, before, &close);
            }
        })
        .map_err(|e| e.to_string())
    }

    fn draw(
        &mut self,
        renderer: &Renderer,
        target: &RenderTarget,
        scene: &RenderTarget,
        [x, y]: [f32; 2],
        mut before: bool,
        figures: &[Figure],
    ) {
        let (Some(depth), Some(seen)) = (scene.depth_texture(), scene.depth_view.as_ref()) else {
            return;
        };
        let device = &renderer.device;
        let size = target.texture.size();
        let fits = |s: &&Source| s.depth == *depth && s.copy.size() == size;
        if self.source.as_ref().filter(fits).is_none() {
            let [copy, last] = ["Picture before crisp figures", "Last picture"].map(|label| {
                device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size,
                    format: target.texture.format(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
            });
            let [color, old] = [&copy, &last].map(|t| t.create_view(&Default::default()));
            before = false;
            let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Crisp figures"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.figures.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(seen),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&old),
                    },
                ],
            });
            self.source = Some(Source {
                depth: depth.clone(),
                copy,
                before: last,
                bindings,
            });
        }
        let Some(source) = &self.source else {
            return;
        };
        let queue = &renderer.queue;
        let frame = [x, y, f32::from(u8::from(before)), 0.];
        queue.write_buffer(&self.figures, 0, bytemuck::cast_slice(&frame));
        queue.write_buffer(&self.figures, 16, bytemuck::cast_slice(figures));
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(
            target.texture.as_image_copy(),
            source.copy.as_image_copy(),
            size,
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Crisp figures"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &source.bindings, &[]);
            pass.draw(0..4, 0..figures.len() as u32);
        }
        encoder.copy_texture_to_texture(
            target.texture.as_image_copy(),
            source.before.as_image_copy(),
            size,
        );
        queue.submit([encoder.finish()]);
    }
}
