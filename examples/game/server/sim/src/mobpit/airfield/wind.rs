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
    /// Offshore showers in easting, northing and two radii, in metres.
    /// These footprints also feed the WebGPU rain curtain and moving map.
    pub const SHOWERS: [[f32; 4]; 2] =
        [[-1446., -817., 610., 513.], [-11420., 1320., 1920., 1670.]];

    pub fn rain(x: f32, y: f32) -> f32 {
        let mut heavy = 0_f32;
        for [east, north, w, h] in Self::SHOWERS {
            let dx = (x - east) / w;
            let dy = (y - north) / h;
            let t = (1. - dx * dx - dy * dy).clamp(0., 1.);
            heavy = heavy.max(t * t * (3. - 2. * t));
        }
        heavy
    }

    /// Metres per second in the same east, north, up frame as the room.
    pub fn at(x: f32, y: f32, z: f32) -> Self {
        let shear = (z.max(0.) / 160.).min(1.);
        let rain = Self::rain(x, y);
        let gust = wave(x * 0.024 + y * 0.018 + z * 0.012);
        let ridge = wave(y * 0.009 - z * 0.004);
        let ripple = wave(x * 0.083 - y * 0.029 + z * 0.051);
        Self {
            east: (-1.85 + 0.64 * gust - 0.48 * ridge) * (1. + 0.85 * shear + rain * 0.51),
            north: (1.05 * wave(x * 0.019 + y * 0.007) + 1.44 * wave(y * 0.007) + 0.39 * ripple)
                * (0.88 + 0.52 * shear + rain * 0.59),
            // The downdraft pulses through the core but loses its
            // vertical component as it spreads out above the water.
            up: (0.46 * gust * ridge + 0.18 * ripple) * (0.23 + 0.77 * shear)
                + rain * shear * (gust * 0.88 + ripple * 0.37 - 0.78),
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

    /// The pitot turns with the fuselage. A vertical climb can carry
    /// full airspeed even at zero ground speed.
    pub fn airspeed(self, p: super::Pilot, [vx, vy, vz]: [f32; 3]) -> f32 {
        let kind = super::kind(p.slot);
        if kind == Kind::Helicopter {
            return self.indicated(kind, vx, vy, p.yaw);
        }
        let [x, y, z] = super::Axes::new(&p).forward;
        ((vx - self.east) * x + (vy - self.north) * y + (vz - self.up) * z).max(0.)
    }

    pub fn sample(s: PitState) -> Self {
        Self::at(s.x, s.y, s.z)
    }
}
