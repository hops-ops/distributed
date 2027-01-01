//! A shop of brick, the way they stood in every high street: a wide front of
//! timber and glass, a storeroom with sash windows above it, and slates on top.
//!
//! All of it follows the brick, a large one from the years when each was taxed.
//! With its share of the mortar it is as long as two are wide, and every wall,
//! opening and level is a number of quarters and courses, so that a mason cuts
//! hardly any.
use super::{
    material::{LATHED, PAINTED, VESSEL},
    Form, Frame, Hall, Material, Plan, Seat,
};

mod joinery;
mod roof;
#[cfg(test)]
mod tests;
mod things;
pub(super) mod works;
use works::{Face, Space, Span, Works, TIES};
use Material::{Brick, Concrete, Glass, Glasswool, Iron, Limestone, Oak, Pine, Plasterboard, Tile};

/// A quarter of the length of a brick, half of it, and its height (mm).
const QUARTER: i16 = 62;
const HALF: i16 = 2 * QUARTER;
const COURSE: i16 = 82;
/// Thickness of the walls: one brick.
const THICK: i16 = 2 * HALF;

const LONG: i16 = 88 * QUARTER;
const DEEP: i16 = 80 * QUARTER;
/// How far the pavement reaches out before the front.
const PAVED: i16 = 900;
/// Length and depth, with that (m).
pub const SIZE: [f32; 2] = [LONG as f32 * 1e-3, (DEEP + PAVED) as f32 * 1e-3];
pub const EAVES: f32 = 0.2;
/// The ground lies a step below the walls.
pub const DEPTH: f32 = (BASE - 80) as f32 * 1e-3;

/// The walls stand on stone, down to here below the ground and up to so many
/// courses.
const BASE: i16 = 5 * COURSE;
const PLINTH: i16 = 8;
/// The two floors that one stands on.
const FLOOR: i16 = UPPER - STEPS * RISE;
const UPPER: i16 = JOISTS + 2 * COURSE + 25;
/// The beam over the front, the heads of the doors, and what carries the upper
/// floor.
const BEAM: i16 = 32 * COURSE;
const JOISTS: i16 = BEAM + LINTEL;
const GIRDER: i16 = JOISTS - 3 * COURSE;
/// A band of stone, then sills and heads of the upper windows.
const BAND: i16 = 38 * COURSE;
const SILL: i16 = 43 * COURSE;
const HEAD: i16 = 58 * COURSE;
/// Tops of the arches and of the walls.
const ARCH: i16 = 3 * COURSE;
const CORNICE: i16 = 61;
const TOP: i16 = 64 * COURSE;
/// Height of the timbers over openings.
const LINTEL: i16 = 2 * COURSE;
/// How far sheets of plaster lie before the walls within, how far the boards
/// below them stick out, and how far the plinth does outside.
const SHEETS: Span = [20, 32];
const PLASTER: i16 = 36;
const OUT: i16 = 30;

/// Width of the windows.
const OPENING: i16 = 16 * QUARTER;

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

/// The fireplace below and the chimney above it, against the wall on the left.
const BREAST: Space = [
    [THICK, 30 * QUARTER, 0],
    [THICK + 6 * QUARTER, 50 * QUARTER, JOISTS],
];
const STACK: Space = [
    [0, 34 * QUARTER, JOISTS + COURSE],
    [2 * THICK, 46 * QUARTER, 101 * COURSE],
];

/// The stairs go up along the wall on the right, through a well in the floor.
const WELL: Space = [
    [LONG - THICK - 18 * QUARTER, THICK + 6 * BOARD, JOISTS],
    [LONG - THICK, THICK + 19 * BOARD, UPPER],
];
/// Width of the floor boards.
const BOARD: i16 = 186;
/// A player is so wide that they touch two steps at once. Both of these
/// together are what they can climb.
const STEPS: i16 = 14;
const RISE: i16 = 180;
const GOING: i16 = 205;

/// Paint on wood.
const WHITE: u8 = 1;
const BLUE: u8 = 3;
const OILED: u8 = 4;

pub fn shop(key: u32, on: Frame) -> Plan {
    // It begins at the corner of the walls, behind the pavement.
    let walls = Frame::level([0., f32::from(PAVED) * 1e-3, 0.]);
    let mut works = Works::new(walls.on(&on));
    works.front();
    // Openings in the front begin at a multiple of six quarters, and are four
    // more long. So every other course ends there with a whole brick.
    for (at, blind) in [(12, 400), (36, 0), (60, 640)] {
        works.window(FRONT, at * QUARTER, true, blind);
    }
    for (at, blind) in [(12, 0), (60, 500)] {
        works.window(BACK, at * QUARTER, false, blind);
    }
    works.window(RIGHT, 32 * QUARTER, false, 0);
    works.back_door();
    works.frame();
    works.stairs();
    works.timbers();
    works.chimney();
    works.plaster();
    works.masonry();
    works.floors(key);
    works.pavement(key);
    works.roof();
    works.gutters();
    works.fittings();
    works.lamps();
    works.trade();
    works.room();
    let mut plan = works.plan;
    // From the plaster of one wall to that of the other.
    let inside = THICK + SHEETS[1];
    plan.halls.push(Hall {
        frame: 0,
        from: [inside, inside, FLOOR],
        to: [LONG - inside, DEEP - inside, roof::level(inside)],
        pitch: roof::PITCH,
        between: None,
        ahead: None,
    });
    plan
}

/// How wide a joist is. Pegs hold what is this thick, and nails only a board.
const JOIST: i16 = HALF;

/// Where the joists lie that go from the front to the back.
fn joist_at(i: i16) -> i16 {
    (12 + 7 * i) * QUARTER
}

/// Every so often from one place to another, both of them included.
fn cuts([from, to]: Span, step: i16, shift: i16) -> Vec<i16> {
    let near = step / 3;
    let inner = (from + shift..to - near).step_by(step as usize);
    let mut all = vec![from];
    all.extend(inner.filter(|&v| v > from + near));
    all.push(to);
    all
}

impl Works {
    /// The girder and the joists of the upper floor. Their ends are let into the
    /// inner half of the walls.
    fn frame(&mut self) {
        let [well, _] = WELL;
        let up = [JOISTS, JOISTS + 2 * COURSE];
        let mut joist = |x: i16, [from, to]: Span| {
            self.timber([[x, from, up[0]], [x + JOIST, to, up[1]]], Oak);
        };
        let walls = [HALF, DEEP - HALF];
        for i in 0..8 {
            joist(joist_at(i), walls);
        }
        joist(well[0] - JOIST, walls);
        // Half a brick away from the corner, which would hang over its end.
        joist(THICK + HALF, [HALF, BREAST[0][1]]);
        joist(THICK + HALF, [BREAST[1][1], DEEP - HALF]);
        // Those around the well carry the whole width of a floor board. The stairs
        // end before the far one and carry nothing of the floor.
        let ends = [
            [WELL[0][1] - BOARD, WELL[0][1]],
            [WELL[1][1] + 80, WELL[1][1] + BOARD],
        ];
        for x in [6, 12].map(|q| well[0] + q * QUARTER) {
            joist(x, [HALF, ends[0][0]]);
            joist(x, [ends[1][1], DEEP - HALF]);
        }
        for y in ends {
            let space = [[well[0], y[0], up[0]], [LONG - HALF, y[1], up[1]]];
            self.timber(space, Oak);
        }
        let y = 24 * QUARTER;
        let girder = [[HALF, y, GIRDER], [well[0], y + THICK, JOISTS]];
        self.timber(girder, Oak);
        for x in [1700, well[0] - HALF] {
            self.column([x, y + HALF], 90, [FLOOR, girder[0][2]]);
        }
    }

    /// Cast iron, round, as wide as this at its foot and its head.
    fn column(&mut self, [x, y]: [i16; 2], half: i16, up: Span) {
        static COLUMN: [[f32; 2]; 10] = [
            [0., 1.],
            [0.02, 1.],
            [0.03, 0.72],
            [0.06, 0.62],
            [0.9, 0.52],
            [0.905, 0.7],
            [0.92, 0.7],
            [0.925, 0.55],
            [0.98, 1.],
            [1., 1.],
        ];
        self.round([x, y], half, up, Iron, &COLUMN).paint = PAINTED;
    }

    /// Something round about an upright line.
    fn round(
        &mut self,
        [x, y]: [i16; 2],
        half: i16,
        up: Span,
        what: Material,
        profile: &'static [[f32; 2]],
    ) -> &mut Seat {
        let space = [[x - half, y - half, up[0]], [x + half, y + half, up[1]]];
        let seat = self.put(space, what);
        seat.form = Form::Round { profile, flutes: 0 };
        seat
    }

    /// One course around a chimney. Below the roof its back is a wall.
    fn ring(&mut self, [lo, hi]: Space, course: i16, back: bool) {
        let [wide, deep] = [0, 1].map(|k| hi[k] - lo[k]);
        for turn in 0..if back { 3 } else { 4_u8 } {
            let at = [
                [lo[0], lo[1]],
                [hi[0], lo[1]],
                [hi[0], hi[1]],
                [lo[0], hi[1]],
            ];
            let long = if turn % 2 == 0 { wide } else { deep };
            let on = Face {
                at: at[usize::from(turn)],
                turn,
                long,
            };
            let own = (course + i16::from(turn)) % 2 == 0;
            let mut reach = if own { [0, long] } else { [HALF, long - HALF] };
            // Up to the wall.
            match turn {
                0 if back => reach[0] = 0,
                2 if back => reach[1] = long,
                _ => {}
            }
            self.leaf(on, reach, course);
        }
    }

    fn chimney(&mut self) {
        let breast = Face {
            at: [BREAST[1][0], BREAST[0][1]],
            turn: 1,
            long: BREAST[1][1] - BREAST[0][1],
        };
        let fire = [4 * QUARTER, breast.long - 4 * QUARTER];
        let mantel = 15 * COURSE;
        self.keep(breast.space(fire, [0, HALF], [BASE, mantel]));
        let rests = [fire[0] - HALF, fire[1] + HALF];
        let stone = breast.space(rests, [0, HALF], [mantel, mantel + 2 * COURSE]);
        self.put(stone, Limestone);
        for course in BASE / COURSE..BREAST[1][2] / COURSE {
            // Free of the stones at the foot of the wall, which carry more.
            let [mut lo, hi] = BREAST;
            lo[0] += if course < PLINTH { 2 } else { 0 };
            self.ring([lo, hi], course, true);
        }
        let [mut lo, mut hi] = BREAST;
        (lo[0], lo[2], hi[2]) = (lo[0] + 4, 0, BASE);
        self.put([lo, hi], Concrete);
        let free = [fire[0] + 2, fire[1] - 2];
        let hearth = breast.space(free, [0, BREAST[1][0] - THICK - 4], [BASE, FLOOR]);
        self.put(hearth, Limestone);
        // A plate of cast iron keeps the fire off the wall.
        let deep = BREAST[1][0] - THICK;
        self.put(
            breast.space(free, [deep - 24, deep - 4], [FLOOR, mantel - 4]),
            Iron,
        );
        // The floor stays clear of it, and settles on its own.
        let [mut lo, mut hi] = BREAST;
        (lo[1], hi[0], hi[1]) = (lo[1] - 4, hi[0] + 4, hi[1] + 4);
        self.keep([lo, hi]);
        // A slab carries the narrower part on top of it.
        let [mut lo, mut hi] = BREAST;
        (lo[0], lo[2], hi[2]) = (lo[0] + 4, JOISTS, JOISTS + COURSE);
        self.put([lo, hi], Limestone);
        // From where the gable is lower than the stack on, that has a back.
        let out = roof::level(STACK[0][1]) / COURSE + 1;
        let [lo, hi] = STACK;
        for course in lo[2] / COURSE..out {
            // The gable is only half as thick as the wall below.
            let x = if course * COURSE < TOP { THICK } else { HALF };
            let up = [0, 1].map(|i| (course + i) * COURSE);
            let space = [[x, lo[1], up[0]], [hi[0], hi[1], up[1]]];
            self.ring(space, course, true);
            self.keep(space);
        }
        for course in out..hi[2] / COURSE {
            let below = hi[2] / COURSE - course;
            let wide = if (4..7).contains(&below) { 28 } else { 0 };
            let [mut lo, mut hi] = STACK;
            for k in 0..2 {
                lo[k] -= wide;
                hi[k] += wide;
            }
            self.ring([lo, hi], course, false);
        }
        self.keep([[lo[0], lo[1], out * COURSE], hi]);
        self.put(
            [[lo[0], lo[1], hi[2]], [hi[0], hi[1], hi[2] + 60]],
            Concrete,
        );
        static POT: [[f32; 2]; 8] = [
            [0., 1.],
            [0.08, 1.],
            [0.1, 0.82],
            [0.8, 0.68],
            [0.82, 0.8],
            [0.9, 0.8],
            [0.92, 0.7],
            [1., 0.72],
        ];
        let x = (lo[0] + hi[0]) / 2;
        for y in [15, 45].map(|v| lo[1] + (hi[1] - lo[1]) / 60 * v) {
            let at = [x - 130, y - 130, hi[2] + 60];
            let space = [at, [x + 130, y + 130, hi[2] + 560]];
            let pot = self.put(space, Tile);
            pot.paint = VESSEL;
            pot.form = Form::Round {
                profile: &POT,
                flutes: 0,
            };
        }
    }

    /// Stones in a row, each about as long as the last one.
    fn blocks(&mut self, on: Face, reach: Span, deep: Span, up: Span, step: Span, what: Material) {
        // Large ones settle each on its own, and so their joints stay open.
        let open = i16::from(what == Limestone);
        for ends in cuts(reach, step[0], step[1]).windows(2) {
            self.keep(on.space([ends[0], ends[1]], deep, up));
            let along = [ends[0] + open, ends[1] - open];
            let seat = self.lay(on.space(along, deep, up), what);
            // Not cast, but rubble and lime.
            seat.paint = (what == Concrete).into();
        }
    }

    fn masonry(&mut self) {
        // The plinth goes down to the foot of the foundations, and a band goes
        // around the building. Both stick out a little.
        for on in WALLS {
            let front = on.turn % 2 == 0;
            for (layer, up) in [
                (0, [0, BASE / 2]),
                (1, [BASE / 2, BASE]),
                (2, [BASE, PLINTH * COURSE]),
            ] {
                let reach = if front == (layer % 2 == 0) {
                    [-OUT, on.long + OUT]
                } else {
                    [THICK, on.long - THICK]
                };
                for gap in self.gaps(on, reach, [-OUT, THICK], up) {
                    self.blocks(
                        on,
                        gap,
                        [-OUT, THICK],
                        up,
                        [672, 336 * (layer % 2)],
                        Limestone,
                    );
                }
            }
            let reach = if front {
                [-OUT, on.long + OUT]
            } else {
                [HALF, on.long - HALF]
            };
            let up = [BAND, BAND + COURSE];
            // The core behind it settles more than the bricks below it.
            // Its joints lie over those of the bricks, or slivers would carry.
            let step = [10 * QUARTER, 4 * QUARTER - reach[0]];
            self.blocks(on, reach, [-OUT, HALF - 2], up, step, Limestone);
        }
        // Under the eaves bricks step out, the first ones like teeth.
        for on in [FRONT, BACK] {
            let up = |course| [course * COURSE, (course + 1) * COURSE];
            for (i, along) in (0..LONG).step_by(HALF as usize).enumerate() {
                let out = if i % 2 == 0 { 40 } else { 0 };
                let along = [along, along + HALF];
                self.put(on.space(along, [-out, HALF], up(CORNICE)), Brick);
            }
            for (i, out) in [(1, 40), (2, 80)] {
                let up = up(CORNICE + i);
                self.blocks(on, [0, LONG], [-out, HALF], up, [THICK, HALF * i], Brick);
            }
        }
        // The inner half of a wall hides behind plaster. Rubble in lime does for it, between the
        // courses of bricks that tie both halves together. They also end where
        // timbers and openings do.
        const ENDS: [i16; 8] = [
            BEAM,
            JOISTS,
            JOISTS + 2 * COURSE,
            SILL - 2 * COURSE,
            SILL,
            HEAD,
            HEAD + LINTEL,
            TOP,
        ];
        for on in WALLS {
            let mut from = PLINTH;
            for course in PLINTH..=TOP / COURSE {
                let ties = (course + i16::from(on.turn % 2)) % TIES == 1;
                // The lower storey carries the most. A high stone would sink less
                // there than the bricks before it.
                let high = course < BEAM / COURSE && course - from == 3;
                if !ties && !high && !ENDS.contains(&(course * COURSE)) {
                    continue;
                }
                let up = [from * COURSE, course * COURSE];
                if up[0] < up[1] {
                    for gap in self.gaps(on, [THICK, on.long - THICK], [HALF, THICK], up) {
                        let step = [5 * THICK, 5 * HALF * (from / TIES % 2)];
                        self.blocks(on, gap, [HALF, THICK], up, step, Concrete);
                    }
                }
                from = course + i16::from(ties);
            }
        }
        for on in WALLS {
            for course in PLINTH..TOP / COURSE {
                // Where two walls meet, they take turns to reach the corner.
                let reach = |inset| [inset, on.long - inset];
                let reach = if (course + i16::from(on.turn)) % 2 == 0 {
                    [reach(0), reach(THICK)]
                } else {
                    [reach(HALF); 2]
                };
                self.course(on, reach, course);
            }
            // Gables carry no more than the roof, and are half as thick.
            if on.turn % 2 == 1 {
                for course in TOP / COURSE.. {
                    let over = roof::over((course + 1) * COURSE).max(0);
                    // At its feet it is parted from the bricks on the cornice, which
                    // hangs over and sinks more.
                    if over < HALF - QUARTER {
                        let up = [course * COURSE, (course + 1) * COURSE];
                        for foot in [[over, HALF - 2], [on.long - HALF + 2, on.long - over]] {
                            self.put(on.space(foot, [0, HALF], up), Brick);
                        }
                    }
                    let from = over.max(HALF);
                    if from + HALF > on.long / 2 {
                        break;
                    }
                    self.leaf(on, [from, on.long - from], course);
                }
            }
        }
    }

    /// Boards around the rooms at the floors, and sheets in rows between the
    /// sills and the heads of the windows. Each is held by a batten behind its
    /// middle. All along the wall it would carry it where it settles.
    fn plaster(&mut self) {
        for on in WALLS {
            let mut row = |deep: Span, up: Span, what: Material, paint: u8| {
                let hidden = deep[1] == SHEETS[0];
                // In a corner it ends at what lines the other wall.
                let end = THICK + deep[1] * (on.turn % 2) as i16;
                let reach = [end, on.long - end];
                let deep = deep.map(|v| THICK + v);
                // Timbers in the wall stay bare.
                for [a, b] in self.gaps(on, reach, [THICK - 4, deep[1]], up) {
                    // It touches none of them, and so it carries nothing.
                    for ends in cuts([a + 2, b - 2], 1600, 0).windows(2) {
                        // What is hidden holds the middle only: a long one
                        // would bend with the wall.
                        let bare = if hidden { (ends[1] - ends[0]) / 4 } else { 0 };
                        let along = [ends[0] + bare, ends[1] - bare];
                        self.lay(on.space(along, deep, up), what).paint = paint;
                    }
                }
            };
            for [from, to] in [
                [FLOOR + 150, GIRDER],
                [GIRDER, JOISTS],
                [JOISTS, UPPER - 30],
                [UPPER + 150, SILL],
                [SILL, HEAD],
                [HEAD, HEAD + LINTEL],
                [HEAD + LINTEL, TOP],
            ] {
                let middle = (from + to) / 2;
                row([0, SHEETS[0]], [middle - 40, middle + 40], Pine, WHITE);
                row(SHEETS, [from + 2, to - 2], Plasterboard, LATHED);
            }
            for floor in [FLOOR, UPPER] {
                row([0, PLASTER], [floor + 4, floor + 150], Pine, WHITE);
            }
        }
    }

    /// Flagstones before the front, as deep as its foundations.
    fn pavement(&mut self, key: u32) {
        let mut rolls = 900;
        for (deep, long) in [([-PAVED, -304], 760), ([-302, -OUT - 2], 520)] {
            let mut x = 0;
            while x < LONG {
                rolls += 1;
                let next = x + long + (super::roll(key, rolls) * 260.) as i16 - 130;
                let next = if next > LONG - 300 { LONG } else { next };
                for [a, b] in self.gaps(FRONT, [x, next], deep, [0, BASE - 60]) {
                    let sunk = (super::roll(key, rolls + 50) * 8.) as i16;
                    self.put(
                        FRONT.space([a + 2, b - 2], deep, [0, BASE - 60 - sunk]),
                        Limestone,
                    );
                }
                x = next;
            }
        }
    }

    fn floors(&mut self, key: u32) {
        let mut rolls = 0;
        let mut roll = |from: i16, to: i16| {
            rolls += 1;
            from + (super::roll(key, rolls) * f32::from(to - from)) as i16
        };
        // Flagstones on a bed. The walls settle beside them.
        const FREE: i16 = THICK + 4;
        let inside = [FREE, LONG - FREE];
        let y = [FREE, BREAST[0][1] - 4, BREAST[1][1] + 4, DEEP - FREE];
        for part in y.windows(2) {
            let part = [part[0], part[1]];
            for y in cuts(part, 1120, 0).windows(2) {
                for x in cuts(inside, 1200, 0).windows(2) {
                    self.fill([[x[0], y[0], 0], [x[1], y[1], FLOOR - 75]], 0, Concrete, 0);
                }
            }
            for y in cuts(part, 448, 0).windows(2) {
                let mut x = inside[0];
                while x < inside[1] {
                    let left = inside[1] - x;
                    let long = if left < 1000 {
                        left
                    } else {
                        roll(480, 860).min(left - 380)
                    };
                    self.fill(
                        [[x, y[0], FLOOR - 75], [x + long, y[1], FLOOR]],
                        0,
                        Limestone,
                        0,
                    );
                    x += long;
                }
            }
        }
        // Boards across the joists. Neighbours end on different ones, but all of
        // them on the one that carries the well.
        for i in 0..(DEEP - 2 * THICK) / BOARD {
            let y = THICK + BOARD * i;
            let joist = |n: i16| joist_at(n) + JOIST / 2;
            let ends = [2, 4, 3][i as usize % 3];
            let x = [inside[0], joist(ends), WELL[0][0], inside[1]];
            for x in x.windows(2) {
                let [near, far] = [y.max(FREE), (y + BOARD).min(DEEP - FREE)];
                let space = [[x[0], near, UPPER - 25], [x[1], far, UPPER]];
                for [a, b] in self
                    .free(space, 0)
                    .into_iter()
                    .filter(|v| v[1] - v[0] > 100)
                {
                    self.lay([[a, near, UPPER - 29], [b, far, UPPER]], Pine)
                        .paint = OILED;
                }
            }
        }
    }
}
