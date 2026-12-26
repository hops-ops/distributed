//! A tree old enough to walk under. The wood is modelled down to the boughs;
//! each bough carries flat sprays, and a renderer cuts the twigs and leaves out
//! of a spray in its shader, so a leafy branch costs a dozen triangles.
use super::{
    add, blend, objects::curved_limb, tint, Color, Crown, Mesh, Placement, Point, Random, Surface,
    BARK,
};
use std::f32::consts::TAU;

/// Rows along a spray and across it.
const ROWS: usize = 5;
const COLUMNS: usize = 3;
/// Length and half the width of a spray, in the metres that its leaves are
/// measured in.
pub const SPRAY: [f32; 2] = [3.2, 1.2];

/// Where each vertex lies on its spray: across it from its stem, plus 8 m times
/// the number of the spray, and along it from its foot. The length is negative
/// for wood. The fronds of ferns count down from -1, and are a unit long and
/// two units wide.
pub fn spray_uv(mesh: &Mesh) -> Vec<f32> {
    let mut uv = [0., -1.].repeat(mesh.materials.len());
    for plant in &mesh.placements {
        let fern = plant.radius == 0.;
        let leaves = plant.vertices.clone();
        let leaves = leaves.filter(|&i| mesh.materials[i] == Surface::Foliage);
        for (leaf, vertex) in leaves.enumerate() {
            let (spray, i) = (leaf / (ROWS * COLUMNS), leaf % (ROWS * COLUMNS));
            let across = 2. * (i % COLUMNS) as f32 / (COLUMNS - 1) as f32 - 1.;
            let along = (i / COLUMNS) as f32 / (ROWS - 1) as f32;
            let number = (plant.vertices.start / 7 + spray) % 512;
            let at = if fern {
                [across - 8. * (number + 1) as f32, along]
            } else {
                [8. * number as f32 + SPRAY[1] * across, SPRAY[0] * along]
            };
            uv[2 * vertex..2 * vertex + 2].copy_from_slice(&at);
        }
    }
    uv
}

/// A spray `long` metres long that leaves `root` towards `turn`, rolled about
/// its stem, and hangs at its end.
fn spray(
    mesh: &mut Mesh,
    root: Point,
    turn: f32,
    [long, rise, roll]: [f32; 3],
    [shade, sun]: [Color; 2],
) {
    let wide = long * SPRAY[1] / SPRAY[0];
    sheet(mesh, root, turn, [shade, sun], |t, u| {
        let height = long * (rise * t - 0.34 * t * t) + wide * u * roll - 0.16 * wide * u * u;
        [long * t, height, wide * u]
    });
}

/// A leafy sheet from `root` towards `turn`. The shape gives how far along,
/// up and across it lies, from its foot (0 to 1) and its stem (-1 to 1).
fn sheet(
    mesh: &mut Mesh,
    root: Point,
    turn: f32,
    [shade, sun]: [Color; 2],
    shape: impl Fn(f32, f32) -> Point,
) {
    let (s, c) = turn.sin_cos();
    let first = mesh.materials.len() as u32;
    for row in 0..ROWS {
        let t = row as f32 / (ROWS - 1) as f32;
        for column in 0..COLUMNS {
            let u = 2. * column as f32 / (COLUMNS - 1) as f32 - 1.;
            let [along, height, across] = shape(t, u);
            let offset = [c * along - s * across, height, s * along + c * across];
            mesh.positions.extend(add(root, offset));
            mesh.colors.extend(blend(shade, sun, t));
            mesh.materials.push(Surface::Foliage);
        }
    }
    let across = COLUMNS as u32;
    for row in 0..ROWS as u32 - 1 {
        for column in 0..across - 1 {
            let a = first + row * across + column;
            mesh.indices
                .extend([a, a + 1, a + across + 1, a, a + across + 1, a + across]);
        }
    }
}

/// A fern at `origin`: a ring of fronds about `long` metres long that rise and
/// arch over.
pub fn fern(mesh: &mut Mesh, origin: Point, long: f32, seed: u32) {
    let start = mesh.materials.len();
    let mut rng = Random::new(seed);
    let turn = rng.range(0., TAU);
    let count = 6 + (rng.sample() * 5.) as u32;
    let light = rng.range(0.8, 1.2);
    let green = [[0.07, 0.19, 0.035], [0.27, 0.50, 0.10]].map(|c| tint(c, light));
    for i in 0..count {
        let a = turn + TAU * (i as f32 + rng.range(-0.3, 0.3)) / count as f32;
        let long = long * rng.range(0.75, 1.1);
        let steep = rng.range(0.75, 1.05);
        let droop = rng.range(0.55, 0.8);
        sheet(mesh, origin, a, green, |t, u| {
            let out = long * (0.24 * t + 0.6 * t * t);
            let up = long * (steep * t - droop * t * t);
            [out, up - 0.035 * long * u * u, 0.21 * long * u]
        });
    }
    mesh.placements.push(Placement {
        vertices: start..mesh.materials.len(),
        center: [origin[0], origin[2]],
        radius: 0.,
        elevation: origin[1],
        crown: Some(Crown::Deciduous),
    });
}

/// Grow one from its root collar at `origin`. Everything below head height
/// stays within `r` of it, and the crown reaches six to nine metres out.
pub fn old_tree(mesh: &mut Mesh, origin: Point, r: f32, seed: u32) {
    let start = mesh.materials.len();
    let mut rng = Random::new(seed);
    let bark = tint(BARK, rng.range(0.82, 1.1));
    // Beech, oak and the odd one that turns early.
    let leaves = match (rng.sample() * 8.) as u32 {
        0..=3 => [[0.13, 0.30, 0.07], [0.36, 0.58, 0.13]],
        4..=6 => [[0.10, 0.25, 0.09], [0.27, 0.50, 0.17]],
        _ => [[0.28, 0.32, 0.07], [0.62, 0.56, 0.14]],
    };
    let turn = rng.range(0., TAU);
    let polar = |a: f32, out: f32, up: f32| [a.cos() * out, up, a.sin() * out];
    let tall = rng.range(11.5, 14.);
    let fork = rng.range(4.9, 5.9);
    let lean = rng.range(0.1, 0.5);

    // The bole flares into buttresses that run out between the roots.
    const SIDES: usize = 15;
    let axis = |h: f32| add(origin, polar(turn, lean * h / fork, h));
    let heights = [-0.35, 0.12, 0.5, 1.1, 2.4, 4., fork, 0.75 * tall, tall];
    let widths = [0.62, 0.56, 0.5, 0.47, 0.44, 0.42, 0.40, 0.17, 0.03].map(|w| w * r);
    let first = mesh.materials.len();
    curved_limb(mesh, &heights.map(axis), &widths, SIDES, bark);
    for (ring, flare) in [0.42, 0.34, 0.17, 0.05].into_iter().enumerate() {
        for side in 0..SIDES {
            let i = 3 * (first + ring * SIDES + side);
            let [x, _, z] = axis(heights[ring]);
            let a = (mesh.positions[i + 2] - z).atan2(mesh.positions[i] - x);
            let buttress = 0.5 + 0.5 * (5. * a + turn).cos();
            let out = flare * r * (0.25 + 0.75 * buttress * buttress);
            mesh.positions[i] += out * a.cos();
            mesh.positions[i + 2] += out * a.sin();
        }
    }

    let mut bough = |mesh: &mut Mesh, foot: Point, a: f32, long: f32, thick: f32| {
        let rise = rng.range(0.02, 0.3);
        let middle = add(foot, polar(a, 0.5 * long, 0.5 * long * rise + 0.1));
        let end = add(foot, polar(a + 0.12, long, long * rise - 0.1));
        curved_limb(
            mesh,
            &[foot, middle, end],
            &[thick, 0.6 * thick, 0.02],
            4,
            bark,
        );
        for (at, side) in [(middle, 0.85), (middle, -0.85), (end, 0.)] {
            let shape = [
                rng.range(2.5, 3.5),
                rng.range(0.02, 0.32),
                rng.range(-0.4, 0.4),
            ];
            let light = rng.range(0.85, 1.12);
            let leaves = leaves.map(|c| tint(c, light));
            spray(mesh, at, a + side + rng.range(-0.25, 0.25), shape, leaves);
        }
    };
    // Great limbs rise steeply, then level out under the light.
    let limbs = 5 + usize::from(r > 1.1);
    for i in 0..limbs {
        let k = i as f32 / limbs as f32;
        let a = turn + TAU * k * 2. + 0.5 * k;
        let up = fork + 0.6 + (tall - fork) * 0.42 * k;
        let out = 4.5 - 1.2 * k;
        let foot = axis(fork - 0.5 + 0.38 * (tall - fork) * k);
        let at = |t: f32| {
            let curve = a + 0.35 * t * t;
            let high = (up - foot[1] + origin[1] + 2.) * (1. - (1. - t) * (1. - t));
            add(foot, polar(curve, out * t, high))
        };
        let thick = r * (0.21 - 0.07 * k);
        let points = [0., 0.2, 0.45, 0.72, 1.].map(at);
        let radii = [1., 0.78, 0.55, 0.33, 0.1].map(|w| w * thick);
        curved_limb(mesh, &points, &radii, 7, bark);
        for (j, t) in [0.38, 0.56, 0.74, 0.88, 1.].into_iter().enumerate() {
            let side = [0.95, -0.95, 0.8, -0.8, 0.][j];
            let long = 2.5 - 1.1 * t;
            bough(mesh, at(t), a + 0.35 * t + side, long, 0.36 * thick);
        }
    }
    for j in 0..7 {
        let t = j as f32 / 6.;
        let foot = axis(tall * (0.74 + 0.26 * t));
        bough(
            mesh,
            foot,
            turn + 2.4 * j as f32,
            1.9 - 1.3 * t,
            0.05 * r * (1.2 - t),
        );
    }
    mesh.placements.push(Placement {
        vertices: start..mesh.materials.len(),
        center: [origin[0], origin[2]],
        radius: r,
        elevation: origin[1],
        crown: Some(Crown::Deciduous),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_crown_spreads_above_a_head_and_its_foot_keeps_to_its_site() {
        for seed in 0..40 {
            let (r, origin) = (0.95 + 0.01 * seed as f32, [3., 0.4, -2.]);
            let mut mesh = Mesh::default();
            old_tree(&mut mesh, origin, r, seed);
            let uv = spray_uv(&mesh);
            assert_eq!(uv.len(), 2 * mesh.materials.len());
            assert!(mesh.indices.len() / 3 < 3200, "{}", mesh.indices.len() / 3);
            let mut reach = 0_f32;
            for (i, p) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
                assert!(p.iter().all(|v| v.is_finite()));
                let q = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
                let out = q[0].hypot(q[2]);
                let leaf = mesh.materials[i] == Surface::Foliage;
                assert_eq!(leaf, uv[2 * i + 1] >= 0.);
                reach = reach.max(out);
                assert!(q[1] > 2.2 || (!leaf && out <= 1.1 * r), "{seed}: {q:?} {r}");
            }
            assert!((6. ..10.).contains(&reach), "{seed}: {reach}");
        }
    }

    #[test]
    fn a_fern_arches_over_its_root_and_counts_its_fronds_apart_from_the_leaves() {
        let mut mesh = Mesh::default();
        old_tree(&mut mesh, [0.; 3], 1., 3);
        let trunk = mesh.materials.len();
        fern(&mut mesh, [5., 1., 0.], 1.2, 9);
        let uv = spray_uv(&mesh);
        for (i, p) in mesh.positions.as_chunks::<3>().0.iter().enumerate() {
            assert_eq!(uv[2 * i] < -4., i >= trunk);
            if i >= trunk {
                assert!((0. ..=1.).contains(&uv[2 * i + 1]));
                assert!((p[0] - 5.).hypot(p[2]) < 1.5 && (0.9..1.9).contains(&p[1]));
            }
        }
    }
}
