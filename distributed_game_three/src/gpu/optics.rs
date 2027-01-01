//! Screen-space light transport at a fraction of the frame resolution.
//! Read the same HDR source image in each evaluation. A single joint
//! bilateral reconstruction applies the results before temporal resolve.
use std::rc::Rc;

use super::{
    photo::{flat, gpu_error, Pool, FORMAT},
    GpuApp, GpuError, GpuNode, Light, NodeKind, PassLabels, ReflectionFrame, RenderTarget,
    Renderer, Scene, Vector3,
};
use crate::{
    film::{shaders, Atmosphere, Film, Image, Pass, Shot, SunlitRoom},
    render::probes::{Field, DIMENSIONS},
};
use three_rs_wasm::{
    camera::{OrthographicCamera, PerspectiveCamera},
    math::Matrix4,
    postprocessing::Effect,
    render_target::RenderTargetOptions,
};

impl GpuApp {
    /// Compile the optional lighting passes for a photographic view. Call once
    /// before changing quality. No extra shaders are mounted for other views.
    ///
    /// # Errors
    /// Returns a GPU error for a non-photographic target or a rejected shader.
    pub async fn enable_transport(&mut self, film: Film) -> Result<(), GpuError> {
        let Some(photo) = &self.photo else {
            return Err(GpuError("Light transport needs photographic output".into()));
        };
        if self.transport.is_none() {
            self.transport =
                Some(Transport::new(&self.renderer, &self.target, &photo.pool.empty.view).await?);
        }
        self.set_film(film);
        Ok(())
    }

    /// Compile deferred transport independently of the live frame loop. The
    /// temporary depth attachment stays valid while normal frames resize.
    /// # Errors
    /// Returns a GPU error if photographic output is unavailable or compilation fails.
    pub fn prepare_transport(
        &self,
    ) -> Result<
        impl std::future::Future<Output = Result<PreparedTransport, GpuError>> + 'static,
        GpuError,
    > {
        let Some(photo) = &self.photo else {
            return Err(GpuError("Light transport needs photographic output".into()));
        };
        let renderer = self.renderer.clone();
        let empty = photo.pool.empty.view.clone();
        let samples = self.target.options.samples;
        Ok(async move {
            let target = RenderTarget::with_options(
                &renderer.device,
                1,
                1,
                RenderTargetOptions {
                    samples,
                    format: FORMAT,
                    ..Default::default()
                },
            )
            .map_err(gpu_error)?;
            let transport = Transport::new(&renderer, &target, &empty).await?;
            Ok(PreparedTransport {
                renderer,
                transport,
            })
        })
    }

    /// Install asynchronously prepared transport. Its depth binding is
    /// replaced with the current scene attachment on the first render.
    /// # Errors
    /// Returns a GPU error if the prepared pipelines belong to another renderer.
    pub fn install_transport(&mut self, prepared: PreparedTransport) -> Result<(), GpuError> {
        if !Rc::ptr_eq(&self.renderer, &prepared.renderer) {
            return Err(GpuError(
                "Light transport belongs to another renderer".into(),
            ));
        }
        self.transport = Some(prepared.transport);
        Ok(())
    }

    /// Current compiled shot, including logical resources and physical slots.
    /// Non-photographic views bypass the graph.
    pub fn shot(&self) -> Option<&Shot> {
        self.photo.as_ref().map(|_| &self.shot)
    }

    /// Apply changed budgets or a debug view. The next frame resizes the
    /// scratch pool. An unchanged setting performs no allocation. Before
    /// transport is enabled, only shots without a surface pass can run.
    pub fn set_film(&mut self, film: Film) {
        let Some(photo) = &self.photo else {
            return;
        };
        if self.shot.film != film {
            // Different illumination can land in the same pooled image
            // (e.g. exchanging air for indirect). Do not accumulate its
            // old contents. Flags pruned by the tier need no reset.
            let next = film.compile_for_adapter(self.temporal.is_some(), photo.stages.compact());
            if self.transport.is_none() && next.has(Pass::Surface) {
                return;
            }
            if self.shot.film.inspect != film.inspect
                || self.shot.plan.steps() != next.plan.steps()
                || (next.has(Pass::Surface) && self.shot.film.reduction() != film.reduction())
            {
                self.reset_temporal();
            }
            self.shot = next;
        }
    }

    /// Update the sky and medium without changing any gameplay weather.
    pub fn set_atmosphere(&mut self, atmosphere: Atmosphere) {
        if let Some(transport) = &mut self.transport {
            transport.atmosphere = atmosphere;
        }
    }

    /// Set the local medium and reflecting floor. Pass the default when
    /// leaving the room or rebasing outside the scene.
    pub fn set_sunlit_room(&mut self, volume: SunlitRoom) {
        if let Some(transport) = &mut self.transport {
            transport.volume = volume;
        }
    }

    /// Upload the bounded probe grid once per lighting refresh. Supplying
    /// the current origin in f64 keeps the grid fixed through handoffs.
    pub fn upload_probes(&mut self, field: &Field, origin: [f64; 3]) {
        if let Some(transport) = &mut self.transport {
            let [x, y, z] = field.first(origin);
            transport.first = [x, y, z, 1.];
            // Two filtered XY reads and one Z blend must average energy,
            // including dim cells next to a bright one. A nonlinear encoding
            // would need eight manual reads to recover that interpolation.
            for (dst, &value) in transport.probe_pixels.iter_mut().zip(field.pixels()) {
                *dst = half::f16::from_f32(value.clamp(0., 4.)).to_bits();
            }
            self.renderer.queue.write_texture(
                transport.probes.texture.as_image_copy(),
                bytemuck::cast_slice(&transport.probe_pixels),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(transport.probes.width * 8),
                    rows_per_image: None,
                },
                transport.probes.texture.size(),
            );
        }
    }
}

/// Optional lighting pipelines prepared independently of a mounted frame loop.
pub struct PreparedTransport {
    renderer: Rc<Renderer>,
    transport: Transport,
}

pub(super) struct Transport {
    surface: Effect,
    ranges: Effect,
    indirect: Effect,
    reflection: Effect,
    air: Effect,
    combine: Effect,
    probes: RenderTarget,
    probe_pixels: Vec<u16>,
    first: [f32; 4],
    atmosphere: Atmosphere,
    volume: SunlitRoom,
    sampler: wgpu::Sampler,
    depth: wgpu::Texture,
    fallback: wgpu::TextureView,
    shadow: Option<wgpu::Texture>,
    revision: u64,
    bindings: [Option<usize>; 6],
    external: Option<[wgpu::Texture; 3]>,
}

pub(super) struct View<'a> {
    pub scene: &'a Scene,
    pub camera: GpuNode,
    pub sun: GpuNode,
    pub lens: &'a PerspectiveCamera,
    pub jitter: [f32; 2],
    pub early_contacts: bool,
    pub external: Option<ReflectionFrame<'a>>,
    pub renderer: &'a Renderer,
    pub target: &'a RenderTarget,
    pub pool: &'a Pool,
    pub shot: &'a Shot,
    pub labels: &'a PassLabels,
}

fn depth_layer(map: &wgpu::Texture) -> wgpu::TextureView {
    map.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        array_layer_count: Some(1),
        ..Default::default()
    })
}

impl Transport {
    pub async fn new(
        renderer: &Renderer,
        scene: &RenderTarget,
        empty: &wgpu::TextureView,
    ) -> Result<Self, GpuError> {
        let missing = || GpuError("Missing scene depth".into());
        let device = &renderer.device;
        let depth = scene.depth_view.as_ref().ok_or_else(missing)?;
        let surface = if scene.options.samples > 1 {
            Effect::with_multisampled_depth(renderer, FORMAT, shaders::SURFACE, depth).await
        } else {
            let source = shaders::SURFACE.replace("depth_multisampled_2d", "depth_2d");
            Effect::with_depth(renderer, FORMAT, &source, depth).await
        }
        .map_err(gpu_error)?;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("probe interpolation"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let [x, y, z] = DIMENSIONS.map(|v| v as u32);
        let probes = flat(renderer, [x, y * z], FORMAT)?;
        let field = (&probes.view, &sampler);
        let none = (empty, &sampler);
        // The shadow atlas only exists once a caster has been rendered.
        let fallback = depth_layer(&device.create_texture(&wgpu::TextureDescriptor {
            label: Some("unshadowed atmosphere"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            format: wgpu::TextureFormat::Depth32Float,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }));
        Ok(Self {
            surface,
            depth: scene.depth_texture().ok_or_else(missing)?.clone(),
            ranges: Effect::new(renderer, wgpu::TextureFormat::Rg16Float, shaders::RANGE)
                .await
                .map_err(gpu_error)?,
            indirect: Effect::with_depth_and_textures(
                renderer,
                FORMAT,
                shaders::INDIRECT,
                &fallback,
                &[field],
            )
            .await
            .map_err(gpu_error)?,
            reflection: Effect::with_textures(
                renderer,
                FORMAT,
                shaders::REFLECTION,
                &[field, none, none, none, none, none],
            )
            .await
            .map_err(gpu_error)?,
            air: Effect::with_depth_and_textures(
                renderer,
                FORMAT,
                shaders::AIR,
                &fallback,
                &[field],
            )
            .await
            .map_err(gpu_error)?,
            combine: Effect::with_textures(renderer, FORMAT, shaders::COMBINE, &[none; 4])
                .await
                .map_err(gpu_error)?,
            probes,
            probe_pixels: vec![0; 4 * DIMENSIONS.iter().product::<usize>()],
            atmosphere: Atmosphere::default(),
            volume: SunlitRoom::default(),
            first: [0.; 4],
            fallback,
            shadow: None,
            sampler,
            revision: 0,
            bindings: [None; 6],
            external: None,
        })
    }

    fn bind(&mut self, view: &View<'_>, shadow: Option<wgpu::Texture>) -> Result<(), GpuError> {
        let View {
            renderer,
            target,
            pool,
            shot,
            ..
        } = view;
        let missing = || GpuError("Missing scene depth".into());
        let depth = target.depth_texture().ok_or_else(missing)?;
        if *depth != self.depth {
            self.surface
                .set_depth(renderer, target.depth_view.as_ref().ok_or_else(missing)?)
                .map_err(gpu_error)?;
            self.depth = depth.clone();
        }
        let field = (&self.probes.view, &self.sampler);
        if self.shadow != shadow {
            let layer = shadow.as_ref().map(depth_layer);
            for pass in [&mut self.indirect, &mut self.air] {
                pass.set_depth_and_textures(
                    renderer,
                    layer.as_ref().unwrap_or(&self.fallback),
                    &[field],
                )
                .map_err(gpu_error)?;
            }
            self.shadow = shadow;
        }
        let names = [
            Image::Tiles,
            Image::Spans,
            Image::Bounce,
            Image::Gloss,
            Image::Air,
            Image::Open,
        ];
        // The contact inspection reads Open in Develop. Bind it here only
        // when the graph includes contact shading during reconstruction.
        let needed = |name| name != Image::Open || (view.early_contacts && shot.has(Pass::Surface));
        let bindings = names.map(|name| shot.plan.slot(name).filter(|_| needed(name)));
        let external = view.external.as_ref().map(|frame| {
            [
                frame.radiance.clone(),
                frame.raw.clone(),
                frame.surface.clone(),
            ]
        });
        let pool_changed = self.revision != pool.revision() || self.bindings != bindings;
        if pool_changed || self.external != external {
            let [tiles, spans, bounce, gloss, air, contacts] = names.map(|name| {
                let target = if needed(name) {
                    pool.get(shot, name)
                } else {
                    &pool.empty
                };
                (&target.view, &self.sampler)
            });
            let external_views = external.as_ref().map(|textures| {
                textures
                    .each_ref()
                    .map(|texture| texture.create_view(&Default::default()))
            });
            let [filtered, raw, surface] = external_views
                .as_ref()
                .map_or([(&pool.empty.view, &self.sampler); 3], |views| {
                    views.each_ref().map(|texture| (texture, &self.sampler))
                });
            self.reflection
                .set_textures(renderer, &[field, tiles, spans, filtered, raw, surface])
                .map_err(gpu_error)?;
            if pool_changed {
                self.combine
                    .set_textures(renderer, &[bounce, gloss, air, contacts])
                    .map_err(gpu_error)?;
            }
            self.revision = pool.revision();
            self.bindings = bindings;
            self.external = external;
        }
        Ok(())
    }

    fn parameters(&self, view: &View<'_>) -> Result<[[f32; 4]; 16], GpuError> {
        let mut rows = [[0.; 4]; 16];
        let View {
            scene,
            camera,
            sun,
            lens,
            jitter,
            target,
            shot,
            ..
        } = view;
        let camera = scene.get(*camera).map_err(gpu_error)?;
        let matrix = camera.matrix_world.as_mat4();
        let (frustum, offset) = super::photo::projection(lens, *jitter)?;
        rows[0] = frustum;
        rows[1] = [
            target.width as f32,
            target.height as f32,
            offset[0],
            offset[1],
        ];
        rows[2] = matrix
            .w_axis
            .truncate()
            .extend(self.atmosphere.wetness.clamp(0., 1.))
            .to_array();
        rows[3] = matrix
            .x_axis
            .truncate()
            .extend(shot.film.tier.map_or(0., |tier| tier as u8 as f32))
            .to_array();
        rows[4] = matrix
            .y_axis
            .truncate()
            .extend(shot.film.inspect as u8 as f32)
            .to_array();
        rows[5] = (-matrix.z_axis).to_array();
        rows[5][3] = f32::from(view.early_contacts);
        let [r, g, b] = self.atmosphere.sky;
        rows[6] = [r, g, b, self.atmosphere.density.clamp(0., 0.03)];
        let node = scene.get(*sun).map_err(gpu_error)?;
        if let NodeKind::Light(Light::Directional {
            color,
            intensity,
            target,
        }) = &node.kind
        {
            let position = node.matrix_world.w_axis.truncate();
            let direction = (position - *target).normalize_or_zero();
            rows[7] = direction
                .extend(*intensity / std::f64::consts::PI)
                .as_vec4()
                .to_array();
            rows[8] = color.0.extend(0.).as_vec4().to_array();
            if self.shadow.is_some() {
                let s = &node.shadow;
                let e = s.extent;
                let [left, right, top, bottom] = s.bounds.unwrap_or([-e, e, e, -e]);
                let projection = OrthographicCamera {
                    left,
                    right,
                    top,
                    bottom,
                    near: s.near,
                    far: s.far,
                    ..Default::default()
                }
                .projection_matrix()
                .map_err(gpu_error)?;
                let up = if direction.cross(node.up).length_squared() < 1e-10 {
                    Vector3::Z
                } else {
                    node.up
                };
                let aim = Matrix4::look_at_rh(position, *target, up);
                let vp = (projection * aim).as_mat4();
                if vp.is_finite() {
                    rows[8][3] = 1.;
                    rows[12..16].copy_from_slice(&vp.to_cols_array_2d());
                }
            }
        }
        rows[9] = self.first;
        rows[10] = [
            f32::from(shot.has(Pass::Indirect)),
            if !shot.has(Pass::Reflection) {
                0.
            } else if view.external.is_some() {
                2.
            } else {
                1.
            },
            f32::from(shot.has(Pass::Air)),
            shot.film.reduction() as f32,
        ];
        let [r, g, b] = self.atmosphere.horizon;
        rows[11] = [
            r,
            g,
            b,
            self.atmosphere.reach.clamp(1., lens.far.max(1.) as f32),
        ];
        Ok(rows)
    }

    pub fn compose(&mut self, view: View<'_>) -> Result<(), GpuError> {
        let renderer = view.renderer;
        let sun = view.scene.get(view.sun).map_err(gpu_error)?;
        let needs_sun = view.shot.has(Pass::Air) || view.shot.has(Pass::Indirect);
        let shadow = if needs_sun && sun.cast_shadow && !sun.shadow.reversed_depth {
            renderer.shadow_atlas().filter(|map| {
                // The mounted sun is inserted before every game-owned light.
                // Its atlas layer is zero. Later layers can include a close map.
                let size = sun.shadow.map_size.unwrap_or(view.scene.shadow_map_size);
                map.width() == size && map.height() == size
            })
        } else {
            None
        };
        self.bind(&view, shadow)?;
        // Retire superseded atlas and depth bindings even when the shot
        // no longer requires transport (a low tier, or raw inspection).
        if !view.shot.has(Pass::Surface) {
            return Ok(());
        }
        let params = self.parameters(&view)?;
        let external = view.external.is_some();
        let View {
            shot,
            target,
            pool,
            labels,
            ..
        } = view;
        let image = |name| pool.get(shot, name);
        for step in shot.plan.steps() {
            let (label, pass) = match step.pass {
                Pass::Surface => ("Surface", &mut self.surface),
                Pass::Tiles | Pass::Spans => {
                    if external {
                        continue;
                    }
                    labels.mark("Depth hierarchy");
                    self.ranges.parameters[0][0] = f32::from(step.pass == Pass::Tiles);
                    self.ranges
                        .apply(
                            renderer,
                            image(step.reads[0]),
                            None,
                            image(step.writes[0].0),
                        )
                        .map_err(gpu_error)?;
                    continue;
                }
                Pass::Indirect => ("Indirect", &mut self.indirect),
                Pass::Reflection => ("Reflection", &mut self.reflection),
                Pass::Air => ("Atmosphere", &mut self.air),
                Pass::Combine => ("Reconstruct", &mut self.combine),
                _ => continue,
            };
            labels.mark(label);
            pass.parameters = params;
            if matches!(step.pass, Pass::Air | Pass::Indirect) {
                self.volume.write(&mut pass.parameters, step.pass);
            }
            let guide = (step.pass != Pass::Surface).then(|| image(Image::Surface));
            let output = image(step.writes[0].0);
            pass.apply(renderer, target, guide, output)
                .map_err(gpu_error)?;
        }
        Ok(())
    }
}
