//! The collision posts double as the source of the WebGPU relief map.
//! Keep computed light and the original height together, so paint, water,
//! ground and trees can sample either with a single storage binding.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;

pub(super) struct Chart {
    source: GpuBuffer,
    kernel: ComputeKernel,
    pub posts: GpuBuffer,
}

impl Chart {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let alloc = |mode| {
            GpuBuffer::zeroed(renderer, (scenery::CHART_SAMPLES * 8) as u64, mode).map_err(error)
        };
        let source = alloc(BufferAccess::Read)?;
        let output = alloc(BufferAccess::ReadWrite)?;
        let address = include_str!("chart.wgsl").replace("@group(1)", "@group(0)");
        let shader = format!("{address}\n{}", include_str!("horizon.wgsl"));
        let kernel = ComputeKernel::new(renderer, &shader, &[&output, &source])
            .await
            .map_err(error)?;
        Ok(Self {
            source,
            kernel,
            posts: GpuBuffer {
                buffer: output.buffer,
                access: BufferAccess::Read,
            },
        })
    }
    pub fn bake(&self, gpu: &GpuApp, coords: &[f32]) -> Result<(), String> {
        debug_assert_eq!(coords.len(), scenery::CHART_SAMPLES * 2);
        let bytes: Vec<u8> = coords.iter().flat_map(|h| h.to_le_bytes()).collect();
        self.source
            .write(gpu.renderer(), 0, &bytes)
            .map_err(error)?;
        let width = (scenery::CHART_SAMPLES.isqrt() as u32).div_ceil(8);
        self.kernel
            .dispatch(gpu.renderer(), [width, width, 1])
            .map_err(error)
    }
}
