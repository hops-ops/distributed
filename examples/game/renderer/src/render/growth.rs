//! The living pattern on stone. One wrapping tile covers every stone, so its
//! cost does not depend on how much of it is in view.
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;

const SIDE: u32 = 256;
/// Steps for a sown tile to fill in, and how many of them one frame runs.
const GROWN: u32 = 3200;
const CATCH_UP: u32 = 48;

pub(super) struct Growth {
    now: GpuBuffer,
    /// The latest pattern: every advance ends here.
    pub cells: GpuBuffer,
    there: ComputeKernel,
    back: ComputeKernel,
    age: u32,
}

impl Growth {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let renderer = gpu.renderer();
        let make =
            |bytes, access| GpuBuffer::zeroed(renderer, bytes, access).map_err(|e| e.to_string());
        let read = |buffer: &GpuBuffer| GpuBuffer {
            buffer: buffer.buffer.clone(),
            access: BufferAccess::Read,
        };
        let now = make(16, BufferAccess::Uniform)?;
        let bytes = u64::from(SIDE * SIDE) * 8;
        let [a, b] = [
            make(bytes, BufferAccess::ReadWrite)?,
            make(bytes, BufferAccess::ReadWrite)?,
        ];
        let cells = read(&a);
        let source = include_str!("growth.wgsl");
        let there = ComputeKernel::new(renderer, source, &[&now, &cells, &b])
            .await
            .map_err(|e| e.to_string())?;
        let back = ComputeKernel::new(renderer, source, &[&now, &read(&b), &a])
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self {
            now,
            cells,
            there,
            back,
            age: 0,
        })
    }

    /// Call only while living stone is loaded.
    pub fn advance(&mut self, gpu: &GpuApp, time: f32) -> Result<(), String> {
        let renderer = gpu.renderer();
        let clock = |sow: f32| {
            let mut bytes = [0; 16];
            bytes[..4].copy_from_slice(&time.to_le_bytes());
            bytes[4..8].copy_from_slice(&sow.to_le_bytes());
            self.now
                .write(renderer, 0, &bytes)
                .map_err(|e| e.to_string())
        };
        let run = |kernel: &ComputeKernel| {
            kernel
                .dispatch(renderer, [SIDE / 8, SIDE / 8, 1])
                .map_err(|e| e.to_string())
        };
        if self.age == 0 {
            clock(1.)?;
            run(&self.back)?;
        }
        clock(0.)?;
        let steps = if self.age < GROWN { CATCH_UP } else { 2 };
        for _ in 0..steps / 2 {
            run(&self.there)?;
            run(&self.back)?;
        }
        self.age = self.age.saturating_add(steps);
        Ok(())
    }
}
