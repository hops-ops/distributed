//! What carries the house: concrete, joists, studs and rafters.
use super::*;

/// One side of the house or of a room. Along it `a` runs against the clock, `d`
/// goes in from the outer face of its studs, and the third measure is up.
#[derive(Clone, Copy)]
pub struct Wall {
    /// Where all of them are 0, on the lattice.
    pub corner: [i16; 2],
    /// By how many quarter turns it is turned from the front.
    pub turn: u8,
    pub long: i16,
    /// The width of its studs.
    pub deep: i16,
    /// How high all of it stands: 0, or [`STOREY`] on the walls of a first storey.
    pub up: i16,
}

impl Wall {
    pub fn new(corner: [i16; 2], turn: u8, long: i16, deep: i16) -> Self {
        Self {
            corner,
            turn,
            long,
            deep,
            up: 0,
        }
    }

    /// Four of them around an area, which they turn their insides to, from the front on.
    pub fn around([[x, y], [to, far]]: Sheet, deep: i16) -> [Self; 4] {
        let (long, wide) = (to - x, far - y);
        [
            Self::new([x, y], 0, long, deep),
            Self::new([to, y], 1, wide, deep),
            Self::new([to, far], 2, long, deep),
            Self::new([x, far], 3, wide, deep),
        ]
    }

    /// The same one on the storey above.
    pub fn raised(self) -> Self {
        Self {
            up: self.up + STOREY,
            ..self
        }
    }

    /// A place on the lattice of the house.
    pub fn place(&self, a: i16, d: i16) -> [i16; 2] {
        let [x, y] = self.corner;
        match self.turn {
            0 => [x + a, y + d],
            1 => [x - d, y + a],
            2 => [x - a, y - d],
            _ => [x + d, y - a],
        }
    }

    /// Where somebody puts something down, who turns it so far (degrees) from
    /// looking straight into the room.
    pub fn spot(&self, [a, d, z]: [i16; 3], turn: i16) -> Spot {
        let [x, y] = self.place(a, d);
        ([x, y, self.up + z], 90 * i16::from(self.turn) + turn)
    }

    pub fn seat(&self, at: [i16; 3], size: [i16; 3], material: Material) -> Seat {
        let ([a, d, z], [long, deep, tall]) = (at, size);
        let [p, q] = [self.place(a, d), self.place(a + long, d + deep)];
        let size = |k: usize| (p[k] - q[k]).abs();
        Seat::new(
            [p[0].min(q[0]), p[1].min(q[1]), self.up + z],
            [size(0), size(1), tall],
            material,
        )
    }

    /// From where to where something is along it that is so far from the front or from the
    /// left side of the house.
    pub fn along(&self, ends: [i16; 2]) -> [i16; 2] {
        let k = usize::from(self.is_side());
        let [from, to] = ends.map(|at| FROM[k] + at - self.corner[k]);
        if self.turn < 2 {
            [from, to]
        } else {
            [-to, -from]
        }
    }

    /// Its own lattice, on that of the house.
    pub fn frame(&self) -> Frame {
        let [x, y] = self.corner;
        Frame {
            at: [x, y, self.up].map(|v| f32::from(v) * 1e-3),
            turn: about(2, f32::from(self.turn) * std::f32::consts::FRAC_PI_2),
        }
    }

    /// Whether it goes from the front to the back.
    pub fn is_side(&self) -> bool {
        self.turn % 2 == 1
    }

    /// From where to where its studs stand. The front and the back go through at
    /// the corners.
    pub fn studs(&self) -> [i16; 2] {
        let from = if self.is_side() { SIX } else { 0 };
        [from, self.long - from]
    }
}

/// What studs leave free, for a window or a door.
#[derive(Clone, Copy)]
pub struct Opening {
    pub along: [i16; 2],
    pub up: [i16; 2],
    /// How many panes a sash has along and up. A door has none.
    pub lights: Option<[i16; 2]>,
}

impl Opening {
    pub fn hole(&self) -> Sheet {
        self.grown(0, 0)
    }

    /// With some more to each side and above.
    pub fn grown(&self, side: i16, above: i16) -> Sheet {
        let ([from, to], [low, high]) = (self.along, self.up);
        [[from - side, low], [to + side, high + above]]
    }
}

/// Equal parts of a length, and where they begin.
pub fn parts([from, to]: [i16; 2], count: i16) -> impl Iterator<Item = [i16; 2]> {
    let end = move |i: i16| from + (i32::from(to - from) * i32::from(i) / i32::from(count)) as i16;
    (0..count).map(move |i| [end(i), end(i + 1) - end(i)])
}

/// So many that none is longer than what one buys.
pub fn stock([from, to]: [i16; 2]) -> i16 {
    (to - from) / STOCK + 1
}

/// Where the lumber stands that is 16 inches apart, from one end of a wall to
/// the other.
pub fn spaced(long: i16) -> impl Iterator<Item = i16> {
    let middle = |i: i16| i / 3 * SHEET[1] + i % 3 * SHEET[1] / 3 - TWO / 2;
    let count = i32::from(long) * 3 / i32::from(SHEET[1]);
    (0..=count as i16).map(move |i| middle(i).clamp(0, long - TWO))
}

/// Concrete with a platform of joists on it.
pub fn platform(house: &House, walls: &[Wall; 4]) -> Vec<Seat> {
    let [long, half] = [house.long, house.deep / 2];
    let mut out = Vec::new();
    let front = &walls[0];
    let joists = BASE + TWO;
    for wall in walls {
        let through = !wall.is_side();
        // The boards of a corner cover each other.
        let within = |by: i16| {
            if through {
                [0, wall.long]
            } else {
                [by, wall.long - by]
            }
        };
        let [stem, sill, rim] = [200, SIX, TWO].map(within);
        out.extend(
            parts(stem, stem[1] / 2100)
                .map(|[a, long]| wall.seat([a, 0, 0], [long, 200, BASE], Concrete)),
        );
        out.extend(
            parts(sill, stock(sill))
                .map(|[a, long]| wall.seat([a, 0, BASE], [long, SIX, TWO], Pine)),
        );
        out.extend(
            parts(rim, stock(rim) + 1)
                .map(|[a, long]| wall.seat([a, 0, joists], [long, TWO, EIGHT], Pine)),
        );
    }
    // Joists from either side lie next to each other on a beam in the middle.
    for a in spaced(long).filter(|&a| a > 0 && a < long - TWO) {
        let reach = half + 150 - TWO;
        out.push(front.seat([a, TWO, joists], [TWO, reach, EIGHT], Pine));
        out.push(walls[2].seat([long - a - 2 * TWO, TWO, joists], [TWO, reach, EIGHT], Pine));
    }
    // Longer ones would sway without another beam halfway to each wall.
    let beams = if house.deep > House::PLAIN.deep {
        &[0, -1, 1][..]
    } else {
        &[0]
    };
    let beam = [200, long - 200];
    let piers = (beam[1] - beam[0]) / 2000;
    let [[foot, _], [end, _]] = chimney::footing(house);
    for middle in beams.iter().map(|n| half + n * half / 2) {
        for (i, more) in [1, 0, 1].into_iter().enumerate() {
            let (d, count) = (middle - 57 + TWO * i as i16, stock(beam) + more);
            out.extend(
                parts(beam, count)
                    .map(|[a, long]| front.seat([a, d, joists - SIX], [long, TWO, SIX], Pine)),
            );
        }
        for i in 0..=piers {
            let a = beam[0] + i * ((beam[1] - beam[0] - 300) / piers);
            // Next to that of the chimney.
            let a = if middle == half && (foot - 300..end).contains(&a) {
                foot - 300
            } else {
                a
            };
            out.push(front.seat([a, middle - 150, 0], [300, 300, joists - SIX], Concrete));
        }
    }
    out.extend(deck(house, front, [joists + EIGHT, DECK], None));
    out
}

/// Sheets of plywood on joists, around the chimney and maybe another hole.
pub fn deck(house: &House, front: &Wall, [z, top]: [i16; 2], hole: Option<Sheet>) -> Vec<Seat> {
    // They end on joists, and none leaves a sliver next to the chimney.
    let shaft = chimney::shaft(house);
    let [[_, d], [end, _]] = shaft.map(|at| at.map(i32::from));
    let row = d / i32::from(SHEET[1]);
    let whole = |step: &i16| {
        let long = i32::from(SHEET[0]);
        (end + row * i32::from(*step)) % long < long - 100
    };
    // Below a second storey the wall of the kitchen carries too much for one to end there.
    let ends = |step: &i16| {
        let under = |row| i32::from(house.inner) + row * i32::from(*step);
        let mut rows = 1..i32::from(house.deep / SHEET[1]);
        house.lift() > 0 && rows.any(|row| under(row) % i32::from(SHEET[0]) < i32::from(FOUR))
    };
    let steps = [4, 5].map(|n| n * SHEET[1] / 3 + 1);
    let step = steps.into_iter().filter(whole).min_by_key(ends);
    let step = step.unwrap_or(steps[0]);
    let holes: Vec<_> = hole.into_iter().chain([shaft]).collect();
    let all = sheets([[0, 0], [house.long, house.deep]], SHEET, step, &holes);
    all.into_iter()
        .map(|s| flat(front, s, z, top - z, Plywood))
        .collect()
}

/// A sheet that lies on a level, over what lies between the walls.
pub fn flat(front: &Wall, [lo, hi]: Sheet, z: i16, thick: i16, material: Material) -> Seat {
    front.seat(
        [lo[0], lo[1], z],
        [hi[0] - lo[0], hi[1] - lo[1], thick],
        material,
    )
}

/// The studs from one end of a wall to the other, up to some height over each place, with what frames its
/// openings, and wool between them if they are deep enough for it. So many carry a header at
/// each of its ends.
pub fn studs(
    wall: &Wall,
    [from, to]: [i16; 2],
    foot: i16,
    top: impl Fn(i16) -> i16,
    more: &[i16],
    openings: &[Opening],
    under: i16,
) -> Vec<Seat> {
    let deep = wall.deep;
    let mut out = Vec::new();
    let post = |a: i16, foot: i16, top: i16| wall.seat([a, 0, foot], [TWO, deep, top - foot], Pine);
    let wool = |full: &mut Vec<[i16; 2]>, foot: i16, top: i16| -> Vec<Seat> {
        full.sort_unstable();
        let gaps = full.windows(2).map(|w| [w[0][1], w[1][0]]);
        gaps.filter(|[a, b]| b - a > 60)
            .map(|[a, b]| wall.seat([a, 0, foot], [b - a, deep, top - foot], Material::Glasswool))
            .collect()
    };
    let spaced: Vec<i16> = spaced(wall.long).collect();
    // Each opening has studs to either side up to its header, and one that goes on.
    let mut taken: Vec<[i16; 2]> = openings
        .iter()
        .map(|o| {
            [
                o.along[0] - (under + 1) * TWO,
                o.along[1] + (under + 1) * TWO,
            ]
        })
        .collect();
    for a in [from, to - TWO].iter().chain(more).chain(&spaced) {
        let free = |&[p, q]: &[i16; 2]| a + TWO <= p || *a >= q;
        if *a >= from && a + TWO <= to && taken.iter().all(free) && top(*a) - foot > FOUR {
            taken.push([*a, a + TWO]);
            out.push(post(*a, foot, top(*a)));
        }
    }
    if deep == SIX {
        out.extend(wool(&mut taken, foot, top(0)));
    }
    for o in openings {
        let ([a, b], [low, head]) = (o.along, o.up);
        for a in [a - (under + 1) * TWO, b + under * TWO] {
            out.push(post(a, foot, top(a)));
        }
        for a in (0..under).flat_map(|i| [a - (i + 1) * TWO, b + i * TWO]) {
            out.push(post(a, foot, head));
            out.push(post(a, head + SIX, top(a)));
        }
        // Two boards with a filling.
        let fill = if deep == SIX {
            Material::Glasswool
        } else {
            Plywood
        };
        for (d, thick, material) in [
            (0, TWO, Pine),
            (TWO, deep - 2 * TWO, fill),
            (deep - TWO, TWO, Pine),
        ] {
            let long = b - a + 2 * under * TWO;
            let at = [a - under * TWO, d, head];
            out.push(wall.seat(at, [long, thick, SIX], material));
        }
        // Short ones keep the distance of the others.
        let short = |&&at: &&i16| at >= a + TWO && at + TWO <= b - TWO;
        let short: Vec<i16> = spaced.iter().filter(short).copied().collect();
        out.extend(short.iter().map(|&a| post(a, head + SIX, top(a))));
        if o.lights.is_some() {
            let sill = low - TWO;
            out.push(wall.seat([a, 0, sill], [b - a, deep, TWO], Pine));
            let mut full: Vec<_> = short
                .iter()
                .chain(&[a, b - TWO])
                .map(|&a| [a, a + TWO])
                .collect();
            out.extend(full.iter().map(|&[a, _]| post(a, foot, sill)));
            if deep == SIX {
                out.extend(wool(&mut full, foot, sill));
            }
        }
    }
    out
}

/// The plates of a wall that ends under a ceiling: one below its studs and two
/// on top of them.
fn plates(wall: &Wall, top: [i16; 2], openings: &[Opening]) -> Vec<Seat> {
    let own = wall.studs();
    let doors: Vec<_> = openings
        .iter()
        .filter(|o| o.lights.is_none())
        .map(Opening::hole)
        .collect();
    let plate = |[a, long]: [i16; 2], z| wall.seat([a, 0, z], [long, wall.deep, TWO], Pine);
    let foot = around([[own[0], DECK], [own[1], DECK + TWO]], &doors);
    let mut out: Vec<_> = foot
        .iter()
        .map(|[lo, hi]| [lo[0], hi[0]])
        // Upstairs no two of them meet in the middle, below what carries the ridge.
        .flat_map(|ends| parts(ends, stock(ends) + if wall.up > 0 { 3 } else { 0 }))
        .map(|part| plate(part, DECK))
        .collect();
    out.extend(parts(own, stock(own)).map(|part| plate(part, TOP - 2 * TWO)));
    // No two of their joints are above each other.
    out.extend(parts(top, stock(top) + 1).map(|part| plate(part, TOP - TWO)));
    out
}

/// An outer wall, and the gable above it. The last two of its openings may lie
/// there.
pub fn outer(house: &House, wall: &Wall, openings: &[Opening]) -> Vec<Seat> {
    let side = wall.is_side();
    let (below, above): (Vec<_>, Vec<_>) = openings.iter().partition(|o| o.up[0] < TOP);
    // The upper plates cover the corners the other way round.
    let top = if side {
        [0, wall.long]
    } else {
        house.span(wall, SIX, 0)
    };
    // To hold plasterboard in the corners, and where the inner walls begin.
    let mut more = Vec::new();
    if !side {
        more.extend([SIX, wall.long - SIX - TWO]);
        // A second storey has its posts on solid ones.
        if !house.is_top(wall) {
            more.extend([1, 2].map(|i| i * TWO));
            more.extend([2, 3].map(|i| wall.long - i * TWO));
        }
    }
    more.extend(house.tees(wall).concat());
    let mut out = plates(wall, top, &below);
    let more_to_carry = house.lift() > 0 || house.is_brick(wall);
    let under = if more_to_carry { 2 } else { 1 };
    let up = |_| TOP - 2 * TWO;
    out.extend(studs(
        wall,
        wall.studs(),
        DECK + TWO,
        up,
        &more,
        &below,
        under,
    ));
    if house.is_gabled(wall) {
        let slim = Wall {
            deep: FOUR,
            ..*wall
        };
        // One in the middle carries the ridge.
        let up = |a: i16| {
            let middle = (a + TWO / 2 - house.deep / 2).abs() < TWO;
            let top = house.under(a + TWO / 2) as i16;
            top.min(if middle { ridge_at(house) } else { top })
        };
        out.extend(studs(&slim, slim.studs(), TOP, up, &[], &above, 1));
    }
    out
}

/// A wall between two rooms.
pub fn inner(wall: &Wall, openings: &[Opening]) -> Vec<Seat> {
    let mut out = plates(wall, wall.studs(), openings);
    let up = |_| TOP - 2 * TWO;
    out.extend(studs(wall, wall.studs(), DECK + TWO, up, &[], openings, 1));
    out
}

/// Joists over the rooms. Each ties the feet of two rafters together.
pub fn ceiling(house: &House, front: &Wall) -> Vec<Seat> {
    // At its ends a rafter is not as high as they are.
    const SHORT: i16 = 60;
    beside(house.long)
        .map(|a| front.seat([a, SHORT, TOP], [TWO, house.deep - 2 * SHORT, EIGHT], Pine))
        .collect()
}

/// What is nailed to the side of a pair of rafters. At the ends the studs of the
/// gables are in between.
fn beside(long: i16) -> impl Iterator<Item = i16> {
    spaced(long).map(move |a| (a + TWO).clamp(FOUR, long - FOUR - TWO))
}

/// The lower edge of the ridge. Its upper ones end where the rafters do.
fn ridge_at(house: &House) -> i16 {
    let top = house.under(house.deep / 2) + f32::from(SIX) * 1.25 - RISE * f32::from(TWO / 2);
    top as i16 - EIGHT
}

/// The ridge, and ties high up between the rafters.
pub fn ridge(house: &House, front: &Wall) -> Vec<Seat> {
    let half = house.deep / 2;
    let at = [half - TWO / 2, ridge_at(house)];
    // That of a high house ends at the last rafters: those stand on solid corners, and the
    // others sink more.
    let end = if house.lift() > 0 || house.ahead {
        TWO
    } else {
        0
    };
    // One of a room in front goes on until it lies on the other roof.
    let over = f32::from(ridge_at(house)) - FEET - 1.25 * f32::from(SIX + THIN);
    let over = if house.joins { (over / RISE) as i16 } else { 0 };
    let all = [end, house.long - end + over];
    let mut out: Vec<_> = parts(all, stock(all))
        .map(|[a, long]| front.seat([a, at[0], at[1]], [long, TWO, EIGHT], Pine))
        .collect();
    let z = TOP + 1500;
    let from = (0..half).find(|&d| house.under(d) + f32::from(SIX) * 1.25 > f32::from(z + FOUR));
    // A low roof has none.
    if let Some(from) = from {
        let ties = beside(house.long).skip(3).step_by(3);
        out.extend(ties.map(|a| front.seat([a, from, z], [TWO, 2 * (half - from), FOUR], Pine)));
    }
    out
}

/// Rafters of one half of the roof, and what carries it beyond the gables, on
/// the lattice of that half.
pub fn rafters(house: &House, wall: &Wall) -> Vec<Seat> {
    let (end, slope) = (house.long, house.slope());
    let tail = TAIL * 5 / 4;
    let lumber = |at: [i16; 3], size: [i16; 3]| Seat::new(at, size, Pine);
    let mut out: Vec<_> = spaced(end)
        .map(|a| {
            let tail = if house.is_cut(wall, a) { 0 } else { tail };
            lumber([a, -tail, 0], [TWO, tail + slope, SIX])
        })
        .collect();
    // Shorter ones stand on the roof that it joins.
    if house.joins {
        for d in [400, 800] {
            let foot = RISE * f32::from(d + TWO) + 1.25 * f32::from(SIX + THIN);
            let foot = (foot / 0.6) as i16;
            let a = [end + d, -d - TWO][usize::from(wall.turn / 2)];
            out.push(lumber([a, foot, 0], [TWO, slope - foot, SIX]));
        }
    }
    // Those of the two halves meet in one plane. One of them stands back a
    // little, so that both can go past the middle.
    let gables = [(-RAKE, 0), (end, 3)].into_iter();
    let is_free = |&(from, _): &(i16, i16)| !house.joins || (from < 0) == (wall.turn == 0);
    for (from, back) in gables.filter(is_free) {
        let out_at = |a: i16| if from < 0 { a } else { end - a - back };
        let board = |a: i16, thick: i16, u: [i16; 2], w: i16, wide: i16, material| {
            let a = if from < 0 { a } else { out_at(a) - thick };
            Seat::new([a, u[0], w], [thick, u[1] - u[0], wide], material).paint(WHITE)
        };
        let past = |w: i16| slope + (RISE * f32::from(w)) as i16;
        out.push(board(-RAKE, TWO, [-tail, past(SIX)], 0, SIX, Pine));
        let short = RAKE - TWO - THIN;
        for u in (0..=slope / SHEET[1]).map(|i| i * SHEET[1]) {
            out.push(board(-RAKE + TWO, short, [u, u + TWO], SIX - FOUR, FOUR, Pine).paint(0));
        }
        let soffit = SIX - FOUR - 10;
        for [u, long] in parts([-tail, past(0)], 2) {
            out.push(board(
                -RAKE + TWO,
                short,
                [u, u + long],
                soffit,
                10,
                Plywood,
            ));
        }
        // It lies on the siding and hides how that ends. Bricks below it come out further.
        let (out_at, parts) = if house.bricks.is_some() && house.lift() == 0 {
            (
                brick::FACE - 25,
                &[([110, 440], 25), ([440, past(soffit)], 63)][..],
            )
        } else {
            (-75, &[([110, past(soffit)], 25)][..])
        };
        for &(up, thick) in parts {
            out.push(board(out_at, thick, up, soffit - SIX, SIX, Pine));
        }
    }
    out
}
