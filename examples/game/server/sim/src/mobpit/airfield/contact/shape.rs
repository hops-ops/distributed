//! Contact geometry in the same yaw, pitch and roll order as the renderer.
//! A point on the high wing moves inward as the aircraft banks. A rotor
//! sweeps a surface, so checking just the tips can miss an entire mast.
use super::*;

pub(super) struct Frame {
    origin: [f32; 3],
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
}

impl Frame {
    pub fn new(s: &PitState, p: &Pilot) -> Self {
        let (sy, cy) = direction(p.yaw);
        let (sp, cp) = direction(p.pitch);
        let (sb, cb) = direction(p.bank);
        Self {
            origin: [s.x, s.y, s.z],
            forward: [cy * cp, sy * cp, sp],
            right: [sy * cb + cy * sp * sb, -cy * cb + sy * sp * sb, -cp * sb],
            up: [sy * sb - cy * sp * cb, -cy * sb - sy * sp * cb, cp * cb],
        }
    }

    pub fn point(&self, f: f32, r: f32, h: f32) -> [f32; 3] {
        std::array::from_fn(|i| {
            self.origin[i] + self.forward[i] * f + self.right[i] * r + self.up[i] * h
        })
    }

    pub fn rotor(
        &self,
        seed: u32,
        stands: &[Stand],
        slot: u8,
        terrain: &mut impl FnMut(f32, f32) -> f32,
    ) -> bool {
        let [mast, height, radius] = HUB;
        let [x, y, z] = self.point(mast, 0., height);
        let [nx, ny, nz] = self.up;
        let low = z - radius * (nx * nx + ny * ny).sqrt() - 0.07;
        let plane = |dx: f32, dy: f32| -(nx * dx + ny * dy) / nz.max(0.1);
        if islands::obstacles(seed, [x, y, low], radius, |dx, dy, top, width| {
            let dz = plane(dx, dy);
            z + dz - 0.07 < top && dx * dx + dy * dy + dz * dz < (radius + width) * (radius + width)
        }) {
            return true;
        }

        for other in stands {
            let dx = other.x - x;
            let dy = other.y - y;
            if other.slot == slot || dx.abs() > 12. || dy.abs() > 12. {
                continue;
            }
            // Parked blades retain a clearance circle. Two occupied
            // helicopters must not interleave their spinning disks.
            if kind(other.slot) == Kind::Helicopter {
                let [a, b] = other.local(mast, 0.);
                let d = (a - x).hypot(b - y);
                let ratio = if d > 0.01 { (radius / d).min(1.) } else { 0. };
                if d < 2. * radius
                    && (z + plane(a - x, b - y) * ratio - other.z - height).abs() < 0.29
                {
                    return true;
                }
            }
            let h = z + plane(dx, dy) - other.z;
            if (-0.02..2.39).contains(&h) && dx * dx + dy * dy < (radius + 0.75).powi(2) {
                return true;
            }
        }
        // The terrain is continuous. Sample the rim in rotor space so
        // a banked disk can catch a slope below the skid contact point.
        const DIAGONAL: f32 = std::f32::consts::FRAC_1_SQRT_2;
        [
            (1., 0.),
            (0., 1.),
            (DIAGONAL, DIAGONAL),
            (DIAGONAL, -DIAGONAL),
        ]
        .into_iter()
        .any(|(f, r)| {
            [-radius, radius].into_iter().any(|d| {
                let [x, y, z] = self.point(mast + d * f, d * r, height);
                !in_chart(x, y) || terrain(x, y).max(islands::SEA) > z + 0.04
            })
        })
    }
}
