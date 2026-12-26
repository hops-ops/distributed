//! The halls of the temple: the three coarsest cuts of the fractal that
//! `render/temple/halls.wgsl` carves on, and the columns that stand in them.
use super::Architecture;
use game_sim::mobpit::{
    temple::{columns, FLOOR},
    ROOM_SIZE,
};
use std::f32::consts::TAU;

/// Cells of the finest cut along a room, and their size.
const CELLS: i32 = 27;
const CELL: f32 = ROOM_SIZE / CELLS as f32;
/// Height of the middle of a crossing, from which the cuts are measured.
pub(crate) const MIDDLE: f32 = FLOOR + 1.5 * CELL;

/// Whether a cell of a room is hollow, counted from the middle of a crossing.
fn hollow(cell: [i32; 3]) -> bool {
    [27, 9, 3].into_iter().any(|period| {
        let near = |v: &i32| 6 * ((v + period / 2).rem_euclid(period) - period / 2).abs() < period;
        cell.iter().filter(|v| near(v)).count() >= 2
    })
}

pub(crate) fn halls() -> Architecture {
    let mut mesh = Architecture::default();
    let white = [1.; 3];
    let half = CELLS / 2;
    for z in -half..=half {
        for y in -1..=4 {
            for x in -half..=half {
                if !hollow([x, y, z]) {
                    continue;
                }
                let middle = [x as f32 * CELL, MIDDLE + y as f32 * CELL, z as f32 * CELL];
                for axis in 0..3 {
                    for side in [-1, 1] {
                        let mut next = [x, y, z];
                        next[axis] += side;
                        // The floor covers what lies below it. Over the vaults
                        // the shader looks on up the shafts.
                        if hollow(next) && (-1..=4).contains(&next[1]) {
                            continue;
                        }
                        let corner = |a: f32, b: f32| {
                            let mut p = middle;
                            p[axis] += side as f32 * CELL / 2.;
                            p[(axis + 1) % 3] += a * CELL / 2.;
                            p[(axis + 2) % 3] += b * CELL / 2.;
                            p
                        };
                        let face = [
                            corner(-1., -1.),
                            corner(1., -1.),
                            corner(1., 1.),
                            corner(-1., 1.),
                        ];
                        mesh.face(&face, white);
                    }
                }
            }
        }
    }
    for column in columns() {
        shaft(&mut mesh, column.x, column.y);
    }
    mesh
}

/// The columns of halls.wgsl, whose surface they have to lie on.
fn shaft(mesh: &mut Architecture, x: f32, y: f32) {
    const SIDES: usize = 48;
    const HEIGHT: f32 = 6. * CELL;
    let smooth = |a: f32, b: f32, v: f32| {
        let t = ((v - a) / (b - a)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let ends = [0., 0.3, 0.7, 1.0, 1.2, 1.45, 1.6, 1.8, 2.4];
    let heights = ends
        .into_iter()
        .chain(ends.into_iter().rev().map(|end| HEIGHT - end));
    let mut below: Option<Vec<[f32; 3]>> = None;
    for up in heights {
        let end = up.min(HEIGHT - up);
        let flare = 0.35 * (-2.6 * end).exp()
            + 0.20 * smooth(1.2, 1.0, end)
            + 0.12 * smooth(0.2, 0., (end - 1.6).abs());
        let flute = 0.06 * smooth(1.2, 1.6, end);
        let ring: Vec<_> = (0..SIDES)
            .map(|i| {
                let angle = i as f32 / SIDES as f32 * TAU;
                let r = 0.62 + flare - flute * (8. * angle).sin().abs();
                [x + r * angle.cos(), FLOOR + up, y + r * angle.sin()]
            })
            .collect();
        if let Some(below) = below.replace(ring.clone()) {
            for i in 0..SIDES {
                let j = (i + 1) % SIDES;
                mesh.face(&[below[i], ring[i], ring[j], below[j]], [1.; 3]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mesh, the shader and the authority have to cut the same stone.
    #[test]
    fn the_halls_stand_where_the_living_walk() {
        for z in -13..=13 {
            for x in -13..=13 {
                let (px, py) = (x as f32 * CELL, z as f32 * CELL);
                let walkable = game_sim::mobpit::temple::ground(px, py) == FLOOR;
                // Shafts of the finest cut stand shut in the stone.
                let shaft = x % 3 == 0 && z % 3 == 0;
                assert!(walkable == hollow([x, -1, z]) || shaft, "{x} {z}");
                if walkable {
                    let roof = game_sim::mobpit::temple::ceiling(px, py);
                    let top = (-1..=4).take_while(|&y| hollow([x, y, z])).count();
                    assert!(roof <= FLOOR + top as f32 * CELL + 1e-3, "{x} {z}");
                }
            }
        }
        let count = halls().indices.len();
        assert!(count < 180_000, "{count}");
    }
}
