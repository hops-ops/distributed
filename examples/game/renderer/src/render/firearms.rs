//! Draw the view weapon and hands in a single indexed pass. The magnifier
//! is a second, square render of the same world, only while looking through
//! glass. Both passes share Mob Pit's device, scene and presentation.
use super::{Camera, CanvasOutput, GpuApp, Light, NodeKind, Object3D, Vector3};
use crate::firearms::{
    bounds::Batches,
    pose::{Frame, Uniforms, FOCAL},
    Detail, Kit, Vertex,
};
use distributed_game_three::three_rs_wasm::{
    render_target::{RenderTarget, RenderTargetOptions},
    renderer::Renderer,
};
use distributed_game_three::wgpu::{self, util::DeviceExt};

struct Mesh {
    kit: Kit,
    detail: Detail,
    batches: Batches,
    geometry: wgpu::Buffer,
    indices: wgpu::Buffer,
    elements: u32,
}

struct Pass {
    weapon: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    sampler: wgpu::Sampler,
    view: RenderTarget,
    lens: RenderTarget,
    paint: wgpu::BindGroup,
    composite: wgpu::BindGroup,
    // Only allocated for an enabled reload focus effect. The foreground
    // cannot sample the same resolved scene it is drawing into.
    backdrop: Option<wgpu::Texture>,
    models: Vec<Mesh>,
}

const VERTEX: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x2];

fn bindings(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    uniform: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    view: &wgpu::TextureView,
    depth: Option<&wgpu::TextureView>,
    background: Option<&wgpu::TextureView>,
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: wgpu::BindingResource::Sampler(sampler),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(view),
        },
    ];
    if let Some(depth) = depth {
        entries.push(wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::TextureView(depth),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::TextureView(background.unwrap_or(view)),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("field arms"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    weapon: bool,
    depth: Option<wgpu::TextureFormat>,
) -> wgpu::RenderPipeline {
    let buffers = [wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &VERTEX,
    }];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if weapon {
            "field arms"
        } else {
            "foreground focus"
        }),
        layout: None,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(if weapon { "kit" } else { "cover" }),
            buffers: if weapon { &buffers } else { &[] },
            compilation_options: Default::default(),
        },
        // The view mesh looks along +Z. Its outward normals point toward
        // the eye on clockwise faces. The composite is a screen triangle.
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Cw,
            cull_mode: weapon.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: depth.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: if weapon { 4 } else { 1 },
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if weapon { "surface" } else { "foreground" }),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(if weapon {
                    wgpu::BlendState::ALPHA_BLENDING
                } else {
                    wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview: None,
        cache: None,
    })
}

impl Pass {
    fn new(gpu: &GpuApp) -> Result<Self, String> {
        let device = &gpu.renderer().device;
        let (width, height) = gpu.size();
        let format = gpu.target_format();
        let target = |w, h, samples| {
            RenderTarget::with_options(
                device,
                w,
                h,
                RenderTargetOptions {
                    samples,
                    format,
                    encode_srgb: false,
                    resolve_depth_buffer: false,
                    store_multisampled_color_buffer: false,
                    store_multisampled_depth_buffer: samples == 4,
                    ..Default::default()
                },
            )
            .map_err(|e| e.to_string())
        };
        let view = target(width, height, 4)?;
        // A placeholder makes binding 2 valid even for open sights.
        let lens = target(1, 1, 1)?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Mob Pit hard surfaces"),
            source: wgpu::ShaderSource::Wgsl(include_str!("firearms.wgsl").into()),
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grip transforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let weapon = pipeline(device, &shader, format, true, view.depth_format());
        let overlay = pipeline(device, &shader, format, false, None);
        let paint = bindings(device, &weapon, &uniforms, &sampler, &lens.view, None, None);
        let composite = bindings(
            device,
            &overlay,
            &uniforms,
            &sampler,
            &view.view,
            view.depth_view.as_ref(),
            None,
        );
        Ok(Self {
            weapon,
            overlay,
            uniforms,
            sampler,
            view,
            lens,
            paint,
            composite,
            backdrop: None,
            models: Vec::new(),
        })
    }

    fn prepare(&mut self, gpu: &GpuApp, kit: Kit, detail: Detail) -> usize {
        if let Some(index) = self
            .models
            .iter()
            .position(|m| m.kit == kit && m.detail == detail)
        {
            return index;
        }
        let mesh = kit.build(detail);
        let upload = |bytes, usage| {
            gpu.renderer()
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("field arms mesh"),
                    contents: bytes,
                    usage,
                })
        };
        let model = Mesh {
            kit,
            detail,
            batches: Batches::new(&mesh),
            geometry: upload(
                bytemuck::cast_slice(&mesh.vertices),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: upload(
                bytemuck::cast_slice(&mesh.indices),
                wgpu::BufferUsages::INDEX,
            ),
            elements: mesh.indices.len() as u32,
        };
        // Keep one build per firearm. Cycling finishes or attachments cannot
        // accumulate buffers even if the user never leaves the room.
        self.models.retain(|m| m.kit.slot != kit.slot);
        self.models.push(model);
        self.models.len() - 1
    }

    fn scope(
        &mut self,
        gpu: &mut GpuApp,
        camera: Object3D,
        frame: Frame,
        kit: Kit,
    ) -> Result<(), String> {
        if frame.scope <= 0. || kit.sockets().aperture <= 0. {
            return Ok(());
        }
        let s = kit.sockets();
        let share = FOCAL * s.aperture / s.relief;
        let size = ((gpu.size().1 as f32 * share / 64.).ceil() as u32 * 64).clamp(256, 1024);
        if self.lens.width != size {
            let device = &gpu.renderer().device;
            self.lens
                .set_size(device, size, size)
                .map_err(|e| e.to_string())?;
            self.paint = bindings(
                device,
                &self.weapon,
                &self.uniforms,
                &self.sampler,
                &self.lens.view,
                None,
                None,
            );
        }
        let NodeKind::Camera(Camera::Perspective(cam)) = &mut gpu
            .scene_mut()
            .get_mut(camera)
            .map_err(|e| e.to_string())?
            .kind
        else {
            return Ok(());
        };
        let previous = (cam.fov, cam.aspect);
        cam.aspect = 1.;
        cam.fov = f64::from(
            (2. * ((frame.hip_fov / 2.).tan() * share / frame.zoom.max(1.)).atan()).to_degrees(),
        );
        let result = gpu.render_to(camera, &self.lens);
        if let NodeKind::Camera(Camera::Perspective(cam)) = &mut gpu
            .scene_mut()
            .get_mut(camera)
            .map_err(|e| e.to_string())?
            .kind
        {
            (cam.fov, cam.aspect) = previous;
        }
        result.map_err(|e| e.to_string())
    }

    fn draw(&mut self, renderer: &Renderer, scene: &RenderTarget, index: usize, data: &Uniforms) {
        let mesh = &self.models[index];
        renderer
            .queue
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(data));
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        if data.focus[3] * self.view.height as f32 >= 0.5 {
            let size = scene.texture.size();
            if self.backdrop.as_ref().is_none_or(|b| b.size() != size) {
                let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("reload focus"),
                    size,
                    dimension: wgpu::TextureDimension::D2,
                    format: scene.texture.format(),
                    mip_level_count: 1,
                    sample_count: 1,
                    usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                self.composite = bindings(
                    &renderer.device,
                    &self.overlay,
                    &self.uniforms,
                    &self.sampler,
                    &self.view.view,
                    self.view.depth_view.as_ref(),
                    Some(&texture.create_view(&Default::default())),
                );
                self.backdrop = Some(texture);
            }
            if let Some(backdrop) = &self.backdrop {
                encoder.copy_texture_to_texture(
                    scene.texture.as_image_copy(),
                    backdrop.as_image_copy(),
                    size,
                );
            }
        }
        let rect = {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("view weapon"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view.multisampled_views[0],
                    depth_slice: None,
                    resolve_target: Some(&self.view.view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: self.view.depth_view.as_ref().map(|view| {
                    wgpu::RenderPassDepthStencilAttachment {
                        view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.weapon);
            pass.set_bind_group(0, &self.paint, &[]);
            pass.set_vertex_buffer(0, mesh.geometry.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            mesh.batches
                .draw(data, self.view.width, self.view.height, |range| {
                    pass.draw_indexed(range, 0, 0..1)
                })
        };
        if let Some([x, y, width, height]) = rect {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("foreground focus"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &scene.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.overlay);
            pass.set_scissor_rect(x, y, width, height);
            pass.set_bind_group(0, &self.composite, &[]);
            pass.draw(0..3, 0..1);
        }
        renderer.queue.submit([encoder.finish()]);
    }
}

#[derive(Default)]
pub(super) struct Arms {
    pub software: bool,
    pub frame: Frame,
    pass: Option<Pass>,
    pub frames: u32,
    pub scopes: u32,
    pub flashed: bool,
}

impl Arms {
    /// The scope uses one sample where the main picture uses four. Asking for
    /// both pipelines here keeps a first impact visible through the glass.
    pub(super) fn prepare_lens(&self, gpu: &mut GpuApp, camera: Object3D) -> Result<(), String> {
        if let Some(pass) = self.pass.as_ref().filter(|p| p.lens.width == 1) {
            gpu.render_to(camera, &pass.lens)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn stow(&mut self) {
        // Release depth, lens and mesh allocations. The adapter choice
        // survives holstering, death, driving and temporary menus.
        *self = Self {
            software: self.software,
            ..Self::default()
        };
    }

    pub fn present(
        &mut self,
        gpu: &mut GpuApp,
        camera: Object3D,
        sky: f64,
        roof: f64,
        practice: Option<(i32, i32)>,
        output: CanvasOutput,
    ) -> Result<(), String> {
        self.flashed = false;
        let f = self.frame;
        let Some(kit) = f.kit().filter(|_| !f.flat) else {
            return gpu.present_resized(output).map_err(|e| e.to_string());
        };
        if self.pass.is_none() {
            self.pass = Some(Pass::new(gpu)?);
        }
        let Some(pass) = self.pass.as_mut() else {
            return Err("No foreground pipeline".into());
        };
        let (w, h) = gpu.size();
        if (pass.view.width, pass.view.height) != (w, h) {
            let device = &gpu.renderer().device;
            pass.view
                .set_size(device, w, h)
                .map_err(|e| e.to_string())?;
            pass.backdrop = None;
            pass.composite = bindings(
                device,
                &pass.overlay,
                &pass.uniforms,
                &pass.sampler,
                &pass.view.view,
                pass.view.depth_view.as_ref(),
                None,
            );
        }
        let detail = if self.software && !f.preview {
            Detail::Compact
        } else {
            Detail::Full
        };
        let index = pass.prepare(gpu, kit, detail);
        pass.scope(gpu, camera, f, kit)?;
        let eye = gpu.scene().get(camera).map_err(|e| e.to_string())?;
        let sun = gpu.scene().get(gpu.sun_node()).map_err(|e| e.to_string())?;
        let l = eye.quaternion.inverse() * sun.position.normalize_or(Vector3::Y);
        let key = [
            l.x as f32,
            l.y as f32,
            -l.z as f32,
            (sky * (1. - 0.55 * roof)) as f32,
        ];
        let mut data = f.uniforms(kit, w as f32 / h.max(1) as f32, key);
        if !f.preview {
            let up = eye.quaternion.inverse() * Vector3::Y;
            data.up = [up.x as f32, up.y as f32, -up.z as f32, 0.];
            if let Some(room) = practice {
                // The camera looks along -Z. Both the room and the view
                // mesh use +Z forward, on opposite sides of the camera.
                let probes = [data.matrices[0][3], data.muzzle].map(|[x, y, z, _]| {
                    let offset = Vector3::new(x.into(), y.into(), -f64::from(z)) / 1000.;
                    let pos = eye.position + eye.quaternion * offset;
                    [pos.x as f32, -pos.z as f32, pos.y as f32]
                });
                let [rear, front] = crate::training::light::sunlight(room, probes);
                data.sunlight = [1.08, 0.87, 0.62, rear];
                data.ambient = [0.57, 0.73, 0.94, front];
            } else {
                let fill = gpu
                    .scene()
                    .get(gpu.hemi_node())
                    .map_err(|e| e.to_string())?;
                // Follow the same moving sun, moon, weather and hemisphere
                // as the world. Preserve some skylight under a roof.
                let radiance = |c: Vector3, power: f64, visibility: f64| {
                    (c * power).extend(visibility).as_vec4().to_array()
                };
                let visibility = 1. - 0.86 * roof;
                if let NodeKind::Light(Light::Directional {
                    color, intensity, ..
                }) = &sun.kind
                {
                    data.sunlight = radiance(
                        color.0,
                        (*intensity / std::f64::consts::PI).clamp(0.2, 1.45),
                        visibility,
                    );
                }
                if let NodeKind::Light(Light::Hemisphere {
                    sky,
                    ground,
                    intensity,
                    ..
                }) = &fill.kind
                {
                    let bounce = (*intensity / std::f64::consts::PI).clamp(0.4, 1.35);
                    data.ambient = radiance(sky.0, bounce, visibility);
                    if ground.0.length_squared() > 0. {
                        data.ground = radiance(ground.0, 0.54 * bounce, 0.);
                    }
                }
            }
        }
        gpu.present_resized_with(|renderer, target| pass.draw(renderer, target, index, &data))
            .map_err(|e| e.to_string())?;
        self.flashed = data.signal[0] > 0.;
        self.frames = self.frames.wrapping_add(1);
        if f.scope > 0. {
            self.scopes = self.scopes.wrapping_add(1);
        }
        Ok(())
    }

    pub fn stats(&self) -> Vec<u32> {
        let meshes = self.pass.as_ref().map_or(&[][..], |p| p.models.as_slice());
        let count = meshes
            .iter()
            .find(|m| Some(m.kit) == self.frame.kit())
            .map_or(0, |m| m.elements / 3);
        vec![
            self.frame.slot.into(),
            count,
            meshes.len() as u32,
            self.frames,
            self.scopes,
        ]
    }
}
