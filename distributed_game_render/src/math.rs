//! Small Y-up vectors and a yaw quaternion. Copy types, no GPU.

/// A 3-vector in three-rs Y-up space unless a caller says otherwise.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    /// X component.
    pub x: f64,
    /// Y component.
    pub y: f64,
    /// Z component.
    pub z: f64,
}

impl Vec3 {
    /// Origin.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    /// Unit Y (three-rs up).
    pub const Y: Self = Self {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    /// Unit scale on every axis.
    pub const ONE: Self = Self {
        x: 1.0,
        y: 1.0,
        z: 1.0,
    };

    /// Construct from components.
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    /// Same value on every axis.
    #[must_use]
    pub const fn splat(value: f64) -> Self {
        Self {
            x: value,
            y: value,
            z: value,
        }
    }

    /// Component-wise addition.
    #[must_use]
    pub const fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
            z: self.z + other.z,
        }
    }

    /// Scale by `factor`.
    #[must_use]
    pub const fn scale(self, factor: f64) -> Self {
        Self {
            x: self.x * factor,
            y: self.y * factor,
            z: self.z * factor,
        }
    }

    /// Euclidean length.
    #[must_use]
    pub fn length(self) -> f64 {
        self.x.hypot(self.y).hypot(self.z)
    }

    /// Unit vector, or [`Self::ZERO`] when the length is ~0.
    #[must_use]
    pub fn normalize_or_zero(self) -> Self {
        let length = self.length();
        if length <= 1e-12 {
            Self::ZERO
        } else {
            self.scale(1.0 / length)
        }
    }
}

/// Rotation around three-rs Y, matching `Quaternion::from_rotation_y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    /// X imaginary component.
    pub x: f64,
    /// Y imaginary component.
    pub y: f64,
    /// Z imaginary component.
    pub z: f64,
    /// Real component.
    pub w: f64,
}

impl Quat {
    /// Identity rotation.
    pub const IDENTITY: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
        w: 1.0,
    };

    /// Yaw around +Y, radians. Positive yaw turns toward +Z.
    #[must_use]
    pub fn from_rotation_y(yaw: f64) -> Self {
        let half = yaw * 0.5;
        Self {
            x: 0.0,
            y: half.sin(),
            z: 0.0,
            w: half.cos(),
        }
    }
}

/// sRGB hex colour `0xRRGGBB` as used by the Mob Pit materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ColorHex(pub u32);

impl ColorHex {
    /// Pack 8-bit channels.
    #[must_use]
    pub const fn from_rgb(r: u8, g: u8, b: u8) -> Self {
        Self(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec3_normalize_or_zero_returns_zero_for_a_null_vector() {
        assert_eq!(Vec3::ZERO.normalize_or_zero(), Vec3::ZERO);
    }

    #[test]
    fn vec3_normalize_or_zero_returns_a_unit_vector() {
        let unit = Vec3::new(0.0, 3.0, 4.0).normalize_or_zero();
        assert!((unit.length() - 1.0).abs() < 1e-12);
        assert!((unit.y - 0.6).abs() < 1e-12);
        assert!((unit.z - 0.8).abs() < 1e-12);
    }

    #[test]
    fn quat_from_rotation_y_zero_is_identity() {
        let q = Quat::from_rotation_y(0.0);
        assert!((q.w - 1.0).abs() < 1e-12);
        assert!(q.y.abs() < 1e-12);
    }

    #[test]
    fn quat_from_rotation_y_half_turn_flips_w_sign() {
        let q = Quat::from_rotation_y(std::f64::consts::PI);
        assert!(q.w.abs() < 1e-12);
        assert!((q.y - 1.0).abs() < 1e-12);
    }
}
