//! Boulders and shingle along exposed foundation banks. Every stone lies in
//! the host's surveyed terrain; the relief is small enough to remain
//! decorative and shares the opaque coastal surface mesh.
use super::{Coast, TidalApron};
use crate::{
    botany::{Detail, Mesh},
    fraction, variation,
};
use std::f32::consts::TAU;

const CLUSTERS: usize = 14;
const SIDES: usize = 8;
const MAX_RELIEF: f32 = 0.18;

#[derive(Clone, Copy)]
struct Patch {
    point: [f32; 2],
    tangent: [f32; 2],
    score: f32,
    key: u32,
}

fn offset(p: [f32; 2], tangent: [f32; 2], along: f32, across: f32) -> [f32; 2] {
    [
        p[0] + tangent[0] * along - tangent[1] * across,
        p[1] + tangent[1] * along + tangent[0] * across,
    ]
}

fn bed(
    datum: f32,
    p: [f32; 2],
    surface: &mut impl FnMut([f32; 2]) -> Option<(f32, [f32; 2])>,
) -> Option<(f32, [f32; 2])> {
    let (h, slope) = surface(p)?;
    ((datum - 0.28..=datum + 0.68).contains(&h) && slope[0].hypot(slope[1]) < 0.87)
        .then_some((h, slope))
}

/// The rock of a country, by the number that `Mesh::cobble` tells it by. The sea brings
/// half of the small stones from elsewhere.
fn kind(biome: u8, key: u32, small: bool) -> u32 {
    if small && fraction(key ^ 0x2f1) < 0.5 {
        return key >> 7;
    }
    [2, 1, 3, 0][usize::from(biome.min(3))]
}

/// A stone, the lower half of it in the shelf. No part of its rim may be over deep
/// water, an edge or a building, or hang over ground that bends away.
fn stone(
    mesh: &mut Mesh,
    patch: Patch,
    [length, width, relief]: [f32; 3],
    fine: usize,
    rock: u32,
    datum: f32,
    surface: &mut impl FnMut([f32; 2]) -> Option<(f32, [f32; 2])>,
) -> bool {
    let [x, z] = patch.point;
    let Some((height, slope)) = bed(datum, patch.point, surface) else {
        return false;
    };
    let rim = (0..SIDES).all(|i| {
        let (s, c) = (TAU * i as f32 / SIDES as f32).sin_cos();
        let [dx, dz] = [length * c, length * s];
        let level = height + slope[0] * dx + slope[1] * dz;
        bed(datum, [x + dx, z + dz], surface).is_some_and(|(h, _)| h > level - 0.5 * relief)
    });
    if rim {
        let half = [length, relief, width];
        mesh.cobble([x, height, z], half, slope, fine, rock, patch.key);
    }
    rim
}

impl Coast {
    /// Place a rocky shoulder on the scoured side of each exposed island,
    /// then scattered pebbles or thin shingle on its depositional fringe.
    /// The same selected patches persist when changing near/mid detail.
    #[allow(clippy::too_many_arguments)]
    pub fn append_outcrops(
        &self,
        mesh: &mut Mesh,
        seed: u32,
        datum: f32,
        biome: u8,
        detail: Detail,
        footings: impl IntoIterator<Item = ([f32; 2], f32, TidalApron)>,
        mut surface: impl FnMut([f32; 2]) -> Option<(f32, [f32; 2])>,
    ) -> usize {
        if self.exposure.is_empty() || detail < Detail::Mid {
            return 0;
        }
        let near = detail >= Detail::Near;
        let mut count = 0;
        let mut occupied: Vec<[f32; 2]> = Vec::with_capacity(CLUSTERS);
        for (center, radius, apron) in footings {
            let key = variation(seed ^ center[0].to_bits() ^ center[1].to_bits().rotate_left(17));
            let mut choices = Vec::with_capacity(36);
            for i in 0..12 {
                let angle = TAU * (fraction(key ^ 13) + i as f32 / 12.);
                let (s, c) = angle.sin_cos();
                for (j, rim) in [1.25, 1.8, 2.45].into_iter().enumerate() {
                    let dist = radius + rim;
                    let delta = [c * dist, s * dist];
                    let point = [center[0] + delta[0], center[1] + delta[1]];
                    let salt = self.exposure(point);
                    if salt < 0.39 {
                        continue;
                    }
                    let Some((h, slope)) = surface(point) else {
                        continue;
                    };
                    if !(datum - 0.08..=datum + 0.50).contains(&h) {
                        continue;
                    }
                    let tilt = slope[0].hypot(slope[1]);
                    if tilt > 0.74 {
                        continue;
                    }
                    let site = variation(key ^ (i * 37 + j as u32 * 49));
                    let clearance = apron.clearance(delta, dist, radius + 1., salt);
                    let scour = clearance - (rim - 1.);
                    let score = scour * 0.8 + tilt * 0.48 + salt * 0.32 + fraction(site) * 0.43
                        - (h - datum - 0.23).abs() * 0.8;
                    choices.push(Patch {
                        point,
                        tangent: [-s, c],
                        score,
                        key: site,
                    });
                }
            }
            choices.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.key.cmp(&b.key)));
            let mut placed: Vec<[f32; 2]> = Vec::with_capacity(2);
            for patch in choices {
                if placed
                    .iter()
                    .any(|p| (p[0] - patch.point[0]).hypot(p[1] - patch.point[1]) < 2.2)
                {
                    continue;
                }
                if occupied
                    .iter()
                    .any(|p| (p[0] - patch.point[0]).hypot(p[1] - patch.point[1]) < 1.45)
                {
                    continue;
                }
                let r = |salt| fraction(patch.key ^ salt);
                let length = 0.22 + 0.28 * r(37);
                let width = length * (0.62 + 0.33 * r(19));
                let relief = (length * (0.45 + 0.2 * r(53))).min(MAX_RELIEF);
                if !stone(
                    mesh,
                    patch,
                    [length, width, relief],
                    if near { 10 } else { 6 },
                    kind(biome, patch.key, false),
                    datum,
                    &mut surface,
                ) {
                    continue;
                }
                placed.push(patch.point);
                occupied.push(patch.point);
                // Unequal neighbours break up the edge without enclosing
                // the foundation in a decorative ring of identical stones.
                let chips = if near { 5 } else { 2 };
                for i in 0..chips {
                    let key = variation(patch.key ^ (i as u32 + 1).wrapping_mul(0xd37a));
                    let along = (fraction(key ^ 13) * 2. - 1.) * (length + 0.58);
                    let across = (fraction(key ^ 31) * 2. - 1.) * (width + 0.32);
                    let chip = Patch {
                        point: offset(patch.point, patch.tangent, along, across),
                        key,
                        ..patch
                    };
                    let size = 0.06 + 0.20 * fraction(key ^ 91).powi(2);
                    stone(
                        mesh,
                        chip,
                        [size * 1.15, size * 0.85, size * 0.52],
                        if near { 6 } else { 4 },
                        kind(biome, key, true),
                        datum,
                        &mut surface,
                    );
                }
                count += 1;
                if count >= CLUSTERS {
                    return count;
                }
                if placed.len() >= if radius > 1.5 { 2 } else { 1 } {
                    break;
                }
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcrops_are_seeded_bounded_and_embedded_in_the_intertidal_bank() {
        let coast = Coast::survey(40., |_| 1.);
        let pads = (0..20).map(|i| {
            (
                [5. + (i % 4) as f32 * 2.5, -11. + (i / 4) as f32 * 4.],
                0.9,
                TidalApron::new(i as u32).around_foundation(382),
            )
        });
        let collect = |detail| {
            let mut mesh = Mesh::default();
            let n = coast.append_outcrops(&mut mesh, 742, 0., 1, detail, pads.clone(), |p| {
                (p[0] > 0. && p[1].abs() < 16.).then_some((0.15 + 0.012 * p[0], [0.012, 0.]))
            });
            (n, mesh)
        };
        let (near_count, near) = collect(Detail::Near);
        let (mid_count, mid) = collect(Detail::Mid);
        assert_eq!(near_count, CLUSTERS);
        assert_eq!(near_count, mid_count);
        assert_eq!(near, collect(Detail::Near).1);
        assert!(near.triangle_count() <= CLUSTERS * 1000);
        assert!(mid.triangle_count() < near.triangle_count());
        for p in near.positions.as_chunks::<3>().0 {
            assert!(p[0] > 0. && p[2].abs() < 16.);
            let height = p[1] - (0.15 + 0.012 * p[0]);
            assert!((-MAX_RELIEF..=MAX_RELIEF).contains(&height));
        }
        assert!(near.wind.iter().all(|&v| v == 0.));
        assert_eq!(collect(Detail::Far).0, 0);
    }

    #[test]
    fn no_stone_hangs_over_the_far_side_of_a_crest() {
        let laid = |x: f32| {
            let patch = Patch {
                point: [x, 0.],
                tangent: [1., 0.],
                score: 1.,
                key: 7,
            };
            let mut crest =
                |[x, _]: [f32; 2]| Some((0.15 - 0.3 * x.abs(), [-0.3 * x.signum(), 0.]));
            let size = [0.44, 0.35, MAX_RELIEF];
            stone(&mut Mesh::default(), patch, size, 1, 0, 0., &mut crest)
        };
        assert!(!laid(0.1) && !laid(-0.1));
        assert!(laid(0.46) && laid(-0.46));
    }
}
