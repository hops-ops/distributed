//! A frame as a camera would take it: less light where things meet, from its
//! depth, a glow around what is brighter than white, and bright light that rolls
//! off instead of ending at white.
use super::GpuError;
use three_rs_wasm::camera::PerspectiveCamera;
use three_rs_wasm::postprocessing::Effect;
use three_rs_wasm::render_target::{RenderTarget, RenderTargetOptions};
use three_rs_wasm::renderer::Renderer;
use three_rs_wasm::scene::Fog;
use three_rs_wasm::tsl::bloom::Bloom;

/// How dark a corner gets.
const STRENGTH: f32 = 3.6;
/// What is brighter than this glows, and how much of it.
const GLOWING: f32 = 1.25;
const GLOW: f32 = 0.22;

pub(super) struct Photo {
    occlusion: Effect,
    bloom: Bloom,
    between: wgpu::Sampler,
    develop: Effect,
    /// How open each place is, and how far away.
    open: RenderTarget,
    pub done: RenderTarget,
}

/// What the frame is drawn in, to keep what is brighter than white.
pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn gpu_error(err: three_rs_wasm::Error) -> GpuError {
    GpuError(err.to_string())
}

fn flat(
    renderer: &Renderer,
    like: &RenderTarget,
    format: wgpu::TextureFormat,
) -> Result<RenderTarget, GpuError> {
    let options = RenderTargetOptions {
        format,
        depth_buffer: false,
        ..Default::default()
    };
    RenderTarget::with_options(&renderer.device, like.width, like.height, options)
        .map_err(gpu_error)
}

fn view(target: &RenderTarget) -> wgpu::TextureView {
    target.texture.create_view(&Default::default())
}

impl Photo {
    pub async fn new(
        renderer: &Renderer,
        frame: &RenderTarget,
        shown: wgpu::TextureFormat,
    ) -> Result<Self, GpuError> {
        let format = wgpu::TextureFormat::Rg16Float;
        let depth = frame.depth_view.as_ref();
        let depth = depth.ok_or_else(|| GpuError("a frame without depth".to_owned()))?;
        let source = include_str!("occlusion.wgsl");
        let occlusion = if frame.options.samples > 1 {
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
        let glow = view(bloom.render(renderer, frame).map_err(gpu_error)?);
        let develop = Effect::with_textures(
            renderer,
            shown,
            include_str!("develop.wgsl"),
            &[(&glow, &between)],
        )
        .await;
        Ok(Self {
            occlusion: occlusion.map_err(gpu_error)?,
            bloom,
            between,
            develop: develop.map_err(gpu_error)?,
            open: flat(renderer, frame, format)?,
            done: flat(renderer, frame, shown)?,
        })
    }

    pub fn take(
        &mut self,
        renderer: &Renderer,
        camera: &PerspectiveCamera,
        fog: Option<&Fog>,
        frame: &RenderTarget,
    ) -> Result<(), GpuError> {
        let resized = (self.done.width, self.done.height) != (frame.width, frame.height);
        let glow = self.bloom.render(renderer, frame).map_err(gpu_error)?;
        if resized {
            self.develop
                .set_textures(renderer, &[(&view(glow), &self.between)])
                .map_err(gpu_error)?;
            for target in [&mut self.open, &mut self.done] {
                target
                    .set_size(&renderer.device, frame.width, frame.height)
                    .map_err(gpu_error)?;
            }
            if let Some(depth) = &frame.depth_view {
                self.occlusion
                    .set_depth(renderer, depth)
                    .map_err(gpu_error)?;
            }
        }
        let high = (camera.fov.to_radians() * 0.5).tan();
        // Nothing gets dark in the haze.
        let haze = match fog {
            Some(Fog::Linear { near, far, .. }) => [near + 0.3 * (far - near), *far],
            _ => [40., 60.],
        };
        self.occlusion.parameters[0] =
            [high * camera.aspect, high, camera.near, camera.far].map(|v| v as f32);
        self.occlusion.parameters[1] = [haze[0] as f32, haze[1] as f32, STRENGTH, 0.];
        self.occlusion
            .apply(renderer, frame, None, &self.open)
            .map_err(gpu_error)?;
        self.develop
            .apply(renderer, frame, Some(&self.open), &self.done)
            .map_err(gpu_error)
    }
}
