//! The volume is synthesized once on the adapter. Both the 24-layer sky
//! ray and the single-sample reflection and shadow paths use this field.
//! At 256 x 256 x 24 its resident size is 6 MiB.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;

pub(super) struct Clouds(GpuBuffer);

impl Clouds {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        const BYTES: u64 = 256 * 256 * 24 * 4;
        let renderer = gpu.renderer();
        let storage = || GpuBuffer::zeroed(renderer, BYTES, BufferAccess::ReadWrite).map_err(error);
        let density = storage()?;
        let light = storage()?;
        let cells = [&density];
        let both = [&density, &light];
        let (generate, scatter) = futures_util::try_join!(
            ComputeKernel::new(renderer, include_str!("vapor.wgsl"), &cells),
            ComputeKernel::new(renderer, include_str!("scatter.wgsl"), &both),
        )
        .map_err(error)?;
        generate.dispatch(renderer, [32, 32, 24]).map_err(error)?;
        scatter.dispatch(renderer, [32, 32, 24]).map_err(error)?;
        Ok(Self(GpuBuffer {
            buffer: light.buffer,
            access: BufferAccess::Read,
        }))
    }

    pub async fn material(
        &self,
        gpu: &GpuApp,
        source: &str,
        buffers: &[&GpuBuffer],
    ) -> Result<Program, String> {
        let index = buffers.len();
        let mut bindings = buffers.to_vec();
        bindings.push(&self.0);
        let volume = include_str!("clouds.wgsl");
        let sky=format!("@group(1) @binding({index}) var<storage,read> cloudCells:array<u32>;\n{volume}\n{source}");
        shader(gpu, &sky, &bindings).await
    }
}
