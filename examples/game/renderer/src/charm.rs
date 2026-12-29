//! Small ornaments set into both sides of the collar or breast. One
//! indexed mesh contains the bezel and two reliefs. The pose folds away
//! the unused relief, even in the shadow pass. Changing equipment never
//! rebuilds an animal, its pipeline or its gait.
use glam::Vec3;
use std::f32::consts::TAU;

const BEZEL: u8 = 26; // follows the tenth primary
const FANG: u8 = 27;
const STAR: u8 = 28;
const SIDES: u32 = 16;

/// Bits 5–7 of the replicated appearance. Lower bits in the fractional
/// part of level follow the existing two coat bits and one camera bit.
pub fn packed(gear: u8) -> f32 {
    f32::from(gear & 7) / 64.
}

pub struct Setting<'a> {
    pub positions: &'a mut Vec<f32>,
    pub colors: &'a mut Vec<f32>,
    pub uv: &'a mut Vec<f32>,
    pub indices: &'a mut Vec<u32>,
}

struct Seat {
    centre: Vec3,
    right: Vec3,
    up: Vec3,
    normal: Vec3,
}

impl Setting<'_> {
    pub fn place(&mut self, centre: Vec3, normal: Vec3, radius: f32) {
        let normal = normal.normalize();
        let right = Vec3::Y.cross(normal).normalize();
        let seat = Seat {
            centre,
            right: radius * right,
            up: radius * normal.cross(right),
            normal: radius * normal,
        };
        self.rim(&seat);
        self.tooth(&seat);
        self.compass(&seat);
    }

    fn put(&mut self, seat: &Seat, joint: u8, pos: [f32; 3], brightness: f32) -> u32 {
        let k = (self.positions.len() / 3) as u32;
        let [x, y, depth] = pos;
        let p = seat.centre + seat.right * x + seat.up * y + seat.normal * depth;
        self.positions.extend(p.to_array());
        self.colors.extend([brightness; 3]);
        self.uv.extend([f32::from(joint) + 0.4 * x, 0.5 + 0.5 * y]);
        k
    }

    fn join(&mut self, a: u32, b: u32) {
        for i in 0..SIDES {
            let j = (i + 1) % SIDES;
            self.indices
                .extend([a + i, a + j, b + j, b + j, b + i, a + i]);
        }
    }

    fn cap(&mut self, centre: u32, ring: u32, front: bool) {
        for i in 0..SIDES {
            let j = (i + 1) % SIDES;
            let [l, r] = if front { [i, j] } else { [j, i] };
            self.indices.extend([centre, ring + l, ring + r]);
        }
    }

    fn rim(&mut self, seat: &Seat) {
        let back = self.put(seat, BEZEL, [0., 0., -0.29], 0.24);
        // Roll the crest over the edge of the recessed enamel.
        let mut last = 0;
        for (radius, z, value) in [
            (0.85, -0.12, 0.44),
            (1., 0.117, 0.77),
            (0.93, 0.253, 1.),
            (0.796, 0.198, 0.62),
        ] {
            let base = (self.positions.len() / 3) as u32;
            for i in 0..SIDES {
                let (y, x) = (i as f32 * TAU / SIDES as f32).sin_cos();
                self.put(seat, BEZEL, [x * radius, y * radius, z], value);
            }
            if last == 0 {
                self.cap(back, base, false);
            } else {
                self.join(last, base);
            }
            last = base;
        }
        let centre = self.put(seat, BEZEL, [0., 0., 0.215], 1.);
        self.cap(centre, last, true);
    }

    fn tooth(&mut self, seat: &Seat) {
        // A convex ivory tip that sweeps left under the root. The
        // narrow indentation beneath the cap holds a band of metal.
        let rows = [
            (0.028, 0.624, 0.309, 0.224, 0.82),
            (0.073, 0.541, 0.367, 0.353, 1.),
            (0.089, 0.327, 0.381, 0.397, 0.85),
            (0.105, 0.256, 0.335, 0.349, 0.55),
            (0.114, 0.146, 0.337, 0.444, 0.99),
            (0.051, -0.129, 0.274, 0.428, 0.94),
            (-0.112, -0.4, 0.163, 0.329, 0.96),
            (-0.454, -0.606, 0.012, 0.227, 1.),
        ];
        for (i, &(cx, cy, w, depth, value)) in rows.iter().enumerate() {
            for (j, u) in [-1.0_f32, -0.84, -0.35, 0.24, 0.83, 1.]
                .into_iter()
                .enumerate()
            {
                let h = 0.19 + (depth - 0.19) * (1. - u * u).sqrt();
                let point = [cx + w * u, cy + w * u * 0.21, h];
                let k = self.put(seat, FANG, point, value * (1. - 0.35 * u.abs()));
                if i > 0 && j > 0 {
                    self.indices.extend([k - 7, k - 1, k, k, k - 6, k - 7]);
                }
            }
        }
    }

    fn compass(&mut self, seat: &Seat) {
        let mut first = 0;
        for (r, z) in [(1., 0.192), (0.925, 0.302)] {
            let ring = (self.positions.len() / 3) as u32;
            for i in 0..SIDES {
                let (y, x) = (i as f32 * TAU / SIDES as f32).sin_cos();
                let d = r * [0.798, 0.26, 0.565, 0.26][i as usize % 4];
                let value = if i % 2 == 0 { 1. } else { 0.64 };
                self.put(seat, STAR, [x * d, y * d, z], value);
            }
            if first != 0 {
                self.join(first, ring);
            }
            first = ring;
        }
        let centre = self.put(seat, STAR, [0., 0., 0.57], 1.);
        self.cap(centre, first, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charm_does_not_change_the_coat_focus_or_level() {
        for level in [0, 1, 2, 12, u16::MAX] {
            for coat in 0..3 {
                for focus in [0, 1] {
                    for gear in [0, 1, 2, 5, 6] {
                        let v = f32::from(level) + (2 * coat + focus) as f32 / 8. + packed(gear);
                        assert_eq!(v.floor() as u16, level);
                        assert_eq!((v.fract() * 4.) as i32, coat);
                        assert_eq!((v * 4.).fract() >= 0.5, focus == 1);
                        assert_eq!(((v * 8.).fract() * 8.) as u8, gear);
                    }
                }
            }
        }
    }

    #[test]
    fn reliefs_and_bezel_can_be_drawn_independently() {
        let (mut p, mut c, mut uv, mut indices) = (vec![], vec![], vec![], vec![]);
        let mut mesh = Setting {
            positions: &mut p,
            colors: &mut c,
            uv: &mut uv,
            indices: &mut indices,
        };
        for side in [-1., 1.] {
            mesh.place(Vec3::Z * side, Vec3::new(0.24, -0.51, side), 0.031);
        }
        let points = p.as_chunks::<3>().0;
        for &[i, j, k] in indices.as_chunks::<3>().0 {
            let [a, b, d] = [i, j, k].map(|n| Vec3::from_array(points[n as usize]));
            let [x, y, z] = [i, j, k].map(|n| uv[2 * n as usize].round() as u8);
            assert_eq!((x, y), (y, z));
            assert!(a.z * b.z > 0. && b.z * d.z > 0.);
            let n = (b - a).cross(d - a);
            assert!(n.length() > 1.0e-9);
            if x != BEZEL {
                assert!(n.dot(Vec3::new(0.24, -0.51, a.z.signum())) > 0.);
            }
        }
    }
}
