//! What a cave adds to the outside of its mountain, the roof and a vault over
//! each doorway, and the stairs within. See cavity.rs for the rest of it.
use super::*;
use game_sim::mobpit::cavern::Cave;

/// A sheet of rock with an upper and a lower face, closed at its edges.
fn slab(
    mesh: &mut Architecture,
    [nx, ny]: [usize; 2],
    color: [f32; 3],
    at: impl Fn(f32, f32) -> [Point; 2],
) {
    let grid: Vec<[Point; 2]> = (0..=ny)
        .flat_map(|j| (0..=nx).map(move |i| (i, j)))
        .map(|(i, j)| at(i as f32 / nx as f32, j as f32 / ny as f32))
        .collect();
    let at = |i: usize, j: usize| grid[i + j * (nx + 1)];
    let mut face = |points: [Point; 4]| mesh.face_as(&points, color, Surface::Rock);
    for j in 0..ny {
        for i in 0..nx {
            let [a, b, c, d] = [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)];
            face([a[0], b[0], c[0], d[0]]);
            face([a[1], d[1], c[1], b[1]]);
        }
    }
    let mut rim = |a: [Point; 2], b: [Point; 2]| face([a[0], b[0], b[1], a[1]]);
    for i in 0..nx {
        rim(at(i + 1, 0), at(i, 0));
        rim(at(i, ny), at(i + 1, ny));
    }
    for j in 0..ny {
        rim(at(0, j), at(0, j + 1));
        rim(at(nx, j + 1), at(nx, j));
    }
}

/// Height of the outer face of the roof.
pub(super) fn roof_top(cave: &Cave, x: f32, y: f32) -> f32 {
    let out = x.abs().max(y.abs()) / HALF;
    let top = cave.ledge(x, y) + 8.3 + 3.6 * (1. - out * out) + 2.2 * cave.noise(x, y, 21, 8);
    top.max(cave.ceiling(x, y) + 1.)
}

pub(super) fn build(mesh: &mut Architecture, cave: &Cave, palette: &Palette, seed: u32) {
    // The roof ends inside the rock around the ledge.
    const SPAN: f32 = 17.3;
    slab(mesh, [40, 40], palette.rock, |u, v| {
        let (x, y) = ((2. * u - 1.) * SPAN, (2. * v - 1.) * SPAN);
        let top = roof_top(cave, x, y);
        [[x, top, y], [x, top - 0.3, y]]
    });
    // A round vault carries it over each doorway, out to the wall.
    for (along_x, sign) in [(true, 1.), (true, -1.), (false, 1.), (false, -1.)] {
        slab(mesh, [14, 6], palette.rock, |u, v| {
            let across = (2. * u - 1.) * 4.6;
            let deep = sign * (16.2 + 3.5 * v);
            let turned = if along_x { across } else { -across } * sign;
            let (x, y) = if along_x {
                (deep, turned)
            } else {
                (turned, deep)
            };
            let round = (9.6 - across * across).max(0.).sqrt();
            let low = cave.ledge(x, y) + 4. + round + 0.5 * cave.noise(x, y, 22, 4);
            let high = cave.ledge(x, y) + 8.4 + 1.3 * cave.noise(x, y, 23, 4);
            [[x, high, y], [x, low, y]]
        });
    }
    for stair in &cave.stairs {
        let run = 2. * Cave::FLIGHT;
        let steps = ((stair.top - cave.floor) / 0.24).round().max(8.) as usize;
        let mut rng = Random::new(seed ^ 0x57a1);
        for i in 0..steps {
            let u = |i: usize| stair.start * (Cave::FLIGHT - run * i as f32 / steps as f32);
            let (from, to) = (u(i), u(i + 1));
            let top = cave.step(stair, (from + to) / 2.) + 0.05;
            let foot = cave.step(stair, to) - 0.5;
            let [inner, outer] = Cave::STAIR.map(|v| v * stair.side);
            let at = |u: f32, v: f32, h: f32| if stair.along_x { [u, h, v] } else { [v, h, u] };
            let ring = |h: f32| {
                let ring = [
                    at(from, inner, h),
                    at(to, inner, h),
                    at(to, outer + 0.5 * stair.side, h),
                    at(from, outer + 0.5 * stair.side, h),
                ];
                // Keep the corners in order for either hand of the stairs.
                if (stair.start * stair.side > 0.) == stair.along_x {
                    ring
                } else {
                    [ring[3], ring[2], ring[1], ring[0]]
                }
            };
            // Paler than the walls, so that the way out can be seen.
            let stone = tint([0.62, 0.64, 0.68], rng.range(0.78, 1.));
            mesh.join_as(&ring(foot), &ring(top), stone, Surface::Masonry);
            mesh.top_as(&ring(top), stone, Surface::Masonry);
        }
    }
}
