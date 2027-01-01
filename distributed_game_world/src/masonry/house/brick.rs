//! Bricks outside: one layer on a ledge of the foundation, tied to the sheathing. That is
//! twice as thick behind them, because they only carry themselves, and siding helps the wall.
use super::*;
use Material::{Brick, Steel};

/// King size, with the mortar around it (mm). Three courses are as high as two rows of
/// siding, and 36 as a storey.
const LONG: i16 = 254;
pub const DEEP: i16 = 64;
const TALL: i16 = 76;
/// A mason lays nothing shorter than this.
const LEAST: i16 = 76;
/// Their outer face, from that of the studs, and how far what lies over some comes out.
pub const FACE: i16 = BACK - DEEP;
pub const BACK: i16 = -2 * THIN;
const NOSE: i16 = 10;

/// Top of the concrete that they stand on, a little over the grass.
const LEDGE: i16 = FRIEZE - 35 * TALL;
/// Where they end below the eaves.
const FRIEZE: i16 = row(21);
/// Where they begin again over a window that is not right below those: on a flat of steel
/// first some that stand upright, as high as three courses.
pub const OVER: i16 = FRIEZE + 2 * TALL;
const ARCH: i16 = 3 * TALL;
const FLAT: i16 = 8;
/// On a gable they end with those. A belt of wood covers them, and siding begins with this
/// row.
const GABLE: i16 = OVER + ARCH;
pub const ROW: i16 = 25;
/// Some lie on edge, so high below a window and from here on below a door.
const EDGE: i16 = SIDING.shows;
const STEP: i16 = LEDGE + 6 * TALL;

/// What they leave free around an opening.
struct Gap {
    along: [i16; 2],
    up: [i16; 2],
    /// Where the flat of steel over it lies.
    flat: Option<i16>,
}

impl Gap {
    fn new(o: &Opening, eaves: i16) -> Self {
        let [[from, _], [to, _]] = o.grown(joinery::BESIDE, 0);
        let low = match o.lights {
            Some(_) => o.up[0] - board(o) - EDGE,
            None => STEP,
        };
        let over = o.up[1] - HEAD + OVER;
        let flat = (over < eaves).then_some(over);
        Self {
            along: [from, to],
            up: [low, flat.map_or(eaves, |z| z + ARCH)],
            flat,
        }
    }
}

/// How high a board is between the sill of a window and the bricks on edge below it, so that
/// these begin with a course.
fn board(o: &Opening) -> i16 {
    (o.up[0] - EDGE - LEDGE).rem_euclid(TALL)
}

/// Where the bricks of a course meet. Both of its ends begin with the same one, and what is
/// cut is somewhere near the middle.
fn joints([from, to]: [i16; 2], first: i16, course: i16) -> Vec<i16> {
    let middle = (from + to) / 2 + LONG * (course * 2 % 5 - 2);
    let half = |long: i16| {
        (0..)
            .map(move |n| first + n * LONG)
            .take_while(move |&a| a < long)
    };
    let mut all: Vec<_> = half(middle - from).map(|a| from + a).collect();
    let right: Vec<_> = half(to - middle).map(|a| to - a).collect();
    if let (Some(&a), Some(&b)) = (all.last(), right.last()) {
        if b - a < LEAST {
            all.pop();
        } else if b - a > LONG {
            all.push((a + b) / 2);
        }
    }
    all.extend(right.into_iter().rev());
    all
}

/// The bricks of a part of a course, cut so that none is only a sliver.
fn bricks([from, to]: [i16; 2], joints: &[i16]) -> Vec<[i16; 2]> {
    let mut cuts: Vec<_> = joints
        .iter()
        .copied()
        .filter(|&a| from < a && a < to)
        .collect();
    let fit = |cuts: &mut Vec<i16>, i: usize, end: i16, next: Option<i16>| {
        let other = next.unwrap_or(from + to - end);
        if (cuts[i] - end).abs() >= LEAST {
            return;
        }
        if (other - end).abs() > LONG {
            cuts[i] = (other + end) / 2;
        } else {
            cuts.remove(i);
        }
    };
    if !cuts.is_empty() {
        let next = cuts.get(1).copied();
        fit(&mut cuts, 0, from, next);
    }
    if let Some(i) = cuts.len().checked_sub(1) {
        let next = i.checked_sub(1).map(|i| cuts[i]);
        fit(&mut cuts, i, to, next);
    }
    let all: Vec<_> = [from].into_iter().chain(cuts).chain([to]).collect();
    all.windows(2).map(|w| [w[0], w[1]]).collect()
}

/// How far beyond its studs a course of a wall reaches, and how long its first brick is. At
/// a corner of two such walls they take turns in going through, and where a room in front
/// meets the house they do so too: that one ends as far before the studs there.
fn course(house: &House, wall: &Wall, n: i16) -> (i16, i16) {
    let odd = n % 2 == 1;
    if house.lift() > 0 {
        // The trim of the corner is behind them.
        (TRIM + THIN + NOSE, if odd { LONG / 2 } else { LONG })
    } else if odd == wall.is_side() {
        (-FACE, LONG)
    } else {
        (-BACK, LONG)
    }
}

/// All of it on one side of the house, around what is open in any of its storeys: those from
/// the ground up, each with its own wall.
pub fn skin(house: &House, storeys: &[(&Wall, &[Opening])], paint: u8) -> Vec<Seat> {
    let wall = storeys[0].0;
    let gable = wall.is_side();
    let eaves = FRIEZE + house.lift();
    let (top, highest) = if gable {
        (GABLE, i16::MAX)
    } else {
        (eaves, eaves)
    };
    let raised = |(wall, all): &(&Wall, &[Opening])| {
        let up = wall.up;
        let all = all.iter().filter(move |o| !gable || o.up[0] < TOP);
        // The way to a room in front is within.
        let ahead = house.ahead_of(wall, 0);
        let all =
            all.filter(move |o| ahead.is_none_or(|[a, b]| !(a[0]..b[0]).contains(&o.along[0])));
        all.map(move |o| Opening {
            up: o.up.map(|z| z + up),
            ..*o
        })
        .collect::<Vec<_>>()
    };
    let openings: Vec<_> = storeys.iter().flat_map(raised).collect();
    let gaps: Vec<_> = openings.iter().map(|o| Gap::new(o, highest)).collect();
    let lay = |[a, b]: [i16; 2], out: i16, [z, top]: [i16; 2], material| {
        wall.seat([a, FACE - out, z], [b - a, DEEP + out, top - z], material)
    };

    let mut all = behind(house, wall, &openings, &gaps);
    // What they stand on sinks with them, and not with the house.
    let reach = |beyond: i16| {
        let all = house.span(wall, -beyond, beyond);
        house.beside(wall, all, -FACE - BACK - beyond)
    };
    let below = reach(if gable { 0 } else { course(house, wall, 0).0 });
    let below = below
        .into_iter()
        .flat_map(|[from, to]| carpentry::parts([from, to], ((to - from) / 2100).max(1)));
    all.extend(
        below.map(|[a, long]| wall.seat([a, FACE, 0], [long, -FACE - CLEAR, LEDGE], Concrete)),
    );
    for n in 0..(top - LEDGE) / TALL {
        let [z, end] = [n, n + 1].map(|n| LEDGE + n * TALL);
        let (mut beyond, first) = course(house, wall, n);
        let joints = joints(house.span(wall, -beyond, beyond), first, n);
        if gable && end > FRIEZE {
            // They end below the roof, and beside what is under the eaves.
            beyond = -(((f32::from(end) - 12. - house.under(0)) / RISE) as i16).max(-THIN);
        }
        let here: Vec<_> = gaps
            .iter()
            .filter(|g| g.up[0] <= z && z < g.up[1])
            .collect();
        let mut free = reach(beyond);
        for [a, b] in here.iter().map(|g| g.along) {
            free = free
                .into_iter()
                .flat_map(|[from, to]| [[from, to.min(a)], [from.max(b), to]])
                .filter(|[from, to]| from < to)
                .collect();
        }
        // The ends of a flat of steel are under the ones next to it.
        let flats = here
            .iter()
            .filter(|g| g.flat == Some(z))
            .flat_map(|g| g.along);
        let flats: Vec<_> = flats.collect();
        for [a, b] in free.into_iter().flat_map(|part| bricks(part, &joints)) {
            let bears = flats.contains(&a) || flats.contains(&b);
            let low = z + if bears { FLAT } else { 0 };
            let high = end - if end == top { CLEAR } else { 0 };
            if bears {
                all.push(lay([a, b], -4, [z, z + FLAT], Steel));
            }
            all.push(lay([a, b], 0, [low, high], Brick).paint(paint));
        }
    }
    for (o, Gap { along, up, flat }) in openings.iter().zip(&gaps) {
        let side_by_side = |z: [i16; 2], out: i16| {
            let count = (along[1] - along[0] + TALL / 2) / TALL;
            carpentry::parts(*along, count)
                .map(move |[a, long]| lay([a, a + long], out, z, Brick).paint(paint))
        };
        if let Some(z) = *flat {
            all.push(lay(*along, -4, [z, z + FLAT], Steel));
            let end = up[1] - if up[1] == top { CLEAR } else { 0 };
            all.extend(side_by_side([z + FLAT, end], 0));
        }
        // On edge below it, and for a door up to what one steps on.
        let Some(_) = o.lights else {
            all.extend(side_by_side([up[0], DECK - CLEAR], 0));
            continue;
        };
        let edge = up[0] + EDGE;
        all.extend(side_by_side([up[0], edge], NOSE));
        if edge < o.up[0] {
            all.push(lay(*along, -NOSE, [edge, o.up[0]], Pine).paint(WHITE));
        }
    }
    if gable {
        all.extend(belt(house, wall));
    }
    all
}

/// The second layer of sheathing, from the ledge up. Its seams are in the middle between
/// openings, and level ones neither where the first layer has some nor between two storeys.
fn behind(house: &House, wall: &Wall, openings: &[Opening], gaps: &[Gap]) -> Vec<Seat> {
    let gable = wall.is_side();
    let (side, high) = if gable {
        (THIN, row(ROW) - CLEAR)
    } else {
        (-BACK, row(22) + house.lift() - CLEAR)
    };
    let holes = openings.iter().zip(gaps).map(|(o, g)| {
        let [from, to] = g.along;
        [[from, o.up[0]], [to, o.up[1] - HEAD + OVER]]
    });
    let holes: Vec<_> = holes.chain(house.ahead_of(wall, THIN)).collect();

    let [start, last] = house.span(wall, -side, -BACK);
    let mut seams = vec![start];
    let mut taken: Vec<_> = gaps.iter().map(|g| g.along).collect();
    taken.sort_unstable();
    let mut end = None;
    for [from, to] in taken {
        seams.extend(end.filter(|&end| end < from).map(|end| (end + from) / 2));
        end = end.max(Some(to));
    }
    seams.push(last);
    let mut rows = vec![LEDGE, DECK];
    rows.extend((LEDGE..high).step_by(SHEET[0] as usize).skip(1));
    rows.push(high);

    let on = wall.frame();
    let below = |p: V3| {
        let [a, _, z] = on.find(p).map(|v| v * 1e3);
        !gable || (z - house.under(a as i16)) * 0.8 < -12.
    };
    let parts = seams.windows(2).flat_map(|w| {
        let part = [w[0], w[1]];
        carpentry::parts(part, carpentry::stock(part))
    });
    let sheets = parts.flat_map(|[a, long]| {
        let up = rows.windows(2);
        up.map(move |z| [[a, z[0]], [a + long, z[1]]])
    });
    sheets
        .flat_map(|sheet| cladding::around(sheet, &holes))
        .filter_map(|s| cladding::trimmed(cladding::upright(wall, s, BACK, THIN, Plywood), below))
        .collect()
}

/// Wood that lies on the bricks below a gable. Near the eaves it is behind the board that
/// follows the roof.
fn belt(house: &House, wall: &Wall) -> Vec<Seat> {
    let up = [GABLE, row(ROW)];
    let under = |w: f32| ((f32::from(up[1]) - w - house.under(0)) / RISE) as i16;
    let [end, free] = [under(12.), under(-124.) + 2];
    let board = |[a, b]: [i16; 2], out: i16| {
        let size = [b - a, DEEP + out, up[1] - up[0]];
        wall.seat([a, FACE - out, up[0]], size, Pine).paint(WHITE)
    };
    let mut all = vec![
        board([end, free], 0),
        board([wall.long - free, wall.long - end], 0),
    ];
    let long = [free, wall.long - free];
    all.extend(
        carpentry::parts(long, carpentry::stock(long)).map(|[a, l]| board([a, a + l], NOSE)),
    );
    all
}
