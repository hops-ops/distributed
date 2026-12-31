//! Contact shadows and glossy screen-space reflections for Habitats.
//! The scene is forward rendered. Reconstruct static-world motion from
//! camera transforms and let depth rejection handle moving silhouettes.
use distributed_game_denoiser::{
    FrameCamera, FrameGuides, ReflectionDenoiser, ReflectionInputs, ReflectionOptions,
    ShadowDenoiser, ShadowInputs, ShadowOptions, Size,
};
use distributed_game_three::{
    gpu::{GpuApp, GpuError, PhotoPass},
    three_rs_wasm::{
        camera::PerspectiveCamera,
        math::{Matrix4, Vector3},
        render_target::RenderTarget,
        renderer::Renderer,
    },
    wgpu::*,
};
use std::{cell::Cell, rc::Rc};

#[derive(Default, Clone, Copy)]
struct Light {
    sun: [f32; 4],
    house: [[f32; 4]; 2],
    cut: bool,
    first_person: bool,
    mode: u8,
}

#[derive(Default)]
pub(super) struct Controls(Rc<Cell<Light>>);

impl Controls {
    pub fn set(&self, gpu: &mut GpuApp, mode: u8) {
        let mut light = self.0.get();
        if mode == light.mode {
            return;
        }
        if mode == 0 {
            gpu.set_photo_pass(None);
        } else if light.mode == 0 {
            gpu.set_photo_pass(Some(Box::new(Rays::new(gpu.renderer(), self.0.clone()))));
        }
        light.mode = mode;
        light.cut = true;
        self.0.set(light);
    }
    pub fn reset(&self) {
        self.0.set(Light {
            cut: true,
            ..self.0.get()
        });
    }
    /// The house is that of climate.wgsl: where its walls are, and its roof.
    pub fn update(&self, sun: Vector3, wet: f32, house: [[f32; 4]; 2], first_person: bool) {
        let mut light = self.0.get();
        light.house = house;
        light.sun = [sun.x as f32, sun.y as f32, sun.z as f32, wet.clamp(0., 1.)];
        light.cut |= light.first_person != first_person;
        light.first_person = first_person;
        self.0.set(light);
    }
}

struct Images {
    size: Size,
    normal: Texture,
    visibility: Texture,
    radiance: Texture,
    hit: Texture,
    depth: Texture,
    motion: Texture,
    rough: Texture,
}

impl Images {
    fn new(device: &Device, size: Size) -> Self {
        use TextureFormat::{R32Float, Rg32Float, Rgba16Float};
        let image = |name, format| {
            device.create_texture(&TextureDescriptor {
                label: Some(name),
                size: Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::STORAGE_BINDING,
                view_formats: &[],
            })
        };
        Self {
            size,
            normal: image("rays normal", Rgba16Float),
            visibility: image("rays visibility", Rgba16Float),
            radiance: image("rays radiance", Rgba16Float),
            hit: image("rays distance", R32Float),
            depth: image("rays depth", R32Float),
            motion: image("rays motion", Rg32Float),
            rough: image("rays roughness", R32Float),
        }
    }
    fn guides(&self) -> FrameGuides<'_> {
        FrameGuides {
            depth: &self.depth,
            normal: &self.normal,
            motion: &self.motion,
            roughness: Some(&self.rough),
        }
    }
}

struct Rays {
    light: Rc<Cell<Light>>,
    images: Option<Images>,
    shadow: ShadowDenoiser,
    reflection: ReflectionDenoiser,
    trace: ComputePipeline,
    guides: ComputePipeline,
    combine: RenderPipeline,
    params: Buffer,
    previous: Option<(Matrix4, Matrix4)>,
    frame: u32,
}

impl Rays {
    fn new(renderer: &Renderer, light: Rc<Cell<Light>>) -> Self {
        let device = &renderer.device;
        let label = Some("Habitats screen-space rays");
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label,
            source: ShaderSource::Wgsl(include_str!("denoise.wgsl").into()),
        });
        let compute = |name| {
            device.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        // Add reflected radiance and attenuate the existing colour by contact
        // shadow opacity. Preserve the scattering data in the HDR alpha channel.
        let combine = device.create_render_pipeline(&RenderPipelineDescriptor {
            label,
            layout: None,
            vertex: VertexState {
                module: &module,
                entry_point: Some("screen"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some("combine"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format: TextureFormat::Rgba16Float,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::COLOR,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        Self {
            light,
            images: None,
            previous: None,
            frame: 0,
            shadow: ShadowDenoiser::new(
                device.clone(),
                renderer.queue.clone(),
                ShadowOptions {
                    timestamps: false,
                    ..Default::default()
                },
            ),
            reflection: ReflectionDenoiser::new(
                device.clone(),
                renderer.queue.clone(),
                ReflectionOptions {
                    timestamps: false,
                    ..Default::default()
                },
            ),
            trace: compute("trace"),
            guides: compute("guides"),
            combine,
            params: device.create_buffer(&BufferDescriptor {
                label,
                size: 17 * 16,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }
}

impl PhotoPass for Rays {
    fn apply(
        &mut self,
        r: &Renderer,
        target: &RenderTarget,
        camera: &PerspectiveCamera,
        world: Matrix4,
    ) -> Result<(), GpuError> {
        let size = Size {
            width: target.width.div_ceil(2),
            height: target.height.div_ceil(2),
        };
        let device = &r.device;
        let fail = |e: distributed_game_denoiser::DenoiserError| GpuError(e.to_string());
        if self.images.as_ref().is_none_or(|i| i.size != size) {
            self.shadow.configure(size).map_err(fail)?;
            self.reflection.configure(size).map_err(fail)?;
            self.images = Some(Images::new(device, size));
            self.previous = None;
        }
        let images = self.images.as_ref().expect("allocated above");
        let view = world.inverse();
        let projection = camera
            .projection_matrix()
            .map_err(|e| GpuError(e.to_string()))?;
        let clip = projection * view;
        let mut light = self.light.get();
        let old = self.previous.filter(|(last, lens)| {
            !light.cut
                && *lens == projection
                && last.w_axis.distance(world.w_axis) < 3.
                && last.z_axis.dot(world.z_axis) > 0.85
        });
        if old.is_none() {
            self.shadow.reset_history();
            self.reflection.reset_history();
        }
        let (prev_world, prev_projection) = old.unwrap_or((world, projection));
        let prev_view = prev_world.inverse();
        let mut params = [[0f32; 4]; 17];
        for (dst, m) in params.as_chunks_mut::<4>().0.iter_mut().zip([
            clip,
            clip.inverse(),
            prev_projection * prev_view,
        ]) {
            dst.copy_from_slice(&m.as_mat4().to_cols_array_2d());
        }
        params[12] = world.w_axis.as_vec4().to_array();
        params[12][3] = (self.frame % 1024) as f32;
        params[13] = light.sun;
        params[14] = [camera.near as f32, camera.far as f32, 0., 0.];
        params[15..].copy_from_slice(&light.house);
        r.queue
            .write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
        let camera = FrameCamera {
            view: view.as_mat4().to_cols_array(),
            projection: projection.as_mat4().to_cols_array(),
            prev_view: prev_view.as_mat4().to_cols_array(),
            prev_projection: prev_projection.as_mat4().to_cols_array(),
            near: camera.near as f32,
            far: camera.far as f32,
            position: None,
            reversed_depth: false,
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        let depth = target
            .depth_view
            .as_ref()
            .ok_or_else(|| GpuError("missing Habitats depth".into()))?;
        let bind = |layout: &BindGroupLayout, inputs: &[(u32, &Texture)]| {
            let views: Vec<_> = inputs
                .iter()
                .map(|(i, t)| (*i, t.create_view(&Default::default())))
                .collect();
            let mut entries = vec![
                BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(depth),
                },
            ];
            entries.extend(views.iter().map(|(binding, v)| BindGroupEntry {
                binding: *binding,
                resource: BindingResource::TextureView(v),
            }));
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("Habitats rays"),
                layout,
                entries: &entries,
            })
        };
        let mut run = |pipe: &ComputePipeline, inputs: &[(u32, &Texture)]| {
            let group = bind(&pipe.get_bind_group_layout(0), inputs);
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
        };
        run(
            &self.trace,
            &[
                (2, &target.texture),
                (3, &images.normal),
                (4, &images.visibility),
                (5, &images.radiance),
                (6, &images.hit),
            ],
        );
        let (shadow, reflection) = if light.mode == 2 {
            (&images.visibility, &images.radiance)
        } else {
            run(
                &self.guides,
                &[
                    (7, &images.normal),
                    (8, &images.depth),
                    (9, &images.motion),
                    (10, &images.rough),
                ],
            );
            self.shadow
                .encode(
                    &mut encoder,
                    ShadowInputs {
                        visibility: &images.visibility,
                    },
                    images.guides(),
                    camera,
                )
                .map_err(fail)?;
            self.reflection
                .encode(
                    &mut encoder,
                    ReflectionInputs {
                        radiance: &images.radiance,
                        hit_distance: &images.hit,
                    },
                    images.guides(),
                    camera,
                )
                .map_err(fail)?;
            (
                self.shadow.output().expect("encoded"),
                self.reflection.output().expect("encoded"),
            )
        };
        let group = bind(
            &self.combine.get_bind_group_layout(0),
            &[(7, &images.normal), (11, shadow), (12, reflection)],
        );
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Habitats lighting"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &target.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.combine);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        r.queue.submit(Some(encoder.finish()));
        self.previous = Some((world, projection));
        self.frame = self.frame.wrapping_add(1);
        light.cut = false;
        self.light.set(light);
        Ok(())
    }
}
