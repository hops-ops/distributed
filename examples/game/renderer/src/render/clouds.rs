//! Advance the volumetric sky independently of the camera. The dome and
//! reflections sample the same two complete panoramas while the GPU builds
//! a third in strips. No frame reads a partially computed map.
use super::*;
use crate::sky_model::{cloudscape, CloudProfile};
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;
use distributed_game_world::weather::clouds::Cloudscape;

const WIDTH: u32 = panorama::CLOUDS[0];
const HEIGHT: u32 = panorama::CLOUDS[1];
const PIXELS: u32 = panorama::PAGE;
const STRIPS: u32 = 32;
const SECONDS: f32 = 1. / 90.;
const PROFILE: usize = 11 + crate::sky_model::PERIODS.len();
const CAPTURE_VECTORS: usize = PROFILE + 1;

pub(super) struct Clouds {
    params: GpuBuffer,
    compute: ComputeKernel,
    stripe: u32,
    previous: u32,
    current: u32,
    target: u32,
    clock: f32,
    blend_steps: u32,
    ready: bool,
    capture: [[f32; 4]; CAPTURE_VECTORS],
    art: u8,
    profile: Option<CloudProfile>,
    page_art: [f32; 3],
    seed: u32,
    flow: Vector3,
    observer: Vector3,
    mode: u8,
    /// Where the eye was in the moving air when each page was begun.
    seen_from: [Vector3; 3],
    overcast: overcast::Overcast,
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
impl Clouds {
    pub async fn new(
        gpu: &GpuApp,
        pages: &GpuBuffer,
        field: &GpuBuffer,
        grain: &distributed_game_three::three_rs_wasm::renderer::GpuTexture,
    ) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let params = GpuBuffer::zeroed(
            renderer,
            (CAPTURE_VECTORS * 16) as u64,
            BufferAccess::Uniform,
        )
        .map_err(|e| e.to_string())?;
        let compute = ComputeKernel::with_sampled_textures(
            renderer,
            include_str!("cumulus.wgsl"),
            &[&params, &panorama::writable(pages)],
            &[(&grain.view, &grain.sampler)],
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(Self {
            params,
            compute,
            stripe: 0,
            previous: 0,
            current: 0,
            target: 0,
            clock: 0.,
            blend_steps: 0,
            ready: false,
            capture: Default::default(),
            art: 0,
            profile: None,
            page_art: [0.; 3],
            seed: game_sim::mobpit::DEFAULT_SEED,
            flow: Vector3::ZERO,
            observer: Vector3::ZERO,
            mode: 0,
            seen_from: Default::default(),
            overcast: overcast::Overcast::new(gpu, pages, field).await?,
        })
    }

    pub fn set_art(&mut self, index: u8) {
        let next = if index <= 4 { index } else { 0 };
        if next != self.art {
            self.stripe = 0;
            self.art = next;
            self.profile = None;
        }
    }

    pub fn default_profile(&self, family: u8) -> Vec<f32> {
        cloudscape(family, self.seed)
            .map(|(spec, _)| CloudProfile::defaults(&spec).to_vec())
            .unwrap_or_default()
    }

    pub fn set_profile(&mut self, input: &[f32]) -> Result<(), String> {
        let profile = CloudProfile::read(self.art, input)?;
        if self.profile != profile {
            self.stripe = 0;
            self.profile = profile;
        }
        Ok(())
    }

    pub fn set_seed(&mut self, seed: u32) {
        if self.seed != seed {
            self.stripe = 0;
            self.seed = seed;
        }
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
        let flow = storm.filter(|f| f.live_temperature).map_or(w.flow, |f| {
            Vector3::from_array(crate::sky_model::live_flow(f.heading, f.elapsed))
        });
        let mode = storm.map_or(0, |f| if f.live_temperature { 1 } else { 2 });
        if mode != self.mode {
            self.stripe = 0;
            self.mode = mode;
        }
        // A seek, a teleport or entering live weather can displace the
        // camera's position in the moving air by more than a cloud octave in
        // one frame. Preserve complete pages at their previous apparent
        // positions while restarting the unpublished target in the new air.
        let shift = (flow - self.flow) * crate::sky_model::CELL_DRIFT + (observer - self.observer);
        let shortest = crate::sky_model::PERIODS
            .into_iter()
            .fold(f64::INFINITY, f64::min);
        if self.ready && shift.length_squared() > shortest * shortest {
            self.stripe = 0;
            for at in &mut self.seen_from {
                *at += shift;
            }
        }
        self.flow = flow;
        self.observer = observer;
        if self.clock >= SECONDS || !self.ready {
            self.clock = (self.clock - SECONDS).clamp(0., SECONDS);
            if self.stripe == 0 {
                self.seen_from[self.target as usize] =
                    observer + flow * crate::sky_model::CELL_DRIFT;
                self.capture[0] = [
                    w.conditions.clouds as f32,
                    w.conditions.rain as f32,
                    w.conditions.snow as f32,
                    w.conditions.storm as f32,
                ];
                self.capture[1] = sky.sun.sun.extend(sky.sun.sunset).as_vec4().to_array();
                self.capture[3..].fill([0.; 4]);
                self.capture[11..PROFILE].copy_from_slice(&crate::sky_model::drift(
                    observer.to_array(),
                    flow.to_array(),
                    self.seed,
                ));
                self.capture[PROFILE] = [1., 478., 1. / 478., 0.];
                self.capture[5][0] = observer.y as f32;
                if let Some(storm) = storm {
                    // Keep the background weather independent of the front.
                    // The lower pass samples the authored moving shelf in
                    // absolute storm coordinates, relative to this capture.
                    self.capture[0] = [0.43, 0., 0., 0.];
                    self.capture[3] = [
                        (storm.front[0] - observer.x) as f32,
                        (storm.front[1] - observer.z) as f32,
                        storm.width,
                        storm.strength,
                    ];
                    self.capture[4] = [
                        storm.heading[0] as f32,
                        storm.heading[1] as f32,
                        storm.rain,
                        storm.tornado.map_or(70., |t| t.cloud_base as f32),
                    ];
                    let [advection, angle] = crate::sky_model::storm(storm.elapsed);
                    self.capture[5] = [
                        observer.y as f32,
                        advection,
                        angle,
                        u8::from(storm.live_temperature) as f32,
                    ];
                    if storm.live_temperature {
                        self.capture[10][2..].copy_from_slice(
                            &crate::sky_model::storm_noise_origin(
                                [observer.x, observer.z],
                                storm.heading,
                                storm.elapsed,
                            ),
                        );
                    }
                    if let Some(vortex) = storm.tornado {
                        let deck = vortex.cloud_vortex();
                        self.capture[6] = [
                            (deck.center.x - observer.x) as f32,
                            (deck.center.y - observer.z) as f32,
                            (deck.radius * 0.55) as f32,
                            deck.weight as f32,
                        ];
                    }
                }
                if let Some((mut spec, cover)) = cloudscape(self.art, self.seed) {
                    if let Some(profile) = self.profile {
                        self.capture[PROFILE] = profile.apply(&mut spec);
                    }
                    if let Some(c) = Cloudscape::new(spec, flow) {
                        let horizontal = [observer.x + flow.x, observer.z + flow.z];
                        // Project in f64 before wrapping each lane. The macro
                        // grid and noise repeat over 64 cells in that basis.
                        let across = horizontal[0] * c.axis.x + horizontal[1] * c.axis.y;
                        let along = horizontal[0] * c.axis.y - horizontal[1] * c.axis.x;
                        let seed = game_sim::grid::unit(distributed_game_world::variation(
                            self.seed ^ 0x934b_7712,
                        ));
                        self.capture[0][0] = self.capture[0][0].max(cover);
                        self.capture[7] = [
                            f32::from(self.art),
                            c.axis.x as f32,
                            c.axis.y as f32,
                            c.spacing as f32,
                        ];
                        self.capture[8] = [
                            (across / c.spacing).rem_euclid(64.) as f32,
                            (along / c.spacing).rem_euclid(64.) as f32,
                            seed,
                            crate::sky_model::authored_clock(
                                storm
                                    .filter(|f| f.live_temperature)
                                    .map_or(w.elapsed, |f| f.elapsed),
                            ),
                        ];
                        self.capture[9] = [
                            c.development as f32,
                            c.streets as f32,
                            c.shelf as f32,
                            c.cirrus as f32,
                        ];
                        self.capture[10][..2]
                            .copy_from_slice(&[c.ripples as f32, c.stratus as f32]);
                    }
                }
                // Keep the compute cost and compatibility skyline on Low;
                // the photographic sky uses the finer optical response.
                self.capture[PROFILE][3] = f32::from(gpu.cinematic());
            }
            self.capture[2] = [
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
            self.blend_steps = (self.blend_steps + 1).min(STRIPS);
            if self.stripe == STRIPS || !self.ready {
                self.stripe = 0;
                self.blend_steps = 0;
                self.previous = self.current;
                self.current = self.target;
                self.page_art[self.current as usize] = self.capture[7][0];
                self.target = (self.target + 1) % 3;
                self.ready = true;
            }
        }
        // Capture may restart without reverting the blend of completed pages.
        let blend = ((self.blend_steps as f32 + self.clock / SECONDS) / STRIPS as f32).min(1.);
        Ok([
            (self.previous * PIXELS) as f32,
            (self.current * PIXELS) as f32,
            blend,
            self.page_art[self.previous as usize]
                + (self.page_art[self.current as usize] - self.page_art[self.previous as usize])
                    * blend,
        ])
    }

    /// The two visible pages use the same relative capture origins for the
    /// dome, its reflections and the shadows that the clouds cast.
    pub fn views(&self) -> [[f32; 4]; 2] {
        let now = self.observer + self.flow * crate::sky_model::CELL_DRIFT;
        [self.previous, self.current].map(|page| {
            crate::sky_model::cloud_view(
                now.to_array(),
                self.seen_from[page as usize].to_array(),
                self.observer.y,
            )
        })
    }

    /// Their shadows on the ground, once the climate of this frame is written.
    pub fn cast(
        &self,
        gpu: &GpuApp,
        sky: &atmosphere::SkyCycle,
        eye: Vector3,
        pages: [f32; 4],
        views: [[f32; 4]; 2],
    ) -> Result<(), String> {
        self.overcast.cast(gpu, sky, eye, pages, views)
    }
}
