//! Exposed bedrock under a break in the height field.
use super::{blend, tint, Color, Mesh, Palette, Point, Random, Surface};

/// Line a convex cut with weathered rock, keeping its entire rim open.
/// Supply a single clockwise ring as seen from above (+x towards +z),
/// without repeating the first point. The top vertices coincide with
/// the supplied ground samples. The dark closure belongs below the fall
/// limit, outside the playable volume.
pub fn rock_cut(mesh: &mut Mesh, rim: &[Point], bottom: f32, palette: &Palette, seed: u32) {
    if rim.len() < 3
        || !bottom.is_finite()
        || rim
            .iter()
            .any(|p| p[1] <= bottom || !p.iter().all(|x| x.is_finite()))
    {
        return;
    }
    let mut rng = Random::new(seed);
    let n = rim.len();
    let centre = rim.iter().fold([0., bottom, 0.], |mut c, p| {
        c[0] += p[0] / n as f32;
        c[2] += p[2] / n as f32;
        c
    });
    // Each vertex owns a profile shared by both adjacent faces. Erode
    // into the cut only below the lip. Keep every ledge too steep to
    // suggest an extra landing place.
    let mut profiles = Vec::with_capacity(n);
    let phase = rng.range(0., std::f32::consts::TAU);
    for (i, &[x, y, z]) in rim.iter().enumerate() {
        let a = rim[(i + n - 1) % n];
        let b = rim[(i + 1) % n];
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let weight = 1. / dx.hypot(dz).max(0.001);
        let depth = y - bottom;
        let scale = (depth / 4.).min(1.);
        let width = 0.14 * scale * dx.hypot(dz).min(1.);
        let at = |drop: f32, inset: f32| {
            [
                x - dz * weight * width * inset,
                y - drop * scale,
                z + dx * weight * width * inset,
            ]
        };
        let vein = 0.65 + 0.12 * (x * 0.71 + z * 0.83 + phase).sin() + rng.range(-0.058, 0.058);
        let shelf = rng.range(0.18, 0.76);
        profiles.push([
            [x, y, z],
            at(rng.range(0.09, 0.16), rng.range(0.12, 0.39)),
            at(rng.range(0.24, 0.37), rng.range(0.04, 0.27)),
            at(vein, shelf),
            at(vein + rng.range(0.027, 0.065), shelf * 0.95),
            at(rng.range(1.02, 1.42), rng.range(0.02, 0.97)),
            at(rng.range(1.84, 2.38), rng.range(0.05, 0.65)),
            [x, bottom, z],
        ]);
    }
    let rock = palette.rock;
    let shale = blend(rock, [0.18, 0.21, 0.27], 0.70);
    let dark = [0.018, 0.022, 0.042];
    for (i, a) in profiles.iter().enumerate() {
        let b = &profiles[(i + 1) % n];
        // Lichen at the turf line and a fractured mineral seam give a
        // scale cue, even on the unlit side of a deep opening.
        let lichen = blend(rock, palette.moss, rng.range(0.13, 0.79));
        let mineral = blend(rock, palette.stone, rng.range(0., 0.82));
        let colors = [
            lichen,
            blend(rock, [0.34, 0.21, 0.12], 0.65),
            rock,
            mineral,
            blend(shale, rock, 0.36),
            shale,
            tint(shale, 0.53),
        ];
        for (j, color) in colors.into_iter().enumerate() {
            let color = tint(color, rng.range(0.76, 1.11));
            let lower = match j {
                6 => dark,
                5 => tint(color, 0.51),
                _ => tint(color, 0.85),
            };
            panel(mesh, [a[j], a[j + 1], b[j + 1], b[j]], color, lower);
        }
        mesh.face_as(&[a[7], centre, b[7]], dark, Surface::Cut);
    }
}

fn panel(mesh: &mut Mesh, points: [Point; 4], top: Color, bottom: Color) {
    let start = (mesh.positions.len() / 3) as u32;
    mesh.positions.extend(points.into_iter().flatten());
    mesh.colors
        .extend([top, bottom, bottom, top].into_iter().flatten());
    mesh.materials.extend([Surface::Cut; 4]);
    mesh.indices
        .extend([start, start + 1, start + 2, start, start + 2, start + 3]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::{cross, Region};

    #[test]
    fn every_wall_faces_the_opening_and_only_the_base_faces_up() {
        let rim = [
            [-1., 1.2, -1.],
            [0., 0.6, -1.],
            [1., 0., -1.],
            [1., 0., 1.],
            [-1., 1., 1.],
        ];
        let build = |seed| {
            let mut mesh = Mesh::default();
            rock_cut(
                &mut mesh,
                &rim,
                -4.,
                &Palette::for_region(Region::Meadow),
                seed,
            );
            mesh
        };
        for seed in 0..32 {
            let mesh = build(seed);
            assert_eq!(mesh.positions, build(seed).positions);
            assert_eq!(mesh.materials, build(seed).materials);
            assert_ne!(mesh.colors, build(seed + 1).colors);
            assert_eq!(mesh.positions.len(), mesh.colors.len());
            assert_eq!(mesh.positions.len() / 3, mesh.materials.len());
            assert!(mesh.materials.iter().all(|&role| role == Surface::Cut));
            assert!(mesh.colors.iter().all(|c| (0.0..=1.0).contains(c)));
            let points = mesh.positions.as_chunks::<3>().0;
            assert!(rim.iter().all(|p| points.contains(p)));
            assert!(points.iter().all(|p| p[0].abs() <= 1. && p[2].abs() <= 1.));
            let mut base = 0;
            for tri in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| points[i as usize]);
                let delta = |p: Point| [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
                let [x, y, z] = cross(delta(b), delta(c));
                if a[1] == -4. && b[1] == -4. && c[1] == -4. {
                    assert!(y > 0.);
                    base += 1;
                } else {
                    assert!(x * a[0] + z * a[2] < 0.);
                    assert!(y.abs() < x.hypot(z));
                }
            }
            assert_eq!(base, rim.len());
        }
    }
}
