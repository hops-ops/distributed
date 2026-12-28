//! What came from the rolling mill: trusses of angles with plates riveted between
//! them, purlins, sheets, the door on its rail, stairs, and a hoist under a beam.
use super::*;
use crate::masonry::{cross, V3};

/// The roof rises by one where it goes in by two.
pub(super) const PITCH: f32 = 0.5;
/// How high the tops of the rafters would be at the front of a wall.
const FOOT: i16 = EAVE + 128;
/// Edge of the angles of rafters, ties and purlins, and of those between them.
const ANGLE: i16 = 75;
const STRUT: i16 = 50;
/// Thickness of the plates.
const PLATE: i16 = 10;
/// Sheets: how wide they lie, and how deep their waves are.
const SHEETS: i16 = 20;
const VERGE: i16 = 120;
const WAVE: i16 = 19;
/// Where the trusses are along the building, by the backs of their angles.
const TRUSSES: [i16; 5] = [
    COLUMN + 90,
    BAY + 150,
    2 * BAY + 150,
    3 * BAY + 150,
    DEEP - COLUMN - 90,
];
/// Where the purlins lie, by how far in from the front of the wall.
const PURLINS: [i16; 5] = [120, 1130, 2200, 3250, 4380];

type Section = &'static [[f32; 3]];

/// An angle with one leg flat at the low or the high end of y, and the other at
/// either end of x.
const fn angle(y: bool, x: bool) -> [[f32; 3]; 4] {
    const T: f32 = 0.1;
    let leg = if x { [1. - T, 1.] } else { [0., T] };
    if y {
        [
            [0., leg[0], leg[1]],
            [1. - T, leg[0], leg[1]],
            [1. - T, 0., 1.],
            [1., 0., 1.],
        ]
    } else {
        [
            [0., 0., 1.],
            [T, 0., 1.],
            [T, leg[0], leg[1]],
            [1., leg[0], leg[1]],
        ]
    }
}
static ANGLES: [[[f32; 3]; 4]; 4] = [
    angle(false, false),
    angle(false, true),
    angle(true, false),
    angle(true, true),
];
static JOIST: [[f32; 3]; 6] = [
    [0., 0., 1.],
    [0.05, 0., 1.],
    [0.05, 0.46, 0.54],
    [0.95, 0.46, 0.54],
    [0.95, 0., 1.],
    [1., 0., 1.],
];
static CHANNEL: [[f32; 3]; 6] = [
    [0., 0., 1.],
    [0.06, 0., 1.],
    [0.06, 0., 0.14],
    [0.94, 0., 0.14],
    [0.94, 0., 1.],
    [1., 0., 1.],
];
/// Bent over the ridge.
static CAP: [[f32; 3]; 3] = [[0., 0., 0.04], [0.5, 0.96, 1.], [1., 0., 0.04]];

/// How many flat strips stand for a wave of a sheet, and how many waves it has.
const STRIPS: usize = 8;
const WAVES: usize = 8;
static SHEET: [[f32; 3]; STRIPS * WAVES + 1] = {
    const HIGH: [f32; STRIPS] = [1., 0.853_55, 0.5, 0.146_45, 0., 0.146_45, 0.5, 0.853_55];
    /// As thick as a sheet of 1.2 mm.
    const THIN: f32 = 0.063;
    let mut all = [[0.; 3]; STRIPS * WAVES + 1];
    let mut i = 0;
    while i < all.len() {
        let low = HIGH[i % STRIPS] * (1. - THIN);
        all[i] = [i as f32 / (STRIPS * WAVES) as f32, low, low + THIN];
        i += 1;
    }
    all
};

/// The turn that brings the z of a lattice to one direction and its y to another
/// one, which is square to it.
fn facing(y: V3, z: V3) -> [f32; 4] {
    let x = cross(y, z);
    // As a rotation matrix with these for its columns.
    let trace = x[0] + y[1] + z[2];
    let [a, b, c, d] = [
        1. + x[0] - y[1] - z[2],
        1. - x[0] + y[1] - z[2],
        1. - x[0] - y[1] + z[2],
        1. + trace,
    ];
    let most = a.max(b).max(c).max(d);
    let [p, q, r] = [y[2] - z[1], z[0] - x[2], x[1] - y[0]];
    let [u, v, w] = [y[0] + x[1], z[0] + x[2], z[1] + y[2]];
    let turn = if most == d {
        [p, q, r, d]
    } else if most == a {
        [a, u, v, p]
    } else if most == b {
        [u, b, w, q]
    } else {
        [v, w, c, r]
    };
    let long = 2. * most.sqrt();
    turn.map(|v| v / long)
}

/// How high the undersides of the sheets are so far in.
pub(super) fn under(deep: i16) -> i16 {
    FOOT + 84 + deep / 2
}

/// How far up the slope something is that is so far in.
fn up(deep: i16) -> i16 {
    (f32::from(deep) * 1f32.hypot(PITCH)).round() as i16
}

/// One side of the roof.
struct Slope {
    /// Its lattice: out of it, along it, and up. `turn` tells which way it runs
    /// along the building.
    frame: u16,
    turn: i16,
    /// The one of the purlins: to the left, out of it, and along the building.
    purlins: u16,
}

impl Slope {
    /// Something between two places along the building.
    fn space(&self, along: Span, out: Span, up: Span) -> Space {
        let [a, b] = along.map(|v| self.turn * v);
        [[out[0], a.min(b), up[0]], [out[1], a.max(b), up[1]]]
    }

    /// An angle whose back is toward the back of the building, with its other leg
    /// at its top.
    fn angle(&self) -> Section {
        &ANGLES[if self.turn > 0 { 3 } else { 1 }]
    }
}

/// Something rolled, on a lattice whose z runs along it.
fn rolled(works: &mut Works, frame: u16, space: Space, section: Section, paint: u8) -> &mut Seat {
    let seat = works.lay(space, Steel);
    (seat.frame, seat.paint, seat.form) = (frame, paint, Form::Rolled(section));
    // It is as strong as it is deep, and breaks across.
    let grid = [1, 1, seat.grid[2]];
    *seat = Seat {
        grid,
        cells: super::super::Cells::full(usize::from(grid[2])),
        ..*seat
    };
    seat
}

/// The lattices of both sides, up from the foot of the rafters.
fn slopes(works: &mut Works) -> [Slope; 2] {
    let long = 1f32.hypot(PITCH);
    let [cos, sin] = [1. / long, PITCH / long];
    [1., -1.].map(|side| {
        let foot = if side > 0. {
            0.
        } else {
            f32::from(LONG) * 1e-3
        };
        let at = [foot, 0., f32::from(FOOT) * 1e-3];
        let (rise, out) = ([side * cos, 0., sin], [-side * sin, 0., cos]);
        let mut lattice = |turn| works.plan.lattice(Frame { at, turn });
        Slope {
            frame: lattice(facing([0., -side, 0.], rise)),
            turn: -side as i16,
            purlins: lattice(facing(out, [0., 1., 0.])),
        }
    })
}

/// A plate that lies on a slope or stands in a truss.
fn plate(works: &mut Works, frame: u16, space: Space) {
    let seat = works.lay(space, Steel);
    (seat.frame, seat.paint) = (frame, LEAD);
}

/// An angle between two nodes of a truss, by how far in and up they are.
fn strut(works: &mut Works, back: i16, [from, to]: [[f32; 2]; 2]) {
    let way = [to[0] - from[0], to[1] - from[1]];
    let long = way[0].hypot(way[1]);
    let way = way.map(|v| v / long);
    let frame = works.plan.lattice(Frame {
        at: [
            from[0] * 1e-3,
            f32::from(back + PLATE) * 1e-3,
            from[1] * 1e-3,
        ],
        turn: facing([0., 1., 0.], [way[0], 0., way[1]]),
    });
    const CLEAR: i16 = 70;
    let half = STRUT / 2;
    let ends = [CLEAR, long as i16 - CLEAR];
    let space = [[-half, 0, ends[0]], [half, STRUT, ends[1]]];
    rolled(works, frame, space, &ANGLES[0], LEAD);
}

/// A truss: rafters and a tie, and slim angles between them. Plates are riveted
/// to the back of the former, and the latter to these.
fn truss(works: &mut Works, slopes: &[Slope; 2], back: i16) {
    let deep = [back - ANGLE, back];
    let plates = [back, back + PLATE];
    let middle = f32::from(LONG) / 2.;
    let level = f32::from(EAVE + 12);
    // Nodes of one half, on the middles of the angles.
    let half = 0.5 * f32::from(ANGLE);
    let rafter = |x: f32| [x, f32::from(FOOT) + PITCH * x - half * 1f32.hypot(PITCH)];
    let tie = |x: f32| [x, level + half];
    let [q, m, r] = [PURLINS[1], PURLINS[2], PURLINS[3]].map(|x| rafter(f32::from(x)));
    let [p, n] = [tie(1500.), tie(2900.)];
    let top = rafter(middle);
    let between = [n, top].map(|v| v.map(|v| 0.5 * v));
    let between = [between[0][0] + between[1][0], between[0][1] + between[1][1]];
    let lie = works.plan.lattice(Frame {
        at: [0., 0., 0.],
        turn: facing([0., 1., 0.], [1., 0., 0.]),
    });
    let z = [EAVE + 12, EAVE + 12 + ANGLE];
    // On this lattice x points down.
    let cuts = [80, 2900, LONG - 2900, LONG - 80];
    for x in cuts.windows(2) {
        let space = [[-z[1], deep[0], x[0]], [-z[0], deep[1], x[1]]];
        rolled(works, lie, space, &ANGLES[3], LEAD);
    }
    for (slope, side) in slopes.iter().zip([1., -1.]) {
        let at = |[x, z]: [f32; 2]| [if side > 0. { x } else { f32::from(LONG) - x }, z];
        // In lengths from node to node.
        let nodes = [up(60), up(PURLINS[1]), up(PURLINS[2]), up(PURLINS[3])];
        for (i, &from) in nodes.iter().enumerate() {
            let to = nodes.get(i + 1).copied().unwrap_or(up(LONG / 2) - 40);
            let space = slope.space(deep, [-ANGLE, 0], [from, to]);
            rolled(works, slope.frame, space, slope.angle(), LEAD);
        }
        for ends in [
            [q, p],
            [p, m],
            [m, n],
            [n, between],
            [between, top],
            [m, between],
            [between, r],
        ] {
            strut(works, back, ends.map(at));
        }
        // Where it lies on the wall.
        let foot = if side > 0. {
            [20, 280]
        } else {
            [LONG - 280, LONG - 20]
        };
        plate(
            works,
            0,
            [[foot[0], back - 90, EAVE], [foot[1], back + 60, EAVE + 12]],
        );
        let heel = if side > 0. {
            [90, 520]
        } else {
            [LONG - 520, LONG - 90]
        };
        plate(
            works,
            0,
            [
                [heel[0], plates[0], EAVE + 12],
                [heel[1], plates[1], EAVE + 250],
            ],
        );
        for ([x, _], [low, high]) in [(p, [0, 190]), (n, [0, 210])] {
            let [x, _] = at([x, 0.]);
            let x = x as i16;
            plate(
                works,
                0,
                [
                    [x - 150, plates[0], EAVE + 12 + low],
                    [x + 150, plates[1], EAVE + 12 + high],
                ],
            );
        }
        for x in [PURLINS[1], PURLINS[2], PURLINS[3]] {
            let space = slope.space(plates, [-220, -6], [up(x) - 140, up(x) + 110]);
            plate(works, slope.frame, space);
        }
        let [x, z] = at(between).map(|v| v as i16);
        plate(
            works,
            0,
            [[x - 110, plates[0], z - 110], [x + 110, plates[1], z + 110]],
        );
    }
    let z = FOOT + LONG / 4;
    let [a, b] = [LONG / 2 - 210, LONG / 2 + 210];
    plate(works, 0, [[a, plates[0], z - 380], [b, plates[1], z - 115]]);
}

pub fn roof(works: &mut Works, key: u32) {
    let slopes = slopes(works);
    for back in TRUSSES {
        truss(works, &slopes, back);
    }
    let mut ends = TRUSSES.map(|y| y - ANGLE / 2);
    (ends[0], ends[4]) = (WALL[1] + 12, DEEP - WALL[1] - 12);
    for slope in &slopes {
        for x in PURLINS.map(|x| slope.turn * up(x)) {
            for y in ends.windows(2) {
                let half = ANGLE / 2;
                let space = [[x - half, 0, y[0]], [x + half + 1, ANGLE, y[1]]];
                rolled(works, slope.purlins, space, &ANGLES[0], LEAD);
            }
        }
        sheets(works, slope, key);
    }
    cap(works);
    // Blocks between the feet of the rafters, up to the sheets.
    for on in [LEFT, RIGHT] {
        let taken = TRUSSES.map(|y| if on.turn == 1 { y } else { DEEP - y });
        let mut at = 250;
        let mut taken = taken.to_vec();
        taken.sort_unstable();
        for y in taken.into_iter().chain([DEEP - 160]) {
            let ends = [at, y - 95];
            if ends[1] - ends[0] > 200 {
                row(works, on, ends, at, [EAVE, EAVE + 190]);
            }
            at = y + 95;
        }
    }
}

/// Two rows of sheets. Some rusted through where water stands between two, one
/// slid down, and some are gone.
fn sheets(works: &mut Works, slope: &Slope, key: u32) {
    let end = |i: i16| {
        let all = i32::from(DEEP + 2 * VERGE) * i32::from(i) / i32::from(SHEETS);
        all as i16 - VERGE
    };
    for (row, reach) in [[up(-220), 2560], [2410, up(LONG / 2) - 25]]
        .into_iter()
        .enumerate()
    {
        for i in 0..SHEETS {
            let own = key ^ (i as u32 * 8 + row as u32 * 2 + u32::from(slope.turn > 0));
            let luck = roll(own, 0x77);
            if luck < 0.03 {
                continue;
            }
            let out = [0, WAVE].map(|v| ANGLE + v + 2 * row as i16);
            let space = slope.space([end(i), end(i + 1)], out, reach);
            let [lo, hi] = space;
            let size = std::array::from_fn(|k| hi[k] - lo[k]);
            let grid = [1, WAVES as u8, (size[2] / 100) as u8];
            let mut seat = Seat::of(lo, size, grid, Steel);
            (seat.frame, seat.paint, seat.form) = (slope.frame, ZINC, Form::Rolled(&SHEET));
            if luck > 0.72 {
                holes(&mut seat, own);
            }
            works.plan.seats.push(seat);
        }
    }
}

/// The storm took one, and it came down inside.
pub fn fallen(works: &mut Works) {
    let (sin, cos) = 0.62f32.sin_cos();
    let frame = works.plan.lattice(Frame {
        at: [5250, 5300, FLOOR].map(|v| f32::from(v) * 1e-3),
        turn: facing([-sin, cos, 0.], [cos, sin, 0.]),
    });
    let wide = (DEEP + 2 * VERGE) / SHEETS;
    // On this lattice x points down or up, and it lies on its waves.
    let up = cross([-sin, cos, 0.], [cos, sin, 0.])[2];
    let low = if up > 0. { 0 } else { -WAVE };
    let grid = [1, WAVES as u8, 25];
    let mut seat = Seat::of([low, -wide / 2, -1250], [WAVE, wide, 2500], grid, Steel);
    (seat.frame, seat.paint, seat.form) = (frame, ZINC, Form::Rolled(&SHEET));
    holes(&mut seat, 5);
    works.plan.seats.push(seat);
}

/// Bent sheets over the ridge.
fn cap(works: &mut Works) {
    let z = under(LONG / 2) + 50 - 100;
    let frame = works.plan.lattice(Frame {
        at: [LONG / 2, 0, z].map(|v| f32::from(v) * 1e-3),
        turn: facing([1., 0., 0.], [0., -1., 0.]),
    });
    let long = (DEEP + 2 * VERGE) / 10;
    for i in 0..10 {
        let y = -(DEEP + VERGE) + i * long;
        rolled(
            works,
            frame,
            [[0, -215, y], [108, 215, y + long]],
            &CAP,
            ZINC,
        );
    }
}

/// Sheets on a frame that hangs from a rail and was pushed half open.
pub fn door(works: &mut Works) {
    let rail = works.plan.lattice(Frame {
        at: [0.; 3],
        turn: facing([0., 0., 1.], [1., 0., 0.]),
    });
    let up = [LINTEL + 30, LINTEL + 130];
    for x in [[COLUMN, 3050], [3050, 6000]] {
        rolled(
            works,
            rail,
            [[-150, up[0], x[0]], [-90, up[1], x[1]]],
            &JOIST,
            LEAD,
        );
    }
    for x in [420, 1700, BAY + 150, LONG / 2, 2 * BAY + 150] {
        // Those in front of the concrete are below what keeps the rain off.
        let block = x < BAY;
        let deep = if block { WALL[0] } else { 0 };
        let top = if block { 280 } else { 200 };
        let space = [[x - 30, -150, up[1]], [x + 30, deep, LINTEL + top]];
        works.lay(space, Steel).paint = LEAD;
    }
    let leaf = [1150, 3950];
    let high = [FLOOR + 15, up[0] - 60];
    let frame = |works: &mut Works, along: Span, z: Span| {
        let seat = works.lay(FRONT.space(along, [-136, -128], z), Steel);
        seat.paint = GREEN;
    };
    let wide = 60;
    let middle = (high[0] + high[1]) / 2;
    for z in [high[0], middle, high[1] - wide] {
        frame(works, leaf, [z, z + wide]);
    }
    for x in [leaf[0], leaf[1] - wide] {
        for z in [[high[0] + wide, middle], [middle + wide, high[1] - wide]] {
            frame(works, [x, x + wide], z);
        }
    }
    for x in [leaf[0] + 350, leaf[1] - 350] {
        let space = FRONT.space([x - 40, x + 40], [-136, -104], [high[1], up[0]]);
        works.lay(space, Steel).paint = LEAD;
    }
    let on = works.plan.lattice(Frame {
        at: [0.; 3],
        turn: facing([1., 0., 0.], [0., 0., 1.]),
    });
    let wide = (leaf[1] - leaf[0]) / 5;
    for i in 0..5 {
        let y = leaf[0] + i * wide;
        let grid = [1, WAVES as u8, ((high[1] - high[0]) / 100) as u8];
        // On this lattice x points out of the wall.
        let mut seat = Seat::of(
            [136, y, high[0]],
            [WAVE, wide, high[1] - high[0]],
            grid,
            Steel,
        );
        (seat.frame, seat.paint, seat.form) = (on, GREEN, Form::Rolled(&SHEET));
        works.plan.seats.push(seat);
    }
}

/// Plates between two channels, up to the loft.
pub fn stairs(works: &mut Works) {
    const STEPS: i16 = 14;
    const GOING: i16 = 205;
    let top = DEEP - COLUMN - BAY;
    let x = [LONG - COLUMN - 960, LONG - COLUMN - 160];
    let rise = f32::from(LOFT - FLOOR) / f32::from(STEPS);
    let level = |i: i16| FLOOR + (rise * f32::from(i)).round() as i16;
    for i in 1..STEPS {
        let y = top - (STEPS - i) * GOING;
        let tread = [[x[0], y, level(i) - 40], [x[1], y + GOING, level(i)]];
        works.lay(tread, Steel).paint = LEAD;
    }
    let y = top - (STEPS - 1) * GOING;
    for x in [x[0], x[1] - 60] {
        let leg = [[x, y + 40, FLOOR], [x + 60, y + 160, level(1) - 40]];
        works.lay(leg, Steel).paint = LEAD;
    }
    let going = f32::from(GOING);
    let long = going.hypot(rise);
    let way = [0., going / long, rise / long];
    let out = [0., -way[2], way[1]];
    for (x, side) in [(x[0], 0), (x[1], 1)] {
        let at = [x, y, level(1) - 20].map(|v| f32::from(v) * 1e-3);
        let frame = works.plan.lattice(Frame {
            at,
            turn: facing(out, way),
        });
        // On this lattice x points to the right.
        let across = if side == 0 { [-55, 0] } else { [0, 55] };
        let length = (long * f32::from(STEPS - 1)) as i16;
        let space = [[across[0], -90, 60], [across[1], 90, length - 40]];
        rolled(works, frame, space, &CHANNEL, LEAD);
    }
    // A railing along the edge of the loft.
    let posts: Vec<i16> = (0..6).map(|i| COLUMN + 40 + i * 1370).collect();
    let deep = [top + 30, top + 70];
    for &x in &posts {
        let post = [[x, deep[0], LOFT], [x + 40, deep[1], LOFT + 1000]];
        works.lay(post, Steel).paint = LEAD;
    }
    for z in [LOFT + 480, LOFT + 960] {
        for x in posts.windows(2) {
            let rail = [[x[0] + 40, deep[0], z], [x[1], deep[1], z + 40]];
            works.lay(rail, Steel).paint = LEAD;
        }
    }
}

/// A joist below the trusses, for a hoist that runs along it.
pub fn hoist(works: &mut Works) {
    let along = works.plan.lattice(Frame {
        at: [LONG / 2, 0, EAVE + 12].map(|v| f32::from(v) * 1e-3),
        turn: facing([0., 0., 1.], [0., 1., 0.]),
    });
    let mut ends = TRUSSES.map(|y| y - ANGLE / 2);
    ends[0] -= 60;
    for y in ends[..4].windows(2) {
        rolled(
            works,
            along,
            [[-50, -200, y[0]], [50, 0, y[1]]],
            &JOIST,
            LEAD,
        );
    }
}

/// Rust eats a sheet where another one covers it, and at its nails.
fn holes(seat: &mut Seat, key: u32) {
    let [_, wide, long] = seat.grid;
    for n in 0..1 + (3. * roll(key, 1)) as u32 {
        let at = [
            roll(key, 10 + n) * f32::from(wide),
            // Most are close to one of its ends.
            roll(key, 20 + n).powi(3) * f32::from(long),
        ];
        let size = 0.8 + 1.4 * roll(key, 30 + n);
        for i in 0..seat.volume() {
            let v = seat.voxel(i);
            let off = [1, 2].map(|k| f32::from(v[k]) + 0.5 - at[k - 1]);
            if off[0].hypot(off[1]) < size {
                seat.cells.take(i);
            }
        }
    }
}
