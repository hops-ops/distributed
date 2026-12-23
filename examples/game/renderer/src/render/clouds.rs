//! Advance the volumetric sky independently of the camera. The dome and
//! reflections sample the same two complete panoramas while the GPU builds
//! a third in strips. No frame reads a partially computed map.
use super::*;
use distributed_game_three::three_rs_wasm::{compute::ComputeKernel, material::Wrapping};
use distributed_game_world::weather::clouds::{Cloudscape, CloudscapeSpec};

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 192;
const STRIPS: u32 = 8;
const PIXELS: u32 = WIDTH * HEIGHT;
const SECONDS: f32 = 1. / 90.;
const CAPTURE_VECTORS: usize = 12 + crate::sky_model::GRAIN_PHASES;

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
    capture: [[f32; 4]; CAPTURE_VECTORS],
    art: u8,
    page_art: [f32; 3],
    seed: u32,
}

/// Art-directed families share the numerical cloudscape's development,
/// spacing and alignment controls. They modify the painted volume only;
/// the world front continues to determine surface weather and discharges.
fn cloudscape(index: u8, seed: u32) -> Option<(CloudscapeSpec, f32)> {
    let (spacing, development, streets, shelf, cirrus, ripples, stratus, cover) = match index {
        1 => (640., 0.96, 0.15, 0.36, 0.20, 0.10, 0.04, 0.65),
        2 => (762., 0.27, 0.70, 0.19, 0.15, 0.91, 0.68, 0.62),
        3 => (360., 0.46, 0.96, 0.00, 0.16, 0.15, 0.00, 0.58),
        4 => (1360., 0.72, 0.42, 0.86, 0.32, 0.29, 0.48, 0.76),
        _ => return None,
    };
    let angle = game_sim::grid::unit(distributed_game_world::variation(seed ^ 0xc10d_51a9));
    let spec = CloudscapeSpec {
        bearing: 159. + f64::from(angle) * 72.,
        spacing,
        development,
        streets,
        shelf,
        cirrus,
        ripples,
        stratus,
        ..CloudscapeSpec::default()
    };
    Some((spec, cover))
}

// WebGPU adapter accepts 2D sampled textures. A one-texel wrap skirt on
// each layer supplies the trilinear lookup across tile boundaries.
pub(super) fn atlas() -> Result<Texture, String> {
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
        let params = GpuBuffer::zeroed(
            renderer,
            (CAPTURE_VECTORS * 16) as u64,
            BufferAccess::Uniform,
        )
        .map_err(|e| e.to_string())?;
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
            art: 0,
            page_art: [0.; 3],
            seed: game_sim::mobpit::DEFAULT_SEED,
        })
    }

    pub fn set_art(&mut self, index: u8) {
        self.art = if index <= 4 { index } else { 0 };
    }

    pub fn set_seed(&mut self, seed: u32) {
        self.seed = seed;
    }

    pub fn advance(
        &mut self,
        gpu: &GpuApp,
        sky: &atmosphere::SkyCycle,
        dt: f32,
        storm: Option<&environment::StormFrame>,
        observer: Vector3,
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
                self.capture[2] = sky.sun.sun.extend(sky.sun.sunset).as_vec4().to_array();
                self.capture[4..].fill([0.; 4]);
                let (cover, grain) =
                    crate::sky_model::background(observer.to_array(), w.flow.to_array(), self.seed);
                self.capture[1] = cover;
                self.capture[12..].copy_from_slice(&grain);
                self.capture[6][0] = observer.y as f32;
                if let Some(storm) = storm {
                    // Keep the background weather independent of the front.
                    // The lower pass samples the authored moving shelf in
                    // absolute storm coordinates, relative to this capture.
                    self.capture[0] = [0.43, 0., 0., 0.];
                    self.capture[4] = [
                        (storm.front[0] - observer.x) as f32,
                        (storm.front[1] - observer.z) as f32,
                        storm.width,
                        storm.strength,
                    ];
                    self.capture[5] = [
                        storm.heading[0] as f32,
                        storm.heading[1] as f32,
                        storm.rain,
                        storm.tornado.map_or(70., |t| t.cloud_base as f32),
                    ];
                    let [advection, angle] = crate::sky_model::storm(storm.elapsed);
                    self.capture[6] = [
                        observer.y as f32,
                        advection,
                        angle,
                        u8::from(storm.live_temperature) as f32,
                    ];
                    if storm.live_temperature {
                        self.capture[11][2..].copy_from_slice(
                            &crate::sky_model::storm_noise_origin(
                                [observer.x, observer.z],
                                storm.heading,
                                storm.elapsed,
                            ),
                        );
                    }
                    if let Some(vortex) = storm.tornado {
                        let deck = vortex.cloud_vortex();
                        self.capture[7] = [
                            (deck.center.x - observer.x) as f32,
                            (deck.center.y - observer.z) as f32,
                            (deck.radius * 0.55) as f32,
                            deck.weight as f32,
                        ];
                    }
                }
                if let Some((spec, cover)) = cloudscape(self.art, self.seed) {
                    if let Some(c) = Cloudscape::new(spec, w.flow) {
                        let horizontal = [observer.x + w.flow.x, observer.z + w.flow.z];
                        // Project in f64 before wrapping each lane. The macro
                        // grid and noise repeat over 64 cells in that basis.
                        let across = horizontal[0] * c.axis.x + horizontal[1] * c.axis.y;
                        let along = horizontal[0] * c.axis.y - horizontal[1] * c.axis.x;
                        let seed = game_sim::grid::unit(distributed_game_world::variation(
                            self.seed ^ 0x934b_7712,
                        ));
                        self.capture[0][0] = self.capture[0][0].max(cover);
                        self.capture[8] = [
                            f32::from(self.art),
                            c.axis.x as f32,
                            c.axis.y as f32,
                            c.spacing as f32,
                        ];
                        self.capture[9] = [
                            (across / c.spacing).rem_euclid(64.) as f32,
                            (along / c.spacing).rem_euclid(64.) as f32,
                            seed,
                            w.elapsed.rem_euclid(4096.) as f32,
                        ];
                        self.capture[10] = [
                            c.development as f32,
                            c.streets as f32,
                            c.shelf as f32,
                            c.cirrus as f32,
                        ];
                        self.capture[11][..2]
                            .copy_from_slice(&[c.ripples as f32, c.stratus as f32]);
                    }
                }
            }
            self.capture[3] = [
                (self.stripe * WIDTH / STRIPS) as f32,
                (self.target * PIXELS) as f32,
                WIDTH as f32,
                HEIGHT as f32,
            ];
            let mut bytes = [0u8; CAPTURE_VECTORS * 16];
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
                self.page_art[self.current as usize] = self.capture[8][0];
                self.target = (self.target + 1) % 3;
                self.ready = true;
            }
        }
        let blend = (self.stripe as f32 + self.clock / SECONDS) / STRIPS as f32;
        Ok([
            (self.previous * PIXELS) as f32,
            (self.current * PIXELS) as f32,
            blend,
            self.page_art[self.previous as usize]
                + (self.page_art[self.current as usize] - self.page_art[self.previous as usize])
                    * blend,
        ])
    }
}
