//! A house of sticks, the way a carpenter builds it in North America: a
//! platform of joists on a low wall of concrete, walls of studs that stand on
//! it, and rafters on top. Sheets of plywood brace all of it, lapped boards and
//! shingles keep the rain out, and wool and plasterboard are within.
//!
//! Its pieces have the sizes that lumber and sheets are sold in. They are cut
//! to length around openings, and nailed.
use super::{about, goods, goods::Spot, Frame, Hall, Material, Plan, Seat, V3};

pub(super) mod carpentry;
pub(super) mod chimney;
mod cladding;
mod joinery;
mod porch;
mod rooms;
mod things;
mod yard;
use super::material::{CLEAN, ENAMEL};
use carpentry::{Opening, Wall};
use cladding::{around, sheets, Lap, Sheet};
pub use yard::{COVERS, HEDGES};
use Material::{Concrete, Pine, Plasterboard, Plywood, Shingle};

/// Length and depth, with the yard in front (m).
pub const SIZE: [f32; 2] = [8.64, 9.73];
pub const EAVES: f32 = 0.4;
pub const DEPTH: f32 = 1e-3 * GROUND as f32;
/// How high the ground is where it is level, as it is in the rooms.
const GROUND: i16 = 450;

/// What is painted how, on wood, on plasterboard, on iron and on wool.
const WHITE: u8 = 1;
const RED: u8 = 2;
const BLUE: u8 = 3;
const FLOOR: u8 = 4;
const STAIN: u8 = 5;
const SAGE: u8 = 2;
/// On wool that is woven: red, cream and blue.
const WOVEN: [u8; 3] = [1, 2, 3];

/// Dressed lumber: a two by four, six or eight is as thick as this and as wide
/// as those (mm).
const TWO: i16 = 38;
const FOUR: i16 = 89;
const SIX: i16 = 140;
const EIGHT: i16 = 184;
/// The longest that is worth carrying (mm).
const STOCK: i16 = 3660;
/// A sheet of plywood or plasterboard (mm). Three studs stand along its short
/// side, so that its edges are nailed.
const SHEET: [i16; 2] = [2440, 1220];
/// Thickness of the sheets in and on the walls, and of boards of trim (mm).
const THIN: i16 = 12;
const TRIM: i16 = 38;
const CASING: i16 = 14;

/// Outer faces of the studs: from, and how far to, in whole sheets.
const FROM: [i16; 2] = [50, 3580];
const LONG: i16 = 7 * SHEET[1];
const DEEP: i16 = 5 * SHEET[1];
/// Tops of the concrete, of the joists and the plywood on them, of the floor,
/// and of the plates on the walls.
const BASE: i16 = 800;
const DECK: i16 = BASE + TWO + EIGHT + 18;
const LEVEL: i16 = DECK + 19;
const TOP: i16 = DECK + 3 * TWO + 2353;
/// Undersides of the ceiling's sheets.
const CEILING: i16 = TOP - THIN;
/// Every opening ends at the same height.
const HEAD: i16 = row(22) - joinery::ABOVE;
/// The inner wall, from the kitchen's side.
const INNER: i16 = 4959;

/// Lapped boards begin below the sill, and an opening's trim ends with a row.
const SIDING: Lap = Lap {
    tall: 140,
    shows: 114,
    thick: 16,
};
const FIRST: i16 = BASE - 30;
const fn row(n: i16) -> i16 {
    FIRST + n * SIDING.shows
}
const SHINGLES: Lap = Lap {
    tall: 183,
    shows: 143,
    thick: 6,
};

/// The roof rises by three for every four, so it is a triangle of whole
/// numbers.
const RISE: f32 = 0.75;
const PITCH: f32 = 0.643_501_1;
/// How deep the rafters are notched over the plates, straight across them.
const NOTCH: i16 = 25;
/// How far the rafters reach beyond the walls, and the roof beyond its gables.
const TAIL: i16 = 250;
const RAKE: i16 = 200;

/// Half of the house along a slope, from the outer face of the studs.
const SLOPE: i16 = (DEEP / 2) * 5 / 4;

/// How high the underside of the rafters is over a place along a gable.
fn under(a: i16) -> f32 {
    let a = f32::from(a.min(DEEP - a));
    f32::from(TOP) - f32::from(NOTCH) * 1.25 + RISE * a
}

/// The four outer walls, from the front one on.
fn walls() -> [Wall; 4] {
    let [x, y] = FROM;
    [
        Wall::new([x, y], 0, LONG, SIX),
        Wall::new([x + LONG, y], 1, DEEP, SIX),
        Wall::new([x + LONG, y + DEEP], 2, LONG, SIX),
        Wall::new([x, y + DEEP], 3, DEEP, SIX),
    ]
}

fn openings() -> [Vec<Opening>; 4] {
    let window = |middle: i16, wide: i16, low: i16, lights| Opening {
        along: [middle - wide / 2, middle + wide / 2],
        up: [row(low), HEAD],
        lights: Some(lights),
    };
    // Below the gables.
    let small = || Opening {
        up: [row(28), row(36) - 95],
        ..window(DEEP / 2, 600, 28, [2, 2])
    };
    let door = Opening {
        along: [2920, 3980],
        up: [DECK, HEAD],
        lights: None,
    };
    [
        vec![
            window(1200, 1000, 9, [3, 2]),
            door,
            window(6990, 1000, 9, [3, 2]),
        ],
        vec![window(rooms::SINK, 1200, 12, [4, 2]), small()],
        vec![window(2290, 1000, 9, [3, 2]), window(6090, 1000, 9, [3, 2])],
        vec![window(4200, 1000, 9, [3, 2]), small()],
    ]
}

/// Build one on a lattice. The same key gives the same house.
pub fn house(key: u32, on: Frame) -> Plan {
    let (walls, openings) = (walls(), openings());
    let [front, right, back, left] = &walls;
    let inner = &Wall::new([FROM[0] + INNER, FROM[1]], 1, DEEP, FOUR);
    let doorway = &Opening {
        along: [900, 1940],
        up: [DECK, HEAD],
        lights: None,
    };
    let mut plan = Plan::new(on);
    // The rooms and what is above them, up to the rafters. Between the studs one
    // is still within, and in front of the siding no longer.
    let ([x, y], within) = (FROM, 60);
    plan.halls.push(Hall {
        frame: 0,
        from: [x + within, y + within, LEVEL],
        to: [x + LONG - within, y + DEEP - within, TOP],
        pitch: RISE,
    });
    let seats = &mut plan.seats;
    seats.extend(carpentry::platform(&walls));
    seats.extend(porch::steps(front));
    seats.extend(porch::frame(front));
    seats.extend(yard::path(front));
    let (posts, panels) = yard::fence(front);
    seats.extend(posts);
    for (wall, openings) in walls.iter().zip(&openings) {
        seats.extend(carpentry::outer(wall, openings));
        seats.extend(cladding::sheathing(wall, openings));
        seats.extend(cladding::corners(wall));
        if wall.corner == front.corner {
            let windows = openings.iter().filter(|o| o.lights.is_some());
            seats.extend(windows.flat_map(|o| joinery::shutters(wall, o)));
        }
        if wall.gabled() {
            seats.extend(joinery::vent(wall));
        } else {
            seats.extend(cladding::eaves(wall));
        }
        for o in openings {
            seats.extend(match o.lights {
                Some(lights) => joinery::window(wall, o, lights),
                None => joinery::door(wall, o),
            });
        }
    }
    seats.extend(joinery::blind(back, &openings[2][1]));
    seats.extend(joinery::curtains(front, &openings[0][0]));
    seats.extend(joinery::curtains(left, &openings[3][0]));
    rooms::bare(left, seats);
    seats.extend(rooms::pipes(left));
    seats.extend(carpentry::inner(inner, doorway));
    seats.extend(carpentry::ceiling(front));
    seats.extend(carpentry::ridge(front));
    seats.extend(joinery::doorway(inner, doorway));
    seats.extend(rooms::lining(&walls, &openings, inner, doorway));
    seats.extend(rooms::floor(&walls, &openings, inner, doorway));
    seats.extend(rooms::lamps(front));
    seats.extend(rooms::furniture(front, inner));
    seats.extend(rooms::sofa(back, LONG - 3300));
    seats.extend(rooms::sockets(front, right, back, inner));
    seats.extend(rooms::supplies(front));
    seats.extend(chimney::chimney(front));
    seats.extend(chimney::stove(front));
    let (pipe, lying, other) = chimney::pipes(front);
    seats.push(pipe);

    // What leans has lattices of its own.
    let mut lay = |frame: Frame, seats: Vec<Seat>| {
        let number = plan.lattice(frame);
        plan.seats.extend(seats.into_iter().map(|s| s.on(number)));
    };
    for (wall, openings) in walls.iter().zip(&openings) {
        let face = Frame {
            at: [0., -1e-3 * f32::from(THIN), 1e-3 * f32::from(FIRST)],
            turn: about(0, std::f32::consts::FRAC_PI_2),
        }
        .on(&wall.frame());
        let boards = cladding::siding(wall, openings);
        let boards = boards.into_iter().map(|s| s.paint(RED)).collect();
        lay(SIDING.frame(&face, 0, 0), boards);
    }
    lay(lying, vec![other]);
    for (frame, seats) in panels {
        lay(frame, seats);
    }
    let (frame, sheets) = rooms::leaning(left);
    lay(frame, sheets);
    for (frame, seats) in [true, false]
        .into_iter()
        .flat_map(|on| porch::roof(front, on))
    {
        lay(frame, seats);
    }
    let vent = chimney::vent();
    for (wall, holes) in [(front, &[][..]), (back, &[vent][..])] {
        let slope = Frame {
            at: [0., 0., 1e-3 * under(0)],
            turn: about(0, PITCH),
        }
        .on(&wall.frame());
        let mut timbers = carpentry::rafters();
        timbers.extend(cladding::deck(holes));
        lay(slope, timbers);
        let over = SHINGLES.frame(&slope, cladding::DRIP, SIX + THIN);
        let ends = [-RAKE - 15, LONG + RAKE + 15];
        let up = [cladding::DRIP, SLOPE + (SIX + THIN + 8) * 3 / 4];
        lay(over, cladding::shingles(ends, up, holes));
    }
    rooms::kitchen(&mut plan, right);
    rooms::island(&mut plan, right);
    things::kitchen(&mut plan, &walls, inner, &openings[1][0]);
    things::living(&mut plan, &walls, inner);
    things::work(&mut plan, front);
    things::books(&mut plan, key, inner);
    things::entrance(&mut plan, front, &openings[0][1]);
    plan
}
