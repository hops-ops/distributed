//! Hemisphere + directional sun. `Light::Sun` aims at the world origin, so
//! a roaming player uses this pair instead.

use crate::math::Vec3;

/// Outdoor fill used by the default [`crate::RendererConfig`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightingConfig {
    /// Hemisphere sky colour.
    pub sky: u32,
    /// Hemisphere ground colour.
    pub ground: u32,
    /// Hemisphere intensity.
    pub hemi_intensity: f64,
    /// Directional light colour.
    pub sun_color: u32,
    /// Directional light intensity.
    pub sun_intensity: f64,
    /// Directional light position (three-rs Y-up). Direction is `position - target`.
    pub sun_position: Vec3,
    /// Directional light target.
    pub sun_target: Vec3,
}

impl LightingConfig {
    /// Cool sky, warm ground, sun from the north-west.
    #[must_use]
    pub const fn outdoor() -> Self {
        Self {
            sky: 0xc5d4e8,
            ground: 0x3a2a22,
            hemi_intensity: 0.7,
            sun_color: 0xfff1d6,
            sun_intensity: 0.85,
            sun_position: Vec3::new(-30.0, 50.0, 20.0),
            sun_target: Vec3::ZERO,
        }
    }

    /// Direction the sun travels, not normalised.
    #[must_use]
    pub fn sun_direction(self) -> Vec3 {
        Vec3::new(
            self.sun_target.x - self.sun_position.x,
            self.sun_target.y - self.sun_position.y,
            self.sun_target.z - self.sun_position.z,
        )
    }
}

impl Default for LightingConfig {
    fn default() -> Self {
        Self::outdoor()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outdoor_sun_direction_points_toward_the_origin_from_the_light() {
        let dir = LightingConfig::outdoor().sun_direction();
        assert_eq!(dir, Vec3::new(30.0, -50.0, -20.0));
    }
}
