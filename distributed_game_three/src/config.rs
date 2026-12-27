//! Renderer defaults shared by host tests and the wasm32 backend.

use crate::lighting::LightingConfig;

/// Why a [`RendererConfig`] was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigError {
    /// Vertical field of view was not in `(1, 179)` degrees.
    Fov(f64),
    /// Near clip was not positive, or far was not greater than near.
    Clip {
        /// Near plane.
        near: f64,
        /// Far plane.
        far: f64,
    },
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fov(fov) => write!(f, "perspective fov must be in (1, 179) degrees, got {fov}"),
            Self::Clip { near, far } => {
                write!(
                    f,
                    "clip planes need 0 < near < far, got near={near} far={far}"
                )
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// Canvas, camera and light defaults for [`crate::gpu::GpuApp`] (wasm32)
/// and for [`CameraRig`].
#[derive(Clone, Debug, PartialEq)]
pub struct RendererConfig {
    /// Clear colour, `0xRRGGBB`.
    pub background: u32,
    /// Vertical field of view in degrees.
    pub fov: f64,
    /// Near clip plane.
    pub near: f64,
    /// Far clip plane.
    pub far: f64,
    /// Hemisphere + directional sun.
    pub lighting: LightingConfig,
    /// Eye height above the follow point's floor offset, first person.
    pub eye_height: f64,
    /// Follow-point height used as the third-person look-at (Mob Pit: 1.2).
    pub follow_height: f64,
    /// Initial orbit distance.
    pub orbit_distance: f64,
    /// Orbit yaw, radians. `PI` sits south of the player looking toward +game y.
    pub orbit_yaw: f64,
    /// Orbit pitch, radians from the horizon.
    pub orbit_pitch: f64,
    /// Radians of look per pixel, first person.
    pub look_first: f64,
    /// Radians of look per pixel, third person.
    pub look_orbit: f64,
    /// Closest orbit distance.
    pub distance_min: f64,
    /// Farthest orbit distance.
    pub distance_max: f64,
    /// Multiplier applied per wheel notch.
    pub zoom_step: f64,
    /// MSAA sample count for the offscreen target.
    pub samples: u32,
    /// Finish a frame as a camera would: less light where things meet, and
    /// bright light that rolls off instead of ending at white.
    pub photographic: bool,
    /// When true, the canvas and target use the sRGB view of the surface
    /// format. Mob Pit's Babylon palette match uses `false` (unorm).
    pub srgb: bool,
}

impl Default for RendererConfig {
    fn default() -> Self {
        Self {
            background: 0x120f14,
            fov: 50.0,
            near: 0.05,
            far: 4000.0,
            lighting: LightingConfig::outdoor(),
            eye_height: 1.6,
            follow_height: 1.2,
            orbit_distance: 22.0,
            orbit_yaw: std::f64::consts::PI,
            orbit_pitch: 0.65,
            look_first: 0.0025,
            look_orbit: 0.005,
            distance_min: 6.0,
            distance_max: 60.0,
            zoom_step: 1.08,
            samples: 1,
            photographic: false,
            srgb: true,
        }
    }
}

impl RendererConfig {
    /// Reject a config the perspective camera cannot use.
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when fov or clip planes are out of range.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !(self.fov.is_finite() && self.fov > 1.0 && self.fov < 179.0) {
            return Err(ConfigError::Fov(self.fov));
        }
        if !(self.near.is_finite()
            && self.far.is_finite()
            && self.near > 0.0
            && self.far > self.near)
        {
            return Err(ConfigError::Clip {
                near: self.near,
                far: self.far,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_matches_the_mob_pit_webgpu_camera() {
        let config = RendererConfig::default();
        assert_eq!(config.fov, 50.0);
        assert_eq!(config.near, 0.05);
        assert_eq!(config.far, 4000.0);
        assert_eq!(config.orbit_distance, 22.0);
        assert_eq!(config.background, 0x120f14);
        config.validate().expect("defaults are valid");
    }

    #[test]
    fn validate_rejects_a_fov_outside_the_open_interval() {
        let config = RendererConfig {
            fov: 180.0,
            ..RendererConfig::default()
        };
        assert_eq!(config.validate(), Err(ConfigError::Fov(180.0)));
    }

    #[test]
    fn validate_rejects_far_not_beyond_near() {
        let config = RendererConfig {
            near: 1.0,
            far: 1.0,
            ..RendererConfig::default()
        };
        assert_eq!(
            config.validate(),
            Err(ConfigError::Clip {
                near: 1.0,
                far: 1.0
            })
        );
    }
}
