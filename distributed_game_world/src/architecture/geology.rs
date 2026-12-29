//! Loose rock: fallen blocks, boulders and the round stones of a stream.
use super::*;
use std::f32::consts::PI;

/// One convex stone cut by random planes. `half` is its half size along each
/// axis. `worn` runs from 0, freshly broken, to 1, rolled smooth by water.
/// `fine` is the number of rings between its poles.
pub fn stone(
    mesh: &mut Mesh,
    center: Point,
    half: Point,
    worn: f32,
    fine: usize,
    color: Color,
    seed: u32,
) {
    let mut rng = Random::new(seed);
    // Planes spread over the sphere, each a little nearer or farther.
    const PLANES: usize = 15;
    let turn = rng.range(0., TAU);
    let planes: [(Point, f32); PLANES] = std::array::from_fn(|i| {
        let up = 1. - (2. * i as f32 + 1.) / PLANES as f32 + rng.range(-0.09, 0.09);
        let flat = (1. - up * up).max(0.).sqrt();
        let (s, c) = (turn + i as f32 * 2.399_963 + rng.range(-0.35, 0.35)).sin_cos();
        let near = rng.range(0.70, 0.98) * (1. - worn) + rng.range(0.90, 0.98) * worn;
        ([flat * c, up, flat * s], near)
    });
    // The harder the power, the sharper the edges between the planes.
    let power = 26. * (1. - worn) + 5. * worn;
    let reach = |d: Point| {
        planes
            .iter()
            .map(|&(n, near)| {
                ((d[0] * n[0] + d[1] * n[1] + d[2] * n[2]) / near)
                    .max(0.)
                    .powf(power)
            })
            .sum::<f32>()
            .powf(-1. / power)
            .min(1.)
    };
    let sides = fine * 3 / 2;
    let yaw = rng.range(0., TAU);
    let (ys, yc) = yaw.sin_cos();
    let at = |ring: usize, side: usize| {
        let (flat, up) = (PI * ring as f32 / fine as f32).sin_cos();
        // Staggered rings give the faces no common grain.
        let a = TAU * (side as f32 + 0.5 * (ring % 2) as f32) / sides as f32;
        let d = [flat * a.cos(), up, flat * a.sin()];
        let r = reach(d);
        let (x, z) = (d[0] * r * half[0], d[2] * r * half[2]);
        add(
            center,
            [x * yc - z * ys, d[1] * r * half[1], x * ys + z * yc],
        )
    };
    // Its faces share their corners: weather takes the edge off even a fresh block.
    let first = mesh.materials.len() as u32;
    let corner = |ring: usize, side: usize| first + (ring * sides + side % sides) as u32;
    for i in 0..(fine + 1) * sides {
        mesh.positions.extend(at(i / sides, i % sides));
        mesh.colors.extend(color);
        mesh.materials.push(Surface::Rock);
    }
    for ring in 0..fine {
        for side in 0..sides {
            let next = side + 1;
            let (a, b) = (corner(ring, side), corner(ring, next));
            let (c, d) = (corner(ring + 1, side), corner(ring + 1, next));
            let faces = if ring % 2 == 0 {
                [[a, b, c], [b, d, c]]
            } else {
                [[a, b, d], [a, d, c]]
            };
            // The rings at the poles close to a point.
            let (top, foot) = (usize::from(ring == 0), usize::from(ring + 1 < fine) + 1);
            mesh.indices.extend(faces[top..foot].iter().flatten());
        }
    }
}

/// A piece of a bed of rock, as joints cut it: level on top and steep at the sides.
/// `origin` is the middle of its underside. It reaches `long` and `broad` far from there
/// along and across `turn`, and `dip` is how much it rises for each metre along x and z.
pub fn bed(
    mesh: &mut Mesh,
    origin: Point,
    [long, high, broad]: Point,
    turn: f32,
    dip: [f32; 2],
    color: Color,
    seed: u32,
) {
    let mut rng = Random::new(seed);
    // The joints around it: which way each looks, how near it is, and how it leans.
    let count = 5 + rng.range(0., 3.) as usize;
    let joints: Vec<[f32; 4]> = (0..count)
        .map(|i| {
            let a = TAU * (i as f32 + rng.range(-0.28, 0.28)) / count as f32;
            [
                a.cos(),
                a.sin(),
                rng.range(0.72, 1.),
                rng.range(-0.07, 0.03),
            ]
        })
        .collect();
    let size = [long, high, broad];
    piece(mesh, origin, size, &joints, turn, dip, color, &mut rng);
}

/// The same, with one joint along each side: a ledge that is straight for most of its
/// length. It reaches `long` and `broad` far there, and its corners are broken off.
pub fn ledge(
    mesh: &mut Mesh,
    origin: Point,
    [long, high, broad]: Point,
    turn: f32,
    color: Color,
    seed: u32,
) {
    const NEAR: f32 = 0.8;
    let mut rng = Random::new(seed);
    let joints = [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]]
        .map(|[x, z]| [x, z, NEAR, rng.range(-0.04, 0.02)]);
    let size = [long / NEAR, high, broad / NEAR];
    piece(mesh, origin, size, &joints, turn, [0.; 2], color, &mut rng);
}

#[expect(clippy::too_many_arguments)]
fn piece(
    mesh: &mut Mesh,
    origin: Point,
    [long, high, broad]: Point,
    joints: &[[f32; 4]],
    turn: f32,
    dip: [f32; 2],
    color: Color,
    rng: &mut Random,
) {
    const SIDES: usize = 16;
    let chips: [f32; SIDES] = std::array::from_fn(|_| rng.range(0., 1.));
    let (ts, tc) = turn.sin_cos();
    let round = 0.045_f32.min(0.25 * high);
    let small = long.min(broad);
    // How high each ring lies, and how far in.
    let rings = [
        (0., round),
        (round, 0.),
        (high - round, 0.),
        (high, 1.6 * round),
    ];
    let first = mesh.materials.len() as u32;
    let mut put = |p: Point| {
        mesh.positions.extend(p);
        mesh.colors.extend(color);
        mesh.materials.push(Surface::Rock);
    };
    for (k, (up, inset)) in rings.into_iter().enumerate() {
        for (i, chip) in chips.into_iter().enumerate() {
            let (s, c) = (TAU * i as f32 / SIDES as f32).sin_cos();
            let reach = joints
                .iter()
                .map(|&[x, z, near, lean]| (near + lean * up / high) / (c * x + s * z).max(0.05))
                .fold(1., f32::min);
            // Its edges are chipped, most where the frost gets in from above.
            let r = reach - (inset + [0., 0.02, 0.02, 0.05][k] * chip) / small;
            let (along, across) = (c * r * long, s * r * broad);
            let (x, z) = (along * tc - across * ts, along * ts + across * tc);
            put(add(origin, [x, up + dip[0] * x + dip[1] * z, z]));
        }
    }
    put(add(origin, [0., high, 0.]));
    let last = rings.len() - 1;
    let at = |ring: usize, side: usize| first + (ring * SIDES + side % SIDES) as u32;
    for side in 0..SIDES {
        for ring in 0..last {
            let [a, b] = [side, side + 1].map(|side| at(ring, side));
            let [c, d] = [side, side + 1].map(|side| at(ring + 1, side));
            mesh.indices.extend([a, c, b, b, c, d]);
        }
        mesh.indices
            .extend([at(last, side), at(last + 1, 0), at(last, side + 1)]);
    }
}

/// A boulder with the blocks that broke off it, inside a circle of radius `r`.
pub fn boulder(mesh: &mut Mesh, origin: Point, r: f32, color: Color, seed: u32) {
    let mut rng = Random::new(seed);
    let high = (0.75 + 0.62 * r).min(2.5) * rng.range(0.82, 1.12);
    let center = add(origin, [0., high * 0.30, 0.]);
    stone(
        mesh,
        center,
        [r * 0.94, high * 0.78, r * 0.86],
        0.,
        12,
        color,
        seed ^ 0x51,
    );
    let turn = rng.range(0., TAU);
    let count = 2 + (rng.range(0., 3.)) as usize;
    for i in 0..count {
        let (s, c) = (turn + i as f32 * 2.1 + rng.range(-0.4, 0.4)).sin_cos();
        let size = r * rng.range(0.20, 0.36);
        let out = r - size * 1.05;
        let at = add(origin, [c * out, size * 0.35, s * out]);
        stone(
            mesh,
            at,
            [size, size * rng.range(0.6, 0.95), size * 0.86],
            0.1,
            8,
            color,
            seed ^ (97 * (i as u32 + 1)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stones_stay_in_their_box_and_face_outwards() {
        for (seed, worn) in [(1, 0.), (7, 0.5), (91, 1.)] {
            for fine in [5, 8, 12] {
                let mut mesh = Mesh::default();
                stone(
                    &mut mesh,
                    [0.; 3],
                    [1., 0.6, 0.8],
                    worn,
                    fine,
                    [0.5; 3],
                    seed,
                );
                let points = mesh.positions.as_chunks::<3>().0;
                assert!(points
                    .iter()
                    .all(|p| p[1].abs() <= 0.6001 && p[0].hypot(p[2]) <= 1.0001));
                let widest = points.iter().map(|p| p[0].hypot(p[2])).fold(0., f32::max);
                assert!(widest > 0.6, "{widest}");
                for face in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = face.map(|i| points[i as usize]);
                    let minus = |p: Point, q: Point| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                    let n = cross(minus(b, a), minus(c, a));
                    let out = n[0] * a[0] + n[1] * a[1] + n[2] * a[2];
                    assert!(out > 0., "seed {seed} fine {fine}: {out}");
                }
            }
        }
    }

    #[test]
    fn a_bed_stays_in_its_box_and_faces_outwards() {
        for seed in 0..40 {
            let mut mesh = Mesh::default();
            let high = 0.1 + 0.015 * seed as f32;
            bed(
                &mut mesh,
                [0.; 3],
                [0.9, high, 0.6],
                0.,
                [0.; 2],
                [0.5; 3],
                seed,
            );
            let points = mesh.positions.as_chunks::<3>().0;
            assert!(points.iter().all(|p| {
                let [x, y, z] = *p;
                (x / 0.9).hypot(z / 0.6) <= 1.0001 && (-1e-4..=high + 1e-4).contains(&y)
            }));
            for face in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = face.map(|i| points[i as usize]);
                let minus = |p: Point, q: Point| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
                let n = cross(minus(b, a), minus(c, a));
                let out = n[0] * a[0] + n[1] * (a[1] - 0.5 * high) + n[2] * a[2];
                assert!(out > 0., "seed {seed}: {out}");
            }
        }
    }

    #[test]
    fn a_boulder_keeps_to_its_circle() {
        for seed in 0..40 {
            let mut mesh = Mesh::default();
            let r = 0.6 + 0.07 * seed as f32;
            boulder(&mut mesh, [0.; 3], r, [0.5; 3], seed);
            for p in mesh.positions.as_chunks::<3>().0 {
                assert!(p[0].hypot(p[2]) <= r * 1.02 && p[1] < 3.2, "{p:?} in {r}");
            }
        }
    }
}
