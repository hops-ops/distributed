//! All that there is to see in the sky, in one buffer: three pages of clouds
//! (clouds.rs), the clear air (weather::air) and the mountains (mountains.rs).
//! Whatever shows the sky binds it and adds `shader` to its source, so that the
//! dome, the water and the light of a stroke agree.
use super::*;

pub(super) const CLOUDS: [u32; 2] = [2048, 384];
pub(super) const PAGE: u32 = CLOUDS[0] * CLOUDS[1];
/// Directions around the horizon, and steps up to `RIDGE_TOP`.
pub(super) const RIDGES: [u32; 2] = [4096, 320];
const AIR: u32 = 3 * PAGE;
const RIDGE: u32 = AIR + atmosphere::DAYLIGHT_TABLE.len() as u32 / 4;
const WORDS: u32 = RIDGE + 2 * RIDGES[0] * RIDGES[1];

pub(super) fn buffer(gpu: &GpuApp) -> Result<GpuBuffer, String> {
    let pages = GpuBuffer::zeroed(gpu.renderer(), u64::from(WORDS) * 4, BufferAccess::Read)
        .map_err(|e| e.to_string())?;
    pages
        .write(
            gpu.renderer(),
            u64::from(AIR) * 4,
            &atmosphere::DAYLIGHT_TABLE,
        )
        .map_err(|e| e.to_string())?;
    Ok(pages)
}

/// The same buffer for a kernel that fills a part of it.
pub(super) fn writable(pages: &GpuBuffer) -> GpuBuffer {
    GpuBuffer {
        access: BufferAccess::ReadWrite,
        buffer: pages.buffer.clone(),
    }
}

pub(super) fn layout() -> String {
    let [width, height] = CLOUDS;
    let [around, up] = RIDGES;
    format!(
        "const CLOUD_SIZE=vec2({width},{height});
const AIR_START={AIR}u;
const RIDGE_START={RIDGE}u;
const RIDGE_SIZE=vec2({around},{up});
const RIDGE_TOP=.34; // rise over run
const SUN_SIDES=vec4(-1.92,-.64,.64,1.92); // where shadows were surveyed, from the noon sun
"
    )
}

pub(super) fn shader(binding: u32) -> String {
    format!(
        "@group(1) @binding({binding}) var<storage,read> sky_pages:array<u32>;\n{}{}\n{}\n{}",
        layout(),
        include_str!("cloud_page.wgsl"),
        include_str!("panorama.wgsl"),
        include_str!("ranges.wgsl")
    )
}
