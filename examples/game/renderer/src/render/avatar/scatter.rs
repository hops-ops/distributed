//! Light that enters skin comes out again a little way off, the red farthest. For the
//! character in the creator, the light on its skin is drawn into the skin's own atlas and
//! blurred there by so many millimetres. The skin reads it back instead of the light that
//! falls on each place alone (scattered.wgsl).
//!
//! The method is d'Eon and Luebke's (GPU Gems 3, chapter 14), in the way SkinPlugin of
//! threepipe goes about it. The pit has no such pass: from there nobody sees 4 mm.
use super::super::{GpuApp, GpuBuffer};
use super::{error, Arc, NodeKind, Object3D, Scene, ShaderProgram, ShadowProgram};
use distributed_game_three::three_rs_wasm::{
    material::{Material, ShaderMaterial},
    render_target::{RenderTarget, RenderTargetOptions},
    scene::Layers,
    shader::DEFAULT_HOOKS,
};
use distributed_game_three::wgpu::{self, util::DeviceExt};

/// Texels along a side of the atlas. On a face one of them is about a millimetre.
const SIZE: u32 = 1024;
/// The standard deviation of each blur, mm. Every one is a mip of the last: the wider
/// it is, the fewer texels it needs. scattered.wgsl has the share of each.
const WIDTHS: [f32; 3] = [0.6, 1.2, 2.5];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// What shines on the flat skin, and the skin itself. All else is on layer 0 alone.
const LAYER: u32 = 1;

pub struct Scatter {
    flat: RenderTarget,
    skin: Arc<Material>,
    pipeline: wgpu::RenderPipeline,
    /// Where each half of each blur goes, and what it reads.
    blurs: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
    pub(super) light: wgpu::TextureView,
    pub(super) sampler: wgpu::Sampler,
}

impl Scatter {
    /// The lights of the scene so far are those that the skin will scatter. `around` and
    /// `buffers` are those of the figure's own programs (`Programs::new`).
    pub async fn new(
        gpu: &mut GpuApp,
        around: &str,
        buffers: &[&GpuBuffer],
    ) -> Result<Self, String> {
        let scene = gpu.scene_mut();
        for id in scene.handles().collect::<Vec<_>>() {
            let node = scene.get_mut(id).map_err(error)?;
            if matches!(node.kind, NodeKind::Light(_)) {
                node.layers.enable(LAYER);
            }
        }
        let renderer = gpu.renderer();
        let device = &renderer.device;
        let program = ShaderProgram::with_projection(
            renderer,
            &[
                include_str!("../sunlight.wgsl"),
                around,
                include_str!("unfold.wgsl"),
            ]
            .join("\n"),
            buffers,
            &[],
            // Counterclockwise triangles of the atlas face the front, so v goes up.
            "fn project_vertex(s:VertexOut,p:vec3<f32>)->VertexOut{
                var flat=s;flat.clip=vec4(s.uv*2.-1.,.5,1.);return flat;}",
        )
        .await
        .map_err(error)?;
        let mut skin = ShaderMaterial::new(Arc::new(program));
        skin.properties.fog = false;
        skin.properties.shadow_program = Some(Arc::new(
            ShadowProgram::new(renderer, DEFAULT_HOOKS)
                .await
                .map_err(error)?,
        ));
        let flat = RenderTarget::with_options(
            device,
            SIZE,
            SIZE,
            RenderTargetOptions {
                samples: 1,
                format: FORMAT,
                depth_buffer: false,
                clear_colors: vec![wgpu::Color::TRANSPARENT],
                ..Default::default()
            },
        )
        .map_err(error)?;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("skin scattering"),
            source: wgpu::ShaderSource::Wgsl(include_str!("scatter.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("skin scattering"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("cover"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("blur"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview: None,
            cache: None,
        });
        let mips = || {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("skin scattering"),
                size: wgpu::Extent3d {
                    width: SIZE,
                    height: SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: WIDTHS.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let (half, light) = (mips(), mips());
        let mut blurs = Vec::new();
        let mut source = flat.view.clone();
        let mut before = 0_f32;
        for (mip, width) in WIDTHS.into_iter().enumerate() {
            // Two blurs in a row are as wide as the root of the sum of their squares.
            let reach = (width * width - before * before).sqrt() / SIZE as f32;
            for (texture, along) in [(&half, [reach, 0.]), (&light, [0., reach])] {
                let target = texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: mip as u32,
                    mip_level_count: Some(1),
                    ..Default::default()
                });
                let along = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("skin scattering"),
                    contents: bytemuck::bytes_of(&along),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let input = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("skin scattering"),
                    layout: &pipeline.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: along.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&source),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                    ],
                });
                blurs.push((target.clone(), input));
                source = target;
            }
            before = width;
        }
        Ok(Self {
            flat,
            skin: Arc::new(Material::Shader(skin)),
            pipeline,
            blurs,
            light: light.create_view(&Default::default()),
            sampler,
        })
    }

    /// Call it before each picture, with the skin that is worn (`Avatar::skin`). It draws
    /// the shadows too, and leaves them for that picture.
    pub fn draw(&self, gpu: &mut GpuApp, skin: &[Object3D]) -> Result<(), String> {
        let camera = gpu.camera_node();
        let scene = gpu.scene_mut();
        let mut worn = Vec::with_capacity(skin.len());
        for &id in skin {
            scene.get_mut(id).map_err(error)?.layers.enable(LAYER);
            worn.push(swap(scene, id, self.skin.clone())?);
        }
        scene.get_mut(camera).map_err(error)?.layers.set(LAYER);
        scene.shadow_auto_update = true;
        let drawn = gpu.render_to(camera, &self.flat).map_err(error);
        // Also after an error: the next frame needs the materials back.
        let scene = gpu.scene_mut();
        scene.shadow_auto_update = false;
        scene.get_mut(camera).map_err(error)?.layers = Layers::default();
        for (&id, material) in skin.iter().zip(worn) {
            swap(scene, id, material)?;
        }
        drawn?;
        let renderer = gpu.renderer();
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        for (target, input) in &self.blurs {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("skin scattering"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Default::default(),
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, input, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
        Ok(())
    }
}

fn swap(scene: &mut Scene, id: Object3D, material: Arc<Material>) -> Result<Arc<Material>, String> {
    match &mut scene.get_mut(id).map_err(error)?.kind {
        NodeKind::Mesh(mesh) => Ok(std::mem::replace(&mut mesh.materials[0], material)),
        _ => Err("skin without a mesh".into()),
    }
}
