//! The exact collision posts are all the field needs from the simulation.
//! One compute invocation per post generates packed normals and lighting.
//! The chart drives both the cockpit displays and ground instancing.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;

pub(super) struct Chart {
    source: GpuBuffer,
    kernel: ComputeKernel,
    pub posts: GpuBuffer,
    pub patches: GpuBuffer,
}

impl Chart {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let alloc = |words: usize, mode| {
            GpuBuffer::zeroed(renderer, (words * 4) as u64, mode).map_err(error)
        };
        let source = alloc(scenery::CHART_SAMPLES, BufferAccess::Read)?;
        let patches = alloc(scenery::PATCHES, BufferAccess::Read)?;
        let output = alloc(3 * scenery::CHART_SAMPLES, BufferAccess::ReadWrite)?;
        let shader = concat!(include_str!("grid.wgsl"), include_str!("horizon.wgsl"));
        let kernel = ComputeKernel::new(renderer, shader, &[&output, &source])
            .await
            .map_err(error)?;
        Ok(Self {
            source,
            kernel,
            patches,
            posts: GpuBuffer {
                buffer: output.buffer,
                access: BufferAccess::Read,
            },
        })
    }
    pub fn bake(&self, gpu: &GpuApp, field: &scenery::Survey) -> Result<(), String> {
        debug_assert_eq!(field.posts.len(), scenery::CHART_SAMPLES);
        let bytes: Vec<u8> = field.posts.iter().flat_map(|h| h.to_le_bytes()).collect();
        self.source
            .write(gpu.renderer(), 0, &bytes)
            .map_err(error)?;
        let indices: Vec<u8> = field.patches.iter().flat_map(|p| p.to_le_bytes()).collect();
        self.patches
            .write(gpu.renderer(), 0, &indices)
            .map_err(error)?;
        let width = (scenery::CHART_SAMPLES.isqrt() as u32).div_ceil(8);
        self.kernel
            .dispatch(gpu.renderer(), [width, width, 1])
            .map_err(error)
    }
}
