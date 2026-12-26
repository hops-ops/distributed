//! An old wall of two faces, tied through its thickness by longer stones and
//! covered by a coping. One of its ends has come down in steps.
use super::{roll, Frame, Material, Plan, Seat};

/// Thickness of a wall, in cells. A coping reaches a cell out on both sides.
pub const DEEP: i16 = 8;
/// Shortest and longest stone of a face, in cells.
pub(super) const STONE: [i16; 2] = [5, 9];

/// The length of a stone that should have `size` where `left` cells are to be
/// filled, so that the last one is not too short.
pub(super) fn fit(size: i16, left: i16) -> i16 {
    match left - size {
        1..=4 if left <= STONE[1] => left,
        1..=4 => left - STONE[0],
        rest => size + rest.min(0),
    }
}

/// The height of a course where `left` cells are to be filled.
pub(super) fn course(left: i16, mut roll: impl FnMut(i16, i16) -> i16) -> i16 {
    match left {
        ..=5 => left,
        6 | 7 => 3,
        _ => roll(3, 5),
    }
}

/// Lay a wall along x from the lattice cell `[x, y]`, `long` cells and `high`
/// cells above `floor`. The same key gives the same stones.
pub fn wall(key: u32, [x0, y0]: [i16; 2], [long, high]: [i16; 2], floor: f32) -> Plan {
    let mut plan = Plan {
        frames: vec![Frame::level([0., 0., floor])],
        seats: Vec::new(),
        inside: None,
    };
    let mut rolls = 0;
    let mut roll = |from: i16, to: i16| {
        rolls += 1;
        from + (roll(key, rolls) * f32::from(to + 1 - from)) as i16
    };
    // How high it stands still, over a place along it.
    let fallen = long * 2 / 5;
    let top = |x: i16| {
        let left = f32::from(x) / f32::from(fallen);
        high - (f32::from(high) * 0.72 * (1. - left).max(0.)) as i16
    };
    // Ends of the stones below, for each face.
    let mut below: [Vec<i16>; 2] = Default::default();
    let mut z = 0;
    while z + 3 <= high {
        let tall = course(high - z, &mut roll);
        let mut ends: [Vec<i16>; 2] = Default::default();
        let mut reach = [0; 2];
        while reach.iter().any(|&x| x < long) {
            let face = usize::from(reach[1] < reach[0]);
            let (x, ahead) = (reach[face], reach[1 - face] - reach[face]);
            // A binder where both faces are level, more of them at the ends.
            let binds = ahead == 0 && (x == 0 || roll(0, 9) < 4);
            let left = long - x;
            let mut size = 0;
            for _ in 0..8 {
                size = if binds {
                    fit(roll(4, 6), left)
                } else if (STONE[0]..=STONE[1]).contains(&ahead) && roll(0, 9) < 5 {
                    ahead
                } else {
                    fit(roll(STONE[0], STONE[1]), left)
                };
                // No joint right above another one.
                let end = x + size;
                let faces = if binds { 0..2 } else { face..face + 1 };
                if end == long || below[faces].iter().flatten().all(|&e| (e - end).abs() > 1) {
                    break;
                }
            }
            // A binder is at most as large as a piece can be.
            let binds = binds && size * DEEP * tall <= super::MOST as i16;
            let granite = binds || x + size == long || roll(0, 11) == 0;
            for (side, reach) in reach.iter_mut().enumerate() {
                if binds || side == face {
                    *reach = x + size;
                    ends[side].push(x + size);
                }
            }
            if z + tall <= top(x + size / 2) {
                let (y, deep) = if binds {
                    (y0, DEEP)
                } else {
                    (y0 + face as i16 * DEEP / 2, DEEP / 2)
                };
                let material = if granite {
                    Material::Granite
                } else {
                    Material::Sandstone
                };
                plan.seats
                    .push(Seat::new([x0 + x, y, z], [size, deep, tall], material));
            }
        }
        below = ends;
        z += tall;
    }
    let mut x = fallen;
    while x < long {
        let size = match long - x {
            left @ ..=11 => left,
            12..=16 => 8,
            _ => roll(8, 11),
        };
        plan.seats.push(Seat::new(
            [x0 + x, y0 - 1, high],
            [size, DEEP + 2, 2],
            Material::Granite,
        ));
        x += size;
    }
    plan
}
