//! What is within: plasterboard, floors, a kitchen, and some furniture.
use super::{goods::KILIM, *};
use crate::masonry::{
    material::{BRASS, CHROME, LIT, STEEL},
    Form,
};
use Material::{Glass, Glasswool, Iron, Worktop};

/// Faces of the plasterboard on an outer wall and beyond the inner one, as
/// depths.
pub const FACE: i16 = SIX + THIN;
/// Along the kitchen's wall: the middle of the sink, and the range.
pub const SINK: i16 = 4298;
pub const RANGE: [i16; 2] = [2488, 3248];
/// How high the bar at its door is over the floor.
pub const RANGE_BAR: i16 = 670;
/// Where the kitchen's cabinets begin, and the corner that they end in.
const UNITS: [i16; 2] = [1288, DEEP - FACE];
const FRIDGE: [i16; 2] = [500, 1250];
/// This much of a wall, from the corner on, waits for its plasterboard. On the
/// other side of the corner only the lower sheet hangs, as far as a stud.
const OPEN: i16 = FACE + SHEET[0];
const HALF: i16 = 18 * SHEET[1] / 3;

static STUFFED: [[f32; 2]; 9] = [
    [0., 0.84],
    [0.02, 0.91],
    [0.06, 0.95],
    [0.14, 0.98],
    [0.5, 1.],
    [0.86, 0.98],
    [0.94, 0.95],
    [0.98, 0.91],
    [1., 0.84],
];
/// A cushion that stands on its edge.
const SOFT: Form = Form::Round {
    profile: &STUFFED,
    flutes: 0,
};

/// The room at the left of the inner wall, and the one at its right, along the
/// front, from one face to the other.
const LIVING: [i16; 2] = [FACE, INNER - FOUR - THIN];
const KITCHEN: [i16; 2] = [INNER + THIN, LONG - FACE];

/// Along the back everything is the other way round.
fn mirrored([from, to]: [i16; 2]) -> [i16; 2] {
    [LONG - to, LONG - from]
}

/// Plasterboard on the walls and the ceiling.
pub fn lining(
    walls: &[Wall; 4],
    openings: &[Vec<Opening>; 4],
    inner: &Wall,
    way: &Opening,
) -> Vec<Seat> {
    // Two of them end just above the lowest plate, so they hang on the studs.
    let up = [DECK + TWO + 2, CEILING];
    let size = [SHEET[0], (up[1] - up[0] + 1) / 2];
    let area = |[from, to]: [i16; 2]| [[from, up[0]], [to, up[1]]];
    let mut out = Vec::new();
    let mut hang = |wall: &Wall, along: [i16; 2], d: i16, holes: &[Sheet], paint: fn(i16) -> u8| {
        let all = sheets(area(along), size, SHEET[1], holes);
        out.extend(all.into_iter().map(|s| {
            let middle = (s[0][0] + s[1][0]) / 2;
            cladding::upright(wall, s, d, THIN, Plasterboard).paint(paint(middle))
        }));
    };
    let holes = |i: usize| openings[i].iter().map(Opening::hole);
    let tee = [INNER - FOUR, INNER];
    let whole = |[from, to]: [i16; 2]| [[from, 0], [to, TOP]];
    // Around the corner that is not done the boards are not painted yet.
    let front: Vec<_> = holes(0).chain([whole(tee)]).collect();
    hang(&walls[0], [SIX, LONG - SIX], SIX, &front, |a| {
        if a > INNER {
            SAGE
        } else {
            WHITE
        }
    });
    let upper = [[HALF, up[0] + size[1]], [LONG, TOP]];
    let back: Vec<_> = holes(2).chain([whole(mirrored(tee)), upper]).collect();
    hang(&walls[2], [SIX, LONG - SIX], SIX, &back, |a| match a {
        a if a > 6700 => 0,
        a if a > LONG - INNER => WHITE,
        _ => SAGE,
    });
    let side = [FACE, DEEP - FACE];
    hang(&walls[1], side, SIX, &holes(1).collect::<Vec<_>>(), |_| {
        SAGE
    });
    let left: Vec<_> = holes(3).chain([whole([0, OPEN])]).collect();
    hang(&walls[3], side, SIX, &left, |a| {
        if a < 3600 {
            0
        } else {
            WHITE
        }
    });
    hang(inner, side, -THIN, &[way.hole()], |_| SAGE);
    hang(inner, side, FOUR, &[way.hole()], |_| WHITE);
    for [from, to] in [[SIX, INNER - FOUR], [INNER, LONG - SIX]] {
        let area = [[from, SIX], [to, DEEP - SIX]];
        // Over the corner that is not done one sees up to the roof.
        let open = [[0, SIX + 4 * SHEET[1]], [3 * SHEET[1] / 3 + TWO, DEEP]];
        let all = sheets(area, SHEET, SHEET[1], &[chimney::shaft(), open]);
        out.extend(
            all.into_iter()
                .map(|s| carpentry::flat(&walls[0], s, CEILING, THIN, Plasterboard).paint(WHITE)),
        );
    }
    out
}

/// Boards on the floor, and skirting along the walls.
pub fn floor(
    walls: &[Wall; 4],
    openings: &[Vec<Opening>; 4],
    inner: &Wall,
    way: &Opening,
) -> Vec<Seat> {
    const BOARD: [i16; 2] = [2743, 138];
    let mut out = Vec::new();
    for [from, to] in [LIVING, KITCHEN] {
        let area = [[from, FACE], [to, DEEP - FACE]];
        let all = sheets(area, BOARD, 970, &[chimney::shaft()]);
        out.extend(
            all.into_iter()
                .map(|s| carpentry::flat(&walls[0], s, DECK, LEVEL - DECK, Pine).paint(FLOOR)),
        );
    }
    let mut skirt = |wall: &Wall, along: [i16; 2], d: i16, doors: &[Sheet]| {
        let strip = [[along[0], LEVEL], [along[1], LEVEL + 120]];
        for s in sheets(strip, [STOCK, 120], 0, doors) {
            out.push(cladding::upright(wall, s, d, CASING, Pine).paint(WHITE));
        }
    };
    let door = |o: &Opening| o.grown(joinery::BESIDE, 0);
    let doors: Vec<_> = openings[0]
        .iter()
        .filter(|o| o.lights.is_none())
        .map(door)
        .collect();
    skirt(&walls[0], LIVING, FACE, &doors);
    skirt(&walls[0], KITCHEN, FACE, &[]);
    skirt(&walls[2], mirrored(LIVING), FACE, &[]);
    let [from, to] = mirrored(KITCHEN);
    skirt(&walls[2], [from + BASES + 20, to], FACE, &[]);
    let side = [FACE + CASING, DEEP - FACE - CASING];
    skirt(&walls[1], [side[0], FRIDGE[0] - 10], FACE, &[]);
    skirt(&walls[3], [OPEN, side[1]], FACE, &[]);
    skirt(inner, side, -THIN - CASING, &[door(way)]);
    // It ends at the chimney, which stands a hair off this wall.
    let [[_, d], [_, e]] = chimney::shaft();
    skirt(inner, side, FOUR + THIN, &[door(way), [[d, 0], [e, TOP]]]);
    out
}

/// Of the cabinets: how deep those on the floor and those on the wall are, and
/// how thick their sides and their doors.
const BASES: i16 = 562;
const UPPERS: i16 = 330;
const SIDE: i16 = 18;
const FRONT: i16 = 19;
/// Top of the cabinets, and of the granite on them.
pub const COUNTER: i16 = LEVEL + 870;
pub const SLAB: i16 = 30;
/// How thick the granite on the wall is.
const SPLASH: i16 = 12;

/// Cabinets in one colour. Doors and drawers have a knob each.
struct Kitchen<'a> {
    wall: &'a Wall,
    paint: u8,
    plan: &'a mut Plan,
}

impl Kitchen<'_> {
    fn add(&mut self, at: [i16; 3], size: [i16; 3], material: Material) {
        let paint = match material {
            Pine | Plywood => self.paint,
            Iron => CLEAN,
            _ => 0,
        };
        let seat = self.wall.seat(at, size, material).paint(paint);
        self.plan.seats.push(seat);
    }

    /// Iron with enamel on it, or rubbed bright.
    fn iron(&mut self, at: [i16; 3], size: [i16; 3], paint: u8) {
        let seat = self.wall.seat(at, size, Iron).paint(paint);
        self.plan.seats.push(seat);
    }

    /// A bar to pull at, on two feet.
    fn bar(&mut self, [a, d, z]: [i16; 3], [wide, tall]: [i16; 2]) {
        const OUT: i16 = 32;
        const THICK: i16 = 20;
        self.iron([a, d + OUT, z], [wide, THICK, tall], CHROME);
        let ends = |long: i16| match long {
            THICK => [0, 0],
            _ => [40, long - THICK - 40],
        };
        for (x, y) in ends(wide).into_iter().zip(ends(tall)) {
            self.iron([a + x, d, z + y], [THICK, OUT, THICK], CHROME);
        }
    }

    /// A frame around a panel, which lies a little deeper.
    fn door(&mut self, [a, b]: [i16; 2], [low, high]: [i16; 2], d: i16, knob: [i16; 2]) {
        const WIDE: i16 = 57;
        let ([a, b], [low, high]) = ([a + 2, b - 2], [low + 2, high - 2]);
        for a in [a, b - WIDE] {
            self.add([a, d, low], [WIDE, FRONT, high - low], Pine);
        }
        let (a, b) = (a + WIDE, b - WIDE);
        for z in [low, high - WIDE] {
            self.add([a, d, z], [b - a, FRONT, WIDE], Pine);
        }
        let panel = [b - a, 9, high - low - 2 * WIDE];
        self.add([a, d, low + WIDE], panel, Pine);
        self.knob([knob[0], d + FRONT, knob[1]], BRASS);
    }

    fn knob(&mut self, at: [i16; 3], paint: u8) {
        goods::knob(self.plan, self.wall.spot(at, 0), 32, paint);
    }

    /// Two sides and what is between them, open at the front.
    fn carcass(&mut self, [a, b]: [i16; 2], [low, high]: [i16; 2], deep: i16, shelves: &[i16]) {
        for a in [a, b - SIDE] {
            self.add([a, FACE, low], [SIDE, deep, high - low], Plywood);
        }
        for &z in shelves {
            self.add([a + SIDE, FACE, z], [b - a - 2 * SIDE, deep, SIDE], Plywood);
        }
    }

    /// One on the floor, with one or two doors or with drawers.
    fn base(&mut self, [a, b]: [i16; 2], doors: i16) {
        let foot = LEVEL + 100;
        self.carcass([a, b], [LEVEL, COUNTER], BASES, &[foot]);
        let toe = [a + SIDE, FACE + BASES - 60, LEVEL];
        self.add(toe, [b - a - 2 * SIDE, SIDE, 100], Plywood);
        let (d, up) = (FACE + BASES, [foot, COUNTER - 4]);
        if doors == 0 {
            for [z, tall] in [[foot, 300], [foot + 304, 260], [foot + 568, 198]] {
                self.add([a + 2, d, z], [b - a - 4, FRONT, tall], Pine);
                self.knob([(a + b) / 2, d + FRONT, z + tall / 2], BRASS);
            }
        }
        self.doors([a, b], up, d, doors, up[1] - 90);
    }

    fn upper(&mut self, [a, b]: [i16; 2], [low, high]: [i16; 2], doors: i16) {
        let shelves = [low, (low + high) / 2, high - SIDE];
        self.carcass([a, b], [low, high], UPPERS, &shelves);
        // It hangs by its back.
        let back = [b - a - 2 * SIDE, 6];
        for w in shelves.windows(2) {
            let z = w[0] + SIDE;
            self.add([a + SIDE, FACE, z], [back[0], back[1], w[1] - z], Plywood);
        }
        self.doors([a, b], [low, high], FACE + UPPERS, doors, low + 90);
    }

    /// Doors side by side, with their knobs where they meet.
    fn doors(&mut self, ends: [i16; 2], up: [i16; 2], d: i16, count: i16, knob: i16) {
        for (i, [a, long]) in carpentry::parts(ends, count.max(1)).enumerate() {
            if count > 0 {
                let at = if i == 0 { a + long - 30 } else { a + 30 };
                self.door([a, a + long], up, d, [at, knob]);
            }
        }
    }

    /// Granite over some of the cabinets, and up the wall behind it.
    fn slab(&mut self, [a, b]: [i16; 2], hole: bool) {
        let size = [b - a, BASES + FRONT + 59, SLAB];
        let seat = self.wall.seat([a, FACE, COUNTER], size, Worktop);
        let on = self.wall.frame();
        let keep = |p: V3| {
            let [a, d, _] = on.find(p).map(|v| v * 1e3);
            !hole || (a - f32::from(SINK)).abs() > 240. || !(210. ..617.).contains(&d)
        };
        self.plan.seats.extend(cladding::trimmed(seat, keep));
        // More of it is glued to the wall, up to the cabinets or the window. It
        // does not rest on the other.
        let foot = COUNTER + SLAB + 2;
        let high = if hole { foot + 98 } else { UPPER[0] - 2 };
        self.add([a, FACE, foot], [b - a, SPLASH, high - foot], Worktop);
    }

    /// A basin under its hole, and a tap.
    fn sink(&mut self) {
        let ([a, b], [from, to], thin) = ([SINK - 258, SINK + 258], [195, 633], 4);
        let foot = COUNTER - 180;
        self.iron([a, from, foot], [b - a, to - from, thin], STEEL);
        let (z, tall) = (foot + thin, 180 - thin);
        for a in [a, b - thin] {
            self.iron([a, from, z], [thin, to - from, tall], STEEL);
        }
        for d in [from, to - thin] {
            self.iron([a + thin, d, z], [b - a - 2 * thin, thin, tall], STEEL);
        }
    }

    /// A range of sheet iron with a hood over it.
    fn range(&mut self) {
        let [a, b] = RANGE;
        let (thin, deep, top) = (4, BASES + FRONT + 40, COUNTER + SLAB - 10);
        let front = FACE + deep - thin;
        for a in [a, b - thin] {
            self.add([a, FACE, LEVEL], [thin, deep, top - LEVEL], Iron);
        }
        let within = b - a - 2 * thin;
        let a = a + thin;
        self.add([a, FACE, LEVEL], [within, thin, top - LEVEL], Iron);
        for (low, high) in [(60, 250), (256, 720), (726, top - LEVEL)] {
            // Its edges are turned in, so what is on it finds hold.
            let at = [a, front - 6, LEVEL + low];
            self.iron(at, [within, 6 + thin, high - low], STEEL);
        }
        // Its door has a window and a bar, and its top is one pane.
        self.add(
            [a + 90, front + thin, LEVEL + 340],
            [within - 180, 6, 260],
            Glass,
        );
        self.bar([a + 40, front + thin, LEVEL + RANGE_BAR], [within - 80, 20]);
        self.add([RANGE[0], FACE, top], [b - RANGE[0], deep, 10], Glass);
        self.add([RANGE[0], FACE, top + 10], [b - RANGE[0], 40, 130], Iron);
        for i in 0..5 {
            self.knob([a + 110 + i * 130, front + thin, LEVEL + 800], CHROME);
        }
        let (low, high) = (LEVEL + 1500, LEVEL + 1620);
        let out = 480;
        for a in [RANGE[0], b - thin] {
            self.iron([a, FACE, low], [thin, out, high - low], STEEL);
        }
        self.iron(
            [a, FACE + out - thin, low],
            [within, thin, high - low],
            STEEL,
        );
        self.iron([RANGE[0], FACE, high], [b - RANGE[0], out, thin], STEEL);
        self.upper(RANGE, [high + thin, UPPER[1]], 2);
        let foot = top + 142;
        self.add(
            [RANGE[0], FACE, foot],
            [b - RANGE[0], SPLASH, low - 2 - foot],
            Worktop,
        );
    }

    /// A box of sheet iron with two doors, and a cabinet over it.
    fn fridge(&mut self) {
        let ([a, b], thin, deep) = (FRIDGE, 3, 640);
        let (foot, high) = (LEVEL + 20, LEVEL + 1750);
        for a in [a, b - thin] {
            self.iron([a, FACE, LEVEL], [thin, deep, high - LEVEL], STEEL);
        }
        let (a, within) = (a + thin, b - a - 2 * thin);
        self.iron([a, FACE, LEVEL], [within, thin, high - LEVEL], STEEL);
        self.iron(
            [a, FACE + thin, high - thin],
            [within, deep - thin, thin],
            STEEL,
        );
        let split = LEVEL + 1220;
        for [z, top] in [[foot, split - 4], [split + 4, high - thin]] {
            self.add([a, FACE + deep - 40, z], [within, 30, top - z], Plywood);
            self.iron([a, FACE + deep - 10, z], [within, thin, top - z], STEEL);
            let long = if z == foot { 760 } else { 340 };
            let z = if z == foot { top - 40 - long } else { z + 40 };
            self.bar([a + 45, FACE + deep - 10 + thin, z], [20, long]);
        }
        let door = [a + 330, FACE + deep - 10 + thin, LEVEL + 1500];
        goods::notes(self.plan, self.wall.spot(door, 0));
        self.upper(FRIDGE, [high + 60, UPPER[1]], 2);
    }
}

/// From where to where the cabinets on the wall go.
const UPPER: [i16; 2] = [LEVEL + 1370, LEVEL + 2130];

pub fn kitchen(plan: &mut Plan, wall: &Wall) {
    let mut all = Kitchen {
        wall,
        paint: WHITE,
        plan,
    };
    let sink = [SINK - 450, SINK + 450];
    all.base([sink[1] + 600, UNITS[1]], 1);
    all.base([sink[1], sink[1] + 600], 0);
    all.base(sink, 2);
    all.base([RANGE[1], sink[0]], 1);
    let next = RANGE[0] - 600;
    all.base([next, RANGE[0]], 1);
    all.base([UNITS[0], next], 0);
    all.slab([SINK + 700, UNITS[1]], false);
    all.slab([SINK - 700, SINK + 700], true);
    all.slab([RANGE[1], SINK - 700], false);
    all.slab([UNITS[0], RANGE[0]], false);
    all.sink();
    all.range();
    // Beside the trim of the window.
    all.upper([SINK + 700, UNITS[1]], UPPER, 2);
    all.upper([RANGE[1], SINK - 700], UPPER, 1);
    all.upper([next, RANGE[0]], UPPER, 2);
    all.upper([UNITS[0], next], UPPER, 2);
    all.fridge();
}

/// Where the back of the island is. A metre is left to the other cabinets, and
/// more to the inner wall.
pub fn middle(right: &Wall) -> Wall {
    let [x, y] = right.corner;
    Wall::new([x - 1685, y + 2300], 1, 1400, SIX)
}

/// The same cabinets in the middle of the kitchen, with a board at their backs.
pub fn island(plan: &mut Plan, right: &Wall) {
    const LONG: i16 = 1400;
    let wall = &middle(right);
    let mut all = Kitchen {
        wall,
        paint: BLUE,
        plan,
    };
    for [a, long] in carpentry::parts([0, LONG], 2) {
        all.base([a, a + long], 2);
    }
    let back = [LONG, SIDE, COUNTER - LEVEL];
    all.add([0, FACE - SIDE, LEVEL], back, Plywood);
    let slab = [LONG + 60, 45 + BASES + FRONT + 40, SLAB];
    all.add([-30, FACE - 45, COUNTER], slab, Worktop);
}

/// Lamps over the table and the island, and one that stands between the sofa and
/// the shelves: each is a rod, a shade, and a bulb below that.
pub fn lamps(front: &Wall) -> Vec<Seat> {
    const RODS: i16 = 450;
    const SHADES: i16 = 160;
    const BULBS: i16 = 50;
    let mut out = Vec::new();
    let mut add = |[a, d]: [i16; 2], wide: i16, [z, top]: [i16; 2], material| {
        let at = [a - wide / 2, d - wide / 2, z];
        let seat = front.seat(at, [wide, wide, top - z], material);
        out.push(match material {
            Iron => seat.paint(CLEAN),
            Glass => seat.paint(LIT).form(chimney::BOWL),
            _ => seat.paint(WHITE).form(chimney::SHADE),
        });
    };
    for at in [[1550, 1475], [6415, 3000]] {
        let rod = CEILING - 25 - RODS;
        add(at, 120, [CEILING - 25, CEILING], Iron);
        add(at, 14, [rod, CEILING - 25], Iron);
        add(at, 360, [rod - SHADES, rod], Pine);
        add(at, 100, [rod - SHADES - BULBS, rod - SHADES], Glass);
    }
    let (at, rod) = ([4405, 5770], LEVEL + 1400);
    add(at, 260, [LEVEL, LEVEL + 20], Iron);
    add(at, 20, [LEVEL + 20, rod], Iron);
    add(at, 100, [rod, rod + BULBS], Glass);
    add(at, 290, [rod + BULBS, rod + BULBS + SHADES], Pine);
    out
}

/// Where the shelves for books begin along the inner wall and in from it, and how
/// high each is.
pub const SHELVES: [i16; 2] = [4650, FOUR + THIN + CASING + 3];
pub const LEVELS: [i16; 6] = [60, 420, 780, 1140, 1500, 1875];

/// A table with two benches, chairs at the stove, a rug, and shelves.
pub fn furniture(front: &Wall, inner: &Wall) -> Vec<Seat> {
    let mut out = Vec::new();
    let mut add = |[a, d, z]: [i16; 3], size, paint| {
        out.push(front.seat([a, d, LEVEL + z], size, Pine).paint(paint));
    };
    let (at, [long, deep, tall]) = ([700, 1050], [1700, 850, 715]);
    for a in [at[0] + 80, at[0] + long - 150] {
        for d in [at[1] + 80, at[1] + deep - 150] {
            add([a, d, 0], [70, 70, tall], WHITE);
        }
        add(
            [a + 25, at[1] + 150, tall - 90],
            [20, deep - 300, 90],
            WHITE,
        );
    }
    for d in [at[1] + 105, at[1] + deep - 125] {
        add([at[0] + 150, d, tall - 90], [long - 300, 20, 90], WHITE);
    }
    for [d, wide] in carpentry::parts([at[1], at[1] + deep], 5) {
        add([at[0], d, tall], [long, wide, 30], FLOOR);
    }
    for d in [at[1] - 330, at[1] + deep + 50] {
        for a in [at[0] + 200, at[0] + long - 235] {
            add([a, d + 20, 0], [35, 240, 415], WHITE);
        }
        add([at[0] + 235, d + 120, 200], [long - 470, 30, 90], WHITE);
        add([at[0], d, 415], [long, 280, 35], FLOOR);
    }
    // They leave a way from the front door to the far corner.
    for d in [chimney::HEARTH[0] + 100, chimney::HEARTH[1] - 130] {
        let (a, [wide, deep]) = (2980, [430, 440]);
        // It looks at the stove, so its back is on the other side.
        for (a, tall) in [(a, 980), (a + deep - TWO, 430)] {
            for d in [d, d + wide - TWO] {
                add([a, d, 0], [TWO, TWO, tall], STAIN);
            }
        }
        add([a + TWO, d, 430], [deep - TWO + 15, wide, 22], STAIN);
        let within = wide - 2 * TWO;
        for z in [560, 700, 840] {
            add([a + 10, d + TWO, z], [16, within, 80], STAIN);
        }
        for d in [d + 8, d + wide - 30] {
            add([a + TWO, d, 180], [deep - 2 * TWO, 22, 30], STAIN);
        }
    }
    let rug = front.seat([2320, 4080, LEVEL], [1700, 960, 12], Glasswool);
    out.push(rug.paint(KILIM));
    // Shelves of bare boards against the inner wall, behind its skirting.
    let ([a, face], wide, deep) = (SHELVES, 1000, 280);
    let mut add = |[x, d, z]: [i16; 3], size, material, paint| {
        let at = [a + x, face + d, LEVEL + z];
        out.push(inner.seat(at, size, material).paint(paint));
    };
    for x in [0, wide - 25] {
        add([x, 0, 0], [25, deep, 1900], Pine, 0);
    }
    for z in LEVELS {
        add([25, 0, z], [wide - 50, deep, 25], Pine, 0);
    }
    out
}

/// A sofa below a window: covers of wool on a frame of wood, and cushions.
pub fn sofa(wall: &Wall, middle: i16) -> Vec<Seat> {
    const WIDE: i16 = 1900;
    const DEEP: i16 = 880;
    const ARM: i16 = 190;
    const BACK: i16 = 210;
    /// Tops of its feet, of its frame, of the seat, of the arms and of the back.
    const UP: [i16; 5] = [60, 149, 440, 620, 725];
    let (a, d) = (middle - WIDE / 2, FACE + CASING + 6);
    let mut out = Vec::new();
    for x in [60, WIDE - 130] {
        for y in [60, DEEP - 130] {
            let at = [a + x, d + y, LEVEL];
            out.push(wall.seat(at, [70, 70, UP[0]], Pine).paint(STAIN));
        }
    }
    let frame = [[60, WIDE - 120, 60], [60, WIDE - 120, DEEP - 60 - TWO]];
    for [x, long, y] in frame {
        let at = [a + x, d + y, LEVEL + UP[0]];
        out.push(wall.seat(at, [long, TWO, UP[1] - UP[0]], Pine).paint(STAIN));
    }
    let mut cover = |[x, y, z]: [i16; 3], size, paint: usize, form| {
        let seat = wall.seat([a + x, d + y, LEVEL + z], size, Glasswool);
        out.push(seat.paint(WOVEN[paint]).form(form));
    };
    let (within, half) = (WIDE - 2 * ARM, WIDE / 2 - ARM);
    for x in [0, WIDE - ARM] {
        cover(
            [x, 0, UP[1]],
            [ARM, DEEP, UP[3] - UP[1]],
            1,
            Form::Wedge(0.86),
        );
    }
    cover(
        [ARM, 0, UP[1]],
        [within, BACK, UP[4] - UP[1]],
        1,
        Form::Block,
    );
    let base = [within, DEEP - BACK - 25, 140];
    cover([ARM, BACK, UP[1]], base, 1, Form::Block);
    for x in [ARM, WIDE / 2] {
        let foot = UP[1] + base[2];
        let seat = [half - 5, DEEP - BACK, UP[2] - foot];
        cover([x + 2, BACK, foot], seat, 1, Form::Block);
        cover([x + 10, BACK, UP[2]], [half - 20, 190, 400], 1, SOFT);
    }
    for (x, paint) in [(ARM + 15, 2), (WIDE - ARM - 435, 0)] {
        cover([x, BACK + 192, UP[2]], [420, 150, 360], paint, SOFT);
    }
    out
}

/// Sockets above the skirting and over the counter, and switches at the doors.
pub fn sockets(front: &Wall, right: &Wall, back: &Wall, inner: &Wall) -> Vec<Seat> {
    const PLATE: [i16; 3] = [72, 5, 116];
    let mut out = Vec::new();
    let mut plate = |wall: &Wall, [a, d, z]: [i16; 3], sign: i16, parts: &[[i16; 4]]| {
        // On the far side of a wall it goes out from its face.
        let from = |on: i16, thick: i16| if sign > 0 { d + on } else { d - on - thick };
        let at = [a, from(0, PLATE[1]), LEVEL + z];
        out.push(wall.seat(at, PLATE, Iron).paint(ENAMEL));
        for &[x, y, wide, tall] in parts {
            let (thick, paint) = if tall > wide {
                (12, ENAMEL)
            } else {
                (2, CLEAN)
            };
            let at = [a + x, from(PLATE[1], thick), LEVEL + z + y];
            out.push(wall.seat(at, [wide, thick, tall], Iron).paint(paint));
        }
    };
    let (two, toggle) = ([[21, 22, 30, 24], [21, 70, 30, 24]], [[30, 46, 12, 24]]);
    let (living, granite) = (FOUR + THIN, FACE + SPLASH);
    let over = COUNTER + SLAB - LEVEL + 170;
    plate(front, [4350, FACE, 300], 1, &two);
    plate(back, [LONG - 1500, FACE, 300], 1, &two);
    plate(inner, [2450, living, 300], 1, &two);
    plate(right, [RANGE[1] + 130, granite, over], 1, &two);
    plate(right, [UNITS[0] + 130, granite, over], 1, &two);
    plate(front, [4150, FACE, 1120], 1, &toggle);
    plate(inner, [2060, -THIN, 1120], -1, &toggle);
    out
}

/// Take the wool out from between some studs of the wall that is not done.
pub fn bare(left: &Wall, seats: &mut Vec<Seat>) {
    let [lo, hi] = left.seat([800, 0, 0], [820, SIX, TOP], Glasswool).ends();
    seats.retain(|s| {
        let [p, q] = s.ends();
        s.material != Glasswool || (0..3).any(|k| p[k] < lo[k] || q[k] > hi[k])
    });
}

/// What waits in the corner that is not done: studs, plasterboard and wool.
pub fn supplies(front: &Wall) -> Vec<Seat> {
    let mut out = Vec::new();
    for i in 0..3 {
        let at = [FACE + 60, DEEP - FACE - 60 - SHEET[1], LEVEL + i * THIN];
        out.push(front.seat(at, [1100, SHEET[1], THIN], Plasterboard));
    }
    for i in 0..5 {
        let at = [
            FACE + 1300 + i % 3 * (FOUR + 12),
            DEEP - FACE - 2500,
            LEVEL + i / 3 * TWO,
        ];
        out.push(front.seat(at, [FOUR, 2353, TWO], Pine));
    }
    for (i, [a, d]) in [[0, 0], [30, 60], [390, 150]].into_iter().enumerate() {
        let at = [FACE + 340 + a, 3200 + d, LEVEL + i as i16 % 2 * SIX];
        out.push(front.seat(at, [368, 1170, SIX], Glasswool));
    }
    out
}

/// What goes through a wall before it is closed: a drain, wires down to their
/// boxes, and boards between the studs.
pub fn pipes(left: &Wall) -> Vec<Seat> {
    let stud = |k: i16| k * SHEET[1] / 3 + TWO / 2;
    let (foot, top) = (DECK + TWO, TOP - 2 * TWO);
    let iron = |at, size| left.seat(at, size, Iron).paint(CLEAN);
    let drain = iron([stud(2) + 150, 35, foot], [76, 76, top - foot]);
    let mut out = vec![drain.form(chimney::PIPE)];
    for (a, z) in [(stud(3), 330), (stud(3) + 255, 1130)] {
        let (z, side) = (LEVEL + z, a > stud(3));
        out.push(iron([if side { a + 58 } else { a }, 78, z], [55, 62, 100]));
        let wire = if side { a + 101 } else { a };
        out.push(iron([wire, 100, z + 100], [12, 12, top - z - 100]));
    }
    let between = [stud(3), stud(4) - TWO];
    let at = [between[0], 0, LEVEL + 800];
    out.push(left.seat(at, [between[1] - between[0], 70, TWO], Pine));
    out
}

/// Two sheets of plasterboard that lean on the studs, on their own lattice.
pub fn leaning(left: &Wall) -> (Frame, Vec<Seat>) {
    const BY: f32 = 0.17;
    let (tall, thick) = (SHEET[1], 2 * THIN);
    let foot = f32::from(SIX) + f32::from(tall) * BY.sin() + f32::from(thick) * BY.cos();
    let frame = Frame {
        at: [1.68, foot * 1e-3, f32::from(LEVEL + 5) * 1e-3],
        turn: about(0, std::f32::consts::FRAC_PI_2 + BY),
    };
    let sheet = |a: i16, w: i16, tall: i16| Seat::new([a, 0, w], [860, tall, THIN], Plasterboard);
    let sheets = vec![sheet(0, THIN, tall), sheet(70, 0, tall - 180)];
    (frame.on(&left.frame()), sheets)
}
