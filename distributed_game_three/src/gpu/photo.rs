//! Render the photographic stages of a shot. The scratch pool is shared with
//! the transport passes. Only named live resources get a texture.
use super::{GpuError, PassLabels};
use crate::film::{Image, Pass, Scratch, Shot};
use three_rs_wasm::camera::PerspectiveCamera;
use three_rs_wasm::postprocessing::Effect;
use three_rs_wasm::render_target::{RenderTarget, RenderTargetOptions};
use three_rs_wasm::renderer::Renderer;
use three_rs_wasm::scene::Fog;
use three_rs_wasm::tsl::bloom::Bloom;

const STRENGTH: f32 = 3.6;
const GLOWING: f32 = 1.25;
const GLOW: f32 = 0.22;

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
            self.slots.truncate(descriptors.len());
            self.revision += 1;
        }
        for (index, &kind) in descriptors.iter().enumerate() {
            let format = match kind {
                Scratch::Geometry | Scratch::Field => FORMAT,
                _ => wgpu::TextureFormat::Rg16Float,
            };
            let [w, h] = kind.size(shot.film, scene, display);
            if let Some(slot) = self.slots.get_mut(index) {
                if slot.texture.format() != format {
                    *slot = flat(renderer, [w, h], format)?;
                } else if [slot.width, slot.height] != [w, h] {
                    slot.set_size(&renderer.device, w, h).map_err(gpu_error)?;
                } else {
                    continue;
                }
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
    occlusion: Effect,
    depth: wgpu::Texture,
    meter: Effect,
    region: Effect,
    pub pool: Pool,
    bloom: Bloom,
    glow: Option<wgpu::Texture>,
    between: wgpu::Sampler,
    revision: u64,
    develop: Effect,
    pub done: RenderTarget,
}

pub(super) struct Exposure<'a> {
    pub renderer: &'a Renderer,
    pub shot: &'a Shot,
    pub camera: &'a PerspectiveCamera,
    pub fog: Option<&'a Fog>,
    pub labels: &'a PassLabels,
    pub frame: &'a RenderTarget,
    pub scene: &'a RenderTarget,
    pub depth_jitter: [f32; 2],
}

impl Photo {
    pub async fn new(
        renderer: &Renderer,
        scene: &RenderTarget,
        shown: wgpu::TextureFormat,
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
        let mut bloom = Bloom::new(renderer).await.map_err(gpu_error)?;
        bloom.threshold = GLOWING;
        bloom.strength = GLOW;
        bloom.radius = 0.4;
        let between = renderer.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pool = Pool::new(renderer)?;
        let develop = Effect::with_textures(
            renderer,
            shown,
            include_str!("develop.wgsl"),
            &[(&pool.empty.view, &between); 2],
        )
        .await;
        Ok(Self {
            occlusion: occlusion.map_err(gpu_error)?,
            depth: scene
                .depth_texture()
                .ok_or_else(|| GpuError("a frame without depth".into()))?
                .clone(),
            meter: Effect::new(renderer, format, include_str!("meter.wgsl"))
                .await
                .map_err(gpu_error)?,
            region: Effect::new(renderer, format, include_str!("region.wgsl"))
                .await
                .map_err(gpu_error)?,
            pool,
            bloom,
            glow: None,
            between,
            revision: 0,
            develop: develop.map_err(gpu_error)?,
            done: flat(renderer, [scene.width, scene.height], shown)?,
        })
    }

    pub fn take(&mut self, shot_frame: Exposure<'_>) -> Result<(), GpuError> {
        let Exposure {
            renderer,
            shot,
            camera,
            fog,
            labels,
            frame,
            scene,
            depth_jitter,
        } = shot_frame;
        if [self.done.width, self.done.height] != [frame.width, frame.height] {
            self.done
                .set_size(&renderer.device, frame.width, frame.height)
                .map_err(gpu_error)?;
        }
        // Temporal upscaling resolves colour at display resolution. Obscurance
        // and transport still operate on the scene's original depth samples.
        if let (Some(depth), Some(view)) = (scene.depth_texture(), scene.depth_view.as_ref()) {
            if *depth != self.depth {
                self.occlusion
                    .set_depth(renderer, view)
                    .map_err(gpu_error)?;
                self.depth = depth.clone();
            }
        }
        let image = |name| self.pool.get(shot, name);
        let mut glow = None;
        for step in shot.plan.steps() {
            match step.pass {
                Pass::Bloom => {
                    labels.mark("Bloom");
                    let target = self.bloom.render(renderer, frame).map_err(gpu_error)?;
                    glow = Some(target.texture.clone());
                }
                Pass::Obscurance => {
                    labels.mark("Obscurance");
                    let high = (camera.fov.to_radians() * 0.5).tan();
                    let haze = match fog {
                        Some(Fog::Linear { near, far, .. }) => [near + 0.3 * (far - near), *far],
                        _ => [40., 60.],
                    };
                    self.occlusion.parameters[0] =
                        [high * camera.aspect, high, camera.near, camera.far].map(|v| v as f32);
                    self.occlusion.parameters[1] = [haze[0] as f32, haze[1] as f32, STRENGTH, 0.];
                    self.occlusion
                        .apply(renderer, frame, None, image(Image::Open))
                        .map_err(gpu_error)?;
                }
                Pass::Meter => {
                    labels.mark("Exposure");
                    let bright = image(Image::Brightness);
                    self.meter.parameters[0] =
                        [1. / bright.width as f32, 1. / bright.height as f32, 0., 0.];
                    self.meter
                        .apply(renderer, frame, None, bright)
                        .map_err(gpu_error)?;
                }
                Pass::Guide | Pass::Region => {
                    self.region.parameters[0][0] = f32::from(step.pass == Pass::Region);
                    self.region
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
                    if self.revision != self.pool.revision() || self.glow != glow {
                        let highlight = glow.as_ref().map(|t| t.create_view(&Default::default()));
                        let textures = [
                            (
                                highlight.as_ref().unwrap_or(&self.pool.empty.view),
                                &self.between,
                            ),
                            (&image(Image::Region).view, &self.between),
                        ];
                        self.develop
                            .set_textures(renderer, &textures)
                            .map_err(gpu_error)?;
                        self.revision = self.pool.revision();
                        self.glow = glow.take();
                    }
                    self.develop.parameters[0] = [
                        shot.film.inspect as u8 as f32,
                        f32::from(shot.has(Pass::Obscurance)),
                        f32::from(shot.has(Pass::Bloom)),
                        0.,
                    ];
                    self.develop.parameters[1] = [depth_jitter[0], depth_jitter[1], 0., 0.];
                    self.develop
                        .apply(renderer, frame, Some(image(Image::Open)), &self.done)
                        .map_err(gpu_error)?;
                }
                // World and transport consume their stages before temporal resolve.
                _ => {}
            }
        }
        Ok(())
    }
}
