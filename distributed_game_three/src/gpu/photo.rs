//! A frame as a camera would take it: less light where things meet, from its
//! depth, more of it in large dark parts, a glow around what is brighter than
//! white, and bright light that rolls off instead of ending at white.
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
/// So many cells high is the map of how bright the parts of a frame are.
const CELLS: u32 = 64;

pub(super) struct Photo {
    occlusion: Effect,
    depth: wgpu::Texture,
    /// How bright each cell is, and what that makes of the regions of the frame.
    meter: Effect,
    region: Effect,
    cells: [RenderTarget; 3],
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

/// The size of the map of a frame.
fn cells([width, height]: [u32; 2]) -> [u32; 2] {
    [
        (CELLS * width).div_ceil(height.max(1)).clamp(1, 4 * CELLS),
        CELLS,
    ]
}

fn view(target: &RenderTarget) -> wgpu::TextureView {
    target.texture.create_view(&Default::default())
}

impl Photo {
    pub async fn new(
        renderer: &Renderer,
        frame: &RenderTarget,
        scene: &RenderTarget,
        shown: wgpu::TextureFormat,
    ) -> Result<Self, GpuError> {
        let format = wgpu::TextureFormat::Rg16Float;
        let depth = scene.depth_view.as_ref();
        let depth = depth.ok_or_else(|| GpuError("a frame without depth".to_owned()))?;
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
        let glow = view(bloom.render(renderer, frame).map_err(gpu_error)?);
        let size = [frame.width, frame.height];
        let cell = || flat(renderer, cells(size), format);
        let cells = [cell()?, cell()?, cell()?];
        let develop = Effect::with_textures(
            renderer,
            shown,
            include_str!("develop.wgsl"),
            &[(&glow, &between), (&view(&cells[2]), &between)],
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
            cells,
            bloom,
            between,
            develop: develop.map_err(gpu_error)?,
            open: flat(renderer, [scene.width, scene.height], format)?,
            done: flat(renderer, size, shown)?,
        })
    }

    pub fn take(
        &mut self,
        renderer: &Renderer,
        camera: &PerspectiveCamera,
        fog: Option<&Fog>,
        frame: &RenderTarget,
        scene: &RenderTarget,
    ) -> Result<(), GpuError> {
        let resized = (self.done.width, self.done.height) != (frame.width, frame.height);
        let glow = self.bloom.render(renderer, frame).map_err(gpu_error)?;
        if resized {
            let [width, height] = cells([frame.width, frame.height]);
            for target in &mut self.cells {
                target
                    .set_size(&renderer.device, width, height)
                    .map_err(gpu_error)?;
            }
            let regions = view(&self.cells[2]);
            let textures = [(&view(glow), &self.between), (&regions, &self.between)];
            self.develop
                .set_textures(renderer, &textures)
                .map_err(gpu_error)?;
            self.done
                .set_size(&renderer.device, frame.width, frame.height)
                .map_err(gpu_error)?;
        }
        // Temporal upscaling resolves colour at the output resolution.
        // Ambient obscurance still operates on individual scene depth texels.
        if let (Some(depth), Some(view)) = (scene.depth_texture(), scene.depth_view.as_ref()) {
            if *depth != self.depth {
                self.open
                    .set_size(&renderer.device, scene.width, scene.height)
                    .map_err(gpu_error)?;
                self.occlusion
                    .set_depth(renderer, view)
                    .map_err(gpu_error)?;
                self.depth = depth.clone();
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
        let [bright, guide, region] = &self.cells;
        self.meter.parameters[0] = [1. / bright.width as f32, 1. / bright.height as f32, 0., 0.];
        self.meter
            .apply(renderer, frame, None, bright)
            .map_err(gpu_error)?;
        for (smooth, from, to) in [(0., bright, guide), (1., guide, region)] {
            self.region.parameters[0][0] = smooth;
            self.region
                .apply(renderer, from, None, to)
                .map_err(gpu_error)?;
        }
        self.develop
            .apply(renderer, frame, Some(&self.open), &self.done)
            .map_err(gpu_error)
    }
}
