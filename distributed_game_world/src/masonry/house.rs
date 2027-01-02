//! A house of sticks, the way a carpenter builds it in North America: a
//! platform of joists on a low wall of concrete, walls of studs that stand on
//! it, and rafters on top. Sheets of plywood brace all of it, lapped boards and
//! shingles keep the rain out, and wool and plasterboard are within.
//!
//! Its pieces have the sizes that lumber and sheets are sold in. They are cut
//! to length around openings, and nailed.
use super::{about, goods, goods::Spot, Form, Frame, Hall, Material, Plan, Seat, V3};

mod brick;
pub(super) mod carpentry;
pub(super) mod chimney;
pub(super) mod cladding;
mod design;
mod ell;
mod gutters;
pub(super) mod joinery;
mod porch;
mod rooms;
mod things;
mod upstairs;
mod yard;
use super::material::{CLEAN, ENAMEL};
use carpentry::{Opening, Wall};
use cladding::{around, sheets, Lap, Sheet};
pub use design::House;
use design::{Corner, FROM};
use Material::{Concrete, Pine, Plasterboard, Plywood, Shingle};

pub const EAVES: f32 = 0.4;
pub const DEPTH: f32 = 1e-3 * GROUND as f32;
/// How high the ground is where it is level, as it is in the rooms.
const GROUND: i16 = 450;

/// What is painted how, on wood.
const WHITE: u8 = 1;
const FLOOR: u8 = 4;
const STAIN: u8 = 5;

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
/// How much higher a second storey stands than the first one. Its siding goes on with whole
/// rows, so its openings end with one too.
const STOREY: i16 = 24 * SIDING.shows;
/// Below a second storey what only covers a wall is this much shorter. It would carry that.
const CLEAR: i16 = 2;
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
/// How high their undersides are over the outer face of the studs.
const FEET: f32 = TOP as f32 - NOTCH as f32 * 1.25;
/// How far the rafters reach beyond the walls, and the roof beyond its gables.
const TAIL: i16 = 250;
const RAKE: i16 = 200;

/// Build one on a lattice. The key only decides what does not matter to anybody else.
pub fn build(house: &House, key: u32, on: Frame) -> Plan {
    let (walls, openings) = (house.walls(), house.openings());
    let [front, right, back, left] = &walls;
    // Outer walls and what is open in them, a storey at a time. The roof is on the last one.
    let mut storeys = vec![(walls, openings.clone())];
    if house.lift() > 0 {
        storeys.push((walls.map(Wall::raised), house.above()));
    }
    let (top, highest) = storeys.last_mut().expect("there is always one");
    let top = *top;
    for side in [1, 3] {
        highest[side].push(house.gable());
    }
    let outer: Vec<_> = storeys.iter().flat_map(|(w, o)| w.iter().zip(o)).collect();
    let within = house.within();
    let door = &house.door();
    // All of it is laid with the kitchen at the right.
    let mut plan = Plan::new(Frame::level([0.; 3]));
    // The rooms and what is above them, up to the rafters. Between the studs one
    // is still within, and in front of the siding no longer.
    let ([x, y], far) = (FROM, 60);
    let ahead = house.ell().map(|[from, to]| {
        let out = y - ell::DEEP + far;
        [[x + from + far, out], [x + to - far, y + far]]
    });
    plan.halls.push(Hall {
        frame: 0,
        from: [x + far, y + far, LEVEL],
        to: [
            x + house.long - far,
            y + house.deep - far,
            TOP + house.lift(),
        ],
        pitch: RISE,
        between: (house.lift() > 0).then_some([CEILING, LEVEL + STOREY]),
        ahead,
    });
    let seats = &mut plan.seats;
    seats.extend(carpentry::platform(house, &walls));
    seats.extend(porch::steps(house, front, door));
    seats.extend(porch::frame(house, front, door));
    seats.extend(yard::path(house, front));
    let (posts, panels) = if house.fenced {
        yard::fence(house, front)
    } else {
        Default::default()
    };
    seats.extend(posts);
    if let Some(paint) = house.bricks {
        for side in 0..4 {
            let side: Vec<_> = storeys
                .iter()
                .map(|(w, o)| (&w[side], &o[side][..]))
                .collect();
            if house.is_brick(side[0].0) {
                seats.extend(brick::skin(house, &side, paint));
            }
        }
    }
    for &(wall, openings) in &outer {
        seats.extend(carpentry::outer(house, wall, openings));
        seats.extend(cladding::sheathing(house, wall, openings));
        seats.extend(cladding::corners(house, wall));
        if house.shutters && wall.corner == front.corner {
            let windows = openings.iter().filter(|o| o.lights.is_some());
            seats.extend(windows.flat_map(|o| joinery::shutters(house, wall, o)));
        }
        if house.is_gabled(wall) {
            seats.extend(joinery::vent(house, wall));
        } else if house.is_top(wall) {
            seats.extend(cladding::eaves(house, wall));
        }
        for o in openings {
            seats.extend(match o.lights {
                Some(lights) => joinery::window(house, wall, o, lights),
                None if o.along == door.along => joinery::door(house, wall, o),
                None => joinery::doorway(wall, o),
            });
        }
    }
    // Curtains but in the kitchen, and a blind behind a sofa or an armchair.
    seats.extend(joinery::blind(back, &openings[2][1]));
    let reads = house.dines && house.wing == 0;
    let below = |wall: usize| openings[wall].iter().filter(|o| o.up[1] == HEAD);
    let curtains = |wall: usize, o| joinery::curtains(&walls[wall], o, house.cloth[0]);
    let front_ones = below(0).filter(|o| o.lights.is_some() && o.along[1] < house.inner);
    seats.extend(front_ones.flat_map(|o| curtains(0, o)));
    seats.extend(below(3).flat_map(|o| match reads {
        true => joinery::blind(left, o),
        false => curtains(3, o),
    }));
    if house.corner == Corner::Work {
        rooms::bare(left, seats);
        seats.extend(rooms::pipes(left));
        seats.extend(rooms::supplies(house, front));
    }
    for (wall, doorway) in &within {
        seats.extend(carpentry::inner(wall, std::slice::from_ref(doorway)));
        seats.extend(joinery::doorway(wall, doorway));
    }
    seats.extend(carpentry::ceiling(house, &top[0]));
    seats.extend(carpentry::ridge(house, &top[0]));
    seats.extend(rooms::lining(house, &walls, &openings, &within));
    seats.extend(rooms::floor(house, &walls, &openings, &within));
    seats.extend(rooms::lamps(house, front));
    seats.extend(rooms::furniture(house, front));
    let (beside, shelves) = (&house.before_kitchen(), [house.shelves(), rooms::SHELVES]);
    seats.extend(rooms::shelves(beside, shelves));
    let sofa = house.long - house.inner + 1659;
    seats.extend(rooms::sofa(back, sofa, 2, house.cloth));
    seats.extend(rooms::sockets(house, &walls));
    seats.extend(chimney::chimney(house, front));
    seats.extend(chimney::stove(house, front));
    let (pipe, lying, other) = chimney::pipes(house, front);
    seats.push(pipe);

    // What leans has lattices of its own.
    let mut lay = |frame: Frame, seats: Vec<Seat>| {
        let number = plan.lattice(frame);
        plan.seats.extend(seats.into_iter().map(|s| s.on(number)));
    };
    for (wall, openings) in outer {
        let boards = cladding::siding(house, wall, openings).into_iter();
        let boards: Vec<_> = boards.map(|s| s.paint(house.siding)).collect();
        if !boards.is_empty() {
            lay(cladding::lapped(wall), boards);
        }
    }
    lay(lying, vec![other]);
    for (frame, seats) in panels {
        lay(frame, seats);
    }
    if house.corner == Corner::Work {
        let (frame, sheets) = rooms::leaning(left);
        lay(frame, sheets);
    }
    let shingled = |all: Vec<Seat>| -> Vec<Seat> {
        let paint = |s: Seat| match s.material {
            Shingle => s.paint(house.roof),
            _ => s,
        };
        all.into_iter().map(paint).collect()
    };
    if house.porch {
        for (frame, seats) in [true, false]
            .into_iter()
            .flat_map(|on| porch::roof(house, front, door, on))
        {
            lay(frame, shingled(seats));
        }
    }
    let vent = chimney::vent(house);
    for (wall, holes) in [(&top[0], &[][..]), (&top[2], &[vent][..])] {
        for (frame, seats) in cladding::half(house, wall, holes) {
            lay(frame, seats);
        }
    }
    let ahead = ell::build(&mut plan, house, key, front);
    rooms::kitchen(&mut plan, house, right);
    things::kitchen(&mut plan, house, &walls, &openings[1][0]);
    things::living(&mut plan, house, &walls);
    things::corner(&mut plan, house, &walls);
    if house.wing > 0 {
        things::bedroom(&mut plan, house, &walls);
    }
    things::books(&mut plan, key, beside, shelves);
    things::entrance(&mut plan, house, front, door);
    if house.lift() > 0 {
        upstairs::build(&mut plan, house, &walls, &storeys[1].1);
    }
    for side in [0, 2] {
        gutters::hang(&mut plan, house, &top[side], 0);
        if let Some(on) = ahead {
            let small = house.small();
            gutters::hang(&mut plan, &small, &small.walls()[side], on);
        }
    }
    if house.mirrored {
        plan.mirror(FROM[0] * 2 + house.long);
    }
    plan.moved(&on)
}
