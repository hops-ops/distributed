//! The shadows of the clouds: how much of the sun they take from the ground
//! around the eye, at the end of the block that every shader reads (climate.wgsl).
use super::*;
use distributed_game_three::three_rs_wasm::compute::ComputeKernel;
use distributed_game_three::wgpu;

const SIDE: u32 = 64;
/// Metres between places, in the map of what is close and in that of the plain.
/// Rooms are a whole number of them wide, so that the maps stay where they are
/// when the scene moves its origin.
const STEPS: [f64; 2] = [5., 40.];
pub(super) const BYTES: usize = STEPS.len() * (SIDE * SIDE) as usize;

/// The block of the climate with room for the maps behind its `size` bytes.
pub(super) fn field(gpu: &GpuApp, size: usize) -> GpuBuffer {
    use wgpu::BufferUsages as Usage;
    let buffer = gpu
        .renderer()
        .device
        .create_buffer(&wgpu::BufferDescriptor {
            label: Some("climate"),
            size: (size + BYTES) as u64,
            // `Overcast` writes the end of it.
            usage: Usage::UNIFORM | Usage::STORAGE | Usage::COPY_DST,
            mapped_at_creation: false,
        });
    GpuBuffer {
        access: BufferAccess::Uniform,
        buffer,
    }
}

/// Where the maps begin, for climate.wgsl.
pub(super) fn corners(eye: Vector3) -> [f64; 4] {
    let [[a, b], [c, d]] =
        STEPS.map(|step| [eye.x, eye.z].map(|v| ((v / step).floor() - f64::from(SIDE / 2)) * step));
    [a, b, c, d]
}

pub(super) struct Overcast {
    frame: GpuBuffer,
    kernel: ComputeKernel,
}

impl Overcast {
    pub async fn new(gpu: &GpuApp, pages: &GpuBuffer, field: &GpuBuffer) -> Result<Self, String> {
        let frame = GpuBuffer::zeroed(gpu.renderer(), 80, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let source = format!(
            "const OVERCAST_SIDE={SIDE}u;\nconst OVERCAST_STEPS=vec2<f32>({},{});\nconst OVERCAST_START={}u;\n{}{}\n{}",
            STEPS[0],
            STEPS[1],
            (field.buffer.size() as usize - BYTES) / 4,
            panorama::layout(),
            include_str!("cloud_page.wgsl"),
            include_str!("overcast.wgsl"),
        );
        let field = GpuBuffer {
            access: BufferAccess::ReadWrite,
            buffer: field.buffer.clone(),
        };
        let kernel = ComputeKernel::new(gpu.renderer(), &source, &[&frame, pages, &field])
            .await
            .map_err(|e| e.to_string())?;
        Ok(Self { frame, kernel })
    }

    /// `views` are the two capture displacements and heights above the eye
    /// also used to project the visible cloud pages.
    pub fn cast(
        &self,
        gpu: &GpuApp,
        sky: &atmosphere::SkyCycle,
        eye: Vector3,
        pages: [f32; 4],
        views: [[f32; 4]; 2],
    ) -> Result<(), String> {
        let sun = sky.sun.sun;
        // A closed sky takes from the sun everywhere (`Clock::light`), and a low sun
        // shines in below the clouds.
        let open = 1. - atmosphere::overcast(sky.weather.conditions.clouds);
        let (horizon, above) = if gpu.cinematic() {
            (0.025, 0.065)
        } else {
            (0.06, 0.2)
        };
        let much = open * atmosphere::smooth(horizon, above, sun.y);
        let [a, b, c, d] = corners(eye);
        let [previous, current, between, _] = pages.map(f64::from);
        let frame = [
            [a - eye.x, b - eye.z, c - eye.x, d - eye.z],
            [sun.x, sun.y.max(horizon), sun.z, much],
            [previous, current, between, eye.y + f64::from(views[0][3])],
            views[0].map(f64::from),
            views[1].map(f64::from),
        ];
        let mut bytes = [0; 80];
        for (v, to) in frame.iter().flatten().zip(bytes.as_chunks_mut::<4>().0) {
            *to = (*v as f32).to_le_bytes();
        }
        self.frame
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|e| e.to_string())?;
        self.kernel
            .dispatch(gpu.renderer(), [SIDE / 4 / 8, SIDE / 8, STEPS.len() as u32])
            .map_err(|e| e.to_string())
    }
}
