//! The picture of the fitting room. Its frames are drawn as light, not as colours of a
//! screen, and developed as a photograph is. While the figure holds its pose they are added
//! up: 64 frames, each through another point of the lens and with the lamps elsewhere, are
//! one picture with a depth of field and with shadows as soft as the lamps are wide.
use super::GpuApp;
use distributed_game_three::three_rs_wasm::{
    postprocessing::Effect,
    render_target::{RenderTarget, RenderTargetOptions},
    scene::Layers,
};
use distributed_game_three::wgpu;

/// More of them do not show.
const FRAMES: u32 = 64;
const LIGHT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) struct Still {
    frame: RenderTarget,
    sum: RenderTarget,
    add: Effect,
    develop: Effect,
    size: (u32, u32),
    held: bool,
    taken: u32,
}

impl Still {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let size = gpu.size();
        let target = |samples| {
            RenderTarget::with_options(
                &renderer.device,
                size.0,
                size.1,
                RenderTargetOptions {
                    samples,
                    format: LIGHT,
                    depth_buffer: samples > 1,
                    resolve_depth_buffer: false,
                    store_multisampled_color_buffer: false,
                    store_multisampled_depth_buffer: false,
                    ..Default::default()
                },
            )
            .map_err(error)
        };
        let more = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        // The frame may be only in a corner of its target (`take`). One glint of a hair must
        // not outshine the 63 frames without it.
        let add = "fn effect(uv:vec2<f32>)->vec4<f32>{
            let at=min(uv*params[0].xy,params[0].zw);
            return vec4(min(textureSampleLevel(input_texture,input_sampler,at,0.).rgb,vec3(8.)),1.);
        }";
        let blend = wgpu::BlendState {
            color: more,
            alpha: more,
        };
        Ok(Self {
            frame: target(4)?,
            sum: target(1)?,
            add: Effect::with_blend(renderer, LIGHT, add, blend)
                .await
                .map_err(error)?,
            develop: Effect::new(
                renderer,
                gpu.target_format(),
                include_str!("../develop.wgsl"),
            )
            .await
            .map_err(error)?,
            size,
            held: false,
            taken: 0,
        })
    }

    /// Which frame of a picture is to be drawn next, if it needs one more. It is always the
    /// first while the figure moves, or when the canvas has another size.
    pub fn next(&mut self, gpu: &GpuApp, holds: bool) -> Result<Option<u32>, String> {
        let size = gpu.size();
        if size != self.size {
            for target in [&mut self.frame, &mut self.sum] {
                target
                    .set_size(&gpu.renderer().device, size.0, size.1)
                    .map_err(error)?;
            }
        }
        if size != self.size || !holds || !self.held {
            self.taken = 0;
        }
        self.size = size;
        self.held = holds;
        Ok((self.taken < FRAMES).then_some(self.taken))
    }

    /// Draw a frame of no more than so many pixels, and add it to the picture.
    pub fn take(&mut self, gpu: &mut GpuApp, pixels: u32) -> Result<(), String> {
        let [wide, high] = super::lens::corner(self.size, pixels);
        self.frame.viewport = [0, 0, wide, high];
        let place = |edge: f32| {
            let (w, h) = (self.size.0 as f32, self.size.1 as f32);
            [(wide as f32 - edge) / w, (high as f32 - edge) / h]
        };
        let ([x, y], [right, down]) = (place(0.), place(0.5));
        self.add.parameters[0] = [x, y, right, down];
        gpu.render_to(gpu.camera_node(), &self.frame)
            .map_err(error)?;
        self.add
            .apply_with_load(gpu.renderer(), &self.frame, None, &self.sum, self.taken > 0)
            .map_err(error)?;
        self.taken += 1;
        Ok(())
    }

    /// `plain` leaves out what needs the pixels around each one.
    pub fn show(&mut self, gpu: &mut GpuApp, plain: bool) -> Result<(), String> {
        // Sharpened as far as the frames have taken the noise out.
        let more = self.taken.saturating_sub(1) as f32;
        let sharp = 0.6 * more / (more + 8.);
        let grain = if plain { 0. } else { 0.012 };
        self.develop.parameters[0] = [1., 0.45, sharp, grain];
        // The figure is on the picture already: the app has nothing to draw but that.
        let camera = gpu.camera_node();
        let layers = |gpu: &mut GpuApp, layers| {
            let node = gpu.scene_mut().get_mut(camera).map_err(error)?;
            Ok::<_, String>(std::mem::replace(&mut node.layers, layers))
        };
        let all = layers(gpu, Layers { mask: 0 })?;
        let mut developed = Ok(());
        let shown = gpu.present_resized_with(|renderer, target| {
            developed = self.develop.apply(renderer, &self.sum, None, target);
        });
        layers(gpu, all)?;
        shown.map_err(error)?;
        developed.map_err(error)
    }
}
