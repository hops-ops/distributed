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
/// The clouds begin 307 m up. They are thickest a little above.
const HEIGHT: f64 = 370.;
const BYTES: usize = STEPS.len() * (SIDE * SIDE) as usize;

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

    /// `pages` are the two of the sky and how far it is between them, `seen` the way
    /// that the clouds have come since each, against the eye, and how high that was.
    pub fn cast(
        &self,
        gpu: &GpuApp,
        sky: &atmosphere::SkyCycle,
        eye: Vector3,
        pages: [f32; 4],
        seen: [Vector3; 2],
    ) -> Result<(), String> {
        let smooth = |from: f64, to: f64, x: f64| {
            let t = ((x - from) / (to - from)).clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let sun = sky.sun.sun;
        // A closed sky takes from the sun everywhere (`Clock::light`), and a low sun
        // shines in below the clouds.
        let open = 1. - smooth(0.52, 0.98, sky.weather.conditions.clouds);
        let much = open * smooth(0.06, 0.2, sun.y);
        let [a, b, c, d] = corners(eye);
        let [previous, current, between, _] = pages.map(f64::from);
        let frame = [
            [a - eye.x, b - eye.z, c - eye.x, d - eye.z],
            [sun.x, sun.y.max(0.06), sun.z, much],
            [previous, current, between, HEIGHT],
            [seen[0].x, HEIGHT - seen[0].y, seen[0].z, 0.],
            [seen[1].x, HEIGHT - seen[1].y, seen[1].z, 0.],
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
