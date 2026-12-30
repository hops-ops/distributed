//! Shells that were washed up, and stranded driftwood. All geometry uses the
//! same opaque surface batch as the surrounding vegetation. Nothing moves
//! with the wind or obstructs gameplay.
use super::Coast;
use crate::{
    botany::{Detail, LeafShape, Mesh, Organ, PlantTexture},
    fraction, variation,
};
use std::f32::consts::TAU;

#[derive(Clone, Copy)]
struct Patch {
    origin: [f32; 2],
    bed: f32,
    slope: [f32; 2],
    along: [f32; 2],
    scale: f32,
    seed: u32,
}

impl Patch {
    fn sample(self, a: f32, b: f32, h: f32) -> [f32; 3] {
        let dx = (a * self.along[0] - b * self.along[1]) * self.scale;
        let dz = (a * self.along[1] + b * self.along[0]) * self.scale;
        let y = self.bed + dx * self.slope[0] + dz * self.slope[1] + h * self.scale;
        [self.origin[0] + dx, y, self.origin[1] + dz]
    }
    /// A shell of one of five kinds, with the convex side up or on its back.
    fn shell(self, mesh: &mut Mesh, kind: u32, near: bool) {
        let first = mesh.maps.len();
        let roll = |salt| fraction(self.seed ^ salt);
        let on_back = kind != WHELK && roll(5) < 0.35;
        let number = kind + 5 * u32::from(on_back) + 10 * (self.seed % 3);
        let [rows, columns] = match (near, kind) {
            (true, WHELK) => [5, 6],
            (true, _) => [3, 7],
            _ => [2, 4],
        };
        let mut point = |[along, up, across]: [f32; 3], chart: [f32; 2]| {
            let at = self.sample(along - 0.5, across, up - 0.03);
            let skin = (PlantTexture::Leaf, chart);
            mesh.point(at, [0.5; 3], roll(9), 0., Organ::Tissue, skin)
        };
        if kind == WHELK {
            let mut seams = Vec::new();
            for row in 0..=rows {
                // From the open end to the point. Each whorl is a step narrower.
                let t = row as f32 / rows as f32;
                let r = 0.29 * (t / 0.3).min(1.).powf(0.6) * ((1. - t) / 0.7).min(1.);
                for side in 0..=columns {
                    let u = side as f32 / columns as f32;
                    let (s, c) = (TAU * (u % 1.)).sin_cos();
                    let end = point([t, 0.24 * (1. - 0.6 * t) - r * c, r * s], [u, t]);
                    if side == columns {
                        seams.push([end - columns as u32, end]);
                    }
                }
            }
            mesh.seams.extend(seams);
        } else {
            // How far it opens, how round its rim is, its width and height, and its bend.
            let [open, round, wide, high, bend] = [
                [1.12, 0.45, 1.0, 0.20, 0.],
                [1.50, 0.80, 1.0, 0.40, 0.04],
                [1.40, 2.00, 0.70, 0.26, 0.10],
                [1.50, 0.90, 1.5, 0.16, 0.],
            ][kind as usize];
            for row in 0..=rows {
                let v = (row as f32 / rows as f32).powf(1.4);
                for column in 0..=columns {
                    let u = column as f32 / columns as f32;
                    let side = 2. * u - 1.;
                    let (s, c) = (open * side).sin_cos();
                    let long = v * c.powf(round);
                    // It is highest near the hinge, and flat at the rim.
                    let k = 2. * v.powf(0.7) - 1.;
                    let dome = high * ((1. - k * k) * (1. - side.powi(4))).max(0.).sqrt();
                    let up = if on_back { high + 0.05 - dome } else { dome };
                    point([long * c, up, wide * long * s + bend * v * v], [u, v]);
                }
            }
        }
        mesh.strip(first, [rows, columns], LeafShape::Shell, number as f32);
    }
}

/// The last kind, after scallops, cockles, mussels and tellins.
const WHELK: u32 = 4;
/// The lengths of small and large ones in metres.
const SIZES: [[f32; 2]; 5] = [
    [0.070, 0.130],
    [0.030, 0.055],
    [0.045, 0.085],
    [0.022, 0.042],
    [0.045, 0.100],
];

impl Coast {
    /// Scatter small clusters of shells and wood on actual, accessible
    /// tidal banks. The sample callback returns bed and two height
    /// derivatives, or None at structures, holes, paths and unsafe edges.
    /// Returns the number of accepted patches. No overhead inland.
    pub fn append_wrack(
        &self,
        mesh: &mut Mesh,
        seed: u32,
        datum: f32,
        detail: Detail,
        mut surface: impl FnMut([f32; 2]) -> Option<(f32, [f32; 2])>,
    ) -> usize {
        if self.exposure.is_empty() || detail < Detail::Mid {
            return 0;
        }
        let near = detail >= Detail::Near;
        let n = (self.extent * 0.83).round().clamp(1., 48.) as u32;
        let mut used = 0;
        for cell in 0..n * n {
            let key = variation(seed.wrapping_add(cell.wrapping_mul(0x9e3779b9)));
            let r = |salt| fraction(key ^ salt);
            let axis = |i: u32, offset: f32| ((i as f32 + offset) / n as f32 - 0.5) * self.extent;
            let origin = [axis(cell % n, r(2)), axis(cell / n, r(7))];
            let exposure = self.exposure(origin);
            if exposure < 0.35 || r(37) > exposure * 0.73 {
                continue;
            }
            let Some((bed, slope)) = surface(origin) else {
                continue;
            };
            let height = bed - datum;
            let tilt = slope[0].hypot(slope[1]);
            if !(-0.08..=0.36).contains(&height) || tilt > 0.44 {
                continue;
            }
            let bearing = if tilt > 0.035 {
                slope[0].atan2(-slope[1])
            } else {
                TAU * r(82)
            };
            let (s, c) = (bearing + 0.47 * (r(93) - 0.5)).sin_cos();
            let drift = r(13) < 0.16;
            let scale = 0.49 + 0.53 * r(33);
            let patch = Patch {
                origin,
                bed,
                slope,
                scale,
                along: [c, s],
                seed: key,
            };
            if drift {
                // Reject logs that bridge an abrupt ledge or a missing
                // triangle. Check the whole branch against the actual bed.
                let grounded =
                    [(-0.48, 0.), (0.44, -0.04), (0.17, 0.30)]
                        .into_iter()
                        .all(|(a, b)| {
                            let [x, h, z] = patch.sample(a, b, 0.);
                            surface([x, z]).is_some_and(|(actual, _)| (actual - h).abs() < 0.046)
                        });
                if !grounded {
                    continue;
                }
                mesh.driftwood(detail, key, |[a, h, b]| patch.sample(a, b, h));
            } else {
                // What floats alike is washed up together.
                for i in 0..if near { 3 + key % 5 } else { 2 } {
                    let r = |salt| fraction(key ^ (i * 0x101 + salt));
                    let (s, c) = (TAU * r(418)).sin_cos();
                    let out = 0.42 * i as f32 / 7. + 0.10 * r(419);
                    let at = [origin[0] + out * c, origin[1] + out * s];
                    let Some((y, grad)) = surface(at).filter(|(y, _)| (y - bed).abs() < 0.11)
                    else {
                        continue;
                    };
                    let kind = [key >> 8, key >> (9 + i)][(r(95) < 0.4) as usize] % 5;
                    let [small, large] = SIZES[kind as usize];
                    let (s, c) = (TAU * r(814)).sin_cos();
                    Patch {
                        origin: at,
                        bed: y,
                        slope: grad,
                        along: [c, s],
                        scale: small + (large - small) * r(96),
                        seed: variation(key ^ i),
                    }
                    .shell(mesh, kind, near);
                }
            }
            used += 1;
            if used == 40 {
                break;
            }
        }
        used
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrack_stays_on_gentle_tidal_sand_and_has_a_fixed_budget() {
        let coast = Coast::survey(40., |_| 1.);
        let collect = |detail| {
            let mut mesh = Mesh::default();
            let n = coast.append_wrack(&mut mesh, 382, 0., detail, |[x, z]| {
                if x < 0. || z < 0. {
                    None
                } else {
                    Some((0.1, [0.; 2]))
                }
            });
            (n, mesh)
        };
        let (n, near) = collect(Detail::Near);
        let (m, mid) = collect(Detail::Mid);
        assert_eq!(n, 40);
        assert_eq!(m, n);
        let faces = [&near, &mid].map(Mesh::triangle_count);
        assert!(faces[0] < 10_000 && faces[1] < faces[0], "{faces:?}");
        assert_eq!(near, collect(Detail::Near).1);
        assert!(near
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .all(|p| p[0] > -0.22 && p[2] > -0.22 && p[1] < 0.36));
        assert!(near
            .indices
            .iter()
            .all(|&i| (i as usize) < near.organs.len()));
        assert_eq!(collect(Detail::Far).0, 0);
        for ground in [
            None,
            Some((1., [0.; 2])),
            Some((-0.6, [0.; 2])),
            Some((0.1, [1., 0.])),
        ] {
            let mut empty = Mesh::default();
            assert_eq!(
                coast.append_wrack(&mut empty, 382, 0., Detail::Near, |_| ground),
                0
            );
            assert_eq!(empty.triangle_count(), 0);
        }
    }
}
