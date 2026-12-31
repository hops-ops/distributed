//! Shared frame inputs. Conventions match `@pmndrs/denoiser-ffx`.

use crate::math::Mat4;

/// Working size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// Depth, normals, motion and optional roughness, all the same size as the signal.
pub struct FrameGuides<'a> {
    /// Hardware depth (`Depth32Float` / `Depth24Plus`) or `R32Float`.
    pub depth: &'a wgpu::Texture,
    /// World-space unit normals in `[-1, 1]` (`Rgba16Float` / `Rgba8Snorm`).
    pub normal: &'a wgpu::Texture,
    /// NDC delta, current minus previous (`Rg16Float` or `Rg32Float`).
    pub motion: &'a wgpu::Texture,
    /// Perceptual roughness `[0, 1]`. Required for reflections.
    pub roughness: Option<&'a wgpu::Texture>,
}

/// Camera matrices for one frame. Column-major, unjittered projection.
#[derive(Clone, Copy, Debug)]
pub struct FrameCamera {
    /// Current view matrix.
    pub view: Mat4,
    /// Current projection matrix, without jitter.
    pub projection: Mat4,
    /// Previous view matrix.
    pub prev_view: Mat4,
    /// Previous projection matrix, without jitter.
    pub prev_projection: Mat4,
    /// Near plane.
    pub near: f32,
    /// Far plane.
    pub far: f32,
    /// World-space camera position. Shadows reconstruct it from `view` when `None`.
    pub position: Option<[f32; 3]>,
    /// Reversed-Z (1 = near). Default false.
    pub reversed_depth: bool,
}

/// One-ray shadow visibility.
pub struct ShadowInputs<'a> {
    /// 1 spp visibility, `[0, 1]`, 1 = lit. `R32Float` / `R16Float` / `R8Unorm`.
    pub visibility: &'a wgpu::Texture,
}

/// One-ray glossy reflections.
pub struct ReflectionInputs<'a> {
    /// Scene-linear HDR radiance, `Rgba16Float`.
    pub radiance: &'a wgpu::Texture,
    /// Ray hit distance, `R16Float` or `R32Float`. `0` means a miss.
    pub hit_distance: &'a wgpu::Texture,
}

/// GPU time of the last submitted dispatch, when timestamp queries are available.
#[derive(Clone, Debug, Default)]
pub struct GpuTimings {
    /// Per-pass times in milliseconds, plus `total`.
    pub passes: Vec<(String, f64)>,
}

impl GpuTimings {
    /// Sum of the recorded passes, or `None` when timestamps were not taken.
    #[must_use]
    pub fn total_ms(&self) -> Option<f64> {
        self.passes
            .iter()
            .find(|(name, _)| name == "total")
            .map(|(_, ms)| *ms)
    }
}

pub(crate) fn is_depth_format(format: wgpu::TextureFormat) -> bool {
    matches!(
        format,
        wgpu::TextureFormat::Depth32Float
            | wgpu::TextureFormat::Depth24Plus
            | wgpu::TextureFormat::Depth24PlusStencil8
            | wgpu::TextureFormat::Depth32FloatStencil8
    )
}

pub(crate) fn check_size(
    name: &'static str,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<(), crate::DenoiserError> {
    if texture.width() != width || texture.height() != height {
        return Err(crate::DenoiserError::SizeMismatch {
            name,
            got_width: texture.width(),
            got_height: texture.height(),
            width,
            height,
        });
    }
    Ok(())
}
