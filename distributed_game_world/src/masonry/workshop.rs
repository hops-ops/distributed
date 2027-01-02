//! A small workshop from the years between the wars: a frame of concrete that
//! was poured where it stands, blocks between its columns, steel windows, and
//! sheets on a light roof of angles.
//!
//! All of it follows the frame. From one column to the next there is room for
//! six blocks and a half, and every level is a number of courses.
use super::{
    material::{AGED, GRIME},
    roll,
    shop::works::{Face, Space, Span, Works},
    Cells, Form, Frame, Hall, Material, Plan, Seat,
};

pub(super) mod steel;
#[cfg(test)]
mod tests;
mod things;
use std::f32::consts::TAU;
use Material::{Concrete, Glass, Pine, Reinforced, Steel};

/// How thick columns are, and from one to the next (mm).
const COLUMN: i16 = 300;
const BAY: i16 = 2900;
const LONG: i16 = 3 * BAY + COLUMN;
const DEEP: i16 = 4 * BAY + COLUMN;
/// How far the slab before the door reaches out.
const APRON: i16 = 1100;
/// Length and depth, with that (m).
pub const SIZE: [f32; 2] = [LONG as f32 * 1e-3, (DEEP + APRON) as f32 * 1e-3];
pub const EAVES: f32 = 0.35;
/// The ground lies a little below the floor.
pub const DEPTH: f32 = (FLOOR - 50) as f32 * 1e-3;

/// A block of cinders and cement with its joints, and where a wall of them
/// stands, in from the front of the columns.
const BLOCK: i16 = 400;
const COURSE: i16 = 200;
const WALL: Span = [55, 245];

/// The floor, the beams on the ground between the columns, what lies on the
/// columns, and the top of that.
const FLOOR: i16 = 600;
const KERB: i16 = 800;
const HEAD: i16 = KERB + 19 * COURSE;
const EAVE: i16 = HEAD + 2 * COURSE;
/// Sill of the windows.
const SILL: i16 = KERB + 6 * COURSE;
/// What spans the door.
const LINTEL: i16 = KERB + 14 * COURSE;
/// The loft over the last bay, and how thick it is.
const LOFT: i16 = KERB + 11 * COURSE;
const SLAB: i16 = 140;

const FRONT: Face = Face {
    at: [0, 0],
    turn: 0,
    long: LONG,
};
const RIGHT: Face = Face {
    at: [LONG, 0],
    turn: 1,
    long: DEEP,
};
const BACK: Face = Face {
    at: [LONG, DEEP],
    turn: 2,
    long: LONG,
};
const LEFT: Face = Face {
    at: [0, DEEP],
    turn: 3,
    long: DEEP,
};
const WALLS: [Face; 4] = [FRONT, RIGHT, BACK, LEFT];

/// Of concrete: broken stone below a floor, and a block. None is what was poured
/// between boards.
const HARDCORE: u8 = 1;
const CINDER: u8 = 2;
/// Of concrete with bars in it: a floor, which was smoothed with a trowel.
const TROWELLED: u8 = 1;
/// Of steel: painted long ago, dipped in zinc, red lead, or bright from use. None
/// is rust.
const GREEN: u8 = 1;
const ZINC: u8 = 2;
const LEAD: u8 = 3;
const BRIGHT: u8 = 4;

pub fn workshop(key: u32, on: Frame) -> Plan {
    // It begins at the corner of the walls, behind the apron.
    let walls = Frame::level([0., f32::from(APRON) * 1e-3, 0.]);
    let mut works = Works::new(walls.on(&on));
    frame(&mut works);
    floors(&mut works);
    loft(&mut works);
    for (on, bay) in [
        (LEFT, 3),
        (LEFT, 1),
        (RIGHT, 0),
        (RIGHT, 1),
        (RIGHT, 2),
        (FRONT, 2),
    ] {
        let from = bay * BAY + COLUMN;
        let up = [SILL, HEAD];
        window(
            &mut works,
            on,
            [from, from + BAY - COLUMN],
            up,
            [6, 6],
            key ^ from as u32,
        );
    }
    for on in [FRONT, BACK] {
        let middle = LONG / 2;
        let up = [EAVE + 3 * COURSE, EAVE + 7 * COURSE];
        let lintel = [middle - 900, middle + 900];
        works.put(on.space(lintel, WALL, [up[1], up[1] + COURSE]), Reinforced);
        window(
            &mut works,
            on,
            [middle - 700, middle + 700],
            up,
            [3, 2],
            key ^ 0x51,
        );
    }
    works.keep(FRONT.space([BAY + COLUMN, 2 * BAY], WALL, [FLOOR, LINTEL]));
    blocks(&mut works);
    steel::roof(&mut works, key);
    steel::door(&mut works);
    steel::stairs(&mut works);
    steel::hoist(&mut works);
    steel::fallen(&mut works);
    things::things(&mut works, key);
    spall(&mut works.plan, key);
    let mut plan = works.plan;
    plan.halls.push(Hall {
        frame: 0,
        from: [COLUMN, COLUMN, FLOOR],
        to: [LONG - COLUMN, DEEP - COLUMN, steel::under(COLUMN)],
        pitch: steel::PITCH,
        between: None,
        ahead: None,
    });
    plan
}

/// Where the columns stand along one side, the first one at its left end.
fn columns(on: Face) -> impl Iterator<Item = i16> {
    (0..=(on.long - COLUMN) / BAY).map(|i| i * BAY)
}

/// Pads, columns, the beams between them on the ground and those on top.
fn frame(works: &mut Works) {
    for on in WALLS {
        // The last one is the first one of the next side.
        for at in columns(on).filter(|&a| a + COLUMN < on.long) {
            let pad = [(at - 75).max(0), (at + COLUMN + 75).min(on.long)];
            works.put(on.space(pad, [0, 450], [0, 250]), Reinforced);
            works.put(
                on.space([at, at + COLUMN], [0, COLUMN], [250, HEAD]),
                Reinforced,
            );
            let between = [at + COLUMN, at + BAY];
            let door = on.turn == 0 && at == BAY;
            let up = [250, if door { FLOOR } else { KERB }];
            works.put(on.space(between, [0, COLUMN], up), Reinforced);
            if door {
                let up = [LINTEL, LINTEL + 2 * COURSE];
                works.put(on.space(between, [0, COLUMN], up), Reinforced);
            }
        }
        // Those of the long sides go through at the corners.
        let mut ends: Vec<_> = columns(on).map(|a| a + COLUMN / 2).collect();
        let last = ends.len() - 1;
        let corner = if on.turn % 2 == 1 { 0 } else { COLUMN };
        (ends[0], ends[last]) = (corner, on.long - corner);
        for x in ends.windows(2) {
            works.put(
                on.space([x[0], x[1]], [0, COLUMN], [HEAD, EAVE]),
                Reinforced,
            );
        }
    }
    // It keeps the rain off whoever opens the door.
    for x in [BAY, LONG / 2] {
        let up = [LINTEL + 200, LINTEL + 320];
        let along = [x, x + LONG / 2 - BAY];
        works.put(FRONT.space(along, [-1000, 0], up), Reinforced);
    }
}

/// Broken stone, and a slab that was poured on it field by field.
fn floors(works: &mut Works) {
    let within = [COLUMN, COLUMN, LONG - COLUMN, DEEP - COLUMN];
    for ([x0, y0, x1, y1], [n, m], top) in [
        (within, [6, 8], FLOOR),
        ([BAY, -APRON, LONG - BAY, 0], [2, 1], FLOOR - 20),
    ] {
        let cut = |[a, b]: Span, n: i16, i: i16| {
            a + (i32::from(b - a) * i32::from(i) / i32::from(n)) as i16
        };
        for i in 0..n {
            for j in 0..m {
                let x = [cut([x0, x1], n, i), cut([x0, x1], n, i + 1)];
                let y = [cut([y0, y1], m, j), cut([y0, y1], m, j + 1)];
                // The pads of the columns are in its way.
                let clear = |[a, b]: Span, [from, to]: Span| {
                    if from == COLUMN {
                        [a.max(from + 150), b.min(to - 150)]
                    } else {
                        [a, b]
                    }
                };
                let (u, v) = (clear(x, [x0, x1]), clear(y, [y0, y1]));
                let fill = [[u[0], v[0], 0], [u[1], v[1], top - 150]];
                works.put(fill, Concrete).paint = HARDCORE;
                let slab = [[x[0], y[0], top - 150], [x[1], y[1], top]];
                works.put(slab, Reinforced).paint = TROWELLED;
            }
        }
    }
}

/// A slab from a beam across the shop to one in the wall behind it.
fn loft(works: &mut Works) {
    let front = DEEP - COLUMN - BAY;
    let under = [LOFT - SLAB - 350, LOFT - SLAB];
    let posts = [BAY + 25, 2 * BAY + 25];
    for x in posts {
        let post = [[x, front, FLOOR], [x + 250, front + 250, under[0]]];
        works.put(post, Reinforced);
    }
    let ends = [COLUMN, posts[0] + 125, posts[1] + 125, LONG - COLUMN];
    for x in ends.windows(2) {
        let beam = [[x[0], front, under[0]], [x[1], front + 250, under[1]]];
        works.put(beam, Reinforced);
    }
    for at in columns(BACK).filter(|&a| a + COLUMN < LONG) {
        let up = [LOFT - 2 * COURSE, LOFT];
        let along = [at + COLUMN, at + BAY];
        works.put(BACK.space(along, [0, COLUMN], up), Reinforced);
    }
    let wide = (LONG - 2 * COLUMN) / 6;
    for i in 0..6 {
        let x = [0, 1].map(|k| COLUMN + (i + k) * wide);
        let slab = [[x[0], front, under[1]], [x[1], DEEP - COLUMN, LOFT]];
        works.put(slab, Reinforced);
    }
}

/// Bars that cross each other, and panes between them. Boys threw stones, and
/// somebody nailed boards over some of the holes.
fn window(works: &mut Works, on: Face, along: Span, up: Span, panes: Span, key: u32) {
    const RIM: i16 = 40;
    const BAR: i16 = 24;
    let sill = [up[0], up[0] + 60];
    // Cast in two, and not pressed between the columns.
    let middle = (along[0] + along[1]) / 2;
    for half in [[along[0] + 6, middle], [middle, along[1] - 6]] {
        works.put(on.space(half, [WALL[0] - 60, WALL[1]], sill), Concrete);
    }
    works.keep(on.space(along, WALL, up));
    let [a, b] = [along[0] + RIM, along[1] - RIM];
    // It carries nothing of what is above it.
    let top = up[1] - 6;
    let [c, d] = [sill[1] + RIM, top - RIM];
    let mut bar = |along: Span, deep: Span, up: Span| {
        works.lay(on.space(along, deep, up), Steel).paint = GREEN;
    };
    bar(along, [130, 170], [sill[1], c]);
    bar(along, [130, 170], [d, top]);
    bar([along[0], a], [130, 170], [c, d]);
    bar([b, along[1]], [130, 170], [c, d]);
    let at =
        |[a, b]: Span, n: i16, i: i16| a + (i32::from(b - a) * i32::from(i) / i32::from(n)) as i16;
    for i in 1..panes[0] {
        let x = at([a, b], panes[0], i);
        bar([x - BAR / 2, x + BAR / 2], [130, 150], [c, d]);
    }
    for j in 1..panes[1] {
        let z = at([c, d], panes[1], j);
        bar([a, b], [150, 170], [z - BAR / 2, z + BAR / 2]);
    }
    for i in 0..panes[0] {
        for j in 0..panes[1] {
            let end = |i: i16| match at([a, b], panes[0], i) {
                x if x == a || x == b => [x; 2],
                x => [x - BAR / 2, x + BAR / 2],
            };
            let x = [end(i)[1], end(i + 1)[0]];
            let gap = |j: i16| if j == 0 || j == panes[1] { 0 } else { 3 };
            let z = [
                at([c, d], panes[1], j) + gap(j),
                at([c, d], panes[1], j + 1) - gap(j + 1),
            ];
            let luck = roll(key, (i * 16 + j) as u32);
            if luck < 0.08 {
                continue;
            }
            if luck > 0.97 {
                works.lay(on.space(x, [138, 150], z), Pine).paint = AGED;
                continue;
            }
            let seat = works.lay(on.space(x, [146, 150], z), Glass);
            seat.paint = GRIME;
            if luck < 0.20 {
                shard(seat, key ^ (i * 16 + j) as u32);
            }
        }
    }
}

/// Blocks wherever nothing else is: between the columns, and up to the roof at
/// both ends.
fn blocks(works: &mut Works) {
    for on in WALLS {
        for at in columns(on).filter(|&a| a + COLUMN < on.long) {
            for course in 0..(HEAD - KERB) / COURSE {
                let up = [0, 1].map(|i| KERB + (course + i) * COURSE);
                let reach = [at + COLUMN, at + BAY];
                for gap in works.gaps(on, reach, WALL, up) {
                    row(works, on, gap, at + COLUMN + course % 2 * COURSE, up);
                }
            }
        }
    }
    for on in [FRONT, BACK] {
        for course in 0..12 {
            let up = [0, 1].map(|i| EAVE + (course + i) * COURSE);
            let ends = [course * BLOCK, LONG - course * BLOCK];
            // Right under the ridge a hole lets the smoke out.
            if course < 11 {
                for gap in works.gaps(on, ends, WALL, up) {
                    row(works, on, gap, course % 2 * COURSE, up);
                }
            }
            if course > 0 {
                // Cut as steep as the roof.
                for (from, slope) in [(ends[0] - BLOCK, [0.05, 1.]), (ends[1], [1., 0.05])] {
                    let slope = if on.turn == 0 {
                        slope
                    } else {
                        [slope[1], slope[0]]
                    };
                    let space = on.space([from, from + BLOCK], WALL, up);
                    let seat = works.lay(space, Concrete);
                    (seat.form, seat.paint) = (Form::Slope(slope), CINDER);
                }
            }
        }
    }
}

/// Some of a course, with a joint so far along the wall.
fn row(works: &mut Works, on: Face, [a, b]: Span, joint: i16, up: Span) {
    let mut cuts = vec![a];
    cuts.extend((a + 1..b).filter(|v| (v - joint).rem_euclid(BLOCK) == 0));
    cuts.push(b);
    for x in cuts.windows(2) {
        works.lay(on.space([x[0], x[1]], WALL, up), Concrete).paint = CINDER;
    }
}

/// What a stone leaves of a pane: a hole, and long teeth that point to where it
/// went through.
fn shard(seat: &mut Seat, key: u32) {
    // They are slimmer than its cells.
    seat.grid = seat.grid.map(|n| if n > 1 { (2 * n).min(16) } else { 1 });
    seat.cells = Cells::full(seat.volume());
    let grid = seat.grid.map(f32::from);
    let wide: Vec<_> = (0..3).filter(|&k| seat.grid[k] > 1).collect();
    let teeth = 5. + (4. * roll(key, 7)).floor();
    for i in 0..seat.volume() {
        let v = seat.voxel(i);
        let off = [0, 1].map(|n| {
            let k = wide[n];
            (f32::from(v[k]) + 0.5) / grid[k] - 0.3 - 0.4 * roll(key, n as u32)
        });
        let around = (off[1].atan2(off[0]) / TAU + 1. + roll(key, 2)) * teeth;
        let tooth = 8 + around as u32 % teeth as u32;
        let tip = 0.04 + 0.20 * roll(key, tooth);
        let gap = 0.34 + 0.22 * roll(key ^ 0x31, tooth);
        if off[0].hypot(off[1]) < tip + (gap - tip) * (2. * around.fract() - 1.).abs() {
            seat.cells.take(i);
        }
    }
}

/// Where water got to the bars they rusted, and burst the edges off the concrete:
/// at the feet of columns, and below beams.
fn spall(plan: &mut Plan, key: u32) {
    let cast = |s: &Seat| s.material == Reinforced && !s.is_board() && s.at[2] > 0;
    let edges = plan.seats.iter_mut().filter(|s| cast(s)).enumerate();
    for (n, seat) in edges {
        let key = key ^ (n as u32).wrapping_mul(0x9e37);
        if roll(key, 0) > 0.55 {
            continue;
        }
        let long = seat.long();
        let sides = [(long + 1) % 3, (long + 2) % 3];
        let slices = f32::from(seat.grid[long]);
        // A beam loses its lower edges.
        let corner = sides.map(|k| {
            let last = k != 2 && roll(key, 1 + k as u32) > 0.5;
            if last {
                seat.grid[k] - 1
            } else {
                0
            }
        });
        let many = 2. + 4. * roll(key, 5);
        let from = if long == 2 {
            3. + 5. * roll(key, 6)
        } else {
            roll(key, 6) * (slices - many)
        };
        for i in 0..seat.volume() {
            let v = seat.voxel(i);
            let on = f32::from(v[long]) + 0.5;
            if sides.iter().zip(corner).all(|(&k, c)| v[k] == c)
                && (from..from + many).contains(&on)
            {
                seat.cells.take(i);
            }
        }
    }
}
