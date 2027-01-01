//! A cottage of one room: stone walls around a stone floor, and a roof of oak.
//! It is as long as it is along x, and its door is in the wall at the front,
//! where y is 0.
use super::{
    about, roll,
    wall::{course, fit, STONE},
    Cells, Form, Frame, Hall, Material, Plan, Seat, CELL,
};
use std::f32::consts::{FRAC_PI_2, SQRT_2};

mod goods;
mod hearth;

/// Outer length and depth, in cells.
pub const LONG: i16 = 92;
pub const DEEP: i16 = 62;
/// How far the roof reaches beyond the walls, in cells.
pub const EAVES: [i16; 2] = [3, 5];
/// The walls, the timber and both sides of the roof lie on the first lattices.
/// On the others is what stands in it.
pub const LATTICES: u16 = 4;
/// Level of the floor that one stands on.
pub const FLOOR: i16 = 2;
/// Thickness of the walls.
pub(super) const THICK: i16 = 5;
/// Undersides and tops of the window sills, the tops of door and windows, the
/// tops of their lintels, and the tops of the walls. A course ends at each.
const LEVELS: [i16; 5] = [11, 13, 31, 34, 37];
/// Cells of the roof's lattice from the eaves to the ridge, below the rafters.
const SLOPE: i16 = 42;

/// Between two places along a wall and two levels there is no stone.
struct Opening {
    wall: usize,
    along: [i16; 2],
    up: [i16; 2],
}

/// The roof's lattice on that of the walls. It is turned by an eighth about x,
/// so that its y climbs the front slope and its z the back one. The rafters'
/// undersides meet the outer edges of the plates.
fn roof() -> Frame {
    let y = f32::from(DEEP) / 2. - f32::from(SLOPE) / SQRT_2;
    let plate = f32::from(LEVELS[4] + 2);
    Frame {
        at: [0., y * CELL, (plate - (1. - y)) * CELL],
        turn: [0.382_683_43, 0., 0., 0.923_879_5],
    }
}

/// Build one on a lattice. The same key gives the same cottage.
pub fn cottage(key: u32, on: Frame) -> Plan {
    let mut rolls = 0;
    let mut roll = |from: i16, to: i16| {
        rolls += 1;
        from + (roll(key, rolls) * f32::from(to + 1 - from)) as i16
    };
    let roof = roof();
    let mut plan = Plan {
        frames: vec![on, roof.on(&on)],
        ground: vec![0],
        seats: Vec::new(),
        // The boards of the roof lie ten cells above the walls here.
        halls: vec![Hall {
            frame: 0,
            from: [THICK, THICK, FLOOR].map(|v| v * 70),
            to: [LONG - THICK, DEEP - THICK, LEVELS[4] + 10].map(|v| v * 70),
            pitch: 1.,
            between: None,
            ahead: None,
        }],
    };
    let [under, sill, head, lintel, top] = LEVELS;
    let mut open = |wall, from: [i16; 2], wide, low| {
        let from = roll(from[0], from[1]);
        Opening {
            wall,
            along: [from, from + wide],
            up: [low, head],
        }
    };
    let openings = [
        open(0, [16, 24], 19, 0),
        open(0, [54, 64], 12, sill),
        open(1, [30, 44], 12, sill),
        open(3, [22, 28], 12, sill),
    ];

    // Whether a cell above the walls is below the roof, and free of timber.
    let below_roof = |[x, y, z]: [i16; 3]| {
        let at = [x, y, z].map(|v| (f32::from(v) + 0.5) * CELL);
        let [_, u, w] = roof.find(at).map(|v| v / CELL);
        let ridge = f32::from(SLOPE);
        let plate = z < top + 2 && !(4..DEEP - 4).contains(&y);
        let beam = (hearth::STACK[0][1]..LONG - 2).contains(&x) && u > ridge - 2.4 && w > -2.4;
        w < -0.4 && u < ridge - 0.4 && !plate && !beam
    };
    // The cell of a voxel.
    let place =
        |seat: &Seat, i: usize| -> [i16; 3] { seat.middle(i).map(|v| (v / CELL).floor() as i16) };
    let mut z = 0;
    // Ends of the stones below, for each wall.
    let mut below: [Vec<i16>; 4] = Default::default();
    for level in 0.. {
        let next = LEVELS.into_iter().find(|&l| l > z);
        let tall = course(next.map_or(STONE[1], |l| l - z), &mut roll);
        let mut any = false;
        for (wall, below) in below.iter_mut().enumerate() {
            let side = wall % 2 == 1;
            let long = if wall < 2 { LONG } else { DEEP };
            // The walls take turns at the corners.
            let own = (level % 2 == 0) == (wall < 2);
            let (mut from, mut to) = if own {
                (0, long)
            } else {
                (THICK, long - THICK)
            };
            if z >= top {
                let inside = |y: &i16| below_roof([0, *y, z]);
                if wall < 2 || !(0..DEEP).any(|y| inside(&y)) {
                    continue;
                }
                from = (0..DEEP).find(inside).unwrap_or(0);
                to = (0..DEEP).rfind(inside).unwrap_or(0) + 1;
            }
            // What is left between the openings and their lintels.
            let mut gaps: Vec<[i16; 2]> = openings
                .iter()
                .filter(|o| o.wall == wall)
                .filter_map(|o| match z {
                    z if (o.up[0]..o.up[1]).contains(&z) => Some(o.along),
                    z if (head..lintel).contains(&z) => Some([o.along[0] - 4, o.along[1] + 4]),
                    z if z == under && o.up[0] == sill => Some([o.along[0] - 4, o.along[1] + 4]),
                    _ => None,
                })
                .collect();
            gaps.sort_unstable();
            gaps.push([to, to]);
            let mut ends = Vec::new();
            for [gap, after] in gaps {
                while from < gap {
                    let mut size = 0;
                    for _ in 0..8 {
                        size = fit(roll(STONE[0], STONE[1]), gap - from);
                        let end = from + size;
                        // No joint right above another one.
                        if end == gap || below.iter().all(|&e| (e - end).abs() > 1) {
                            break;
                        }
                    }
                    let corner = own && (from == 0 || from + size == long);
                    let material = if corner || roll(0, 11) == 0 {
                        Material::Granite
                    } else {
                        Material::Sandstone
                    };
                    let mut seat = if wall < 2 {
                        let y = if side { DEEP - THICK } else { 0 };
                        Seat::rough([from, y, z], [size, THICK, tall], material)
                    } else {
                        let x = if side { LONG - THICK } else { 0 };
                        Seat::rough([x, from, z], [THICK, size, tall], material)
                    };
                    if z >= top {
                        let mut cells = Cells::default();
                        for i in (0..seat.volume()).filter(|&i| below_roof(place(&seat, i))) {
                            cells.put(i);
                        }
                        seat.cells = cells;
                    }
                    if seat.cells.count() >= super::strike::gravel(&seat) {
                        plan.seats.push(seat);
                        any = true;
                    }
                    from += size;
                    ends.push(from);
                }
                from = after;
            }
            *below = ends;
        }
        z += tall;
        if z > top && !any {
            break;
        }
    }

    // A sill is one long stone that sticks out in front.
    for o in openings.iter().filter(|o| o.up[0] == sill) {
        let (from, long) = (o.along[0] - 4, o.along[1] - o.along[0] + 8);
        let (at, size) = match o.wall {
            0 => ([from, -1], [long, THICK + 1]),
            1 => ([from, DEEP - THICK], [long, THICK + 1]),
            2 => ([-1, from], [THICK + 1, long]),
            _ => ([LONG - THICK, from], [THICK + 1, long]),
        };
        plan.seats.push(Seat::rough(
            [at[0], at[1], under],
            [size[0], size[1], sill - under],
            Material::Granite,
        ));
    }

    // Flagstones, with a step in the door.
    let door = &openings[0].along;
    let mut flag = |at: [i16; 2], size: [i16; 2]| {
        let size = [size[0], size[1], FLOOR];
        plan.seats
            .push(Seat::rough([at[0], at[1], 0], size, Material::Granite));
    };
    flag([door[0], 0], [door[1] - door[0], THICK]);
    let mut y = THICK;
    while y < DEEP - THICK {
        let deep = fit_flag(roll(9, 11), DEEP - THICK - y);
        let mut x = THICK;
        while x < LONG - THICK {
            let long = fit_flag(roll(8, 11), LONG - THICK - x);
            flag([x, y], [long, deep]);
            x += long;
        }
        y += deep;
    }

    let mut oak = |frame: u16, at: [i16; 3], size: [i16; 3]| {
        plan.seats
            .push(Seat::rough(at, size, Material::Oak).on(frame));
    };
    for o in &openings {
        let (from, long) = (o.along[0] - 4, o.along[1] - o.along[0] + 8);
        for [in_wall, deep] in [[0, 3], [3, 2]] {
            let across = in_wall + [0, DEEP - THICK, 0, LONG - THICK][o.wall];
            let tall = lintel - head;
            if o.wall < 2 {
                oak(0, [from, across, head], [long, deep, tall]);
            } else {
                oak(0, [across, from, head], [deep, long, tall]);
            }
        }
    }
    // Plates on the long walls carry the rafters, and ties hold the plates
    // together.
    for y in [1, DEEP - 4] {
        for [from, to] in [[0, 31], [31, 61], [61, LONG]] {
            oak(0, [from, y, top], [to - from, 3, 2]);
        }
    }
    for x in [17, 37, 53, 73] {
        oak(0, [x, 1, top + 2], [2, DEEP - 2, 2]);
    }
    // The front rafters end at the back ones, on top of a beam.
    const RAFTERS: [i16; 10] = [0, 3, 15, 27, 39, 51, 63, 75, 87, 90];
    for x in RAFTERS {
        oak(1, [x, -7, 0], [2, SLOPE + 7, 2]);
        oak(1, [x, SLOPE, -SLOPE - 6], [2, 2, SLOPE + 8]);
    }
    // The beam begins at the chimney.
    for [from, to] in [[hearth::STACK[0][1], LONG / 2], [LONG / 2, LONG - 2]] {
        oak(1, [from, SLOPE - 2, -2], [to - from, 2, 2]);
    }
    // Boards from the eaves up, on lattices with x up the slope and z out of it.
    // Those of the back cover the ends at the ridge.
    let front = plan.part(1, [0, 0, 140], about(2, FRAC_PI_2));
    let back = plan.part(1, [0, (SLOPE + 2) * 70, 0], [-0.5, -0.5, -0.5, 0.5]);
    let mut joints = [0; 2];
    for row in 0..26 {
        // The chimney goes through the last two of each slope.
        let [left, right] = hearth::STACK[0];
        let cut = row % 13 > 10;
        // No two rows in a row end on the same rafter, and none is a stub.
        joints = loop {
            let any = [[28, 64], [16, 52], [40, 76], [28, 52], [40, 64]][roll(0, 4) as usize];
            if !any
                .iter()
                .any(|x| joints.contains(x) || cut && x - right < 12)
            {
                break any;
            }
        };
        let (first, from) = if cut {
            (Some([-EAVES[0], left]), right)
        } else {
            (None, -EAVES[0])
        };
        let ends = joints.into_iter().chain([LONG + EAVES[0]]);
        let rest = ends.scan(from, |from, to| Some([std::mem::replace(from, to), to]));
        for [from, to] in first.into_iter().chain(rest) {
            let (side, foot, along) = if row < 13 {
                (front, -8 * 70, -to)
            } else {
                (back, -(SLOPE + 7) * 70 - 55, from)
            };
            // Their ends do not touch: only the rafter below holds both.
            let at = [foot + row % 13 * 280, along * 70 + 2, 0];
            let board = Seat::new(at, [280, (to - from) * 70 - 4, 70], Material::Oak);
            // The next one begins on its thin edge.
            let lapped = board.form(Form::Slope([1., 0.5]));
            plan.seats.push(lapped.on(side));
        }
    }
    hearth::chimney(&mut plan, &mut roll);
    hearth::fire(&mut plan);
    goods::goods(&mut plan);
    plan
}

/// Like [`fit`], for flagstones.
fn fit_flag(size: i16, left: i16) -> i16 {
    match left {
        ..=11 => left,
        12..=16 => left / 2,
        _ => size.min(left - 6),
    }
}
