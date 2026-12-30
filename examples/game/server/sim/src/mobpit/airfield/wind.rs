//! A steady maritime wind with shear and patches of mechanical turbulence.
//! The field is spatial. Two aircraft crossing a ridge sample the same air
//! even if their input clocks or browser frame rates are different.
use super::{direction, Kind, PitState, PI, TAU};

#[derive(Clone, Copy, Debug, Default)]
pub struct Wind {
    pub east: f32,
    pub north: f32,
    pub up: f32,
}

fn wave(a: f32) -> f32 {
    direction(a - ((a + PI) / TAU).floor() * TAU).0
}

impl Wind {
    /// Metres per second in the same east, north, up frame as the room.
    pub fn at(x: f32, y: f32, z: f32) -> Self {
        let shear = (z.max(0.) / 160.).min(1.);
        let gust = wave(x * 0.024 + y * 0.018 + z * 0.012);
        let ridge = wave(y * 0.009 - z * 0.004);
        let ripple = wave(x * 0.083 - y * 0.029 + z * 0.051);
        Self {
            east: (-1.85 + 0.64 * gust - 0.48 * ridge) * (1. + 0.85 * shear),
            north: (1.05 * wave(x * 0.019 + y * 0.007) + 1.44 * wave(y * 0.007) + 0.39 * ripple)
                * (0.88 + 0.52 * shear),
            up: (0.46 * gust * ridge + 0.18 * ripple) * (0.23 + 0.77 * shear),
        }
    }

    pub fn indicated(self, kind: Kind, vx: f32, vy: f32, yaw: f32) -> f32 {
        let (a, b) = (vx - self.east, vy - self.north);
        match kind {
            Kind::Helicopter => (a * a + b * b).sqrt(),
            Kind::Plane => {
                let (sin, cos) = direction(yaw);
                (a * cos + b * sin).max(0.)
            }
        }
    }

    pub fn sample(s: PitState) -> Self {
        Self::at(s.x, s.y, s.z)
    }
}
