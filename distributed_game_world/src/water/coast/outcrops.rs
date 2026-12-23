//! Low strata and shingle along exposed foundation banks. Every stone is
//! embedded in the host's surveyed terrain; the relief is small enough to
//! remain decorative and shares the opaque coastal surface mesh.
use super::{Coast, TidalApron};
use crate::{
    botany::{Detail, Mesh, Organ, PlantTexture},
    fraction, mix, variation, Rgb,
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

fn rock_color(biome: u8, key: u32) -> Rgb {
    let (dark, light) = match biome {
        0 => ([0.21, 0.25, 0.27], [0.59, 0.62, 0.59]),
        1 => ([0.28, 0.22, 0.18], [0.67, 0.53, 0.37]),
        2 => ([0.20, 0.27, 0.20], [0.56, 0.57, 0.46]),
        _ => ([0.18, 0.23, 0.22], [0.47, 0.50, 0.43]),
    };
    mix(dark, light, fraction(key ^ 0xa093).clamp(0.2, 0.85))
}

fn bed(
    datum: f32,
    p: [f32; 2],
    surface: &mut impl FnMut([f32; 2]) -> Option<(f32, [f32; 2])>,
) -> Option<f32> {
    let (h, slope) = surface(p)?;
    ((datum - 0.28..=datum + 0.68).contains(&h) && slope[0].hypot(slope[1]) < 0.87).then_some(h)
}

/// A partly buried irregular stone, with a dark bedding layer and an
/// exposed, inset cap. Sample each ring and the centre independently so
/// it conforms to the actual shelf instead of levitating above the slope.
fn stone(
    mesh: &mut Mesh,
    patch: Patch,
    shape: [f32; 3],
    color: Rgb,
    datum: f32,
    surface: &mut impl FnMut([f32; 2]) -> Option<(f32, [f32; 2])>,
) -> bool {
    let Some(center) = bed(datum, patch.point, surface) else {
        return false;
    };
    let [length, width, relief] = shape;
    let mut positions = [[[0.; 3]; 3]; SIDES];
    for (i, layers) in positions.iter_mut().enumerate() {
        let key = patch.key ^ (i as u32).wrapping_mul(0x9e37);
        let angle = TAU * i as f32 / SIDES as f32 + 0.17 * (fraction(key ^ 5) - 0.5);
        let (s, c) = angle.sin_cos();
        let jagged = 0.82 + 0.26 * fraction(key ^ 0x198);
        for (layer, scale, lift) in [
            (0, 1., -0.045),
            (1, 1.04, relief * 0.31),
            (
                2,
                0.67 + 0.16 * fraction(key ^ 13),
                relief * (0.72 + 0.28 * fraction(key ^ 31)),
            ),
        ] {
            let p = offset(
                patch.point,
                patch.tangent,
                length * c * scale * jagged,
                width * s * scale * jagged,
            );
            let Some(height) = bed(datum, p, surface) else {
                return false;
            };
            layers[layer] = [p[0], height + lift, p[1]];
        }
    }
    for (i, layers) in positions.iter().enumerate() {
        // Reserve the middle of each edge as well as its vertices.
        let a = layers[1];
        let b = positions[(i + 1) % SIDES][1];
        if bed(datum, [(a[0] + b[0]) * 0.5, (a[2] + b[2]) * 0.5], surface).is_none() {
            return false;
        }
    }
    let first = (mesh.positions.len() / 3) as u32;
    for (layer, base_tone) in [0.52, 0.78, 1.04].into_iter().enumerate() {
        for (i, layers) in positions.iter().enumerate() {
            let variation = 0.86 + 0.25 * fraction(patch.key ^ (i as u32).wrapping_mul(0x1789));
            let tone = base_tone * variation;
            mesh.point(
                layers[layer],
                color.map(|v| v * tone),
                0.,
                0.,
                Organ::Tissue,
                (
                    PlantTexture::Surface,
                    [i as f32 / SIDES as f32, layer as f32 * 0.5],
                ),
            );
        }
    }
    let top = mesh.point(
        [patch.point[0], center + relief, patch.point[1]],
        color,
        0.,
        0.,
        Organ::Tissue,
        (PlantTexture::Surface, [0.5, 0.5]),
    );
    for i in 0..SIDES as u32 {
        let next = (i + 1) % SIDES as u32;
        for layer in 0..2 {
            let a = first + layer * SIDES as u32;
            let b = a + SIDES as u32;
            mesh.quad(a + i, b + i, b + next, a + next);
        }
        let upper = first + 2 * SIDES as u32;
        mesh.tri(top, upper + next, upper + i);
    }
    true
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
                let color = rock_color(biome, patch.key);
                let layered = r(71) > 0.29;
                let length = if layered {
                    0.63 + 0.42 * r(37)
                } else {
                    0.32 + 0.21 * r(37)
                };
                let width = if layered {
                    0.18 + 0.20 * r(19)
                } else {
                    0.26 + 0.13 * r(19)
                };
                let relief = 0.10 + (MAX_RELIEF - 0.10) * r(53);
                if !stone(
                    mesh,
                    patch,
                    [length, width, relief],
                    color,
                    datum,
                    &mut surface,
                ) {
                    continue;
                }
                placed.push(patch.point);
                occupied.push(patch.point);
                // Unequal neighbours break up the edge without enclosing
                // the foundation in a decorative ring of identical stones.
                let chips = if detail >= Detail::Near { 5 } else { 2 };
                for i in 0..chips {
                    let key = variation(patch.key ^ (i as u32 + 1).wrapping_mul(0xd37a));
                    let along = (fraction(key ^ 13) * 2. - 1.) * (length + 0.58);
                    let across = (fraction(key ^ 31) * 2. - 1.) * (width + 0.32);
                    let chip = Patch {
                        point: offset(patch.point, patch.tangent, along, across),
                        key,
                        ..patch
                    };
                    let size = 0.10 + 0.24 * fraction(key ^ 91);
                    let tone = mix(color, rock_color(biome, key), 0.54);
                    stone(
                        mesh,
                        chip,
                        [size * 1.15, size * 0.75, 0.035 + size * 0.23],
                        tone,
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
        assert!(near.triangle_count() <= CLUSTERS * 6 * SIDES * 5);
        assert!(mid.triangle_count() < near.triangle_count());
        for p in near.positions.as_chunks::<3>().0 {
            assert!(p[0] > 0. && p[2].abs() < 16.);
            let height = p[1] - (0.15 + 0.012 * p[0]);
            assert!((-0.046..=MAX_RELIEF + 0.001).contains(&height));
        }
        assert!(near.wind.iter().all(|&v| v == 0.));
        assert_eq!(collect(Detail::Far).0, 0);
    }
}
