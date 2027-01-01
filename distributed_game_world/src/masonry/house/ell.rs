//! A room in front of the bedroom, below a gable of its own. It is a small house without a
//! right side, which is turned to the street and joins the front of the other one. The two
//! roofs meet in two valleys.
use super::{rooms::FACE, upstairs::Face, *};

/// How far it comes out, and how wide it is.
pub const DEEP: i16 = 2 * SHEET[1];
const WIDE: i16 = 3190;
/// How far the ends of rafters are from a wall, and the boards nailed to them.
pub const OUT: i16 = TAIL + SIX * 3 / 5;
/// How wide and how thick what stands in the corner between it and the house is: siding on both
/// sides hides the half of that.
pub const CORNER: i16 = 64;
/// How high its rows of plywood next to a valley are.
const STRIP: i16 = SHINGLES.shows;
/// How wide and how thick the metal is on each side of a valley.
const METAL: [i16; 2] = [140, 4];

/// How far from the outer face of the studs a place is, so far up on a slope and over the
/// undersides of its rafters.
fn inward(u: i16, w: i16) -> i16 {
    ((4 * i32::from(u) - 3 * i32::from(w)) / 5) as i16
}

impl House {
    /// From where to where that room is along the front, if there is one.
    pub fn ell(&self) -> Option<[i16; 2]> {
        let end = self.wing + SIX;
        self.ahead.then_some([end - WIDE, end])
    }

    /// That room as a house of its own.
    pub fn small(&self) -> Self {
        Self {
            long: DEEP,
            deep: WIDE,
            wing: 0,
            corner: Corner::Desk,
            ahead: false,
            joins: true,
            ..*self
        }
    }

    /// From where to where something goes along a wall: it ends so far from a corner, or so far
    /// from the other house.
    pub fn span(&self, wall: &Wall, corner: i16, other: i16) -> [i16; 2] {
        let by = |turn| {
            if self.joins && wall.turn == turn {
                other
            } else {
                corner
            }
        };
        [by(2), wall.long - by(0)]
    }

    /// What is left of that where the room stands before the wall, so far from that.
    pub fn beside(&self, wall: &Wall, [from, to]: [i16; 2], by: i16) -> Vec<[i16; 2]> {
        match self.ell() {
            Some([a, b]) if wall.turn == 0 => vec![[from, a - by], [b + by, to]],
            _ => vec![[from, to]],
        }
    }

    /// That room as a hole in what is on a wall, with so much to each side.
    pub fn ahead_of(&self, wall: &Wall, by: i16) -> Option<Sheet> {
        let [a, b] = self.ell().filter(|_| wall.turn == 0)?;
        Some([[a - by, 0], [b + by, TOP]])
    }

    /// Whether a rafter ends at the wall because a wall of the other house is there. Those
    /// beside it end below the other roof.
    pub fn is_cut(&self, wall: &Wall, a: i16) -> bool {
        const LEAST: i16 = 60;
        let free = match (self.ell(), wall.turn) {
            (Some([from, to]), 0) => (from - a - TWO).max(a - to),
            _ if self.joins => [wall.long - a - TWO, a][usize::from(wall.turn / 2)],
            _ => LEAST,
        };
        free < LEAST
    }

    /// Where the other roof is instead of this one, in rows that begin at `foot` and are so
    /// high, at so much over the rafters.
    pub fn valleys(&self, wall: &Wall, foot: i16, tall: i16, w: i16) -> Vec<Sheet> {
        let rows = (0..).map(|i| foot + i * tall);
        let rows = rows.map(|u| ([u, u + tall], inward(u + tall / 2, w)));
        let half = self.deep / 2;
        match self.ell() {
            Some([a, b]) if wall.turn == 0 => rows
                .map(|(u, d)| ([a + d, b - d], u))
                .take_while(|([a, b], _)| a < b)
                .map(|([a, b], [u, to])| [[a, u], [b, to]])
                .collect(),
            _ if self.joins => rows
                .take_while(|(_, d)| *d < half + tall)
                .map(|([u, to], d)| {
                    if wall.turn == 0 {
                        [[wall.long + d, u], [wall.long + half + tall, to]]
                    } else {
                        [[-half - tall, u], [-d, to]]
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// From where to where its roof goes, with so much beyond its gables.
    pub fn roofed(&self, wall: &Wall, more: i16) -> [i16; 2] {
        self.span(wall, -more, -self.deep / 2)
    }

    /// Plywood next to the valleys, where it lies in short rows.
    pub fn strips(&self, wall: &Wall, [foot, ridge]: [i16; 2]) -> Vec<Sheet> {
        let (end, area) = match self.ell() {
            Some([a, b]) if wall.turn == 0 => (0, vec![[a - OUT, a + OUT], [b - OUT, b + OUT]]),
            _ if self.joins && wall.turn == 0 => {
                (ridge, vec![[wall.long - OUT, wall.long + self.deep / 2]])
            }
            _ if self.joins => (ridge, vec![[-self.deep / 2, OUT]]),
            _ => return Vec::new(),
        };
        let holes = self.valleys(wall, foot, STRIP, SIX);
        let all = area.into_iter();
        all.flat_map(|[a, b]| cladding::sheets([[a, foot], [b, end]], [STOCK, STRIP], 0, &holes))
            .collect()
    }
}

/// All of it, on a lattice of its own: the number of that.
pub fn build(plan: &mut Plan, house: &House, key: u32, front: &Wall) -> Option<u16> {
    let [from, to] = house.ell()?;
    let small = &house.small();
    let on = Frame {
        at: [FROM[0] + to + FROM[1], FROM[1] - DEEP - FROM[0], 0].map(|v| 1e-3 * f32::from(v)),
        turn: about(2, std::f32::consts::FRAC_PI_2),
    };
    let walls = small.walls();
    let [right, _, left, street] = &walls;
    let large = Opening {
        lights: Some([house.panes[0] + 1, house.panes[1]]),
        ..small.window(WIDE / 2, 1400, 9, house.panes)
    };
    let openings = [
        (right, Vec::new()),
        (
            left,
            vec![small.window(DEEP / 2, 800, 9, [2, house.panes[1]])],
        ),
        (street, vec![large]),
    ];
    let mut seats = platform(small, &walls);
    for (wall, openings) in &openings {
        if let Some(paint) = house.bricks {
            seats.extend(brick::skin(small, &[(*wall, &openings[..])], paint));
        }
        seats.extend(carpentry::outer(small, wall, openings));
        seats.extend(cladding::sheathing(small, wall, openings));
        seats.extend(cladding::corners(small, wall));
        if small.is_gabled(wall) {
            seats.extend(joinery::vent(small, wall));
        } else {
            seats.extend(cladding::eaves(small, wall));
        }
        for o in openings {
            let lights = o.lights.unwrap_or(house.panes);
            seats.extend(joinery::window(small, wall, o, lights));
            seats.extend(joinery::curtains(wall, o, house.cloth[0]));
        }
    }
    if house.shutters {
        seats.extend(joinery::shutters(small, street, &large));
    }
    seats.extend(carpentry::ceiling(small, right));
    seats.extend(carpentry::ridge(small, right));
    // Plasterboard, and skirting along it.
    let paint = house.walls[1];
    let (under, upon) = (-THIN - CLEAR, -CASING - CLEAR);
    for (wall, openings) in &openings {
        let (span, skirt) = if wall.is_side() {
            ([SIX, WIDE - SIX], under)
        } else {
            ([FACE, DEEP - THIN], upon)
        };
        Face {
            wall,
            doors: openings,
            d: SIX,
            span,
            skirt: [skirt; 2],
            paint,
        }
        .close(&mut seats);
    }
    let room = [[SIX, SIX], [DEEP, WIDE - SIX]];
    let sheets = cladding::sheets(room, [SHEET[0], (WIDE - 2 * SIX + 2) / 3], 0, &[]);
    let hung = |s| carpentry::flat(right, s, CEILING, THIN, Plasterboard).paint(WHITE);
    seats.extend(sheets.into_iter().map(hung));
    let by = FACE + CLEAR;
    let floor = [[by, by], [DEEP - THIN - CLEAR, WIDE - by]];
    let boards = cladding::sheets(floor, [2743, 136], 970, &[]);
    let laid = |s| carpentry::flat(right, s, DECK, LEVEL - DECK, Pine).paint(FLOOR);
    seats.extend(boards.into_iter().map(laid));

    let number = plan.lattice(on);
    plan.ground.push(number);
    plan.seats.extend(seats.into_iter().map(|s| s.on(number)));
    let mut lay = |frame: Frame, seats: Vec<Seat>| {
        let number = plan.lattice(frame);
        plan.seats.extend(seats.into_iter().map(|s| s.on(number)));
    };
    for (wall, openings) in &openings {
        let boards = cladding::siding(small, wall, openings).into_iter();
        let boards: Vec<_> = boards.map(|s| s.paint(house.siding)).collect();
        if !boards.is_empty() {
            lay(cladding::lapped(wall).on(&on), boards);
        }
    }
    for wall in [right, left] {
        for (frame, seats) in cladding::half(small, wall, &[]) {
            lay(frame.on(&on), seats);
        }
        let (slope, left) = (cladding::slope(wall).on(&on), wall.turn == 0);
        lay_metal(&mut lay, &slope, if left { DEEP - OUT } else { OUT }, left);
    }
    let slope = cladding::slope(front);
    lay_metal(&mut lay, &slope, from - OUT, true);
    lay_metal(&mut lay, &slope, to + OUT, false);

    // What is on the side of it that the front of the other house is.
    let mut way = house.openings()[0].clone();
    way.retain(|o| (from..to).contains(&o.along[0]));
    Face {
        wall: front,
        doors: &way,
        d: -THIN,
        span: [from + SIX, to - SIX],
        skirt: [under; 2],
        paint,
    }
    .close(&mut plan.seats);
    let middle = [(from + to) / 2, -DEEP / 2];
    plan.seats.extend(rooms::hanging(front, middle));
    things::study(plan, key, [from, to], front);
    Some(number)
}

/// Concrete below three sides, and joists from one side to the other.
fn platform(small: &House, walls: &[Wall; 4]) -> Vec<Seat> {
    let mut out = Vec::new();
    let joists = BASE + TWO;
    for wall in [&walls[0], &walls[2], &walls[3]] {
        let within = |by: i16| {
            let by = if wall.is_side() { by } else { 0 };
            [by, wall.long - by]
        };
        let [stem, sill, rim] = [200, SIX, TWO].map(within);
        out.extend(
            carpentry::parts(stem, 2)
                .map(|[a, long]| wall.seat([a, 0, 0], [long, 200, BASE], Concrete)),
        );
        for ([a, to], z, size) in [(sill, BASE, [SIX, TWO]), (rim, joists, [TWO, EIGHT])] {
            out.push(wall.seat([a, 0, z], [to - a, size[0], size[1]], Pine));
        }
    }
    let front = &walls[0];
    for a in carpentry::spaced(small.long).filter(|&a| a > 0) {
        let size = [TWO, small.deep - 2 * TWO, EIGHT];
        out.push(front.seat([a, TWO, joists], size, Pine));
    }
    let deck = cladding::sheets([[0, 0], [small.long, small.deep]], SHEET, 0, &[]);
    let z = joists + EIGHT;
    out.extend(
        deck.into_iter()
            .map(|s| carpentry::flat(front, s, z, DECK - z, Plywood)),
    );
    out
}

/// A sheet of metal along a valley, on the slope that lies so at its left or at its right. It
/// begins at the eaves and covers the ends of the shingles.
fn lay_metal(lay: &mut impl FnMut(Frame, Vec<Seat>), slope: &Frame, from: i16, left: bool) {
    let w = SIX + THIN + 3 * SHINGLES.thick;
    let up = (5 * i32::from(-OUT) + 3 * i32::from(w)) / 4;
    let steep = 1.25_f32.atan();
    let turn = if left {
        steep
    } else {
        std::f32::consts::PI - steep
    };
    let frame = Frame {
        at: [from, up as i16, w].map(|v| 1e-3 * f32::from(v)),
        turn: about(2, turn),
    };
    // So long is a way of which each of both horizontal parts is 1.
    let long = f32::from(WIDE / 2 + OUT) * (1. + 1.25 * 1.25_f32).sqrt();
    let at = [0, if left { 0 } else { -METAL[0] }, 0];
    let sheet = Seat::new(at, [long as i16, METAL[0], METAL[1]], Material::Steel);
    lay(frame.on(slope), vec![sheet]);
}
