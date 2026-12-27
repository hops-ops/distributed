//! The living pattern on stone. One wrapping tile covers every stone, so its
//! cost does not depend on how much of it is in view.
use super::*;

const SIDE: u32 = 256;
/// Steps for a sown tile to fill in, and how many of them one frame runs.
const GROWN: u32 = 3200;
const CATCH_UP: u32 = 48;

pub(super) struct Growth {
    now: GpuBuffer,
    /// The latest pattern: every advance ends here.
    pub cells: GpuBuffer,
    kernel: compute::Kernel<3>,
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
        // Separate sowing constants let the first dispatch initialize A
        // without a queue write between it and the first A -> B step.
        let mut seed = [0; 16];
        seed[4..8].copy_from_slice(&1f32.to_le_bytes());
        let sow =
            GpuBuffer::new(renderer, &seed, BufferAccess::Uniform).map_err(|e| e.to_string())?;
        let kernel = compute::Kernel::new(
            gpu,
            "Living stone",
            include_str!("growth.wgsl"),
            [[&now, &a, &b], [&now, &b, &a], [&sow, &b, &a]],
            [SIDE / 8, SIDE / 8, 1],
        )
        .await?;
        Ok(Self {
            now,
            cells,
            kernel,
            age: 0,
        })
    }

    /// Call only while living stone is loaded.
    pub fn advance(&mut self, gpu: &GpuApp, time: f32) -> Result<(), String> {
        self.now
            .write(gpu.renderer(), 0, &time.to_le_bytes())
            .map_err(|e| e.to_string())?;
        let steps = if self.age < GROWN { CATCH_UP } else { 2 };
        let sow = (self.age == 0).then_some(2);
        compute::submit(gpu, "Living stone", |pass| {
            self.kernel.run(
                pass,
                sow.into_iter().chain((0..steps / 2).flat_map(|_| [0, 1])),
            );
        });
        self.age = self.age.saturating_add(steps);
        Ok(())
    }
}
