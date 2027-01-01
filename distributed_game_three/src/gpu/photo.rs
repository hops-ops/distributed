//! Render the photographic stages of a shot. The scratch pool is shared with
//! the transport passes. Only named live resources get a texture.
use super::{GpuError, PassLabels};
use crate::film::{shaders, Image, Pass, Scratch, Shot};
use three_rs_wasm::camera::PerspectiveCamera;
use three_rs_wasm::postprocessing::Effect;
use three_rs_wasm::render_target::{RenderTarget, RenderTargetOptions};
use three_rs_wasm::renderer::Renderer;
use three_rs_wasm::scene::Fog;

#[path = "glow.rs"]
mod glow;

const STRENGTH: f32 = 3.6;

/// Preserve values brighter than white, and the scatter channel in alpha.
pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) fn gpu_error(err: three_rs_wasm::Error) -> GpuError {
    GpuError(err.to_string())
}

pub(super) fn flat(
    renderer: &Renderer,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> Result<RenderTarget, GpuError> {
    let options = RenderTargetOptions {
        format,
        depth_buffer: false,
        ..Default::default()
    };
    RenderTarget::with_options(&renderer.device, width, height, options).map_err(gpu_error)
}

/// The pool has one allocation for each physical slot in the compiled graph.
/// Changing quality drops unreachable transient targets on the next frame.
pub(super) struct Pool {
    slots: Vec<RenderTarget>,
    pub(super) empty: RenderTarget,
    revision: u64,
}

impl Pool {
    pub fn new(renderer: &Renderer) -> Result<Self, GpuError> {
        Ok(Self {
            slots: Vec::new(),
            empty: flat(renderer, [1; 2], FORMAT)?,
            revision: 1,
        })
    }

    pub fn prepare(
        &mut self,
        renderer: &Renderer,
        shot: &Shot,
        scene: [u32; 2],
        display: [u32; 2],
    ) -> Result<(), GpuError> {
        let descriptors = shot.plan.slots();
        if descriptors.len() < self.slots.len() {
            // Each three-rs Effect can cache two groups with their input
            // textures. Dispose the storage after the last submission even
            // when an inactive stage is still holding its old group.
            for old in self.slots.drain(descriptors.len()..) {
                old.dispose();
            }
            self.revision += 1;
        }
        for (index, &kind) in descriptors.iter().enumerate() {
            let format = match kind {
                Scratch::Geometry | Scratch::Field => FORMAT,
                _ => wgpu::TextureFormat::Rg16Float,
            };
            let [w, h] = kind.size(shot.film, scene, display);
            if let Some(slot) = self.slots.get_mut(index) {
                if slot.texture.format() == format && [slot.width, slot.height] == [w, h] {
                    continue;
                }
                let next = flat(renderer, [w, h], format)?;
                std::mem::replace(slot, next).dispose();
            } else {
                self.slots.push(flat(renderer, [w, h], format)?);
            }
            self.revision += 1;
        }
        Ok(())
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn get(&self, shot: &Shot, image: Image) -> &RenderTarget {
        shot.plan
            .slot(image)
            .map_or(&self.empty, |i| &self.slots[i])
    }
}

pub(super) struct Photo {
    pub pool: Pool,
    pub stages: Stages,
}

// Keep effect state independent of the textures read during development.
pub(super) struct Stages {
    occlusion: Effect,
    shade: Option<Effect>,
    depth: wgpu::Texture,
    pyramid: Option<Box<Pyramid>>,
    develop: Effect,
    pub done: RenderTarget,
}

struct Pyramid {
    meter: Effect,
    region: Effect,
    bloom: glow::Glow,
    glow: Option<wgpu::Texture>,
    between: wgpu::Sampler,
    revision: u64,
}

pub(super) struct Exposure<'a> {
    pub renderer: &'a Renderer,
    pub shot: &'a Shot,
    pub camera: &'a PerspectiveCamera,
    pub fog: Option<&'a Fog>,
    pub labels: &'a PassLabels,
    pub early_contacts: bool,
    pub scene: &'a RenderTarget,
    pub depth_jitter: [f32; 2],
    pub cinematic_exposure: Option<f32>,
}

impl Photo {
    pub async fn new(
        renderer: &Renderer,
        scene: &RenderTarget,
        shown: wgpu::TextureFormat,
        temporal: bool,
        compact: bool,
    ) -> Result<Self, GpuError> {
        let format = wgpu::TextureFormat::Rg16Float;
        let depth = scene
            .depth_view
            .as_ref()
            .ok_or_else(|| GpuError("a frame without depth".into()))?;
        let source = include_str!("occlusion.wgsl");
        let occlusion = if scene.options.samples > 1 {
            Effect::with_multisampled_depth(renderer, format, source, depth).await
        } else {
            let source = source.replace("depth_multisampled_2d", "depth_2d");
            Effect::with_depth(renderer, format, &source, depth).await
        };
        let pool = Pool::new(renderer)?;
        let (pyramid, develop) = if compact {
            (None, Effect::new(renderer, shown, shaders::LOCAL).await)
        } else {
            let between = renderer.device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let develop = Effect::with_textures(
                renderer,
                shown,
                shaders::DEVELOP,
                &[(&pool.empty.view, &between); 2],
            )
            .await;
            let pyramid = Pyramid {
                meter: Effect::new(renderer, format, include_str!("meter.wgsl"))
                    .await
                    .map_err(gpu_error)?,
                region: Effect::new(renderer, format, include_str!("region.wgsl"))
                    .await
                    .map_err(gpu_error)?,
                bloom: glow::Glow::new(renderer).await?,
                glow: None,
                between,
                revision: 0,
            };
            (Some(Box::new(pyramid)), develop)
        };
        Ok(Self {
            pool,
            stages: Stages {
                occlusion: occlusion.map_err(gpu_error)?,
                shade: if temporal {
                    Some(
                        Effect::new(renderer, FORMAT, shaders::SHADE)
                            .await
                            .map_err(gpu_error)?,
                    )
                } else {
                    None
                },
                depth: scene
                    .depth_texture()
                    .ok_or_else(|| GpuError("a frame without depth".into()))?
                    .clone(),
                pyramid,
                develop: develop.map_err(gpu_error)?,
                done: flat(renderer, [scene.width, scene.height], shown)?,
            },
        })
    }
}

impl Stages {
    pub fn compact(&self) -> bool {
        self.pyramid.is_none()
    }

    pub fn prepare(
        &mut self,
        pool: &mut Pool,
        view: &Exposure<'_>,
        display: [u32; 2],
    ) -> Result<(), GpuError> {
        let Exposure {
            renderer,
            shot,
            scene,
            labels,
            ..
        } = *view;
        pool.prepare(renderer, shot, [scene.width, scene.height], display)?;
        if let (Some(depth), Some(depth_view)) = (scene.depth_texture(), scene.depth_view.as_ref())
        {
            if *depth != self.depth {
                self.occlusion
                    .set_depth(renderer, depth_view)
                    .map_err(gpu_error)?;
                self.depth = depth.clone();
            }
        }
        if view.early_contacts {
            let open = pool.get(shot, Image::Open);
            obscure(&mut self.occlusion, view, open)?;
            // Transport includes contacts in its own reconstruction. A shot
            // without transport borrows one surface from the transient pool.
            if !shot.has(Pass::Surface) {
                labels.mark("Reconstruct");
                self.shade
                    .as_ref()
                    .ok_or_else(|| GpuError("Missing temporal contact pass".into()))?
                    .apply(
                        renderer,
                        scene,
                        Some(open),
                        pool.get(shot, Image::Illuminated),
                    )
                    .map_err(gpu_error)?;
            }
        }
        Ok(())
    }

    pub fn take(
        &mut self,
        pool: &Pool,
        view: &Exposure<'_>,
        frame: &RenderTarget,
        coverage: Option<&RenderTarget>,
    ) -> Result<(), GpuError> {
        let Exposure {
            renderer,
            shot,
            labels,
            ..
        } = *view;
        if [self.done.width, self.done.height] != [frame.width, frame.height] {
            self.done
                .set_size(&renderer.device, frame.width, frame.height)
                .map_err(gpu_error)?;
        }
        let image = |name| pool.get(shot, name);
        if !shot.has(Pass::Bloom) {
            if let Some(pyramid) = &mut self.pyramid {
                pyramid.bloom.release();
            }
        }
        let mut glow = None;
        for step in shot.plan.steps() {
            match step.pass {
                Pass::Bloom => {
                    labels.mark("Bloom");
                    let pyramid = self.pyramid.as_mut().expect("bloom requires a pyramid");
                    glow = Some(pyramid.bloom.render(renderer, frame, shot.film.tier)?);
                }
                Pass::Obscurance if !view.early_contacts => {
                    obscure(&mut self.occlusion, view, image(Image::Open))?;
                }
                Pass::Meter => {
                    labels.mark("Exposure");
                    let bright = image(Image::Brightness);
                    let meter = &mut self
                        .pyramid
                        .as_mut()
                        .expect("meter requires a pyramid")
                        .meter;
                    meter.parameters[0] =
                        [1. / bright.width as f32, 1. / bright.height as f32, 0., 0.];
                    meter
                        .apply(renderer, frame, None, bright)
                        .map_err(gpu_error)?;
                }
                Pass::Guide | Pass::Region => {
                    let region = &mut self
                        .pyramid
                        .as_mut()
                        .expect("regions require a pyramid")
                        .region;
                    region.parameters[0][0] = f32::from(step.pass == Pass::Region);
                    region
                        .apply(
                            renderer,
                            image(step.reads[0]),
                            None,
                            image(step.writes[0].0),
                        )
                        .map_err(gpu_error)?;
                }
                Pass::Develop => {
                    labels.mark("Develop");
                    if let Some(pyramid) = self
                        .pyramid
                        .as_mut()
                        .filter(|p| p.revision != pool.revision() || p.glow != glow)
                    {
                        let highlight = glow.as_ref().map(|t| t.create_view(&Default::default()));
                        let textures = [
                            (
                                highlight.as_ref().unwrap_or(&pool.empty.view),
                                &pyramid.between,
                            ),
                            (&image(Image::Region).view, &pyramid.between),
                        ];
                        self.develop
                            .set_textures(renderer, &textures)
                            .map_err(gpu_error)?;
                        pyramid.revision = pool.revision();
                        pyramid.glow = glow.take();
                    }
                    self.develop.parameters[0] = [
                        shot.film.inspect as u8 as f32,
                        f32::from(shot.has(Pass::Obscurance) && !view.early_contacts),
                        f32::from(shot.has(Pass::Bloom)),
                        // Only correct the low-pass filter on resolved frames.
                        // Upscaling integrates a wider footprint than native AA.
                        coverage.map_or(0., |mask| {
                            if mask.width == frame.width && mask.height == frame.height {
                                0.6
                            } else {
                                1.4
                            }
                        }),
                    ];
                    self.develop.parameters[1][..2].copy_from_slice(&view.depth_jitter);
                    self.develop.parameters[1][2] = f32::from(view.cinematic_exposure.is_some());
                    self.develop.parameters[1][3] = view.cinematic_exposure.unwrap_or(1.);
                    // A resolved frame already includes its contacts. Reuse
                    // that binding for the confidence of the current sample.
                    let field = coverage.unwrap_or_else(|| image(Image::Open));
                    self.develop
                        .apply(renderer, frame, Some(field), &self.done)
                        .map_err(gpu_error)?;
                }
                // World and transport consume their stages before temporal resolve.
                _ => {}
            }
        }
        Ok(())
    }
}

/// Recover the actual frustum from the unjittered camera matrix. A
/// shifted lens or tiled view changes the UV centre independently of zoom.
/// Geometry uses a right-handed projection while textures start at the top.
pub(super) fn projection(
    camera: &PerspectiveCamera,
    jitter: [f32; 2],
) -> Result<([f32; 4], [f32; 2]), GpuError> {
    let m = camera.projection_matrix().map_err(gpu_error)?;
    let scale = [
        m.x_axis.x.recip(),
        m.y_axis.y.recip(),
        camera.near,
        // Infinite-far perspective. Depth reconstruction is bounded by the
        // largest value the half-float transport and contact buffers store.
        camera.far.min(1.0e12),
    ];
    let offset = [
        jitter[0] - 0.5 * m.z_axis.x as f32,
        jitter[1] + 0.5 * m.z_axis.y as f32,
    ];
    Ok((scale.map(|v| v as f32), offset))
}

/// Reconstruct contacts on the same depth grid as the world. A fresh
/// unjittered still and the diagnostics keep their original late shading.
fn obscure(pass: &mut Effect, view: &Exposure<'_>, open: &RenderTarget) -> Result<(), GpuError> {
    let Exposure {
        labels,
        camera,
        fog,
        renderer,
        scene,
        depth_jitter,
        ..
    } = *view;
    labels.mark("Obscurance");
    let (frustum, offset) = projection(camera, depth_jitter)?;
    let haze = match fog {
        Some(Fog::Linear { near, far, .. }) => [near + 0.3 * (far - near), *far],
        _ => [40., 60.],
    };
    pass.parameters[0] = frustum;
    pass.parameters[1] = [haze[0] as f32, haze[1] as f32, STRENGTH, 0.];
    pass.parameters[2] = [offset[0], offset[1], 0., 0.];
    pass.apply(renderer, scene, None, open).map_err(gpu_error)
}
