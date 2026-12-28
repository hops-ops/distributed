//! A Doric temple in ruins: a room within a ring of columns, on three steps and
//! below a roof of timber and tiles. One column of a flank fell long ago, and
//! what it carried with it.
//!
//! The first lattice begins at a corner of the entablature. The frieze sets all
//! places along it: every second triglyph is above a column, and the last one
//! is at the corner. So the columns stand closer there, as they do in Greece.
use super::{roll, Form, Frame, Hall, Material, Plan, Seat, V3};
use Material::{Limestone, Marble, Oak, Tile};

/// Lower diameter of a column (mm). Its height is five and a half of these.
const WIDE: i16 = 800;
const HIGH: i16 = WIDE / 2 * 11;
/// Width of a triglyph, and from one to the next.
const BARS: i16 = 372;
const STEP: i16 = 930;
/// Columns along the front and along a flank.
const FRONT: i16 = 6;
const FLANK: i16 = 7;
/// What the entablature measures.
const LONG: [i16; 2] = [along(FRONT - 1) + BARS / 2, along(FLANK - 1) + BARS / 2];
/// Half of its depth.
const HALF: i16 = 370;

/// How high a step is and how wide, and how far the floor reaches out from
/// below the entablature.
const RISE: i16 = 280;
const TREAD: i16 = 390;
const LEDGE: i16 = 100;
/// The highest ground, and the floor.
const GRASS: i16 = 400;
const FLOOR: i16 = GRASS + 3 * RISE;
/// Top of what is paved beside it, clear of the ground.
const PAVING: i16 = GRASS + 60;
/// The feet of the entablature, its frieze and its cornice.
const BEAM: i16 = FLOOR + HIGH;
const FRIEZE: i16 = BEAM + 560;
const CORNICE: i16 = FRIEZE + 560;
/// A band on top of the beams and another one on the frieze.
const BAND: i16 = 60;
/// How high the cornice is, and how far it stands out.
const CROWN: i16 = 220;
const OUT: i16 = 300;
const ROOF: i16 = CORNICE + CROWN;

/// So far in the cornice of a flank reaches, and a gable begins.
const EDGE: i16 = 400;

/// So far in the frame of the roof reaches along a flank. From there on all
/// joints of the cornice and the roof are, so that nothing lies across one of
/// what bears it, and between two of the plates below the cornice.
const RIM: i16 = BARS + 46 + STEP / 2;

/// How much the roof rises, and how thick is what frames it.
const PITCH: f32 = 0.25;
const RAKE: i16 = 200;
/// How high the rafters begin in it.
const FOOT: i16 = 5;
/// How much thinner a tile is at its upper end (mm).
const LEAN: f32 = 18.;

/// The outer wall of the room: from which axis to which, and its thickness.
const WALL: i16 = 370;
const ROOM: [[i16; 2]; 2] = [
    [along(1) - WALL / 2, along(1) - WALL / 2],
    [along(FRONT - 2) + WALL / 2, along(FLANK - 2) + WALL / 2],
];
/// How long its stones are.
const ASHLAR: i16 = 1240;
/// Across which axis the wall with the door stands.
const DOOR: i16 = along(2);
const GATE: i16 = 1860;

/// Where the column stood that fell to the right. Its lowest drum still does.
const LOST: i16 = along(2);
/// How far in the back of a gable is.
const GABLE: i16 = 400;

/// Beside the steps there lies a pavement.
const PAVED: i16 = 1860;

/// Length and depth (m).
pub const SIZE: [f32; 2] = [
    (LONG[0] + 2 * STEPS + PAVED) as f32 * 1e-3,
    (LONG[1] + 2 * STEPS) as f32 * 1e-3,
];
pub const EAVES: f32 = 0.;
pub const DEPTH: f32 = GRASS as f32 * 1e-3;
const STEPS: i16 = LEDGE + 2 * TREAD;

/// The middle of the triglyph above a column.
const fn along(column: i16) -> i16 {
    BARS / 2 + 2 * STEP * column
}

/// Drums of a column. It grows thinner toward the top, and more so the higher
/// it gets, which makes it swell a little.
const DRUMS: usize = 8;
static SHAFT: [[[f32; 2]; 2]; DRUMS] = {
    let mut all = [[[0., 1.], [1., 1.]]; DRUMS];
    let mut i = 0;
    while i < DRUMS {
        all[i][1][1] = thin(i + 1) / thin(i);
        i += 1;
    }
    all
};
/// How wide a shaft still is on top of some of its drums.
const fn thin(drums: usize) -> f32 {
    let up = drums as f32 / DRUMS as f32;
    1. - 0.13 * up - 0.09 * up * up
}

/// The cushion below the plate of a capital: three rings, then a side that is
/// almost straight and turns in below the plate.
static CUSHION: [[f32; 2]; 17] = [
    [0., 0.735],
    [0.05, 0.735],
    [0.06, 0.752],
    [0.10, 0.752],
    [0.11, 0.742],
    [0.13, 0.742],
    [0.14, 0.770],
    [0.18, 0.770],
    [0.19, 0.758],
    [0.21, 0.758],
    [0.40, 0.840],
    [0.58, 0.913],
    [0.74, 0.968],
    [0.84, 0.991],
    [0.91, 1.],
    [0.96, 0.995],
    [1., 0.970],
];
const PILLOW: i16 = 210;
const PLATE: i16 = 150;

/// Where stones of about this length part between two ends, if one of the
/// joints is at `on`.
fn cuts([from, to]: [i16; 2], on: i16, long: i16) -> impl Iterator<Item = [i16; 2]> {
    // Nobody lays a sliver at an end.
    let least = long / 3;
    let joints = (from + 1..to).filter(move |v| (v - on).rem_euclid(long) == 0);
    let joints = joints.filter(move |v| (from + least..=to - least).contains(v));
    let ends: Vec<_> = [from].into_iter().chain(joints).chain([to]).collect();
    (1..ends.len()).map(move |i| [ends[i - 1], ends[i]])
}

type Rect = [[i16; 2]; 2];

fn grown([from, to]: Rect, by: i16) -> Rect {
    [from.map(|v| v - by), to.map(|v| v + by)]
}

struct Site {
    plan: Plan,
    key: u32,
}

impl Site {
    /// A random number of a piece that is added next.
    fn roll(&self, k: u32) -> f32 {
        roll(self.key ^ self.plan.seats.len() as u32, k)
    }

    /// Whether something at a point of a seat came down with the lost column.
    /// The hole reaches `more` to both sides (mm), and up to the ridge.
    fn fell(&self, seat: &Seat, point: V3, more: f32) -> bool {
        let frames = &self.plan.frames;
        let p = frames[usize::from(seat.frame)].place(point);
        let [x, y, z] = frames[0].find(p).map(|v| v * 1e3);
        let above = z - f32::from(BEAM);
        let reach = if above < 0. {
            f32::from(STEP)
        } else {
            f32::from(2 * STEP - BARS / 2) + 0.2 * above + more
        };
        let from = if seat.frame == 0 {
            ROOM[1][0]
        } else {
            LONG[0] / 2
        };
        x > f32::from(from)
            && z > f32::from(FLOOR + HIGH / DRUMS as i16)
            && (y - f32::from(LOST)).abs() < reach
    }

    /// Put in a piece, if it did not fall: a stone with its middle, and a timber
    /// with any part of it.
    fn add(&mut self, seat: Seat, more: f32) {
        let gone = if seat.material.is_wood() {
            (0..seat.volume()).any(|i| self.fell(&seat, seat.middle(i), more))
        } else {
            let middle = seat.grid.map(|n| 0.5 * f32::from(n));
            self.fell(&seat, seat.point(middle), more)
        };
        if !gone {
            self.plan.seats.push(seat);
        }
    }

    /// Now and then a corner of a stone went long ago, next to this place on its
    /// lattice (mm).
    fn worn(&self, mut seat: Seat, at: [i16; 3], often: f32) -> Seat {
        if self.roll(21) < often {
            let wide = 90. + 90. * self.roll(22);
            for i in 0..seat.volume() {
                let p = seat.middle(i);
                let off: V3 = std::array::from_fn(|k| p[k] * 1e3 - f32::from(at[k]));
                if off.iter().map(|v| v * v).sum::<f32>() < wide * wide {
                    seat.cells.take(i);
                }
            }
        }
        seat
    }

    fn block(&mut self, [a, b]: [[i16; 3]; 2], material: Material) {
        let size = std::array::from_fn(|k| b[k] - a[k]);
        self.add(Seat::new(a, size, material), 0.);
    }

    /// A block whose top is cut to the slope of the roof, `gap` above the lower
    /// face of its frame.
    fn under(&mut self, [x, y]: [[i16; 2]; 2], low: i16, gap: i16, material: Material) {
        let high = x.map(|x| ROOF + plane(x.min(LONG[0] - x)) + gap - low);
        let most = high[0].max(high[1]);
        let size = [x[1] - x[0], y[1] - y[0], most];
        let ends = high.map(|v| f32::from(v) / f32::from(most));
        let seat = Seat::new([x[0], y[0], low], size, material);
        self.add(seat.form(Form::Slope(ends)), 0.);
    }

    /// One course around a rectangle, so thick inward. Its joints go by the
    /// frieze, `shift`ed along it.
    fn ring(
        &mut self,
        [[x0, y0], [x1, y1]]: Rect,
        deep: i16,
        [low, high]: [i16; 2],
        shift: i16,
        material: Material,
    ) {
        // Steps chip where they stand out. What is higher needs its edge: the
        // cornice bears on it.
        let often = if high > FLOOR { 0. } else { 0.16 };
        let mut lay = |a: [i16; 2], b: [i16; 2], out: [i16; 2]| {
            let seat = Seat::new(
                [a[0], a[1], low],
                [b[0] - a[0], b[1] - a[1], high - low],
                material,
            );
            self.add(self.worn(seat, [out[0], out[1], high], often), 0.);
        };
        for (y, out) in [(y0, y0), (y1 - deep, y1)] {
            for [a, b] in cuts([x0, x1], shift, STEP) {
                lay([a, y], [b, y + deep], [a, out]);
            }
        }
        for (x, out) in [(x0, x0), (x1 - deep, x1)] {
            for [a, b] in cuts([y0 + deep, y1 - deep], shift, STEP) {
                lay([x, a], [x + deep, b], [out, a]);
            }
        }
    }

    fn column(&mut self, at: [i16; 2], foot: i16) {
        for (seat, [x, y, z]) in column() {
            let seat = Seat {
                at: [at[0] + x, at[1] + y, foot + z],
                ..seat
            };
            self.add(self.chipped(seat), 0.);
        }
    }

    /// Drums chip along their joints.
    fn chipped(&self, seat: Seat) -> Seat {
        let Form::Round { flutes: 1.., .. } = seat.form else {
            return seat;
        };
        let (sin, cos) = (std::f32::consts::TAU * self.roll(23)).sin_cos();
        let up = if self.roll(24) < 0.5 { 0. } else { 1. };
        let on = [0.5 + 0.5 * cos, 0.5 + 0.5 * sin, up];
        let at = std::array::from_fn(|k| seat.at[k] + (f32::from(seat.size[k]) * on[k]) as i16);
        self.worn(seat, at, 0.3)
    }

    /// Something that lies beside the steps: where its foot is (mm), and which
    /// way that points, by a turn about its own axis, a tilt of that away from
    /// upright and a turn of all of it, in radians.
    fn lie(&mut self, seat: Seat, at: V3, [roll, tilt, turn]: V3) {
        let about = |k: usize, angle: f32| {
            let (sin, cos) = (0.5 * angle).sin_cos();
            let mut turn = [0., 0., 0., cos];
            turn[k] = sin;
            Frame { at: [0.; 3], turn }
        };
        let place = Frame {
            at: at.map(|v| v * 1e-3),
            ..about(2, turn)
        };
        let frame = about(2, roll).on(&about(0, -tilt)).on(&place);
        let frame = frame.on(&self.plan.frames[0]);
        let number = self.plan.frames.len() as u16;
        self.plan.frames.push(frame);
        self.plan.seats.push(seat.on(number));
    }

    /// The same on both slopes of the roof: from and to so far up it, along the
    /// building, and above its lower face.
    fn slopes(&mut self, [a, b]: [[i16; 3]; 2], material: Material, form: Form, more: f32) {
        let size = std::array::from_fn(|k| b[k] - a[k]);
        for left in [true, false] {
            let x = if left { a[0] } else { -b[0] };
            let form = match form {
                Form::Slope([a, b]) if !left => Form::Slope([b, a]),
                form => form,
            };
            let seat = Seat::new([x, a[1], a[2]], size, material).form(form);
            self.add(seat.on(if left { 1 } else { 2 }), more);
        }
    }
}

/// The pieces of a column around its foot.
fn column() -> impl Iterator<Item = (Seat, [i16; 3])> {
    let shaft = HIGH - PILLOW - PLATE;
    let level = move |i: usize| (i32::from(shaft) * i as i32 / DRUMS as i32) as i16;
    let drums = (0..DRUMS).map(move |i| {
        // Even, so that it has its middle on the lattice.
        let wide = (f32::from(WIDE / 2) * thin(i)).round() as i16 * 2;
        let form = Form::Round {
            profile: &SHAFT[i],
            flutes: 20,
        };
        (wide, level(i), level(i + 1), form)
    });
    let plate = WIDE / 20 * 22;
    let cushion = Form::Round {
        profile: &CUSHION,
        flutes: 0,
    };
    let top = [
        (plate - 20, shaft, shaft + PILLOW, cushion),
        (plate, shaft + PILLOW, HIGH, Form::Block),
    ];
    drums.chain(top).map(|(wide, low, high, form)| {
        let at = [-wide / 2, -wide / 2, low];
        let seat = Seat::new(at, [wide, wide, high - low], Marble);
        (seat.form(form), at)
    })
}

pub fn temple(key: u32, on: Frame) -> Plan {
    let corner = f32::from(STEPS) * 1e-3;
    let first = Frame::level([corner, corner, 0.]).on(&on);
    let mut site = Site {
        plan: Plan::new(first),
        key,
    };
    platform(&mut site);
    colonnade(&mut site);
    entablature(&mut site);
    room(&mut site);
    base(&mut site);
    // Whatever has a frame of its own comes after the roof, which has the first.
    roof(&mut site);
    for i in [2, FRONT - 3] {
        ionic(&mut site, [along(i), along(1)]);
    }
    fallen(&mut site);
    site.plan
}

/// Three steps around a core that nobody sees, and the floor on it.
fn platform(site: &mut Site) {
    let floor = grown([[0; 2], LONG], LEDGE);
    let [[x0, y0], [x1, y1]] = floor;
    let core = FLOOR - RISE;
    for x in cuts([x0, x1], 0, 2 * STEP) {
        for y in cuts([y0, y1], 0, 2 * STEP) {
            site.block([[x[0], y[0], 0], [x[1], y[1], core]], Limestone);
        }
    }
    let lower = grown(floor, 2 * TREAD);
    let half = BARS / 2 + STEP / 2;
    site.ring(lower, 2 * TREAD, [0, GRASS], half, Limestone);
    site.ring(lower, 2 * TREAD, [GRASS, GRASS + RISE], 0, Marble);
    let middle = grown(floor, TREAD);
    site.ring(middle, TREAD, [GRASS + RISE, core], half, Marble);
    // Each column stands on the middle of a slab.
    let deep = half + LEDGE;
    site.ring(floor, deep, [core, FLOOR], half, Marble);
    let [[x0, y0], [x1, y1]] = grown(floor, -deep);
    for y in cuts([y0, y1], half, STEP) {
        for x in cuts([x0, x1], half, STEP) {
            site.block([[x[0], y[0], core], [x[1], y[1], FLOOR]], Marble);
        }
    }
}

fn colonnade(site: &mut Site) {
    // The corner columns stand below the middle of the beams.
    let at = |i: i16, long: i16| along(i).clamp(HALF, long - HALF);
    for i in 0..FRONT {
        for j in 0..FLANK {
            if i % (FRONT - 1) == 0 || j % (FLANK - 1) == 0 {
                site.column([at(i, LONG[0]), at(j, LONG[1])], FLOOR);
            }
        }
    }
}

/// Beams from column to column, the frieze, and a cornice that stands out.
fn entablature(site: &mut Site) {
    let all = [[0; 2], LONG];
    let inner = grown(all, -HALF);
    let beams = |site: &mut Site, rect: Rect, high| {
        let [[x0, y0], [x1, y1]] = rect;
        for y in [y0, y1 - HALF] {
            for [a, b] in cuts([x0, x1], along(0), 2 * STEP) {
                site.block([[a, y, BEAM], [b, y + HALF, high]], Marble);
            }
        }
        for x in [x0, x1 - HALF] {
            for [a, b] in cuts([y0 + HALF, y1 - HALF], along(0), 2 * STEP) {
                site.block([[x, a, BEAM], [x + HALF, b, high]], Marble);
            }
        }
    };
    beams(site, all, FRIEZE - BAND);
    beams(site, inner, FRIEZE);
    site.ring(
        grown(all, 30),
        HALF + 30,
        [FRIEZE - BAND, FRIEZE],
        0,
        Marble,
    );
    site.ring(inner, HALF, [FRIEZE, CORNICE], RIM, Marble);
    site.ring(
        grown(all, 15),
        HALF + 15,
        [CORNICE - BAND, CORNICE],
        RIM,
        Marble,
    );
    // Triglyphs, with slabs between them that stand back a little.
    const BACK: i16 = 45;
    let frieze = [FRIEZE, CORNICE - BAND];
    let bars = |site: &mut Site, at: [i16; 2]| {
        let at = [at[0], at[1], frieze[0]];
        let seat = Seat::new(at, [BARS, HALF, frieze[1] - frieze[0]], Marble);
        site.add(seat.form(Form::Bars(3)), 0.);
    };
    // Two times three pegs under each of them. The joints of the beams are between
    // the two, so these are clear of each other, and of the band.
    const PEG: i16 = 28;
    let pegs = |site: &mut Site, at: [i16; 2], k: usize| {
        for half in [0, BARS / 2 + 5] {
            let mut at = [at[0], at[1], FRIEZE - BAND - 60];
            at[k] += half;
            let mut size = [PEG, PEG, 50];
            size[k] = BARS / 2 - 5;
            site.add(Seat::new(at, size, Marble).form(Form::Bars(3)), 0.);
        }
    };
    for (x, y) in (0..2 * FRONT - 1).flat_map(|i| [0, LONG[1] - HALF].map(|y| (STEP * i, y))) {
        bars(site, [x, y]);
        let out = if y == 0 { -PEG } else { LONG[1] };
        pegs(site, [x, out], 0);
        if x + BARS < LONG[0] {
            let y = if y == 0 { BACK } else { y };
            let to = [x + STEP, y + HALF - BACK, frieze[1]];
            site.block([[x + BARS, y, frieze[0]], to], Marble);
        }
    }
    for (y, x) in (0..2 * FLANK - 2).flat_map(|i| [0, LONG[0] - HALF].map(|x| (STEP * i, x))) {
        let out = if x == 0 { -PEG } else { LONG[0] };
        pegs(site, [out, y], 1);
        if y > 0 {
            let at = [x, y, frieze[0]];
            let size = [HALF, BARS, frieze[1] - frieze[0]];
            site.add(Seat::new(at, size, Marble).form(Form::Bars(3)), 0.);
        }
        let from = (y + BARS).max(HALF);
        let to = (y + STEP).min(LONG[1] - HALF);
        let x = if x == 0 { BACK } else { x };
        site.block(
            [[x, from, frieze[0]], [x + HALF - BACK, to, frieze[1]]],
            Marble,
        );
    }
    cornice(site);
}

/// How high the lower face of the roof's frame is above the cornice, so far in
/// from the left.
fn plane(x: i16) -> i16 {
    (f32::from(x + OUT) * PITCH).round() as i16
}

/// It is level along the front, and its back leans with the roof along a flank.
fn cornice(site: &mut Site) {
    let deep = OUT + 2 * HALF;
    for y in [-OUT, LONG[1] + OUT - deep] {
        for [a, b] in cuts([EDGE, LONG[0] - EDGE], RIM, STEP) {
            site.block([[a, y, CORNICE], [b, y + deep, ROOF]], Marble);
        }
    }
    let ends = [[-OUT, RIM], [LONG[1] - RIM, LONG[1] + OUT]];
    for [a, b] in cuts([RIM, LONG[1] - RIM], RIM, STEP).chain(ends) {
        for x in [[-OUT, EDGE], [LONG[0] - EDGE, LONG[0] + OUT]] {
            site.under([x, [a, b]], CORNICE, 0, Marble);
        }
    }
    // Under it, one plate above each triglyph and one between them. They are gone
    // where it is.
    const OVER: i16 = OUT - 60;
    let mut plate = |[x, y]: [i16; 2], [w, d]: [i16; 2]| {
        let seat = Seat::new([x, y, CORNICE - 40], [w, d, 40], Marble);
        site.add(seat, 500.);
    };
    for i in 0..4 * FRONT - 3 {
        for y in [-15 - OVER, LONG[1] + 15] {
            plate([STEP / 2 * i, y], [BARS, OVER]);
        }
    }
    for i in 0..4 * FLANK - 3 {
        for x in [-15 - OVER, LONG[0] + 15] {
            plate([x, STEP / 2 * i], [OVER, BARS]);
        }
    }
}

/// Walls of squared stones around a room, with a porch before its door.
fn room(site: &mut Site) {
    let [[x0, y0], [x1, y1]] = ROOM;
    let middle = LONG[0] / 2;
    let top = ROOF + plane(x0);
    // Slabs stand upright at the foot. One joint is level with the beams.
    let stand = FLOOR + 1040;
    let even = |from: i16, to: i16, n: i16| {
        (0..n)
            .map(move |i| [i, i + 1].map(|i| from + (to - from) / n * i + (to - from) % n * i / n))
    };
    let courses = [[FLOOR, stand]]
        .into_iter()
        .chain(even(stand, BEAM, 7))
        .chain(even(BEAM, top, 4));
    // The courses over the door, over the porch and below the roof.
    const LINTEL: usize = 5;
    const PORCH: usize = 8;
    const LAST: usize = 11;
    let gate = [middle - GATE / 2, middle + GATE / 2];
    // Two beams lie across the walls: one above the porch, and one that bears
    // the ridge. Two more go on from the walls to the gables.
    let tie = along(FLANK / 2 + 1);
    let porch = [y0, y0 + WALL];
    let sides = [x0, x1 - WALL];
    for (i, rows) in courses.enumerate() {
        // No joint of the course on the lintel is near an end of it.
        let shift = if i % 2 == 0 { ASHLAR / 2 } else { 0 };
        let gaps = match i {
            PORCH => vec![porch],
            LAST => vec![porch, [tie - 125, tie + 125], [y1 - WALL, y1]],
            _ => vec![],
        };
        let ends = gaps.iter().flatten().copied();
        let ends: Vec<_> = [y0].into_iter().chain(ends).chain([y1]).collect();
        for part in ends.as_chunks::<2>().0.iter().filter(|p| p[0] < p[1]) {
            for [a, b] in cuts(*part, shift, ASHLAR) {
                for x in sides {
                    if i == LAST {
                        site.under([[x, x + WALL], [a, b]], rows[0], FOOT - 40, Marble);
                    } else {
                        site.block([[x, a, rows[0]], [x + WALL, b, rows[1]]], Marble);
                    }
                }
            }
        }
        let inner = [x0 + WALL, x1 - WALL];
        for [a, b] in cuts(inner, middle + shift, ASHLAR) {
            site.block([[a, y1 - WALL, rows[0]], [b, y1, rows[1]]], Marble);
        }
        // One long stone lies over the door.
        let over = [gate[0] - STEP / 2, gate[1] + STEP / 2];
        let parts = match i {
            0..LINTEL => vec![[inner[0], gate[0]], [gate[1], inner[1]]],
            LINTEL => vec![[inner[0], over[0]], [over[1], inner[1]]],
            _ => vec![inner],
        };
        let y = DOOR - WALL / 2;
        for [a, b] in parts
            .into_iter()
            .flat_map(|p| cuts(p, middle + shift, ASHLAR))
        {
            site.block([[a, y, rows[0]], [b, y + WALL, rows[1]]], Marble);
        }
        // A frame around the door, cut like the wall, with a small cornice.
        let [out, face] = [y - 50, y];
        if i < LINTEL {
            for x in [gate[0] - 200, gate[1]] {
                site.block([[x, out, rows[0]], [x + 200, face, rows[1]]], Marble);
            }
        } else if i == LINTEL {
            let [a, b] = [gate[0] - 200, gate[1] + 200];
            let top = rows[0] + 200;
            site.block([[a, out, rows[0]], [b, face, top]], Marble);
            site.block([[a - 70, out - 90, top], [b + 70, face, top + 80]], Marble);
        }
        match i {
            LINTEL => site.block(
                [[over[0], y, rows[0]], [over[1], y + WALL, rows[1]]],
                Marble,
            ),
            PORCH => {
                for [a, b] in cuts([x0, x1], along(0), 2 * STEP) {
                    site.block([[a, porch[0], rows[0]], [b, porch[1], rows[1]]], Marble);
                }
            }
            LAST => {
                site.block([[x0, tie - 125, rows[0]], [x1, tie + 125, rows[1]]], Oak);
            }
            _ => {}
        }
    }
    site.plan.halls.push(Hall {
        from: [x0 + WALL, DOOR + WALL / 2, FLOOR],
        to: [x1 - WALL, y1 - WALL, top],
        pitch: PITCH,
    });
}

/// The foot of a slender column: two rolls and a hollow between them.
static BASE: [[f32; 2]; 16] = [
    [0., 0.95],
    [0.06, 0.985],
    [0.15, 1.],
    [0.24, 0.985],
    [0.33, 0.93],
    [0.35, 0.87],
    [0.39, 0.87],
    [0.46, 0.80],
    [0.55, 0.785],
    [0.62, 0.81],
    [0.65, 0.81],
    [0.67, 0.85],
    [0.76, 0.875],
    [0.86, 0.85],
    [0.90, 0.76],
    [1., 0.74],
];
/// Leaves of stone below the scrolls of a capital.
static LEAVES: [[f32; 2]; 6] = [
    [0., 0.925],
    [0.15, 0.925],
    [0.20, 0.955],
    [0.55, 0.985],
    [0.85, 1.],
    [1., 0.98],
];
/// A scroll from its front to its back: rings around an eye at both ends, and a
/// waist that leaves room for the leaves.
static SCROLL: [[f32; 2]; 27] = [
    [0., 0.20],
    [0.012, 0.24],
    [0.024, 0.24],
    [0.025, 0.46],
    [0.036, 0.50],
    [0.048, 0.50],
    [0.049, 0.74],
    [0.060, 0.78],
    [0.072, 0.78],
    [0.073, 0.98],
    [0.085, 1.],
    [0.25, 0.98],
    [0.38, 0.82],
    [0.50, 0.76],
    [0.62, 0.82],
    [0.75, 0.98],
    [0.915, 1.],
    [0.927, 0.98],
    [0.928, 0.78],
    [0.940, 0.78],
    [0.951, 0.74],
    [0.952, 0.50],
    [0.964, 0.50],
    [0.975, 0.46],
    [0.976, 0.24],
    [0.988, 0.24],
    [1., 0.20],
];

/// A slender column in the porch: nine times as high as it is wide, with a
/// capital of two scrolls.
fn ionic(site: &mut Site, [x, y]: [i16; 2]) {
    const THIN: i16 = 500;
    let round = |profile, flutes| Form::Round { profile, flutes };
    let mut from = FLOOR;
    let mut put = |site: &mut Site, [wide, deep, high]: [i16; 3], form| {
        let at = [x - wide / 2, y - deep / 2, from];
        site.add(Seat::new(at, [wide, deep, high], Marble).form(form), 0.);
        from += high;
    };
    put(site, [690, 690, 250], round(&BASE, 0));
    const PARTS: usize = 6;
    static PART: [[[f32; 2]; 2]; PARTS] = [
        [[0., 1.], [1., 0.985]],
        [[0., 1.], [1., 0.982]],
        [[0., 1.], [1., 0.978]],
        [[0., 1.], [1., 0.974]],
        [[0., 1.], [1., 0.968]],
        [[0., 1.], [1., 0.962]],
    ];
    let mut wide = f32::from(THIN);
    for (i, part) in PART.iter().enumerate() {
        let level = |i: usize| (3845 * i / PARTS) as i16;
        let even = (0.5 * wide).round() as i16 * 2;
        put(site, [even, even, level(i + 1) - level(i)], round(part, 24));
        wide *= part[1][1];
    }
    put(site, [450, 450, 80], round(&LEAVES, 0));
    put(site, [390, 500, 170], Form::Block);
    put(site, [400, 560, 55], Form::Block);
    // The scrolls hang at the sides of the block, let into it a little. Nothing
    // lies on them.
    for side in [-1., 1.] {
        let seat = Seat::new([-115, -115, 0], [230, 230, 500], Marble);
        let at = [
            f32::from(x) + side * 290.,
            f32::from(y - 250),
            f32::from(BEAM - 55 - 10 - 115),
        ];
        let turn = [0., std::f32::consts::FRAC_PI_2, 0.];
        site.lie(seat.form(round(&SCROLL, 0)), at, turn);
    }
}

/// The base in the room. The god that stood on it was carried off long ago, and
/// only the tablet with the name is left.
fn base(site: &mut Site) {
    let [x, y] = [LONG[0] / 2, ROOM[1][1] - WALL - 880];
    let mut from = FLOOR;
    let steps = [
        (1900, 1200, 220),
        (1420, 960, 90),
        (1300, 840, 700),
        (1420, 960, 60),
        (1520, 1060, 110),
    ];
    for (wide, deep, high) in steps {
        let at = [x - wide / 2, y - deep / 2, from];
        site.add(Seat::new(at, [wide, deep, high], Marble), 0.);
        from += high;
    }
    let tablet = [
        [x - 450, y - 460, FLOOR + 450],
        [x + 450, y - 420, FLOOR + 870],
    ];
    site.block(tablet, Marble);
}

/// The lost column lies in its drums beside the steps, like dominoes, among some
/// of what it bore.
fn fallen(site: &mut Site) {
    let edge = LONG[0] + STEPS;
    for [a, b] in cuts([-STEPS, LONG[1] + STEPS], 0, STEP + BARS) {
        for [x, to] in [[edge, edge + 1400], [edge + 1400, edge + PAVED]] {
            site.block([[x, a, 0], [to, b, PAVING]], Limestone);
        }
    }
    let ground = f32::from(PAVING);
    let mut at = [f32::from(edge) + 640., f32::from(LOST) + 260.];
    let mut turn = -0.14;
    let (drums, top): (Vec<_>, Vec<_>) = column().skip(1).partition(|(_, at)| {
        // The capital is above the shaft.
        at[2] < HIGH - PILLOW - PLATE
    });
    for (i, (seat, _)) in drums.into_iter().enumerate() {
        let [wide, _, high] = seat.size.map(f32::from);
        turn = f32::clamp(turn + 0.16 * (site.roll(31) - 0.35), -0.14, 0.1);
        // It lies on its side, which is thinner at the far end.
        let lean = 0.5 * wide * (1. - thin(i + 2) / thin(i + 1)) / high;
        let half = seat.size[0] / 2;
        let seat = Seat {
            at: [-half, -half, 0],
            ..seat
        };
        let seat = site.chipped(seat);
        let foot = [at[0], at[1], ground + 0.5 * wide - 1.];
        // Its lattice has a corner between two quarters, where it would not lie.
        let roll = std::f32::consts::FRAC_PI_2 + 0.36 * (site.roll(32) - 0.5);
        site.lie(seat, foot, [roll, std::f32::consts::FRAC_PI_2 + lean, turn]);
        let far = high + 90. + 60. * site.roll(33);
        at = [at[0] - far * turn.sin(), at[1] + far * turn.cos()];
    }
    // The capital came down on its head.
    let high = f32::from(PILLOW + PLATE);
    let (sin, cos) = turn.sin_cos();
    // Neither on the steps nor beside the pavement.
    let x = (at[0] - 560. * sin).clamp(f32::from(edge) + 640., f32::from(edge + PAVED) - 640.);
    let on = [x, at[1] + 560. * cos, ground + high];
    for (seat, [x, y, z]) in top {
        let up = z - (HIGH - PILLOW - PLATE);
        let seat = Seat {
            at: [x, y, up],
            ..seat
        };
        site.lie(seat, on, [0., std::f32::consts::PI, turn + 0.5]);
    }
    // Two halves of a beam, and what stood on it.
    let x = f32::from(edge);
    let beam = |long: i16| Seat::new([-HALF / 2, 0, 0], [HALF, long, 500], Marble);
    let broken = |site: &Site, mut seat: Seat| {
        let long = f32::from(seat.size[1]) * 1e-3;
        for i in 0..seat.volume() {
            let [x, y, z] = seat.middle(i);
            if y > long - 0.3 + 0.5 * x - 0.35 * z + 0.12 * (site.roll(40 + i as u32) - 0.5) {
                seat.cells.take(i);
            }
        }
        seat
    };
    let half = broken(site, beam(1150));
    site.lie(half, [x + 760., 1650., ground], [0., 0., -0.5]);
    let half = broken(site, beam(980));
    site.lie(half, [x + 1500., 11_900., ground], [0., 0., 2.75]);
    let bars = Seat::new([-BARS / 2, 0, 0], [BARS, HALF, 500], Marble).form(Form::Bars(3));
    site.lie(
        bars,
        [x + 1500., 700., ground + f32::from(HALF)],
        [0., std::f32::consts::FRAC_PI_2, 0.4],
    );
}

/// Gables of slabs, a frame of marble around both slopes, and rafters, laths
/// and tiles within it.
fn roof(site: &mut Site) {
    let middle = LONG[0] / 2;
    let angle = PITCH.atan();
    let (sin, cos) = angle.sin_cos();
    for (x, sign) in [(-OUT, -1.), (LONG[0] + OUT, 1.)] {
        let (s, c) = (0.5 * angle).sin_cos();
        let slope = Frame {
            at: [f32::from(x) * 1e-3, 0., f32::from(ROOF) * 1e-3],
            turn: [0., sign * s, 0., c],
        };
        let slope = slope.on(&site.plan.frames[0]);
        site.plan.frames.push(slope);
    }
    // Two more for what lies upside down on the tiles, each of which leans a
    // little back. Up is along y there.
    for (slope, sign) in [(1, 1.), (2, -1.)] {
        let (s, c) = (0.5 * (LEAN / 770.)).sin_cos();
        let tiles = Frame {
            at: [0.; 3],
            turn: [0., sign * s, 0., c],
        };
        const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let over = Frame {
            at: [0.; 3],
            turn: [HALF, sign * HALF, 0., 0.],
        };
        let over = over.on(&tiles).on(&site.plan.frames[slope]);
        site.plan.frames.push(over);
    }
    // So far up a slope, at a height over it, is this place across.
    let up = |x: i16, high: i16| ((f32::from(x + OUT) + f32::from(high) * sin) / cos) as i16;

    // Tiles lie in seven rows, the lowest a little over the edge, and two between
    // two rafters.
    let plain = Form::Block;
    let first = up(EDGE, 0);
    let row = (up(middle, RAKE) - first) / 6;
    let eaves = first - row;
    let tile = STEP / 2;
    let gable = OUT + RIM;
    // The lowest stone of the frame ties the corner to the gable, and ends above
    // a joint of it.
    let low = first + row;
    let on = (f32::from(low) * cos) as i16 - OUT;
    for y in [[20, GABLE], [LONG[1] - GABLE, LONG[1] - 20]] {
        for [a, b] in cuts([EDGE, middle], on, STEP) {
            site.under([[a, b], y], ROOF, 0, Marble);
            site.under([[LONG[0] - b, LONG[0] - a], y], ROOF, 0, Marble);
        }
    }
    for y in [-OUT, LONG[1] + OUT - gable] {
        let upper = cuts([low, up(middle, 0)], eaves, row);
        for [a, b] in [[0, low]].into_iter().chain(upper) {
            site.slopes([[a, y, 0], [b, y + gable, RAKE]], Marble, plain, 0.);
        }
        // Between the two uppermost, whose ends lean apart. It carries no tile.
        let wide = (2. * f32::from(RAKE) * sin) as i16;
        let at = [middle - wide / 2, y, ROOF + plane(middle)];
        let size = [wide, gable, (f32::from(RAKE) * cos) as i16 - 40];
        site.add(Seat::new(at, size, Marble).form(Form::Wedge(0.05)), 0.);
    }
    let within = [RIM, LONG[1] - RIM];
    let gutter = 600;
    for [a, b] in cuts(within, RIM, STEP) {
        site.slopes([[0, a, 0], [gutter, b, RAKE]], Marble, plain, 600.);
    }

    // Rafters lie behind the cornice and on the ridge. They are clear of the
    // wall, which would pry them up: it settles less than the columns do.
    let lath = 25;
    for y in cuts([2 * HALF, LONG[1] - 2 * HALF], RIM, STEP) {
        for x in [[EDGE, 2 * HALF], [LONG[0] - 2 * HALF, LONG[0] - EDGE]] {
            site.under([x, y], CORNICE, FOOT, Marble);
        }
    }
    // The outermost ones are next to the marble. Laths go from the middle of one
    // to the middle of the next, so that none is a lever.
    let ends = [within[0] + 70, within[1] - 70];
    let far = |y: &i16| ends.iter().all(|e| (e - y).abs() > STEP / 2);
    let between = cuts(within, RIM, STEP).skip(1).map(|c| c[0]);
    let rafters = [ends[0]].into_iter().chain(between.filter(far));
    let rafters: Vec<_> = rafters.chain([ends[1]]).collect();
    for &y in &rafters {
        let more = 300. * site.roll(1) - 200.;
        let beam = [
            [up(2 * HALF - 150, FOOT), y - 65, FOOT],
            [up(middle, FOOT), y + 65, RAKE - lath],
        ];
        site.slopes(beam, Oak, plain, more);
    }
    // Two timbers side by side are the ridge, on posts above the walls and next
    // to the gables.
    let ridge = ROOF + plane(middle) - 330;
    let props = [DOOR, along(FLANK / 2 + 1)];
    let mut from = GABLE;
    for to in props.into_iter().chain([LONG[1] - GABLE]) {
        for x in [[middle - 190, middle], [middle, middle + 190]] {
            site.under([x, [from, to]], ridge, FOOT, Oak);
        }
        from = to;
    }
    let stands = ROOF + plane(ROOM[0][0]);
    let next = [GABLE + 125, LONG[1] - GABLE - 125].map(|y| (y, ROOF));
    for (y, foot) in props.map(|y| (y, stands)).into_iter().chain(next) {
        let ends = [
            [middle - 185, y - 125, foot],
            [middle + 185, y + 125, ridge],
        ];
        site.block(ends, Oak);
    }
    for foot in (0..7).map(|i| eaves + row * i) {
        // A tile hangs on one lath below its middle, so that nothing bends it
        // when the rafters do.
        let x = foot + row / 2;
        if x - 110 >= gutter {
            for [a, b] in rafters.windows(2).map(|w| [w[0], w[1]]) {
                let more = 600. + 300. * site.roll(1);
                let board = [[x - 110, a, RAKE - lath], [x + 110, b, RAKE]];
                site.slopes(board, Oak, plain, more);
            }
        }
        for [a, b] in cuts([-150, LONG[1] + 150], RIM, tile) {
            // All that lay on a lath which is gone, and more. Those on the marble
            // of the gables stayed.
            let marble = b <= RIM || a >= LONG[1] - RIM;
            let more = if marble {
                0.
            } else {
                1500. + 400. * site.roll(1)
            };
            let ends = [[foot, a, RAKE], [foot + row, b, RAKE + 36]];
            site.slopes(ends, Tile, Form::Slope([1., 0.5]), more);
        }
        // Another one covers each joint, and lies on only one of the two: it
        // would pry them apart.
        let low = -(RAKE + 36) - (i32::from(foot) * LEAN as i32 / i32::from(row)) as i16;
        for [_, y] in cuts([-150, LONG[1] - RIM + tile], RIM, tile) {
            for (frame, y) in [(3, y - 150), (4, -y)] {
                let more = if y.abs() <= RIM { 0. } else { 2200. };
                let cover = Seat::new([y, foot, low - 60], [150, row, 60], Tile);
                site.add(cover.form(Form::Wedge(0.4)).on(frame), more);
            }
        }
    }
}
