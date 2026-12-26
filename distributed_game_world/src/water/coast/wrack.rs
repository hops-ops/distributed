//! Piles of shell debris and stranded driftwood. All geometry uses the
//! same opaque surface batch as the surrounding vegetation. Nothing moves
//! with the wind or obstructs gameplay.
use super::Coast;
use crate::{
    botany::{Detail, Mesh, Organ, PlantTexture},
    fraction, mix, variation, Rgb,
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
    fn add(self, mesh: &mut Mesh, p: [f32; 3], color: Rgb, uv: [f32; 2]) -> u32 {
        mesh.point(p, color, 0., 0., Organ::Tissue, (PlantTexture::Surface, uv))
    }

    // A shelly hinge with dark radial notches, a raised mantle and an
    // uneven scalloped fan. The buried edge points into the sand.
    fn shell(self, mesh: &mut Mesh, ribs: u32) {
        let base = mix(
            [0.86, 0.35, 0.19],
            [0.97, 0.92, 0.71],
            fraction(self.seed ^ 82),
        );
        let hinge = self.add(
            mesh,
            self.sample(-0.36, 0., -0.06),
            base.map(|v| v * 0.59),
            [0.5, 0.],
        );
        for j in 0..=ribs {
            let u = j as f32 / ribs as f32;
            let (s, c) = ((u - 0.5) * 2.32).sin_cos();
            let ridge = if j % 2 == 0 { 1. } else { 0.76 };
            let radius = 0.93 + 0.06 * ridge + 0.09 * fraction(self.seed ^ j);
            let mid = self.add(
                mesh,
                self.sample(
                    c * 0.60 - 0.36,
                    s * 0.58,
                    0.21 * ridge * (1. - s.abs() * 0.55),
                ),
                base.map(|v| v * ridge),
                [u, 0.57],
            );
            let tip = self.add(
                mesh,
                self.sample(c * radius - 0.36, s * radius, 0.017 + 0.027 * ridge),
                mix(base, [0.94, 0.89, 0.72], 0.57).map(|v| v * ridge),
                [u, 1.],
            );
            if j > 0 {
                mesh.tri(hinge, mid, mid - 2);
                mesh.quad(mid - 2, mid, tip, tip - 2);
            }
        }
    }

    // Driftwood is aligned along the wrack line with a split branch and
    // weathered, pale tips. Keep the trunk below the avatar's ankle.
    fn branch(self, mesh: &mut Mesh, fork: bool, sides: u32) {
        let ring = |t: f32| {
            if fork {
                [
                    -0.17 + 0.34 * t,
                    0.30 * t,
                    0.025 + 0.13 * t,
                    0.057 - 0.03 * t,
                ]
            } else {
                [
                    t - 0.5,
                    0.043 * (5. * t).sin(),
                    0.01 + 0.028 * (3. * t).sin(),
                    0.078 - 0.038 * t,
                ]
            }
        };
        let first = (mesh.positions.len() / 3) as u32;
        for j in 0..=3 {
            let t = j as f32 / 3.;
            let [x, z, h, r] = ring(t);
            for i in 0..sides {
                let u = i as f32 / sides as f32;
                let (s, c) = (TAU * u).sin_cos();
                let tone = 0.3 * fraction(self.seed ^ (91 * i + 27 * j)) + 0.35 * u + 0.24 * t;
                let color = mix([0.13, 0.074, 0.041], [0.69, 0.53, 0.33], tone);
                let offset = if fork { -0.7 * c * r } else { 0. };
                let v = self.add(
                    mesh,
                    self.sample(x + offset, z + c * r, h + s * r),
                    color,
                    [u, t],
                );
                if j > 0 {
                    let next = first + j * sides + (i + 1) % sides;
                    mesh.quad(v - sides, v, next, next - sides);
                }
            }
        }
        for i in 1..sides - 1 {
            mesh.tri(first, first + i, first + i + 1);
            let last = first + 3 * sides;
            mesh.tri(last, last + i + 1, last + i);
        }
    }
}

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
            let scale = if drift {
                0.49 + 0.53 * r(33)
            } else {
                0.085 + 0.124 * r(139)
            };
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
                let sides = if near { 7 } else { 4 };
                patch.branch(mesh, false, sides);
                patch.branch(mesh, true, sides);
            } else {
                patch.shell(mesh, if near { 14 } else { 6 });
                if near && r(68) > 0.38 {
                    for i in 0..2 {
                        let [x, _, z] = patch.sample(-1.35 + 2.7 * i as f32, 1.2 * r(i + 418), 0.);
                        let Some((y, grad)) = surface([x, z]) else {
                            continue;
                        };
                        if (y - bed).abs() > 0.11 {
                            continue;
                        }
                        let (sz, sx) = (TAU * r(i + 814)).sin_cos();
                        Patch {
                            origin: [x, z],
                            bed: y,
                            slope: grad,
                            along: [sx, sz],
                            scale: scale * (0.35 + 0.36 * r(i + 95)),
                            seed: key ^ 83 ^ i,
                        }
                        .shell(mesh, 8);
                    }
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
        assert!(near.triangle_count() < 5000 && mid.triangle_count() < near.triangle_count());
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
