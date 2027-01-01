//! Contact shadows and glossy screen-space reflections for Habitats.
//! The scene is forward rendered. Reconstruct static-world motion from
//! camera transforms and let depth rejection handle moving silhouettes.
use distributed_game_denoiser::{
    FrameCamera, FrameGuides, ReflectionDenoiser, ReflectionInputs, ReflectionOptions,
    ShadowDenoiser, ShadowInputs, ShadowOptions, Size,
};
use distributed_game_three::{
    gpu::{GpuApp, GpuError, PhotoPass, ReflectionFrame},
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
    house: [[f32; 4]; 3],
    cut: bool,
    first_person: bool,
    mode: u8,
    route: ReflectionRoute,
}

/// The planned film owns the reflected contribution when its stage reaches
/// the final image. Legacy photography has its own standalone composite.
#[derive(Clone, Copy, Default, PartialEq)]
#[repr(u8)]
pub(super) enum ReflectionRoute {
    #[default]
    Disabled,
    Standalone,
    Transport,
}

#[derive(Default)]
pub(super) struct Controls(Rc<Cell<Light>>);

impl Controls {
    pub fn set(&self, gpu: &mut GpuApp, mode: u8) {
        let mut light = self.0.get();
        if mode == light.mode {
            return;
        }
        gpu.reset_temporal();
        if mode == 0 {
            gpu.set_photo_pass(None);
        } else if light.mode == 0 {
            gpu.set_photo_pass(Some(Box::new(Rays::new(gpu, self.0.clone()))));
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
    /// The house is that of climate.wgsl: where its walls are, its roof, and a room before it.
    pub fn update(
        &self,
        sun: Vector3,
        house: [[f32; 4]; 3],
        first_person: bool,
        route: ReflectionRoute,
    ) {
        let mut light = self.0.get();
        light.house = house;
        light.sun = [sun.x as f32, sun.y as f32, sun.z as f32, 0.];
        light.cut |= light.first_person != first_person || light.route != route;
        light.route = route;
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

#[derive(Clone, Copy)]
struct History {
    world: Matrix4,
    lens: Matrix4,
    projection: Matrix4,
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
    previous: Option<History>,
    jitter: [f32; 2],
    frame: u32,
}

impl Rays {
    fn new(gpu: &GpuApp, light: Rc<Cell<Light>>) -> Self {
        let renderer = gpu.renderer();
        let device = &renderer.device;
        // Both forms of textureLoad use index zero (mip or MSAA sample).
        let source = format!(
            "{}\n{}",
            distributed_game_three::material::MATERIAL_GUIDE_WGSL,
            include_str!("denoise.wgsl")
        );
        let shader = if gpu.depth_samples() == 1 {
            source
                .replace("texture_depth_multisampled_2d", "texture_depth_2d")
                .into()
        } else {
            source.into()
        };
        let label = Some("Habitats screen-space rays");
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label,
            source: ShaderSource::Wgsl(shader),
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
            jitter: [0.; 2],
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
                size: 18 * 16,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }
}

impl PhotoPass for Rays {
    fn set_depth_jitter(&mut self, offset: [f32; 2]) {
        self.jitter = offset;
    }

    fn reflection_frame(&self) -> Option<ReflectionFrame<'_>> {
        let light = self.light.get();
        if light.route != ReflectionRoute::Transport {
            return None;
        }
        let images = self.images.as_ref()?;
        Some(ReflectionFrame {
            radiance: if light.mode == 2 {
                &images.radiance
            } else {
                self.reflection.output()?
            },
            raw: &images.radiance,
            surface: &images.normal,
        })
    }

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
        let lens = camera
            .projection_matrix()
            .map_err(|e| GpuError(e.to_string()))?;
        // Use the true projection for depth reconstruction and motion.
        // Only a change in the unjittered lens invalidates history.
        let [x, y] = self.jitter.map(f64::from);
        let projection = Matrix4::from_translation(Vector3::new(2. * x, -2. * y, 0.)) * lens;
        let current = History {
            world,
            lens,
            projection,
        };
        let clip = projection * view;
        let mut light = self.light.get();
        let old = self.previous.filter(|last| {
            !light.cut
                && last.lens == lens
                && last.world.w_axis.distance(world.w_axis) < 3.
                && last.world.z_axis.dot(world.z_axis) > 0.85
        });
        if old.is_none() {
            self.shadow.reset_history();
            self.reflection.reset_history();
        }
        let previous = old.unwrap_or(current);
        let prev_projection = previous.projection;
        let prev_view = previous.world.inverse();
        let mut params = [[0f32; 4]; 18];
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
        params[14] = [
            camera.near as f32,
            camera.far as f32,
            light.route as u8 as f32,
            0.,
        ];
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
                    (13, &images.visibility),
                ],
            );
            // trace emits full visibility and combine applies zero shadow
            // below this solar elevation. Keep filtering reflections at
            // night, and start a fresh shadow history at sunrise.
            let shadow = if light.sun[1] > 0.02 {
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
                self.shadow.output().expect("encoded")
            } else {
                self.shadow.reset_history();
                &images.visibility
            };
            let reflection = if light.route != ReflectionRoute::Disabled {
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
                self.reflection.output().expect("encoded")
            } else {
                self.reflection.reset_history();
                &images.radiance
            };
            (shadow, reflection)
        };
        let group = bind(
            &self.combine.get_bind_group_layout(0),
            &[
                (7, &images.normal),
                (11, shadow),
                (12, reflection),
                (13, &images.visibility),
                (14, &images.radiance),
            ],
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
        self.previous = Some(current);
        self.frame = self.frame.wrapping_add(1);
        light.cut = false;
        self.light.set(light);
        Ok(())
    }
}
