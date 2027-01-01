//! A second storey: joists on the walls of the first one, stairs up to it, and its rooms. A
//! hall at the back leads from the stairs past two bedrooms to a bathroom.
use super::{goods::*, rooms::FACE, *};
use crate::masonry::{
    material::{CHROME, HONED, VESSEL},
    Form,
};
use Material::{Ceramic, Glasswool, Iron, Slate, Tin};

/// The lumber that carries its floor.
const JOIST: i16 = STOREY + DECK - TOP - 28;
/// Steps from one floor to the next, two of which are no higher than a player steps. The last
/// one is the floor above.
const STEPS: i16 = 16;
const GOING: i16 = 240;
/// How far a tread reaches out over the riser below it, and how thick it is.
const NOSE: i16 = 25;
const TREAD: i16 = 30;
/// Treads stand on the one below on something this thick, or they would tip.
const RISER: i16 = 100;
/// The joist next to the stairs, and how far these reach out below it.
const BESIDE: i16 = SHEET[1] - TWO / 2;
const OUT: i16 = BESIDE + 40;
/// How high the rail is over the front of a tread.
const RAIL: i16 = 830;

/// Places are from the left side of the house and from its front, between studs.
impl House {
    /// Where the stairs end, and the hall above them begins.
    pub fn landing(&self) -> i16 {
        self.deep - 1403
    }

    /// Where each step begins, and the landing.
    fn riser(&self, i: i16) -> i16 {
        self.landing() - (STEPS - 1 - i) * GOING
    }

    /// The hole in the floor above the stairs. It begins where somebody tall would hit their head.
    pub fn well(&self) -> Sheet {
        [[SIX, self.riser(2) - 80], [BESIDE, self.landing()]]
    }

    /// Where the bathroom begins, which ends at the back and at the right. Its wall is above the
    /// edge of a sheet, where no board then lies over two of them.
    pub fn bath(&self) -> [i16; 2] {
        [self.inner + 1280, self.landing() - 950]
    }

    /// Where the far side of an inner wall meets this one of the outer walls.
    pub fn meets(&self, turn: u8) -> i16 {
        let bath = self.bath();
        [self.inner, bath[1], bath[0], self.well()[0][1]][usize::from(turn)]
    }

    /// What of the wall at the left the stairs hide.
    pub fn beside_stairs(&self, left: &Wall) -> Sheet {
        let [from, to] = left.along([self.riser(0) - NOSE, self.landing() + 18]);
        [[from, 0], [to, TOP]]
    }

    /// Its inner walls and their doors: along the hall, between the bedrooms, beside the
    /// stairs and before them, and two around the bathroom.
    fn walls_above(&self) -> [(Wall, Vec<Opening>); 6] {
        let ([x, y], hall, [left, near]) = (FROM, self.landing(), self.bath());
        let [[_, head], _] = self.well();
        let across =
            |[from, to]: [i16; 2], d: i16| Wall::new([x + from, y + d], 0, to - from, FOUR);
        let along = |a: i16, [from, to]: [i16; 2]| {
            Wall::new([x + a, y + from - SIX], 1, to - from + 2 * SIX, FOUR)
        };
        let door = |from: i16| Opening {
            along: [from, from + 900],
            up: [DECK, HEAD],
            lights: None,
        };
        let doors = [260, self.inner + 100 - BESIDE].map(door);
        let bath = along(left, [near - FOUR, self.deep - SIX]);
        let way = bath.along([hall + 196, hall + 1096])[0];
        [
            (across([BESIDE, left - FOUR], hall), doors.to_vec()),
            (along(self.inner, [SIX, hall]), Vec::new()),
            (along(BESIDE + FOUR, [head - FOUR, hall]), Vec::new()),
            (across([SIX, BESIDE], head - FOUR), Vec::new()),
            (bath, vec![door(way)]),
            (across([left, self.long - SIX], near - FOUR), Vec::new()),
        ]
        .map(|(wall, doors)| (wall.raised(), doors))
    }
}

/// All of it but its outer walls, which the front one of the first storey stands for, and the
/// roof.
pub fn build(plan: &mut Plan, house: &House, walls: &[Wall; 4], openings: &[Vec<Opening>; 4]) {
    let (front, above) = (&walls[0], &walls.map(Wall::raised));
    let within = house.walls_above();
    let seats = &mut plan.seats;
    seats.extend(platform(house, walls));
    for (wall, doors) in &within {
        seats.extend(carpentry::inner(wall, doors));
        seats.extend(doors.iter().flat_map(|o| joinery::doorway(wall, o)));
    }
    seats.extend(lining(house, above, openings, &within));
    seats.extend(floors(house, &above[0]));
    stairs(plan, house, front);
    furnish(plan, house, above, openings);
}

/// Joists from the front to the back, around the stairs, and plywood on them.
fn platform(house: &House, walls: &[Wall; 4]) -> Vec<Seat> {
    let (front, whole) = (&walls[0], [TWO, house.deep - TWO]);
    let well @ [[from, head], [_, end]] = house.well();
    let mut out = Vec::new();
    for wall in walls {
        let by = if wall.is_side() { TWO } else { 0 };
        let all = [by, wall.long - by];
        let rim = carpentry::parts(all, carpentry::stock(all) + 1);
        out.extend(rim.map(|[a, long]| wall.seat([a, 0, TOP], [long, TWO, JOIST], Pine)));
    }
    let mut joist = |a: i16, [d, to]: [i16; 2]| {
        out.push(front.seat([a, d, TOP], [TWO, to - d, JOIST], Pine));
    };
    let free = |a: &i16| *a > 0 && *a < house.long - TWO;
    for a in carpentry::spaced(house.long).filter(free) {
        if a < BESIDE {
            joist(a, [whole[0], head - 2 * TWO]);
            joist(a, [end + 2 * TWO, whole[1]]);
        } else {
            joist(a, whole);
        }
    }
    // More of them below the walls that stand between two, and around the stairs.
    for a in [BESIDE + TWO, house.inner - 60, house.bath()[0] - 60] {
        joist(a, whole);
    }
    // The walls at the sides stand on two as well.
    let sides = [from - TWO, house.long - SIX];
    sides.into_iter().for_each(|a| joist(a, whole));
    for d in [head - 2 * TWO, head - TWO, end, end + TWO] {
        out.push(front.seat([from, d, TOP], [BESIDE - from, TWO, JOIST], Pine));
    }
    let up = [TOP + JOIST, DECK + STOREY];
    out.extend(carpentry::deck(house, front, up, Some(well)));
    out
}

/// Sheets on one face of a wall.
pub struct Face<'a> {
    pub wall: &'a Wall,
    pub doors: &'a [Opening],
    /// How deep in the wall they begin.
    pub d: i16,
    /// From where to where there are studs for them, or the sheets beside them.
    pub span: [i16; 2],
    /// How much longer the skirting is at both ends: it lies between other faces, or goes on
    /// around a corner. There may be none.
    pub skirt: [i16; 2],
    pub paint: u8,
}

/// Plasterboard on the walls and the ceilings, skirting, and what hides the joists around the
/// stairs.
fn lining(
    house: &House,
    [front, right, back, left]: &[Wall; 4],
    openings: &[Vec<Opening>; 4],
    within: &[(Wall, Vec<Opening>); 6],
) -> Vec<Seat> {
    let [hall, between, beside, before, bath, near_bath] =
        within.each_ref().map(|(w, o)| (w, &o[..]));
    let [front, right, back, left] =
        [(front, 0), (right, 1), (back, 2), (left, 3)].map(|(w, i)| (w, &openings[i][..]));
    let [[_, head], [_, end]] = house.well();
    let (long, deep, inner) = (house.long, house.deep, house.inner);
    let [a, d] = house.bath();
    let [living, kitchen, bed] = house.walls;
    // Where sheets go under others at a corner and where they end there, and around one.
    let (under, upon, past) = (-THIN - CLEAR, -CASING - CLEAR, [THIN, CASING]);
    let all = [
        // The bedroom at the front, which goes on over the foot of the stairs.
        (front, false, [SIX, inner - FOUR], [under, under], bed),
        (between, true, [FACE, end - THIN], [upon, upon], bed),
        (
            hall,
            false,
            [BESIDE + FOUR, inner - FOUR],
            [under, under],
            bed,
        ),
        (
            beside,
            false,
            [head - FOUR, end - THIN],
            [past[0], upon],
            bed,
        ),
        (
            before,
            false,
            [SIX, BESIDE + FOUR + THIN],
            [under, past[1]],
            bed,
        ),
        (left, false, [FACE, head - FOUR - THIN], [upon, upon], bed),
        // The stairs and the hall. There is no skirting where there is no floor.
        (before, true, [FACE, BESIDE - THIN], [-BESIDE, 0], living),
        (left, false, [head, deep - FACE], [head - end, upon], living),
        (
            beside,
            true,
            [head, end + FOUR],
            [head - end, past[0]],
            living,
        ),
        (back, false, [SIX, a - FOUR], [under, under], living),
        (
            hall,
            true,
            [BESIDE - THIN, a - FOUR],
            [past[1], under],
            living,
        ),
        (
            bath,
            true,
            [end + FOUR + THIN, deep - FACE],
            [upon, upon],
            living,
        ),
        // The other bedroom, and the way to it.
        (front, false, [inner, long - SIX], [under, under], kitchen),
        (between, false, [FACE, end - THIN], [upon, upon], kitchen),
        (right, false, [FACE, d - FOUR - THIN], [upon, upon], kitchen),
        (
            near_bath,
            false,
            [a - FOUR - THIN, long - SIX],
            [past[1], under],
            kitchen,
        ),
        (bath, true, [d - FOUR, end - THIN], [past[0], upon], kitchen),
        (hall, false, [inner, a - FOUR], [under, under], kitchen),
        // The bathroom.
        (near_bath, true, [a, long - SIX], [under, under], WHITE),
        (bath, false, [d + THIN, deep - FACE], [upon, upon], WHITE),
        (back, false, [a, long - SIX], [under, under], WHITE),
        (right, false, [d + THIN, deep - FACE], [upon, upon], WHITE),
    ];
    let mut out = Vec::new();
    for ((wall, doors), far, span, skirt, paint) in all {
        Face {
            wall,
            doors,
            d: face(wall, far),
            span,
            skirt,
            paint,
        }
        .close(&mut out);
    }
    // Below those around the stairs, down to the ceiling.
    let rim = [CEILING - STOREY, DECK + TWO + 2 - CLEAR];
    for (wall, far, span) in [
        (left.0, false, [head, end]),
        (beside.0, true, [head, end]),
        (before.0, true, [FACE, BESIDE - THIN]),
    ] {
        let [from, to] = wall.along(span);
        let strip = [[from, rim[0]], [to, rim[1]]];
        let strips = cladding::sheets(strip, SHEET, 0, &[]);
        let d = face(wall, far);
        out.extend(strips.into_iter().map(|s| {
            let seat = cladding::upright(wall, s, d, THIN, Plasterboard);
            seat.paint(living)
        }));
    }
    let shaft = chimney::shaft(house);
    for room in rooms(house) {
        // They are cut so that none is only a strip.
        let deep = room[1][1] - room[0][1];
        let count = (deep - 1) / SHEET[1] + 1;
        let size = [SHEET[0], (deep + count - 1) / count];
        let all = cladding::sheets(room, size, SHEET[1], &[shaft]);
        out.extend(
            all.into_iter()
                .map(|s| carpentry::flat(front.0, s, CEILING, THIN, Plasterboard).paint(WHITE)),
        );
    }
    out
}

/// How deep in a wall the sheets on one of its faces begin: on the one that looks to the back
/// or to the left, or on the other one.
fn face(wall: &Wall, far: bool) -> i16 {
    if far || wall.deep == SIX {
        wall.deep
    } else {
        -THIN
    }
}

impl Face<'_> {
    pub fn close(&self, out: &mut Vec<Seat>) {
        let (wall, d) = (self.wall, self.d);
        let up = [DECK + TWO + 2, CEILING];
        let [from, to] = wall.along(self.span);
        let holes: Vec<_> = self.doors.iter().map(Opening::hole).collect();
        let sheets = |area, size, holes: &[Sheet]| cladding::sheets(area, size, SHEET[1], holes);
        let size = [SHEET[0], (up[1] - up[0] + 1) / 2];
        let boards = sheets([[from, up[0]], [to, up[1]]], size, &holes);
        out.extend(
            boards
                .into_iter()
                .map(|s| cladding::upright(wall, s, d, THIN, Plasterboard).paint(self.paint)),
        );
        let doors = self.doors.iter().filter(|o| o.lights.is_none());
        let doors: Vec<_> = doors.map(|o| o.grown(joinery::BESIDE, 0)).collect();
        let [from, to] = wall.along([self.span[0] - self.skirt[0], self.span[1] + self.skirt[1]]);
        let strip = [[from, LEVEL + CLEAR], [to, LEVEL + 120]];
        // On the far side it goes out the other way.
        let d = if d < 0 { d - CASING } else { d + THIN };
        let boards = if from < to {
            cladding::sheets(strip, [STOCK, 120], 0, &doors)
        } else {
            Vec::new()
        };
        out.extend(
            boards
                .into_iter()
                .map(|s| cladding::upright(wall, s, d, CASING, Pine).paint(WHITE)),
        );
    }
}

/// The floors of its rooms and the ceilings above them, from studs to studs. The third one is
/// that over the stairs, which has no floor.
fn rooms(house: &House) -> [Sheet; 7] {
    let (long, deep, inner) = (house.long - SIX, house.deep - SIX, house.inner);
    let [[_, head], [_, end]] = house.well();
    let [a, d] = house.bath();
    [
        [[BESIDE + FOUR, SIX], [inner - FOUR, end]],
        [[SIX, SIX], [BESIDE + FOUR, head - FOUR]],
        [[SIX, head], [BESIDE, deep]],
        [[BESIDE, end + FOUR], [a - FOUR, deep]],
        [[inner, SIX], [long, d - FOUR]],
        [[inner, d - FOUR], [a - FOUR, end]],
        [[a, d], [long, deep]],
    ]
}

/// Boards on its floors, and slabs in the bathroom.
fn floors(house: &House, front: &Wall) -> Vec<Seat> {
    const BOARD: [i16; 2] = [2743, 136];
    // They keep clear of the walls, but not of each other. Where there is a door its threshold
    // is as wide as the wall with the sheets on it, and on the landing it is the last step.
    let ([[_, head], [_, end]], shaft) = (house.well(), chimney::shaft(house));
    let (c, t) = (CLEAR, THIN);
    let less = [
        [[c, c], [c, t]],
        [[c, c], [-c, c]],
        [[c, end - head], [c, c]],
        [[-c, t], [t, c]],
        [[c, c], [c, c]],
        [[c, 0], [c, t]],
        [[t, c], [c, c]],
    ];
    let mut all = rooms(house);
    for ([lo, hi], [less, more]) in all.iter_mut().zip(less) {
        for k in 0..2 {
            lo[k] += less[k];
            hi[k] -= more[k];
        }
    }
    let [rooms @ .., bath] = all;
    let thick = LEVEL - DECK;
    // The first row is cut to half, so that no other only reaches the next sheet below. Not at
    // the landing.
    let boards = rooms.into_iter().flat_map(|[lo, hi]| {
        let half = if lo[1] >= end { 0 } else { BOARD[1] / 2 };
        let from = [lo[0], lo[1] - half];
        cladding::sheets([from, hi], BOARD, 970, &[shaft, [from, [hi[0], lo[1]]]])
    });
    let boards = boards.map(|s| carpentry::flat(front, s, DECK, thick, Pine).paint(FLOOR));
    let [across, along] = [0, 1].map(|k| carpentry::parts([bath[0][k], bath[1][k]], 7));
    let along: Vec<_> = along.collect();
    let slabs = across.flat_map(|[a, long]| {
        let slab = move |&[d, deep]: &[i16; 2]| {
            front
                .seat([a, d, DECK], [long, deep, thick], Slate)
                .paint(HONED)
        };
        along.iter().map(slab).collect::<Vec<_>>()
    });
    boards.chain(slabs).collect()
}

/// Treads and risers along the wall at the left, a side of boards below them, and a rail.
fn stairs(plan: &mut Plan, house: &House, front: &Wall) {
    let up = |i: i16| LEVEL + (i32::from(i) * i32::from(STOREY) / i32::from(STEPS)) as i16;
    let (left, end) = (FACE + 2, house.landing());
    let steps = (0..STEPS - 1).map(|i| (house.riser(i), [up(i), up(i + 1)]));
    let steps: Vec<_> = steps.collect();
    let mut put = |at: [i16; 3], size, paint| {
        plan.seats.push(front.seat(at, size, Pine).paint(paint));
    };
    // As long as it is below the ceiling a step reaches out to where its balusters stand.
    let wide = |top: i16| {
        if top < CEILING {
            OUT
        } else {
            BESIDE - THIN - 2
        }
    };
    // Nothing of them touches the floor above, which sinks with its walls.
    let last = end - 16;
    for &(d, [low, high]) in &steps {
        let (out, under) = (wide(high), high - TREAD);
        let side = out - NOSE;
        put([left, d, low], [side - left, RISER, under - low], WHITE);
        let far = (d + GOING + RISER).min(last);
        put(
            [left, d - NOSE, under],
            [out - left, far - d + NOSE, TREAD],
            STAIN,
        );
        for [d, deep] in carpentry::parts([d + RISER, far], 2) {
            put([side - 18, d, LEVEL], [18, deep, under - LEVEL], WHITE);
        }
    }
    for &(d, [_, high]) in steps.iter().skip(1).step_by(2) {
        put(
            [left, d + RISER + 5, LEVEL],
            [TWO, FOUR, high - TREAD - LEVEL],
            0,
        );
    }
    // Boards close what is below them at the back, and the last riser is nailed to the joists.
    let top = steps[steps.len() - 1].1[1];
    for [a, wide] in carpentry::parts([left, OUT - NOSE], 8) {
        put([a, end, LEVEL], [wide, 18, CEILING - LEVEL - 2], WHITE);
    }
    let long = BESIDE - THIN - left;
    put(
        [left, end - 14, top + 2],
        [long, 14, DECK + STOREY - top - 2],
        WHITE,
    );
    put(
        [left, end - NOSE, DECK + STOREY],
        [long, NOSE, LEVEL - DECK],
        STAIN,
    );

    // A newel, and two balusters on each tread, up to the rail or the ceiling.
    let (line, newel) = (BESIDE + 4, house.riser(0) - 82);
    let mut post = |d: i16, wide: i16, [low, high]: [i16; 2], form, paint| {
        let at = [line - wide / 2, d - wide / 2, low];
        let seat = front.seat(at, [wide, wide, high - low], Pine);
        plan.seats.push(seat.paint(paint).form(form));
    };
    for (wide, low, high, form) in [
        (112, 0, 280, Form::Block),
        (100, 280, 870, TURNED),
        (100, 870, 1080, Form::Block),
        (132, 1080, 1104, Form::Block),
        (92, 1104, 1186, BALL),
    ] {
        post(newel, wide, [LEVEL + low, LEVEL + high], form, STAIN);
    }
    let steep = f32::from(STOREY) / f32::from(STEPS * GOING);
    let nose = [house.riser(0) - NOSE, up(1) + RAIL];
    for &(d, [_, tread]) in &steps {
        for d in [d + 22, d + 22 + GOING / 2] {
            // Let into the rail a little, as that leans and their tops are level.
            let rail = nose[1] + (f32::from(d - nose[0]) * steep) as i16 + 10;
            if CEILING - tread > 200 {
                post(d, 40, [tread, rail.min(CEILING - 2)], TURNED, WHITE);
            }
        }
    }
    let ([x, y], slope) = (front.corner, steep.atan());
    let on = plan.lattice(Frame {
        at: [x + line, y + nose[0], nose[1]].map(|v| f32::from(v) * 1e-3),
        turn: about(0, slope),
    });
    // From the newel until its upper edge meets the ceiling.
    let from = (f32::from(newel + 50 - nose[0]) / slope.cos()) as i16;
    let to = (f32::from(CEILING - nose[1]) - 54. * slope.cos()) / slope.sin();
    let rail = Seat::new([-29, from, 0], [58, to as i16 - from, 52], Pine);
    plan.seats.push(rail.paint(STAIN).on(on));
}

/// Lamps, curtains, and what stands in the rooms.
fn furnish(plan: &mut Plan, house: &House, above: &[Wall; 4], openings: &[Vec<Opening>; 4]) {
    let [[_, head], [_, end]] = house.well();
    let (long, deep, inner) = (house.long, house.deep, house.inner);
    let [a, d] = house.bath();
    // The walls around what is free of a room, like outer ones, so that what stands at those
    // can stand there.
    let around = |[lo, hi]: Sheet| {
        let at = |p: [i16; 2], by: i16| [0, 1].map(|k| FROM[k] + p[k] + by);
        Wall::around([at(lo, -FACE), at(hi, FACE)], SIX).map(Wall::raised)
    };
    // A cupboard stands at the skirting.
    let within = |[lo, hi]: Sheet| around([lo.map(|v| v + CASING), hi.map(|v| v - CASING)]);
    let room = [
        [BESIDE + FOUR + THIN, FACE],
        [inner - FOUR - THIN, end - THIN],
    ];
    let (own, by) = (around(room), within(room));
    let nook = around([[FACE, FACE], [BESIDE + FOUR, head - FOUR - THIN]]);
    let room = [[inner + THIN, FACE], [long - FACE, d - FOUR - THIN]];
    let (other, near) = (around(room), within(room));
    let bath = around([[a + THIN, d + THIN], [long - FACE, deep - FACE]]);
    let front = &above[0];
    let hall = end + FOUR + (deep - end - FOUR - SIX) / 2;
    for at in [
        [(BESIDE + inner) / 2, 1900],
        [inner + 1400, 1900],
        [a + 1080, d + 1100],
        [(BESIDE + a) / 2, hall],
    ] {
        plan.seats.extend(rooms::hanging(front, at));
    }
    for o in &openings[0] {
        plan.seats
            .extend(joinery::curtains(front, o, house.cloth[0]));
    }
    plan.seats
        .extend(joinery::blind(&above[1], &openings[1][0]));

    // A wide bed between the window and the chimney, clothes beside the door.
    things::for_two(plan, &own[1], FACE + 1330);
    rooms::wardrobe(
        plan,
        &by[2],
        FACE + inner - FOUR - THIN - 3700,
        house.units[1],
    );
    let rug = own[1].seat([FACE + 430, FACE + 1500, LEVEL], [1800, 900, 12], Glasswool);
    plan.seats.push(rug.paint(KILIM));
    // A desk over the foot of the stairs.
    let on =
        |a: i16, d: i16, z: i16, turn: i16| nook[3].spot([FACE + a, FACE + d, LEVEL + z], turn);
    let desk = stand(plan, on(620, 290, 0, 0));
    plan.table(desk, [1000, 540, 740], [48, 3], (Pine, STAIN));
    let chair = stand(plan, on(600, 740, 0, 20));
    plan.stool(chair, 440, (Pine, STAIN));
    lamp(plan, on(230, 200, 740, 0), GREEN);
    pile(plan, on(960, 210, 740, 12), 3);
    newspaper(plan, on(600, 320, 740, 176));

    // Somebody sleeps alone in the other one.
    bed(
        plan,
        other[2].spot([FACE + 560, FACE + 24, LEVEL], 0),
        PLAID,
    );
    let beside = |z: i16| other[2].spot([FACE + 1330, FACE + 250, LEVEL + z], 0);
    round_table(plan, beside(0), [400, 520]);
    lamp(plan, beside(520), COBALT);
    rooms::wardrobe(plan, &near[3], FACE + 1150, house.units[0]);
    let rug = other[2].seat(
        [FACE + 1300, FACE + 1300, LEVEL],
        [1200, 1500, 12],
        Glasswool,
    );
    plan.seats.push(rug.paint(JUTE));

    let study = |a: i16, d: i16, z: i16, turn| other[0].spot([FACE + a, FACE + d, LEVEL + z], turn);
    let desk = stand(plan, study(2010, 440, 0, 0));
    plan.table(desk, [1100, 560, 740], [48, 3], (Pine, FLOOR));
    let chair = stand(plan, study(1960, 930, 0, 30));
    plan.stool(chair, 440, (Pine, FLOOR));
    lamp(plan, study(2420, 380, 740, 0), STONE);
    pile(plan, study(1620, 400, 740, -14), 4);
    mug(plan, study(2150, 560, 740, 70), COBALT, true);

    // The larger one has room for somebody who reads.
    if inner > House::PLAIN.inner {
        things::reading(plan, house, &own[2], FACE + inner - FOUR - THIN - 4950);
    }
    let runner = [BESIDE + 300, end + FOUR + THIN + 200, LEVEL];
    let runner = front.seat(runner, [a - BESIDE - 800, 740, 12], Glasswool);
    plan.seats.push(runner.paint(KILIM));
    let hall = house.walls_above()[0].0;
    for (a, frame) in [(-1500, FLOOR), (-900, STAIN)] {
        let [a, _] = hall.along([inner + a; 2]);
        let at = hall.spot([a, FOUR + THIN, LEVEL + 1600], 0);
        picture(plan, at, [420, 540], frame, PRINT);
    }
    bathroom(plan, &bath, long - a - THIN - FACE);
}

/// A tub on feet, a basin below a mirror, and what else one needs there. It is so long.
fn bathroom(plan: &mut Plan, [front, _, back, _]: &[Wall; 4], long: i16) {
    let at = |wall: &Wall, a: i16, d: i16, z: i16| wall.spot([FACE + a, FACE + d, LEVEL + z], 0);
    let mut tub = Thing::new(plan, at(front, long - 850, 430, 0));
    for x in [-380, 380] {
        for y in [-130, 130] {
            let foot = [x - 45, y - 45, 0];
            tub.block(foot, [90, 90, 140], Iron, CLEAN).form = CLAW;
        }
    }
    tub.block([-800, -370, 140], [1600, 740, 450], Tin, ENAMEL | VESSEL)
        .form = TUB;
    // Its pipes come up through the floor.
    for y in [-75, 75] {
        tub.block([-840, y - 12, 0], [24, 24, 700], Iron, CHROME)
            .form = chimney::PIPE;
    }
    tub.block([-846, -100, 700], [36, 200, 36], Iron, CHROME);
    tub.block([-810, -14, 700], [130, 28, 28], Iron, CHROME);

    let mut basin = Thing::new(plan, at(back, 1200, 240, 0));
    basin
        .block([-95, -95, 0], [190, 190, 690], Ceramic, CHINA)
        .form = FOOT;
    let bowl = basin.block([-280, -215, 690], [560, 430, 150], Ceramic, CHINA | VESSEL);
    bowl.form = chimney::BOWL;
    basin.block([-200, -236, 790], [400, 76, 50], Ceramic, CHINA);
    basin.block([-12, -210, 840], [24, 24, 120], Iron, CHROME);
    basin.block([-12, -186, 936], [24, 110, 24], Iron, CHROME);
    picture(plan, at(back, 1200, 0, 1450), [480, 640], WHITE, PRINT);
    // A mirror hangs in that frame.
    let pane = plan.seats.last_mut().expect("it was just laid");
    (pane.material, pane.paint) = (Iron, CHROME);

    let mut seat = Thing::new(plan, at(back, 430, 0, 0));
    seat.block([-110, 20, 0], [220, 230, 400], Ceramic, CHINA);
    seat.block([-210, 15, 400], [420, 170, 330], Ceramic, CHINA);
    seat.block([-220, 5, 730], [440, 190, 26], Ceramic, CHINA);
    seat.block([-120, 250, 0], [240, 330, 210], Ceramic, CHINA)
        .form = FOOT;
    seat.block([-185, 200, 210], [370, 470, 190], Ceramic, CHINA)
        .form = chimney::BOWL;
    seat.block([-190, 200, 400], [380, 475, 26], Pine, WHITE)
        .form = chimney::PIPE;
    seat.block([-35, 65, 756], [70, 70, 8], Iron, CHROME).form = chimney::PIPE;
}

const fn turned(profile: &'static [[f32; 2]]) -> Form {
    Form::Round { profile, flutes: 0 }
}
/// Parts of a newel and of balusters.
const TURNED: Form = turned(&[
    [0., 0.92],
    [0.13, 0.92],
    [0.15, 0.62],
    [0.18, 0.95],
    [0.21, 0.62],
    [0.34, 1.],
    [0.44, 0.90],
    [0.78, 0.50],
    [0.80, 0.80],
    [0.82, 0.50],
    [0.85, 0.80],
    [1., 0.80],
]);
const BALL: Form = turned(&[
    [0., 0.55],
    [0.08, 0.55],
    [0.16, 0.74],
    [0.30, 0.94],
    [0.50, 1.],
    [0.70, 0.94],
    [0.84, 0.74],
    [0.94, 0.44],
    [1., 0.15],
]);
const CLAW: Form = turned(&[[0., 0.62], [0.2, 0.74], [0.42, 0.5], [0.7, 0.72], [1., 1.]]);
const TUB: Form = turned(&[
    [0., 0.70],
    [0.04, 0.72],
    [0.14, 0.82],
    [0.32, 0.90],
    [0.70, 0.94],
    [0.93, 0.95],
    [0.96, 1.],
    [1., 1.],
]);
const FOOT: Form = turned(&[
    [0., 1.],
    [0.08, 0.96],
    [0.25, 0.66],
    [0.8, 0.62],
    [1., 0.95],
]);
