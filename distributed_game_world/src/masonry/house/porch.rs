//! What is in front of the door: steps, a landing, and for some a small roof over
//! it that a carpenter lays over that of the house.
use super::*;

/// How far the outer faces of its beams are beside the door, and how far its roof
/// comes out.
const ASIDE: i16 = 660;
const HALF: i16 = ASIDE + House::DOOR / 2;
const OUT: i16 = 1290;
/// How far its ridge goes in over the other roof.
const IN: i16 = 800;
/// The landing, beside the door and away from the front.
pub const LANDING: i16 = 720;
const DEPTH: i16 = 1100;
const STEP: i16 = 240;
/// How far all of it comes out from the front.
pub const REACH: i16 = DEPTH + 3 * STEP;
/// Top of its beams, just below the soffit.
const BEAMS: i16 = row(22) - 18;
/// The underside of its rafters over the outer faces of its beams.
const FOOT: i16 = BEAMS - NOTCH * 5 / 4;
const TAIL: i16 = 135;
/// How far its roof goes beside the door.
pub const BESIDE: i16 = ASIDE + 230;
/// Boards on its rafters.
const BOARD: [i16; 2] = [140, 19];
/// How high the shingles of the house are over the undersides of its rafters.
const OVER: i16 = (SIX + THIN + 16) * 5 / 4;

/// A landing and three steps, of which the ground may hide some. They do not sink with a house
/// that is heavy.
pub fn steps(house: &House, front: &Wall, door: &Opening) -> Vec<Seat> {
    let beside = |far: i16| [door.along[0] - far, door.along[1] + far];
    let mut d = house.face(front) - house.clear(front);
    let mut out = Vec::new();
    let mut step = |deep: i16, along: [i16; 2], tall: i16| {
        d -= deep;
        out.extend(
            carpentry::parts(along, 2)
                .map(|[a, long]| front.seat([a, d, 0], [long, deep, tall], Concrete)),
        );
    };
    step(DEPTH, beside(LANDING), DECK);
    for i in 1..4 {
        step(STEP, beside(220), DECK - 170 * i);
    }
    out
}

/// Posts, a rail to each side, and if there is a roof its beams and its ridge.
pub fn frame(house: &House, front: &Wall, door: &Opening) -> Vec<Seat> {
    let roof = house.porch;
    let sides = [door.along[0] - ASIDE, door.along[1] + ASIDE];
    let mut out = Vec::new();
    let mut add = |at: [i16; 3], size| out.push(front.seat(at, size, Pine).paint(WHITE));
    let (wall, foot) = (house.face(front), DECK);
    let under = BEAMS - SIX;
    let post = wall - DEPTH + 20;
    for a in [sides[0], sides[1] - FOUR] {
        let [middle, d] = [a + FOUR / 2, post + SIX / 2];
        let mut block = |wide: i16, [z, top]: [i16; 2]| {
            add([middle - wide / 2, d - wide / 2, z], [wide, wide, top - z]);
        };
        // It ends under a beam, or a little over the rails.
        let top = if roof { under } else { foot + 980 };
        block(180, [foot, foot + 150]);
        block(120, [foot + 150, top - 40]);
        block(170, [top - 40, top]);
        if roof {
            add([a, post, under], [FOUR, wall - post, SIX]);
        }
        // Its rail ends at the wall.
        let rail = [d + 60, wall];
        let rails = [foot + 150, foot + 860];
        for z in rails {
            add([a, rail[0], z], [FOUR, rail[1] - rail[0], TWO]);
        }
        for [d, long] in carpentry::parts(rail, 6) {
            let at = [middle - TWO / 2, d + (long - TWO) / 2, rails[0] + TWO];
            add(at, [TWO, TWO, rails[1] - rails[0] - TWO]);
        }
    }
    if !roof {
        return out;
    }
    let (a, long) = (sides[0] + FOUR, 2 * (HALF - FOUR));
    add([a, post + 25, under], [long, FOUR, SIX]);
    let middle = sides[0] + HALF;
    let top = FOOT + HALF * 3 / 4 + FOUR * 5 / 4 - TWO * 3 / 8;
    add(
        [middle - FOUR / 2, post + 25, BEAMS],
        [FOUR, TWO, top - SIX - BEAMS],
    );
    let end = inside(house, front, top - SIX);
    add([middle - TWO / 2, -OUT, top - SIX], [TWO, OUT + end, SIX]);
    out
}

/// How far in from the front of the studs the roof of the house is as high as
/// this. What is lower ends at its eaves, and below a second storey all at the wall.
fn inside(house: &House, front: &Wall, z: i16) -> i16 {
    if house.lift() > 0 {
        return house.face(front);
    }
    let over = f32::from(z - OVER) - FEET;
    ((over / RISE) as i16).max(-super::TAIL - SIX * 3 / 5 - 22)
}

/// One half of its roof: two lattices with what is on each.
pub fn roof(house: &House, front: &Wall, door: &Opening, left: bool) -> [(Frame, Vec<Seat>); 2] {
    let [x, y] = front.corner;
    let sides = [door.along[0] - ASIDE, door.along[1] + ASIDE];
    let reach = if house.lift() > 0 {
        inside(house, front, 0)
    } else {
        IN
    };
    let long = OUT + reach;
    let side = if left {
        Wall::new([x + sides[0], y + reach], 3, long, FOUR)
    } else {
        Wall::new([x + sides[1], y - OUT], 1, long, FOUR)
    };
    // From the front on, the one half goes the other way than the other.
    let along = |[from, to]: [i16; 2]| {
        if left {
            [long - to, long - from]
        } else {
            [from, to]
        }
    };
    let slope = Frame {
        at: [0., 0., 1e-3 * f32::from(FOOT)],
        turn: about(0, PITCH),
    }
    .on(&side.frame());
    // What lies so high over the rafters goes this far up.
    let end = |w: i16| HALF * 5 / 4 + w * 3 / 4;
    // Each row ends where it meets the other roof.
    let beyond = |from: i16, tall: i16, w: i16| -> Vec<Sheet> {
        (0..)
            .map(|i| from + i * tall)
            .take_while(|&u| u < end(w))
            .map(|u| {
                let z = FOOT + (u + tall / 2) * 3 / 5 + w * 4 / 5;
                let [a, b] = along([OUT + inside(house, front, z), long + 50]);
                [[a, u], [b, u + tall]]
            })
            .collect()
    };
    let mut timbers = Vec::new();
    let mut rafter = |o: i16, [from, to]: [i16; 2], w: i16, wide: i16, paint| {
        let [a, _] = along([o, o + TWO]);
        timbers.push(Seat::new([a, from, w], [TWO, to - from, wide], Pine).paint(paint));
    };
    rafter(0, [-TAIL, end(0)], FOUR - SIX, SIX, WHITE);
    for o in [410, 820] {
        rafter(o, [-TAIL, end(0)], 0, FOUR, 0);
    }
    if house.lift() > 0 {
        rafter(long - TWO, [-TAIL, end(0)], 0, FOUR, 0);
    } else {
        // Two more stand on the other roof.
        for d in [0, 400] {
            let foot = FEET + RISE * f32::from(d + TWO) + f32::from(OVER - FOOT);
            rafter(OUT + d, [(foot / 0.6) as i16, end(0)], 0, FOUR, 0);
        }
    }
    let [a, b] = along([0, OUT + inside(house, front, 0)]);
    timbers.push(Seat::new([a, -TAIL - 19, 0], [b - a, 19, FOUR], Pine).paint(WHITE));
    let [wide, thick] = BOARD;
    let top = FOUR + thick;
    let area = [[0, -TAIL - 19], [long, end(top)]];
    let holes = beyond(area[0][1], wide, top);
    timbers.extend(
        cladding::sheets(area, [STOCK, wide], 0, &holes)
            .into_iter()
            .map(|[lo, hi]| {
                let size = [hi[0] - lo[0], hi[1] - lo[1], thick];
                Seat::new([lo[0], lo[1], FOUR], size, Pine).paint(WHITE)
            }),
    );
    let drip = -TAIL - 34;
    let holes = beyond(drip, SHINGLES.shows, top + SHINGLES.thick);
    let shingles = cladding::shingles(along([-15, long]), [drip, end(top + 8)], &holes);
    [
        (slope, timbers),
        (SHINGLES.frame(&slope, drip, top), shingles),
    ]
}
