//! The mountains around the horizon. They are surveyed once for each world.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;

/// Distances at which the survey measures heights.
const RINGS: u32 = 512;

pub(super) struct Mountains {
    params: GpuBuffer,
    survey: ComputeKernel,
}

impl Mountains {
    pub async fn new(gpu: &GpuApp, pages: &GpuBuffer) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let params =
            GpuBuffer::zeroed(renderer, 16, BufferAccess::Uniform).map_err(|e| e.to_string())?;
        let heights = u64::from(panorama::RIDGES[0] * RINGS) * 4;
        let heights = GpuBuffer::zeroed(renderer, heights, BufferAccess::ReadWrite)
            .map_err(|e| e.to_string())?;
        let source = format!(
            "{}const RINGS={RINGS};\n{}",
            panorama::layout(),
            include_str!("mountains.wgsl")
        );
        let pages = panorama::writable(pages);
        let survey = ComputeKernel::new(renderer, &source, &[&params, &pages, &heights])
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self { params, survey })
    }

    pub fn survey(&self, gpu: &GpuApp, seed: u32) -> Result<(), String> {
        let [around, up] = panorama::RIDGES;
        // The heights, what stands in front at each step up, and how it looks.
        let stages = [
            [around / 8, RINGS / 8, 1],
            [around / 64, 1, 1],
            [around / 8, up / 8, 1],
        ];
        for (stage, groups) in (0_u32..).zip(stages) {
            let mut bytes = [0; 16];
            bytes[..4].copy_from_slice(&seed.to_le_bytes());
            bytes[4..8].copy_from_slice(&stage.to_le_bytes());
            self.params
                .write(gpu.renderer(), 0, &bytes)
                .map_err(|e| e.to_string())?;
            self.survey
                .dispatch(gpu.renderer(), groups)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
