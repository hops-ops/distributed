//! Standard-material descriptors. The wasm32 backend caches one GPU
//! material per colour.

/// Shared WGSL surface convention. Pass linear albedo, unit world normal,
/// roughness and metallic weight to `dg_surface`. Materials can adjust
/// occlusion, emission, transmission and scattering. Use `dg_response`
/// to evaluate a local light with the world directions to the eye and source.
pub const SURFACE_WGSL: &str = include_str!("surface.wgsl");

/// Pack opaque reflection guides into the scene's HDR alpha channel.
/// Shared by material writers and transport consumers.
pub const MATERIAL_GUIDE_WGSL: &str = include_str!("gpu/optics/material.wgsl");

/// A matte MeshStandardMaterial, matching the Mob Pit look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialDesc {
    /// `0xRRGGBB`.
    pub color: u32,
    /// Roughness in `[0, 1]`.
    pub roughness: f64,
    /// Metalness in `[0, 1]`.
    pub metalness: f64,
}

impl MaterialDesc {
    /// Mob Pit default: rough, non-metal, tinted by `color`.
    #[must_use]
    pub const fn matte(color: u32) -> Self {
        Self {
            color,
            roughness: 0.92,
            metalness: 0.0,
        }
    }
}

impl Default for MaterialDesc {
    fn default() -> Self {
        Self::matte(0xffffff)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matte_keeps_the_requested_colour_and_mob_pit_pbr() {
        let desc = MaterialDesc::matte(0x6cb6ff);
        assert_eq!(desc.color, 0x6cb6ff);
        assert_eq!(desc.roughness, 0.92);
        assert_eq!(desc.metalness, 0.0);
    }
}
