//! Advance the volumetric sky independently of the camera. The dome and
//! reflections sample the same two complete panoramas while the GPU builds
//! a third in strips. No frame reads a partially computed map.
use super::*;
use distributed_game_three::three_rs_wasm::{compute::ComputeKernel, material::Wrapping};

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 192;
const STRIPS: u32 = 8;
const PIXELS: u32 = WIDTH * HEIGHT;
const SECONDS: f32 = 1. / 90.;

pub(super) const PANORAMA: &str = include_str!("panorama.wgsl");

pub(super) struct Clouds {
    pub atlas: GpuBuffer,
    params: GpuBuffer,
    compute: ComputeKernel,
    stripe: u32,
    previous: u32,
    current: u32,
    target: u32,
    clock: f32,
    ready: bool,
    capture: [[f32; 4]; 4],
}

// WebGPU adapter accepts 2D sampled textures. A one-texel wrap skirt on
// each layer supplies the trilinear lookup across tile boundaries.
fn atlas() -> Result<Texture, String> {
    let source = include_bytes!(concat!(env!("OUT_DIR"), "/cumulus.rg"));
    let mut bytes = Vec::with_capacity(400 * 300 * 4);
    for y in 0..300 {
        for x in 0..400 {
            let z = (y / 50) * 8 + x / 50;
            let i = (((z * 48 + (y % 50 + 47) % 48) * 48) + (x % 50 + 47) % 48) * 2;
            bytes.extend([source[i], source[i + 1], 0, 255]);
        }
    }
    let mut texture = Texture::from_rgba(400, 300, bytes, false).map_err(|e| e.to_string())?;
    texture.flip_y = false;
    Ok(texture)
}
fn coverage() -> Result<Texture, String> {
    let source = &super::atmosphere::CLOUD_COVER;
    let rgba = source
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|&[r, g]| [r, g, 0, 255])
        .collect();
    let mut texture = Texture::from_rgba(256, 256, rgba, false).map_err(|e| e.to_string())?;
    texture.flip_y = false;
    texture.wrap_s = Wrapping::Repeat;
    texture.wrap_t = Wrapping::Repeat;
    Ok(texture)
}

impl Clouds {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let output =
            GpuBuffer::zeroed(renderer, u64::from(3 * PIXELS * 4), BufferAccess::ReadWrite)
                .map_err(|e| e.to_string())?;
        let params =
            GpuBuffer::zeroed(renderer, 64, BufferAccess::Uniform).map_err(|e| e.to_string())?;
        let grain = renderer
            .upload_texture(&Arc::new(atlas()?))
            .map_err(|e| e.to_string())?;
        let mask = renderer
            .upload_texture(&Arc::new(coverage()?))
            .map_err(|e| e.to_string())?;
        let compute = ComputeKernel::with_sampled_textures(
            renderer,
            include_str!("cumulus.wgsl"),
            &[&params, &output],
            &[(&grain.view, &grain.sampler), (&mask.view, &mask.sampler)],
        )
        .await
        .map_err(|e| e.to_string())?;
        let atlas = GpuBuffer {
            access: BufferAccess::Read,
            buffer: output.buffer.clone(),
        };
        Ok(Self {
            atlas,
            params,
            compute,
            stripe: 0,
            previous: 0,
            current: 0,
            target: 0,
            clock: 0.,
            ready: false,
            capture: Default::default(),
        })
    }

    pub fn advance(
        &mut self,
        gpu: &GpuApp,
        sky: &atmosphere::SkyCycle,
        dt: f32,
    ) -> Result<[f32; 4], String> {
        self.clock += dt;
        let w = &sky.weather;
        if self.clock >= SECONDS || !self.ready {
            self.clock = (self.clock - SECONDS).clamp(0., SECONDS);
            if self.stripe == 0 {
                self.capture[0] = [
                    w.conditions.clouds as f32,
                    w.conditions.rain as f32,
                    w.conditions.snow as f32,
                    w.conditions.storm as f32,
                ];
                self.capture[1] = w.flow.extend(w.elapsed).as_vec4().to_array();
                self.capture[2] = sky.sun.sun.extend(sky.sun.sunset).as_vec4().to_array();
            }
            self.capture[3] = [
                (self.stripe * WIDTH / STRIPS) as f32,
                (self.target * PIXELS) as f32,
                WIDTH as f32,
                HEIGHT as f32,
            ];
            let mut bytes = [0u8; 64];
            for (v, b) in self
                .capture
                .iter()
                .flatten()
                .zip(bytes.as_chunks_mut::<4>().0)
            {
                b.copy_from_slice(&v.to_le_bytes());
            }
            self.params
                .write(gpu.renderer(), 0, &bytes)
                .map_err(|e| e.to_string())?;
            let width = if self.ready { WIDTH / STRIPS } else { WIDTH };
            self.compute
                .dispatch(gpu.renderer(), [width / 8, HEIGHT / 8, 1])
                .map_err(|e| e.to_string())?;
            self.stripe += 1;
            if self.stripe == STRIPS || !self.ready {
                self.stripe = 0;
                self.previous = self.current;
                self.current = self.target;
                self.target = (self.target + 1) % 3;
                self.ready = true;
            }
        }
        let blend = (self.stripe as f32 + self.clock / SECONDS) / STRIPS as f32;
        Ok([
            (self.previous * PIXELS) as f32,
            (self.current * PIXELS) as f32,
            blend,
            sky.weather.flow.y as f32,
        ])
    }
}
