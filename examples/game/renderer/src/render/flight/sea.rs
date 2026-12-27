//! Reuse the four spectral bands of the Habitats ocean. Wave evolution,
//! foam history and the tree shadow atlas never cross the Wasm boundary.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;
use distributed_game_world::water::spectral::{SeaState, Spectrum, CELLS};

fn sampler(storage: &GpuBuffer) -> GpuBuffer {
    GpuBuffer {
        buffer: storage.buffer.clone(),
        access: BufferAccess::Read,
    }
}

pub(super) struct Channel {
    pub waves: GpuBuffer,
    ocean: water::GpuOcean,
    seconds: f32,
    elapsed: f32,
}

impl Channel {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let grid = GpuBuffer::zeroed(gpu.renderer(), (CELLS * 32) as u64, BufferAccess::ReadWrite)
            .map_err(error)?;
        let spectrum = Spectrum::new(game_sim::mobpit::DEFAULT_SEED);
        let ocean = water::GpuOcean::new(gpu, &grid, &spectrum).await?;
        Ok(Self {
            waves: sampler(&grid),
            ocean,
            seconds: 0.,
            elapsed: 1. / 30.,
        })
    }
    pub fn seed(&mut self, gpu: &GpuApp, seed: u32) -> Result<(), String> {
        self.elapsed = 1. / 30.;
        self.ocean.reseed(gpu, &Spectrum::new(seed))
    }
    pub fn advance(&mut self, gpu: &GpuApp, dt: f32, reduced: bool) -> Result<(), String> {
        let sea = SeaState::weather(0.45, 0., 0.);
        self.seconds += dt * sea.rate * if reduced { 0.16 } else { 1. };
        self.elapsed += dt;
        if self.elapsed >= 1. / 30. {
            self.ocean
                .advance(gpu, self.seconds, self.elapsed.min(0.1), sea)?;
            self.elapsed = 0.;
        }
        Ok(())
    }
}

pub(super) struct TreeShade {
    pub atlas: GpuBuffer,
    kernel: ComputeKernel,
    count: GpuBuffer,
    populated: bool,
}

impl TreeShade {
    const BYTES: u64 = 4096 * 4096;
    pub async fn new(gpu: &GpuApp, chart: &GpuBuffer, forest: &GpuBuffer) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let storage =
            GpuBuffer::zeroed(renderer, Self::BYTES, BufferAccess::ReadWrite).map_err(error)?;
        let count = GpuBuffer::zeroed(renderer, 16, BufferAccess::Uniform).map_err(error)?;
        let address = include_str!("chart.wgsl").replace("@group(1)", "@group(0)");
        let source = format!("{address}\n{}", include_str!("canopy.wgsl"));
        let kernel = ComputeKernel::new(renderer, &source, &[&count, chart, forest, &storage])
            .await
            .map_err(error)?;
        Ok(Self {
            atlas: sampler(&storage),
            kernel,
            count,
            populated: false,
        })
    }
    /// One workgroup per tree, only when the island seed changes.
    pub fn bake(&mut self, gpu: &GpuApp, count: u32) -> Result<(), String> {
        let renderer = gpu.renderer();
        if self.populated {
            self.atlas
                .write(renderer, 0, &vec![0; Self::BYTES as usize])
                .map_err(error)?;
        }
        self.populated = true;
        if count == 0 {
            return Ok(());
        }
        self.count
            .write(renderer, 0, &count.to_le_bytes())
            .map_err(error)?;
        self.kernel
            .dispatch(renderer, [256, count.div_ceil(256), 1])
            .map_err(error)
    }
}
