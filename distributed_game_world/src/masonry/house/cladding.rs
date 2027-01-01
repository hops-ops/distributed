//! What closes the house: sheets, boards that lap, and shingles.
use super::*;

/// A part of a surface: its lower and its upper corner (mm).
pub type Sheet = [[i16; 2]; 2];

/// What is left of a sheet around some holes: all that is beside each, and a
/// strip below and one above it. So no joint runs on from a corner of a hole
/// to the side, where it would open first.
pub fn around(sheet: Sheet, holes: &[Sheet]) -> Vec<Sheet> {
    let mut left = vec![sheet];
    for hole in holes {
        let cut = |[lo, hi]: Sheet| {
            let p = [0, 1].map(|k| hole[0][k].clamp(lo[k], hi[k]));
            let q = [0, 1].map(|k| hole[1][k].clamp(lo[k], hi[k]));
            if (0..2).any(|k| p[k] >= q[k]) {
                return vec![[lo, hi]];
            }
            let mut out = vec![
                [lo, [p[0], hi[1]]],
                [[q[0], lo[1]], hi],
                [[p[0], lo[1]], [q[0], p[1]]],
                [[p[0], q[1]], [q[0], hi[1]]],
            ];
            out.retain(|[lo, hi]| (0..2).all(|k| lo[k] < hi[k]));
            out
        };
        left = left.into_iter().flat_map(cut).collect();
    }
    left
}

/// Cover an area with rows of sheets. Each row begins a `step` further back than
/// the one below it, so that no two joints meet.
pub fn sheets([lo, hi]: Sheet, size: [i16; 2], step: i16, holes: &[Sheet]) -> Vec<Sheet> {
    let mut out = Vec::new();
    for (row, z) in (lo[1]..hi[1]).step_by(size[1] as usize).enumerate() {
        let shift = (row as i32 * i32::from(step) % i32::from(size[0])) as i16;
        for a in (lo[0] - shift..hi[0]).step_by(size[0] as usize) {
            let sheet = [
                [a.max(lo[0]), z],
                [(a + size[0]).min(hi[0]), (z + size[1]).min(hi[1])],
            ];
            out.extend(around(sheet, holes));
        }
    }
    out
}

/// A sheet on a wall, whose outer face is at a depth.
pub fn upright(wall: &Wall, [lo, hi]: Sheet, d: i16, thick: i16, material: Material) -> Seat {
    wall.seat(
        [lo[0], d, lo[1]],
        [hi[0] - lo[0], thick, hi[1] - lo[1]],
        material,
    )
}

/// Boards that each cover the upper edge of the one below.
#[derive(Clone, Copy)]
pub struct Lap {
    pub tall: i16,
    /// How much of its height is seen.
    pub shows: i16,
    pub thick: i16,
}

impl Lap {
    /// By how much they lean.
    fn lean(&self) -> f32 {
        (f32::from(self.thick) / f32::from(self.shows)).asin()
    }

    /// The lattice of the boards on a surface that is itself level on a frame,
    /// at some distance from it. Up there is along the second axis.
    pub fn frame(&self, on: &Frame, from: i16, over: i16) -> Frame {
        let back = f32::from(self.tall) * f32::from(self.thick) / f32::from(self.shows);
        Frame {
            at: [0., f32::from(from) * 1e-3, (f32::from(over) + back) * 1e-3],
            turn: about(0, -self.lean()),
        }
        .on(on)
    }

    /// Boards over an area that begins at 0, on that lattice.
    pub fn lay(&self, [lo, hi]: Sheet, long: i16, step: i16, holes: &[Sheet]) -> Vec<Sheet> {
        // One below a hole or below the end is as high as it is seen.
        let mut out = sheets([lo, hi], [long, self.shows], step, holes);
        let more = self.tall - self.shows;
        for board in &mut out {
            let over = [
                [board[0][0], board[1][1]],
                [board[1][0], board[1][1] + more],
            ];
            if board[1][1] + more <= hi[1] && around(over, holes) == [over] {
                board[1][1] += more;
            }
        }
        out
    }

    pub fn seat(&self, [lo, hi]: Sheet, material: Material) -> Seat {
        let row = lo[1] / self.shows;
        let up = f32::from(lo[1]) * self.lean().cos();
        Seat::new(
            [lo[0], up.round() as i16, row * self.thick],
            [hi[0] - lo[0], hi[1] - lo[1], self.thick],
            material,
        )
    }
}

/// Only the voxels of a seat that are to be kept, by the place of their middle
/// on the lattice (m).
pub fn trimmed(mut seat: Seat, keep: impl Fn(V3) -> bool) -> Option<Seat> {
    for i in 0..seat.volume() {
        if !keep(seat.middle(i)) {
            seat.cells.take(i);
        }
    }
    (seat.cells.count() > 0).then_some(seat)
}

/// Plywood around a wall, from the sill to its plates or to the roof. The joists
/// behind its lower edge are high enough to carry what hangs on it.
pub fn sheathing(house: &House, wall: &Wall, openings: &[Opening]) -> Vec<Seat> {
    let mut holes: Vec<_> = openings.iter().map(Opening::hole).collect();
    holes.extend(house.ahead_of(wall, 0));
    let gable = house.is_gabled(wall);
    // That of two storeys parts where one stands on the other.
    let foot = if wall.up > 0 {
        TOP - STOREY + CLEAR
    } else {
        BASE + TWO
    };
    let out = if wall.is_side() { 0 } else { THIN };
    let high = if !house.is_top(wall) {
        FIRST + STOREY
    } else if gable {
        house.under(house.deep / 2) as i16 + SIX
    } else {
        // It is nailed to the plates, but clear of the rafters.
        TOP - 55
    };
    let [from, to] = house.span(wall, -out, THIN);
    let area = [[from, foot], [to, high]];
    let on = wall.frame();
    // It covers the sides of the last rafters, but does not reach their tops
    // with any of its voxels.
    let below = |p: V3| {
        let [a, _, z] = on.find(p).map(|v| v * 1e3);
        !gable || (z - house.under(a as i16)) * 0.8 < 62.
    };
    // Below a second storey they are cut so that none is only a strip.
    let tall = if house.is_top(wall) {
        SHEET[1]
    } else {
        (high - foot + 2) / 3
    };
    sheets(area, [SHEET[0], tall], SHEET[1], &holes)
        .into_iter()
        .filter_map(|s| trimmed(upright(wall, s, -THIN, THIN, Plywood), below))
        .collect()
}

/// How many rows of siding are below the roof or the board at the top of a wall.
fn rows(house: &House, wall: &Wall) -> i16 {
    if house.is_gabled(wall) {
        house.rows()
    } else if house.is_top(wall) {
        21
    } else {
        STOREY / SIDING.shows - 1
    }
}

/// Siding of a wall on its own lattice, between the boards at its corners and
/// up to the frieze or to the roof.
pub fn siding(house: &House, wall: &Wall, openings: &[Opening]) -> Vec<Seat> {
    let first = match (house.is_brick(wall), house.is_gabled(wall)) {
        (true, false) => return Vec::new(),
        (true, true) => brick::ROW,
        _ => 0,
    };
    let mut holes: Vec<Sheet> = openings
        .iter()
        .map(|o| {
            let [[from, low], [to, high]] = o.grown(joinery::BESIDE, joinery::ABOVE);
            let low = (low - FIRST) / SIDING.shows * SIDING.shows;
            [[from, low], [to, high - FIRST]]
        })
        .collect();
    holes.extend(house.ahead_of(wall, THIN + ell::CORNER));
    let end = if wall.is_side() {
        FOUR - THIN
    } else {
        FOUR - TRIM - THIN
    };
    let [from, to] = house.span(wall, end, THIN + ell::CORNER);
    let area = [
        [from, first * SIDING.shows],
        [to, rows(house, wall) * SIDING.shows],
    ];
    let boards = SIDING.lay(area, STOCK, 1430, &holes);
    let under_roof = |[lo, hi]: Sheet| {
        // Where the upper edge of what is seen of it meets the roof.
        let z = FIRST + lo[1] + SIDING.shows;
        let from = ((f32::from(z) - 12. - house.under(0)) / RISE) as i16;
        let from = if house.is_gabled(wall) {
            from.max(0)
        } else {
            0
        };
        [
            [lo[0].max(from), lo[1]],
            [hi[0].min(wall.long - from), hi[1]],
        ]
    };
    joined(boards.into_iter().map(under_roof).collect())
        .into_iter()
        .filter(|[lo, hi]| hi[0] - lo[0] > FOUR)
        .map(|b| SIDING.seat(b, Pine))
        .collect()
}

/// Boards of which none is so short that it misses the studs: the one next to it
/// is longer instead.
fn joined(mut boards: Vec<Sheet>) -> Vec<Sheet> {
    const LEAST: i16 = SHEET[1] / 3;
    boards.sort_unstable_by_key(|[lo, _]| [lo[1], lo[0]]);
    let mut out: Vec<Sheet> = Vec::new();
    for b in boards {
        let short = |[lo, hi]: &Sheet| hi[0] - lo[0] < LEAST;
        match out.last_mut() {
            Some(a) if (short(a) || short(&b)) && a[1] == [b[0][0], b[1][1]] => a[1] = b[1],
            _ => out.push(b),
        }
    }
    out
}

/// White boards at the corners of a wall, and a frieze below the eaves or the next storey.
pub fn corners(house: &House, wall: &Wall) -> Vec<Seat> {
    let (gable, rows) = (house.is_gabled(wall), rows(house, wall));
    let (d, thick) = match house.is_brick(wall) {
        // It lies on the bricks.
        true if house.is_top(wall) && !gable => (brick::FACE, brick::DEEP),
        true => return Vec::new(),
        false => (-THIN - TRIM, TRIM),
    };
    let from = if wall.is_side() { -THIN } else { d };
    let top = if gable {
        house.under(0) as i16 + TWO
    } else {
        row(rows) - house.clear(wall)
    };
    let board = |[lo, hi]: Sheet| upright(wall, [lo, hi], d, thick, Pine).paint(WHITE);
    let mut out = Vec::new();
    let other = if house.is_brick(wall) {
        -brick::BACK
    } else {
        THIN
    };
    let all = house.span(wall, from, other);
    if !house.is_brick(wall) {
        out.extend([(2, all[0], 0), (0, all[1], 1)].map(|(turn, end, back)| {
            // Between two houses it fills the corner.
            let [wide, thick] = if house.joins && wall.turn == turn {
                [ell::CORNER; 2]
            } else {
                [FOUR, TRIM]
            };
            let a = end - back * wide;
            let area = [[a, FIRST], [a + wide, top]];
            upright(wall, area, -THIN - thick, thick, Pine).paint(WHITE)
        }));
    }
    if !gable {
        for all in house.beside(wall, all, -house.face(wall)) {
            out.extend(
                carpentry::parts(all, carpentry::stock(all))
                    .map(|[a, long]| board([[a, row(rows)], [a + long, row(rows + 1)]])),
            );
        }
    }
    out
}

/// The box below the eaves of a long wall.
pub fn eaves(house: &House, wall: &Wall) -> Vec<Seat> {
    // The upper corner of a rafter's end is as far out as this.
    let out_to = TAIL + SIX * 3 / 5;
    let foot = row(22) + 1;
    let ends = house.span(wall, -RAKE, out_to + 20);
    let all = house.beside(wall, ends, out_to);
    let stock = |all: &[i16; 2]| carpentry::stock(*all);
    let mut out: Vec<_> = all
        .iter()
        .flat_map(|all| carpentry::parts(*all, stock(all)))
        .map(|[a, long]| {
            let at = [a, -out_to - 20, foot - 12];
            wall.seat(at, [long, 20, SIX], Pine).paint(WHITE)
        })
        .collect();
    let within = house.span(wall, TWO - RAKE, out_to);
    let soffits = house.beside(wall, within, THIN);
    let soffits = soffits.into_iter().zip(&all);
    let soffits = soffits.flat_map(|(part, all)| carpentry::parts(part, stock(all) + 1));
    out.extend(soffits.map(|[a, long]| {
        let size = [long, out_to - THIN, 9];
        wall.seat([a, -out_to, foot], size, Plywood).paint(WHITE)
    }));
    // Its ends: one under the last rafter, and one against the wall.
    let on = wall.frame();
    let below = |p: V3| {
        let [_, d, z] = on.find(p).map(|v| v * 1e3);
        (z - house.under(0) - RISE * d) * 0.8 < 60.
    };
    // There are none where another house begins.
    let is_free = |turn| !(house.joins && wall.turn == turn);
    let free = [is_free(2), is_free(0)];
    let both = |at: [i16; 2]| at.into_iter().zip(free).filter(|(_, free)| *free);
    for (a, _) in both([ends[0] + 10, ends[1] - 10 - 25]) {
        let seat = wall.seat([a, -out_to, foot], [25, out_to - THIN, 200], Pine);
        out.extend(trimmed(seat, below).map(|s| s.paint(WHITE)));
    }
    let short = RAKE - TWO - THIN;
    for (a, _) in both([within[0], wall.long + THIN]) {
        let at = [a, -THIN - TRIM, foot + 9];
        out.push(wall.seat(at, [short, TRIM, 215], Pine).paint(WHITE));
    }
    out
}

/// Plywood on the rafters of one half of the roof, on its lattice.
pub fn deck(house: &House, wall: &Wall, holes: &[Sheet]) -> Vec<Seat> {
    let ridge = house.slope() + (RISE * f32::from(SIX)) as i16;
    let foot = -TAIL * 5 / 4 - 40;
    let [from, to] = house.span(wall, -RAKE, ell::OUT);
    // Before the front it makes way for the roof of a room there.
    let ahead = house.ahead_of(wall, ell::OUT);
    let ahead = ahead.map(|[[a, _], [b, _]]| [[a, foot], [b, 0]]);
    let holes: Vec<_> = holes.iter().copied().chain(ahead).collect();
    let holes = &holes[..];
    // It begins with half a sheet where only a strip would be left at the ridge.
    let [long, wide] = SHEET;
    let first = if (ridge - foot) % wide < wide / 4 {
        wide / 2
    } else {
        0
    };
    let mut all = sheets(
        [[from, foot], [to, foot + first]],
        [long, first.max(1)],
        0,
        holes,
    );
    all.extend(sheets(
        [[from, foot + first], [to, ridge]],
        SHEET,
        wide,
        holes,
    ));
    all.extend(house.strips(wall, [foot, ridge]));
    all.into_iter()
        .map(|[lo, hi]| {
            let size = [hi[0] - lo[0], hi[1] - lo[1], THIN];
            Seat::new([lo[0], lo[1], SIX], size, Plywood)
        })
        .collect()
}

/// Where the first shingles begin on a slope.
pub const DRIP: i16 = -TAIL * 5 / 4 - 55;

/// Shingles on a slope from its eaves up to its ridge, on their own lattice.
/// Each row is moved by half of one of the three tabs that a shingle has.
pub fn shingles([from, to]: [i16; 2], [drip, ridge]: [i16; 2], holes: &[Sheet]) -> Vec<Seat> {
    const SIZE: i16 = 912;
    let holes: Vec<_> = holes
        .iter()
        .map(|h| h.map(|[a, u]| [a, u - drip]))
        .collect();
    let ridge = ridge - drip;
    let top = (ridge - 100) / SHINGLES.shows * SHINGLES.shows;
    let rows = SHINGLES.lay([[from, 0], [to, top]], SIZE, SIZE / 6, &holes);
    let wide = |[lo, hi]: &Sheet| hi[0] - lo[0] > TWO;
    let mut out: Vec<_> = rows
        .into_iter()
        .filter(wide)
        .map(|s| SHINGLES.seat(s, Shingle))
        .collect();
    // Those over the ridge are twice as thick.
    for [a, long] in carpentry::parts([from, to], (to - from) / 299) {
        let caps = around([[a, top], [a + long, ridge]], &holes);
        out.extend(caps.into_iter().filter(wide).map(|cap| {
            let mut seat = SHINGLES.seat(cap, Shingle);
            seat.size[2] = 2 * SHINGLES.thick;
            seat
        }));
    }
    out
}

/// The lattice of siding on a wall, over that of its house.
pub fn lapped(wall: &Wall) -> Frame {
    let face = Frame {
        at: [0., -1e-3 * f32::from(THIN), 1e-3 * f32::from(FIRST)],
        turn: about(0, std::f32::consts::FRAC_PI_2),
    };
    SIDING.frame(&face.on(&wall.frame()), 0, 0)
}

/// The lattice of the rafters over a wall.
pub fn slope(wall: &Wall) -> Frame {
    Frame {
        at: [0., 0., 1e-3 * FEET],
        turn: about(0, PITCH),
    }
    .on(&wall.frame())
}

/// Half of a roof around some holes: what is on the rafters' lattice, and the shingles.
pub fn half(house: &House, wall: &Wall, holes: &[Sheet]) -> [(Frame, Vec<Seat>); 2] {
    let slope = slope(wall);
    let mut timbers = carpentry::rafters(house, wall);
    timbers.extend(deck(house, wall, holes));
    let over = SIX + THIN;
    let up = [DRIP, house.slope() + (over + 8) * 3 / 4];
    let mut holes = holes.to_vec();
    holes.extend(house.valleys(wall, DRIP, SHINGLES.shows, over + SHINGLES.thick));
    let paint = |s: Seat| s.paint(house.roof);
    let all = shingles(house.roofed(wall, RAKE + 15), up, &holes).into_iter();
    [
        (slope, timbers),
        (SHINGLES.frame(&slope, DRIP, over), all.map(paint).collect()),
    ]
}
