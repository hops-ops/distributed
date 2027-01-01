//! The light in a hall: by day what comes in through its windows, its door and
//! every hole that was struck into it, in the evening that of its lamps, and what
//! the walls throw on from there. Where the sun shines in, its patches on the floor and
//! the walls light the rest of the hall.
use super::{
    material::{FIRESIDE, LIT},
    turned, Hall, Material, Piece, Plan, V3,
};
use std::sync::LazyLock;

/// At how many places it is known, along x, along y and upward.
pub const PLACES: [usize; 3] = [10, 10, 5];
pub const ALL: usize = PLACES[0] * PLACES[1] * PLACES[2];
/// Of these upward so many are in the lower one of two storeys, if a hall has those.
const LOWER: usize = 3;

/// At how many places along x and y the light that falls out of a hall is known,
/// and how far around it (m).
pub const GLOW: usize = 24;
const AROUND: f32 = 4.;

/// At how many places along a wall and up it is known how open it is.
pub const WALLS: [usize; 2] = [48, 12];

/// Edge of a cell of what keeps light out (m), and how thick a wall and all
/// that hangs on it may be.
const CELL: f32 = 0.125;
const WALL: f32 = 0.8;

/// How far apart one looks for places where light comes in (m).
const STEP: f32 = 2. * CELL;

/// The most places at which light is taken to come in.
const OPENINGS: usize = 128;

/// How many ways one looks from a place.
const RAYS: usize = 32;

/// How much light a wall, a floor or a chair throws back.
const BACK: f32 = 0.55;

/// Nothing stands between two places.
const OPEN: f32 = 2.;

/// How bright a lamp is a metre away, if light from all around is 1.
const LAMP: f32 = 1.;

/// How bright a face is that the sun shines on, if the sky is 1.
const SUNLIT: f32 = 1.6;

#[derive(Clone, Debug, PartialEq)]
pub struct Daylight {
    openings: Vec<Opening>,
    lamps: Vec<V3>,
    hearths_lit: bool,
    /// At each place how much light there is from all around, as a part of that
    /// under the open sky, and the mean of where it comes from, for [`falls`]. The
    /// first ones lie along x. After those of the day follow those of the lamps.
    pub light: Vec<[f32; 4]>,
    /// How much light of the lamps falls out through the openings, at places on
    /// the ground, the first ones along x.
    pub glow: Vec<f32>,
    /// How far along the way from each place to the next one along x a wall stands
    /// (0 to 1), or [`OPEN`], and the same along y.
    pub apart: Vec<f32>,
    /// How open the walls in the west, east, south and north are, for what mirrors
    /// their windows: at places along x or y, and then upward.
    pub walls: Vec<f32>,
}

/// Where light gets in: its middle, which way is out, and how large it is.
type Opening = (V3, V3, f32);

/// The light in a hall while it is worked out. A frame of a game has no time for
/// all of it.
pub struct Dawn {
    dark: Dark,
    /// Corners of the hall and of a second one in front of it, those of a box around both, and
    /// what parts its storeys.
    halls: Vec<[V3; 2]>,
    ends: [V3; 2],
    between: Option<[f32; 2]>,
    places: Vec<V3>,
    /// The closest place in one of the halls to each of them: the light outside of both is as
    /// it is there.
    home: Vec<usize>,
    openings: Vec<Opening>,
    lamps: Vec<V3>,
    /// The first lamps are standing fires. The rest are luminous glass.
    hearths: usize,
    apart: Vec<f32>,
    /// What was seen, at the first places.
    seen: Vec<Seen>,
}

/// What is seen from a place.
struct Seen {
    /// Light of the day and of the lamps that comes straight from there.
    first: [[f32; 4]; 2],
    /// The place at the end of each ray in [`DIRECTIONS`] that ends on something.
    meets: [Option<usize>; RAYS],
    /// Those close by, and how much each counts here.
    beside: Vec<(usize, f32)>,
    /// Whether it is in a cupboard or a chimney: most that is seen from there is near.
    shut: bool,
}

/// How far one sees on average in the free air of a room, at least (m).
const AIR: f32 = 0.7;

/// What keeps light out: for each cell which part of a ray along x, y and z
/// ends there.
struct Dark {
    from: V3,
    size: [usize; 3],
    cells: Vec<V3>,
}

impl Dark {
    /// The cell around a point, or the closest one.
    fn cell(&self, p: V3) -> [usize; 3] {
        std::array::from_fn(|k| (((p[k] - self.from[k]) / CELL) as usize).min(self.size[k] - 1))
    }

    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        x + self.size[0] * (y + self.size[1] * z)
    }

    /// Light ends at the middle of a piece, across each of its axes.
    fn fill(&mut self, plan: &Plan, piece: &Piece) {
        let frame = plan.frame(piece);
        for [lo, hi] in piece.blocks(plan) {
            for k in 0..3 {
                let [i, j] = [(k + 1) % 3, (k + 2) % 3];
                let steps = |k: usize| ((hi[k] - lo[k]) / (0.5 * CELL)).ceil().max(1.);
                let (n, m) = (steps(i), steps(j));
                let area = (hi[i] - lo[i]) * (hi[j] - lo[j]) / (n * m * CELL * CELL);
                let mut normal = [0.; 3];
                normal[k] = area;
                let normal = turned(frame.turn, normal);
                for s in 0..(n * m) as usize {
                    let mut p = [0.5 * (lo[k] + hi[k]); 3];
                    p[i] = lo[i] + (hi[i] - lo[i]) * ((s % n as usize) as f32 + 0.5) / n;
                    p[j] = lo[j] + (hi[j] - lo[j]) * ((s / n as usize) as f32 + 0.5) / m;
                    let p = frame.place(p);
                    let within =
                        |k| (0. ..self.size[k] as f32 * CELL).contains(&(p[k] - self.from[k]));
                    if (0..3).all(within) {
                        let at = self.index(self.cell(p));
                        for (cell, n) in self.cells[at].iter_mut().zip(normal) {
                            *cell = (*cell + n.abs()).min(1.);
                        }
                    }
                }
            }
        }
    }

    /// How much light gets through a wall around a place in it, `out` along k.
    fn through(&self, at: V3, k: usize, out: f32) -> f32 {
        // What is in the cell where a ray begins does not stop it: that is one before the wall.
        let mut way = [0.; 3];
        way[k] = out + CELL.copysign(out);
        // It may lie on the edge between cells: look at those around it.
        let beside = |corner: u8| {
            let mut from = at;
            from[k] -= CELL.copysign(out);
            from[(k + 1) % 3] += (0.5 * f32::from(corner & 1) - 0.25) * STEP;
            from[(k + 2) % 3] += (0.5 * f32::from(corner >> 1) - 0.25) * STEP;
            self.follow(from, way).0
        };
        0.25 * (0..4).map(beside).sum::<f32>()
    }

    /// Follow a ray for all of `way` as long as light is left, and tell how much
    /// is, and which part of the way it went.
    fn follow(&self, from: V3, way: V3) -> (f32, f32) {
        let cell = self.cell(from);
        let mut at = self.index(cell);
        let mut left = 1.;
        // For each axis the next edge between cells, how far it is from there to
        // the one after, how many there are, and where the cell behind it is.
        let mut next = [f32::MAX; 3];
        let mut each = [f32::MAX; 3];
        let mut more = [0; 3];
        let mut step = [
            1,
            self.size[0] as isize,
            (self.size[0] * self.size[1]) as isize,
        ];
        for k in 0..3 {
            let on = way[k] > 0.;
            more[k] = if on {
                self.size[k] - 1 - cell[k]
            } else {
                cell[k]
            };
            if way[k].abs() > 1e-6 {
                let edge = self.from[k] + CELL * (cell[k] + usize::from(on)) as f32;
                next[k] = (edge - from[k]) / way[k];
                each[k] = CELL / way[k].abs();
            }
            if !on {
                step[k] = -step[k];
            }
        }
        // Use a constant axis at each crossing. In Wasm, indexing these
        // arrays with a variable spills the next three edges to memory.
        loop {
            let x = next[0] < next[1];
            let z = next[2] < if x { next[0] } else { next[1] };
            let mut cross = |k: usize| {
                if next[k] >= 1. || more[k] == 0 {
                    return Some((left, 1.));
                }
                at = at.wrapping_add_signed(step[k]);
                left *= 1. - self.cells[at][k];
                if left < 0.04 {
                    return Some((0., next[k]));
                }
                more[k] -= 1;
                next[k] += each[k];
                None
            };
            let end = if z {
                cross(2)
            } else if x {
                cross(0)
            } else {
                cross(1)
            };
            if let Some(hit) = end {
                return hit;
            }
        }
    }
}

impl Dawn {
    fn coordinates(i: usize) -> [usize; 3] {
        let [width, depth, _] = PLACES;
        [i % width, i / width % depth, i / (width * depth)]
    }

    /// Adjacent places, including the centre, in the same order as the grid.
    /// The smoothing radius is one and a half steps along each axis.
    fn nearby(i: usize) -> impl Iterator<Item = usize> {
        let [width, depth, height] = PLACES;
        let [x, y, z] = Self::coordinates(i);
        let span = |at: usize, count| at.saturating_sub(1)..(at + 2).min(count);
        span(z, height).flat_map(move |k| {
            span(y, depth)
                .flat_map(move |j| span(x, width).map(move |i| i + width * (j + depth * k)))
        })
    }

    /// Where each place is in the box of a hall. Storeys share its heights.
    fn places([lo, hi]: [V3; 2], between: Option<[f32; 2]>) -> impl Iterator<Item = V3> {
        let share = |[lo, hi]: [f32; 2], i: usize, all: usize| {
            lo + (hi - lo) * (i as f32 + 0.5) / all as f32
        };
        (0..ALL).map(move |i| {
            let of = Self::coordinates(i);
            std::array::from_fn(|k| match between {
                Some([end, _]) if k == 2 && of[2] < LOWER => share([lo[2], end], of[2], LOWER),
                Some([_, from]) if k == 2 => share([from, hi[2]], of[2] - LOWER, PLACES[2] - LOWER),
                _ => share([lo[k], hi[k]], of[k], PLACES[k]),
            })
        })
    }

    /// Find where light gets into a hall with these pieces around it.
    pub fn new(plan: &Plan, standing: &[Piece], hall: &Hall) -> Self {
        let halls: Vec<[V3; 2]> = plan.ends(hall).collect();
        let lo: V3 =
            std::array::from_fn(|k| halls.iter().map(|h| h[0][k]).fold(f32::MAX, f32::min));
        let hi: V3 =
            std::array::from_fn(|k| halls.iter().map(|h| h[1][k]).fold(f32::MIN, f32::max));
        let gable = |[lo, hi]: [V3; 2]| 0.5 * hall.pitch * (hi[0] - lo[0]).min(hi[1] - lo[1]);
        let high = gable(halls[0]);
        let from = lo.map(|v| v - WALL);
        let to = [hi[0] + WALL, hi[1] + WALL, hi[2] + high + WALL];
        let size: [usize; 3] = std::array::from_fn(|k| ((to[k] - from[k]) / CELL).ceil() as usize);
        let mut dark = Dark {
            from,
            size,
            cells: vec![[0.; 3]; size.iter().product()],
        };
        let near = |p: &&Piece| {
            let [a, b] = plan.box_of(p.seat(plan));
            (0..3).all(|k| a[k] < to[k] && b[k] > from[k])
        };
        let mut lamps = Vec::new();
        for (at, _) in plan.fires(standing.iter().map(|p| p.seat(plan))) {
            // Of its flames, clear of the logs.
            let at = [at[0], at[1], at[2] + 0.2];
            if (0..3).all(|k| (from[k]..to[k]).contains(&at[k])) {
                lamps.push(at);
            }
        }
        let hearths = lamps.len();
        for piece in standing.iter().filter(near) {
            let seat = piece.seat(plan);
            if seat.material != Material::Glass {
                dark.fill(plan, piece);
            } else if [LIT, FIRESIDE].contains(&seat.paint) {
                lamps.push(piece.center(plan));
            }
        }
        let between = plan.between(hall);
        let places: Vec<V3> = Self::places([lo, hi], between).collect();
        Self {
            openings: openings(&dark, &halls, gable),
            home: homes(&places, &halls),
            halls,
            apart: apart(
                &dark,
                &places,
                between.unwrap_or([hi[2]; 2]),
                [lo[2], hi[2]],
            ),
            dark,
            ends: [lo, hi],
            between,
            places,
            lamps,
            hearths,
            seen: Vec::with_capacity(ALL),
        }
    }

    /// Look around from this many more places, and tell the light once that was
    /// done from all of them.
    pub fn advance(&mut self, places: usize) -> Option<Daylight> {
        for i in self.seen.len()..ALL.min(self.seen.len() + places) {
            self.seen.push(self.look(i));
        }
        (self.seen.len() == ALL).then(|| self.light())
    }

    /// Where the sun shines in: each patch on the floor, a wall or a chair, which way
    /// it looks, and how much light it gets.
    fn patches(&self, sun: V3) -> Vec<Opening> {
        let ways = |far: f32| sun.map(|v| v * far);
        let long = self.size().iter().map(|v| v * v).sum::<f32>().sqrt();
        let mut all = std::collections::BTreeMap::<_, (V3, f32)>::new();
        for &(at, out, open) in &self.openings {
            let facing: f32 = (0..3).map(|k| out[k] * sun[k]).sum();
            // Its jambs and the eaves are in the way of what comes in aslant.
            let much = open * facing.max(0.) * self.dark.follow(at, ways(1.5)).0;
            if much < 1e-3 {
                continue;
            }
            let (left, gone) = self.dark.follow(at, ways(-long));
            if left > 0. {
                continue;
            }
            let there: V3 = std::array::from_fn(|k| at[k] - sun[k] * long * gone);
            let stops = self.dark.cells[self.dark.index(
                self.dark
                    .cell(std::array::from_fn(|k| there[k] - 0.01 * sun[k])),
            )];
            let on = |k: usize| stops[k] * sun[k].abs();
            let k = (0..3).fold(2, |best, k| if on(k) > on(best) { k } else { best });
            let patch = all.entry((self.closest(there), k)).or_insert(([0.; 3], 0.));
            (0..3).for_each(|k| patch.0[k] += much * there[k]);
            patch.1 += much;
        }
        let patch = |((_, k), (sum, much)): ((usize, usize), (V3, f32))| {
            let mut out = [0.; 3];
            out[k] = sun[k].signum();
            // Light starts in the air before it.
            let at = std::array::from_fn(|k| sum[k] / much + 1.5 * CELL * out[k]);
            (at, out, much)
        };
        all.into_iter().map(patch).collect()
    }

    /// What patches of sun throw on to all places, like [`Daylight::light`], if the sun
    /// is in that direction. All has to be looked at before.
    pub fn sunshine(&self, sun: V3) -> Vec<[f32; 4]> {
        let patches = self.patches(sun);
        let first = self.places.iter().map(|&place| {
            let mut light = [0.; 4];
            for &(at, out, much) in &patches {
                let way: V3 = std::array::from_fn(|k| at[k] - place[k]);
                let far = way.iter().map(|v| v * v).sum::<f32>();
                let ray = way.map(|v| v / far.sqrt().max(1e-3));
                let facing: f32 = (0..3).map(|k| -ray[k] * out[k]).sum();
                if facing > 0. {
                    let part = much * facing / (4. * std::f32::consts::PI * far + 2. * much);
                    add(
                        &mut light,
                        SUNLIT * part * self.dark.follow(place, way).0,
                        ray,
                    );
                }
            }
            light
        });
        self.thrown(first.collect())
    }

    /// A wall behind a cupboard takes its light from places in that. They have as much as the
    /// air around it.
    fn aired(&self, mut light: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
        let [width, depth, _] = PLACES;
        for i in (0..ALL).filter(|&i| self.seen[i].shut) {
            let [x, y, _] = Self::coordinates(i);
            // Each place beside it, and where it is known whether a wall is between them.
            let beside = [
                (x > 0).then(|| (i - 1, i - 1)),
                (x + 1 < width).then(|| (i + 1, i)),
                (y > 0).then(|| (i - width, ALL + i - width)),
                (y + 1 < depth).then(|| (i + width, ALL + i)),
            ];
            let open = |&(j, wall): &(usize, usize)| !self.seen[j].shut && self.apart[wall] == OPEN;
            let around: Vec<_> = beside.into_iter().flatten().filter(open).collect();
            if !around.is_empty() {
                let sum = |k: usize| around.iter().map(|&(j, _)| light[j][k]).sum::<f32>();
                light[i] = std::array::from_fn(|k| sum(k) / around.len() as f32);
            }
        }
        light
    }

    /// With what walls, floor and ceiling throw on, a few times.
    fn thrown(&self, first: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
        let mut all = self.aired(first.clone());
        for _ in 0..3 {
            let last = std::mem::replace(&mut all, first.clone());
            for (light, seen) in all.iter_mut().zip(&self.seen) {
                for (ray, meets) in DIRECTIONS.iter().zip(seen.meets) {
                    if let Some(there) = meets {
                        let on = falls(&last[there], ray.map(|v| -v));
                        add(light, BACK * on / RAYS as f32, *ray);
                    }
                }
            }
            all = self.aired(all);
        }
        let smooth = self.home.iter().map(|&i| {
            let beside = &self.seen[i].beside;
            let whole: f32 = beside.iter().map(|b| b.1).sum();
            let mut mean = [0.; 4];
            for &(j, much) in beside {
                (0..4).for_each(|k| mean[k] += all[j][k] * much / whole);
            }
            mean
        });
        smooth.collect()
    }

    fn lamplight(&self, place: V3, lamps: &[V3]) -> [f32; 4] {
        let mut evening = [0.; 4];
        for &lamp in lamps {
            let way: V3 = std::array::from_fn(|k| -(lamp[k] - place[k]));
            let far = way.iter().map(|v| v * v).sum::<f32>().max(0.3);
            let sees = LAMP / far * self.dark.follow(lamp, way).0;
            add(&mut evening, sees, way.map(|v| -v / far.sqrt()));
        }
        evening
    }

    fn look(&self, i: usize) -> Seen {
        let (dark, place) = (&self.dark, self.places[i]);
        if self.home[i] != i {
            return Seen {
                first: [[0.; 4]; 2],
                meets: [None; RAYS],
                beside: Vec::new(),
                shut: true,
            };
        }
        let to = |p: V3| -> V3 { std::array::from_fn(|k| p[k] - place[k]) };
        let mut day = [0.; 4];
        for &(at, normal, open) in &self.openings {
            let way = to(at);
            let far = way.iter().map(|v| v * v).sum::<f32>();
            let long = far.sqrt().max(1e-3);
            let ray = way.map(|v| v / long);
            let facing: f32 = (0..3).map(|k| ray[k] * normal[k]).sum();
            if facing <= 0. {
                continue;
            }
            // Of all that is seen from there, this much is the opening.
            let part = open * facing / (4. * std::f32::consts::PI * far + 2. * open);
            let sees = part * outside(ray[2]) * dark.follow(place, way).0;
            add(&mut day, sees, ray);
        }
        let evening = self.lamplight(place, &self.lamps);
        let size = self.size();
        let far = size.iter().map(|v| v * v).sum::<f32>().sqrt();
        let mut meets = [None; RAYS];
        let mut sees = 0.;
        for (meets, ray) in meets.iter_mut().zip(DIRECTIONS.iter()) {
            let way = ray.map(|v| v * far);
            let (left, gone) = dark.follow(place, way);
            sees += far * gone / RAYS as f32;
            let there = std::array::from_fn(|k| place[k] + way[k] * gone);
            *meets = (left == 0.).then(|| self.closest(there));
        }
        // Few rays leave streaks, which go away with some light of the places beside.
        let much = |j: usize| {
            let (a, b) = (Self::coordinates(i), Self::coordinates(j));
            let steps: usize = (0..3).map(|k| a[k].abs_diff(b[k])).sum();
            let sees = dark.follow(place, to(self.places[j])).0 > 0.5;
            sees.then(|| (j, 0.4_f32.powi(steps as i32)))
        };
        Seen {
            first: [day, evening],
            meets,
            beside: Self::nearby(i)
                .filter(|&j| self.home[j] == j)
                .filter_map(much)
                .collect(),
            shut: sees < AIR,
        }
    }

    fn size(&self) -> V3 {
        std::array::from_fn(|k| self.ends[1][k] - self.ends[0][k])
    }

    /// The place in a hall that is closest to a point.
    fn closest(&self, p: V3) -> usize {
        let size = self.size();
        let share = |far: f32, all: usize| ((far * all as f32) as usize).min(all - 1);
        let mut of: [usize; 3] =
            std::array::from_fn(|k| share((p[k] - self.ends[0][k]) / size[k], PLACES[k]));
        if let Some([end, from]) = self.between {
            let (lo, hi) = (self.ends[0][2], self.ends[1][2]);
            of[2] = if p[2] < 0.5 * (end + from) {
                share((p[2] - lo) / (end - lo), LOWER)
            } else {
                LOWER + share((p[2] - from) / (hi - from), PLACES[2] - LOWER)
            };
        }
        self.home[of[0] + PLACES[0] * (of[1] + PLACES[1] * of[2])]
    }

    /// Update the completed field from this same dawn when the fires change.
    /// Keep the geometry, sunlight and full-strength lamp samples intact.
    pub fn set_hearths(&self, field: &mut Daylight, lit: bool) -> bool {
        if self.hearths == 0 || field.hearths_lit == lit || self.seen.len() != ALL {
            return false;
        }
        field.hearths_lit = lit;
        let evening = &mut field.light[ALL..];
        if !lit && self.hearths == self.lamps.len() {
            evening.fill([0.; 4]);
            field.glow.fill(0.);
        } else {
            let first = if lit {
                self.seen.iter().map(|s| s.first[1]).collect()
            } else {
                let glass = &self.lamps[self.hearths..];
                self.places
                    .iter()
                    .map(|&p| self.lamplight(p, glass))
                    .collect()
            };
            evening.copy_from_slice(&self.thrown(first));
            field.glow = self.glow(evening);
        }
        true
    }

    fn glow(&self, evening: &[[f32; 4]]) -> Vec<f32> {
        let (lo, size) = (self.ends[0], self.size());
        // What gets out spreads from there as from a lit pane.
        let panes: Vec<(V3, V3, f32)> = self
            .openings
            .iter()
            .map(|&(at, out, open)| {
                let there = &evening[self.closest(at)];
                (at, out, open * falls(there, out.map(|v| -v)))
            })
            .filter(|p| p.2 > 0.)
            .collect();
        let glow = (0..GLOW * GLOW).map(|i| {
            let of = [i % GLOW, i / GLOW].map(|v| (v as f32 + 0.5) / GLOW as f32);
            let [x, y] = [0, 1].map(|k| lo[k] - AROUND + (size[k] + 2. * AROUND) * of[k]);
            let falls = |(at, out, much): &(V3, V3, f32)| {
                let way = [x - at[0], y - at[1], lo[2] - at[2]];
                let far = way.iter().map(|v| v * v).sum::<f32>();
                let facing: f32 = (0..3).map(|k| way[k] * out[k]).sum();
                much * facing.max(0.) / far.sqrt() / (std::f32::consts::PI * (far + 0.2))
            };
            panes.iter().map(falls).sum()
        });
        glow.collect()
    }

    /// Put together what was seen from everywhere.
    fn light(&self) -> Daylight {
        let [lo, hi] = self.halls[0];
        let thrown = |of: usize| self.thrown(self.seen.iter().map(|s| s.first[of]).collect());
        let mut light = thrown(0);
        if self.lamps.is_empty() {
            light.resize(2 * ALL, [0.; 4]);
        } else {
            light.extend(thrown(1));
        }
        let glow = self.glow(&light[ALL..]);
        let walls = (0..4 * WALLS[0] * WALLS[1]).map(|i| {
            let (side, i) = (i / (WALLS[0] * WALLS[1]), i % (WALLS[0] * WALLS[1]));
            let (k, on) = (side / 2, [i % WALLS[0], i / WALLS[0]]);
            let (from, out) = if side % 2 == 0 { (lo, -1.) } else { (hi, 1.) };
            let mut at = from;
            for (j, on, all) in [(1 - k, on[0], WALLS[0]), (2, on[1], WALLS[1])] {
                at[j] = lo[j] + (hi[j] - lo[j]) * (on as f32 + 0.5) / all as f32;
            }
            if leads(&self.halls, at, k, out) {
                0.
            } else {
                self.dark.through(at, k, out * WALL)
            }
        });
        Daylight {
            glow,
            walls: walls.collect(),
            apart: self.apart.clone(),
            openings: self.openings.clone(),
            lamps: self.lamps.clone(),
            hearths_lit: true,
            light,
        }
    }
}

impl Daylight {
    /// The light in a hall with these pieces around it.
    pub fn of(plan: &Plan, standing: &[Piece], hall: &Hall) -> Self {
        let light = Dawn::new(plan, standing, hall).advance(ALL);
        light.expect("it was looked at from everywhere")
    }

    /// Whether it will be the same. Most blows open nothing.
    pub fn stays(&self, next: &Dawn) -> bool {
        self.openings == next.openings && self.lamps == next.lamps && self.apart == next.apart
    }
}

/// How bright it is outside, where one looks up that steeply.
fn outside(up: f32) -> f32 {
    0.25 + 0.75 * (0.5 + 4. * up).clamp(0., 1.)
}

fn add(light: &mut [f32; 4], much: f32, ray: V3) {
    light[0] += much;
    (0..3).for_each(|k| light[k + 1] += much * ray[k]);
}

/// How much light falls on a face that looks along `n`. What comes from one side
/// is a lobe around it, so it takes nothing from a face that looks away.
pub fn falls(light: &[f32; 4], n: V3) -> f32 {
    let long = light[1..].iter().map(|v| v * v).sum::<f32>().sqrt();
    let toward: f32 = (0..3).map(|k| light[k + 1] * n[k]).sum::<f32>() / long.max(1e-6);
    // 1 is all from there, 0 the same from everywhere.
    let one = (long / light[0].max(1e-6)).min(1.);
    let even = (1. - one) / (1. + one);
    let sharp = 1. + 2. * one;
    let lobe = (sharp + 1.) * (0.5 + 0.5 * toward).max(0.).powf(sharp);
    light[0] * (even + (1. - even) * lobe)
}

/// Both the direct and reflected light use the same evenly spread directions.
static DIRECTIONS: LazyLock<[V3; RAYS]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let z = 1. - (2 * i + 1) as f32 / RAYS as f32;
        let (s, c) = (i as f32 * 2.399_963).sin_cos();
        let r = (1. - z * z).sqrt();
        [r * c, r * s, z]
    })
});

/// Where walls stand between places of [`Daylight::apart`]. Those reach up to the
/// ceiling of their storey, and furniture does not.
fn apart(
    dark: &Dark,
    places: &[V3],
    [end, from]: [f32; 2],
    [floor, ceiling]: [f32; 2],
) -> Vec<f32> {
    let below = |lo: f32, hi: f32| lo + 0.9 * (hi - lo);
    let highest = |p: V3| {
        if p[2] < end {
            below(floor, end)
        } else {
            below(from, ceiling)
        }
    };
    let wall = |i: usize, k: usize, high: bool| {
        let next = [1, PLACES[0]][k];
        if i / next % PLACES[k] + 1 == PLACES[k] {
            return OPEN;
        }
        let [a, b] = [places[i], places[i + next]].map(|p| {
            let z = if high { highest(p) } else { p[2] };
            [p[0], p[1], z]
        });
        let way: V3 = std::array::from_fn(|k| b[k] - a[k]);
        let (left, gone) = dark.follow(a, way);
        if left > 0. {
            return OPEN;
        }
        0.5 * (gone + 1. - dark.follow(b, way.map(|v| -v)).1)
    };
    let both = |i, k| wall(i, k, true).max(wall(i, k, false));
    let all = (0..2).flat_map(|k| (0..ALL).map(move |i| both(i, k)));
    all.collect()
}

/// Whether a place is above the floor of a hall, and so far from its walls.
fn covers([lo, hi]: &[V3; 2], p: V3, far: f32) -> bool {
    (0..2).all(|k| lo[k] + far < p[k] && p[k] < hi[k] - far)
}

/// Whether what is beyond a wall across k is another one of the halls.
fn leads(halls: &[[V3; 2]], mut at: V3, k: usize, out: f32) -> bool {
    at[k] += out * CELL;
    k < 2 && halls.iter().any(|hall| covers(hall, at, 0.))
}

/// For each place the closest one on its level that lies in a hall, and not in the wall
/// between two of them.
fn homes(places: &[V3], halls: &[[V3; 2]]) -> Vec<usize> {
    let within = |p: V3| halls.iter().any(|hall| covers(hall, p, CELL));
    let level = PLACES[0] * PLACES[1];
    let home = |i: usize| {
        if within(places[i]) {
            return i;
        }
        let far = |j: &usize| {
            (places[*j][0] - places[i][0]).powi(2) + (places[*j][1] - places[i][1]).powi(2)
        };
        let all = i / level * level..(i / level + 1) * level;
        let all = all.filter(|&j| within(places[j]));
        all.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(i)
    };
    (0..places.len()).map(home).collect()
}

/// Where light gets in through the walls and the roofs of halls, but not from one to another.
/// What their ceilings are higher than their walls is told by `gable`.
fn openings(dark: &Dark, halls: &[[V3; 2]], gable: impl Fn([V3; 2]) -> f32) -> Vec<Opening> {
    let mut all = Vec::new();
    let sides = [(0, -1.), (0, 1.), (1, -1.), (1, 1.), (2, 1.)];
    for (&[lo, hi], (k, out)) in halls.iter().flat_map(|h| sides.map(|side| (h, side))) {
        let [i, j] = [(k + 1) % 3, (k + 2) % 3];
        let count = |k: usize| ((hi[k] - lo[k]) / STEP).round().max(1.);
        let (n, m) = (count(i), count(j));
        let area = (hi[i] - lo[i]) * (hi[j] - lo[j]) / (n * m);
        for s in 0..(n * m) as usize {
            let mut at = [if out > 0. { hi[k] } else { lo[k] }; 3];
            at[i] = lo[i] + (hi[i] - lo[i]) * ((s % n as usize) as f32 + 0.5) / n;
            at[j] = lo[j] + (hi[j] - lo[j]) * ((s / n as usize) as f32 + 0.5) / m;
            if leads(halls, at, k, out) {
                continue;
            }
            let thick = if k == 2 { gable([lo, hi]) + WALL } else { WALL };
            let open = dark.through(at, k, out * thick);
            if open > 0.05 {
                let mut normal = [0.; 3];
                normal[k] = out;
                all.push((at, normal, open * area));
            }
        }
    }
    let each = all.len().div_ceil(OPENINGS).max(1);
    let some = all.into_iter().step_by(each);
    some.map(|(at, normal, open)| (at, normal, open * each as f32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{cottage, Building, Frame, House, Seat};
    use super::*;

    #[test]
    fn rays_through_a_corner_visit_the_same_faces_in_both_directions() {
        let mut dark = Dark {
            from: [0.; 3],
            size: [2; 3],
            cells: vec![[1.; 3]; 8],
        };
        // Equal distances cross y, x, then z. Any other face stops the ray.
        for (start, step, indices) in [(0.5, 1., [2, 3, 7]), (1.5, -1., [5, 4, 0])] {
            let [y, x, z] = indices;
            dark.cells[y][1] = 0.25;
            dark.cells[x][0] = 0.5;
            dark.cells[z][2] = 0.75;
            let from = [start * CELL; 3];
            let way = [step * CELL; 3];
            assert_eq!(dark.follow(from, way), (0.09375, 1.));
            dark.cells[x][0] = 1.;
            assert_eq!(dark.follow(from, way), (0., 0.5));
        }
    }

    #[test]
    fn smoothing_visits_only_the_nearby_places_in_grid_order() {
        let places: Vec<_> = Dawn::places([[0.; 3], PLACES.map(|n| n as f32)], None).collect();
        for (i, p) in places.iter().enumerate() {
            let near = (0..ALL).filter(|&j| (0..3).all(|k| (p[k] - places[j][k]).abs() < 1.5));
            assert!(Dawn::nearby(i).eq(near), "place {i}");
        }
    }

    fn mean(light: &Daylight) -> f32 {
        light.light[..ALL].iter().map(|l| l[0]).sum::<f32>() / ALL as f32
    }

    /// The light in an empty cottage. `stays` may change the stones of the end
    /// without a chimney, and tells which of them are there.
    fn within(stays: impl Fn(&mut Seat) -> bool) -> Daylight {
        let mut plan = Building::Cottage.plan(5, Frame::level([0.; 3]));
        let end = f32::from(cottage::LONG - cottage::THICK) * super::super::CELL - 0.01;
        let mut left = Vec::new();
        for s in 0..plan.seats.len() {
            if plan.seats[s].frame >= cottage::LATTICES {
                continue;
            }
            let inner = plan.box_of(&plan.seats[s])[0][0] <= end;
            if inner || stays(&mut plan.seats[s]) {
                left.push(plan.whole(s as u16));
            }
        }
        Daylight::of(&plan, &left, &plan.halls[0])
    }

    /// Wherever the edges of the cells are beside them.
    #[test]
    fn a_wall_keeps_light_out_beside_its_windows() {
        for (long, deep, inner) in [(8540, 6100, 4959), (9760, 7320, 6179)] {
            for house in [House::PLAIN, House::PLAIN.higher()] {
                let house = House {
                    long,
                    deep,
                    inner,
                    ..house
                };
                let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
                let light = Daylight::of(&plan, &plan.built().pieces, &plan.halls[0]);
                let sides = light.walls.chunks(WALLS[0] * WALLS[1]);
                for (side, open) in sides.enumerate() {
                    let open = open.iter().sum::<f32>() / open.len() as f32;
                    assert!((0.01..0.3).contains(&open), "side {side}: {open}");
                }
            }
        }
    }

    /// Or the wall behind it would be black.
    #[test]
    fn a_cupboard_has_the_light_of_the_air_around_it() {
        let house = House {
            long: 9760,
            deep: 7320,
            inner: 6179,
            ..House::PLAIN.higher()
        };
        let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
        let mut dawn = Dawn::new(&plan, &plan.built().pieces, &plan.halls[0]);
        let light = dawn.advance(ALL).unwrap();
        // Two of them are in the wardrobe upstairs, whose doors are shut.
        let shut: Vec<_> = (0..ALL).filter(|&i| dawn.seen[i].shut).collect();
        assert!(
            shut.iter()
                .filter(|&&i| i >= LOWER * PLACES[0] * PLACES[1])
                .count()
                >= 2
        );
        for i in shut {
            let part = light.light[i][0] / mean(&light);
            assert!(part > 0.15, "place {i}: {part}");
        }
    }

    #[test]
    fn a_room_in_front_is_lit_by_its_own_windows() {
        let ahead = |h: &House| h.ahead && !h.mirrored;
        let house = House::shapes()
            .into_iter()
            .find(ahead)
            .expect("one of them");
        let plan = Building::House(house).plan(5, Frame::level([0.; 3]));
        let dawn = Dawn::new(&plan, &plan.built().pieces, &plan.halls[0]);
        let [main, room] = dawn.halls[..] else {
            panic!("it has two");
        };
        // None comes from the house through the way in, as if that led outside.
        let inner = |(at, out, _): &&Opening| out[1] < 0. && at[1] > room[1][1] - CELL;
        let inner: Vec<_> = dawn.openings.iter().filter(inner).collect();
        assert!(
            !inner.is_empty()
                && inner
                    .iter()
                    .all(|(at, ..)| !covers(&room, [at[0], room[0][1] + 1., 0.], 0.))
        );
        let street = dawn
            .openings
            .iter()
            .filter(|(at, ..)| at[1] < room[0][1] + CELL);
        assert!(street.count() > 5);
        let (places, home) = (dawn.places.clone(), dawn.home.clone());
        let light = { dawn }.advance(ALL).expect("all of it");
        let own = (0..ALL).filter(|&i| home[i] == i && covers(&room, places[i], 0.));
        let own: Vec<_> = own.collect();
        assert!(own.len() >= 4 * PLACES[2], "{}", own.len());
        for i in own {
            assert!(
                light.light[i][0] > 0.01,
                "{:?} {:?}",
                places[i],
                light.light[i]
            );
        }
        // Beside it, before the front, the light is that of the closest place within.
        let beside: Vec<_> = (0..ALL).filter(|&i| home[i] != i).collect();
        assert!(beside.len() > PLACES[2]);
        for i in beside {
            assert!(!covers(&main, places[i], CELL) && home[home[i]] == home[i]);
            assert_eq!(light.light[i], light.light[home[i]]);
        }
    }

    #[test]
    fn light_comes_in_where_a_wall_is_open() {
        let before = within(|_| true);
        // It is a room, not a field and not a cellar.
        assert!((0.01..0.2).contains(&mean(&before)), "{}", mean(&before));
        let after = within(|_| false);
        assert!(mean(&after) > 1.5 * mean(&before));
        // Most of it is beside the hole, on what looks that way.
        let row = PLACES[0] * (PLACES[1] / 2 + PLACES[1] * (PLACES[2] / 2));
        let [far, near] = [row, row + PLACES[0] - 1].map(|i| after.light[i]);
        assert!(near[0] > 1.5 * far[0], "{near:?} {far:?}");
        let [out, back] = [1., -1.].map(|x| falls(&near, [x, 0., 0.]));
        assert!(out > 3. * back, "{out} {back}");
    }

    #[test]
    fn a_lamp_shines_until_it_is_broken() {
        let evening = |light: &Daylight| light.light[ALL..].iter().map(|l| l[0]).sum::<f32>();
        let lamp = within(|seat| {
            (seat.material, seat.paint) = (Material::Glass, LIT);
            true
        });
        assert!(evening(&lamp) > 0.);
        let dark = within(|_| false);
        assert_eq!(evening(&dark), 0.);
        // Its windows are bright on the ground around it.
        assert!(lamp.glow.iter().any(|&v| v > 0.01));
        assert!(dark.glow.iter().all(|&v| v == 0.));
    }

    #[test]
    fn switching_a_hearth_preserves_the_glass_and_cannot_relight_destroyed_logs() {
        let mut plan = Building::Cottage.plan(5, Frame::level([0.; 3]));
        let hall = &plan.halls[0];
        // Keep the shell and the real logs, with and without independent lamps.
        let mut standing: Vec<_> = (0..plan.seats.len())
            .filter(|&s| plan.seats[s].frame < cottage::LATTICES || plan.seats[s].burns())
            .map(|s| plan.whole(s as u16))
            .collect();
        let mut bare = Dawn::new(&plan, &standing, hall);
        let mut field = bare.advance(ALL).unwrap();
        assert!(field.light[ALL..].iter().any(|v| v[0] > 0.));
        assert!(bare.set_hearths(&mut field, false));
        assert!(field.light[ALL..].iter().all(|v| *v == [0.; 4]));
        assert!(field.glow.iter().all(|&v| v == 0.));

        for (x, paint) in [(2400, LIT), (4200, FIRESIDE)] {
            let glass = Seat::new([x, 1500, 1700], [70; 3], Material::Glass).paint(paint);
            plan.seats.push(glass);
            standing.push(plan.whole((plan.seats.len() - 1) as u16));
        }
        let mut dawn = Dawn::new(&plan, &standing, hall);
        let mut field = dawn.advance(ALL).unwrap();
        let lit = field.clone();
        assert!(!dawn.set_hearths(&mut field, true));
        assert!(dawn.set_hearths(&mut field, false));
        assert!(!dawn.set_hearths(&mut field, false));
        assert!(field.stays(&dawn));
        assert_ne!(&field.light[ALL..], &lit.light[ALL..]);
        assert!(field.glow.iter().any(|&v| v > 0.));

        // The same logs, no longer burning, must leave exactly the same light.
        let mut cold = plan.clone();
        for seat in cold.seats.iter_mut().filter(|seat| seat.burns()) {
            seat.paint = super::super::BARK;
        }
        let expected = Daylight::of(&cold, &standing, hall);
        assert_eq!(field.light, expected.light);
        assert_eq!(field.glow, expected.glow);
        assert!(dawn.set_hearths(&mut field, true));
        assert_eq!(field, lit);

        // New damage received while switched off replaces the old cache.
        assert!(dawn.set_hearths(&mut field, false));
        standing.retain(|p| !p.seat(&plan).burns());
        let mut damaged = Dawn::new(&plan, &standing, hall);
        assert!(!field.stays(&damaged));
        let mut field = damaged.advance(ALL).unwrap();
        let glass = field.clone();
        assert!(!damaged.set_hearths(&mut field, false));
        assert!(!damaged.set_hearths(&mut field, true));
        assert_eq!(field, glass);
    }

    #[test]
    fn a_hole_is_mirrored_in_the_wall_that_has_it() {
        let open = |light: Daylight| -> Vec<f32> {
            let sides = light.walls.chunks(WALLS[0] * WALLS[1]);
            sides
                .map(|s| s.iter().sum::<f32>() / s.len() as f32)
                .collect()
        };
        let [before, after] = [open(within(|_| true)), open(within(|_| false))];
        assert!(before[1] < 0.2 && after[1] > 0.8, "{before:?} {after:?}");
        // The others have a door and windows, and kept them.
        for side in [0, 2, 3] {
            assert!((after[side] - before[side]).abs() < 0.01, "{side}");
            assert!((0.05..0.5).contains(&before[side]), "{before:?}");
        }
    }

    #[test]
    fn a_wall_within_keeps_the_light_of_two_rooms_apart() {
        let mut plan = Building::House(super::super::House::PLAIN).plan(5, Frame::level([0.; 3]));
        let of = |plan: &Plan| {
            let all: Vec<_> = (0..plan.seats.len())
                .map(|s| plan.whole(s as u16))
                .collect();
            Daylight::of(plan, &all, &plan.halls[0])
        };
        let walls = |light: &Daylight| light.apart.iter().filter(|&&v| v != OPEN).count();
        let light = of(&plan);
        assert!(walls(&light) >= 20, "{}", walls(&light));
        assert!(light
            .apart
            .iter()
            .all(|&v| v == OPEN || (0. ..=1.).contains(&v)));
        // A cottage is one room, with a chimney in it.
        assert!(walls(&within(|_| true)) < 4);
        plan.seats
            .iter_mut()
            .for_each(|s| s.material = Material::Glass);
        assert_eq!(walls(&of(&plan)), 0);
    }

    #[test]
    fn a_patch_of_sun_lights_the_wall_beside_it_and_the_ceiling_above() {
        let plan = Building::Cottage.plan(5, Frame::level([0.; 3]));
        let end = f32::from(cottage::LONG - cottage::THICK) * super::super::CELL - 0.01;
        let left: Vec<_> = (0..plan.seats.len())
            .filter(|&s| plan.seats[s].frame < cottage::LATTICES)
            .filter(|&s| plan.box_of(&plan.seats[s])[0][0] <= end)
            .map(|s| plan.whole(s as u16))
            .collect();
        let mut dawn = Dawn::new(&plan, &left, &plan.halls[0]);
        dawn.advance(ALL).expect("it was looked at from everywhere");
        let mean = |sun: V3| {
            let light = dawn.sunshine(sun);
            light.iter().map(|l| l[0]).sum::<f32>() / ALL as f32
        };
        // The end of the cottage that looks east is gone.
        let low = std::f32::consts::FRAC_1_SQRT_2;
        let (east, west) = (mean([low, 0., low]), mean([-low, 0., low]));
        assert!(east > 0.02 && east > 4. * west, "{east} {west}");
        // It comes from the floor.
        let light = dawn.sunshine([low, 0., low]);
        let near = light[PLACES[0] - 2 + PLACES[0] * (PLACES[1] / 2 + PLACES[1] * 3)];
        let [down, up] = [-1., 1.].map(|z| falls(&near, [0., 0., z]));
        assert!(down > 2. * up, "{down} {up}");
        // Nothing of it is left at night.
        assert_eq!(mean([0., 0., -1.]), 0.);
    }

    #[test]
    fn glass_lets_light_in() {
        let glass = within(|seat| {
            seat.material = Material::Glass;
            true
        });
        assert_eq!(glass, within(|_| false));
    }

    #[test]
    fn it_does_not_matter_in_how_many_steps_it_is_worked_out() {
        let plan = Building::House(super::super::House::PLAIN).plan(5, Frame::level([0.; 3]));
        let mut all: Vec<_> = (0..plan.seats.len())
            .map(|s| plan.whole(s as u16))
            .collect();
        let hall = &plan.halls[0];
        let whole = Daylight::of(&plan, &all, hall);
        let mut dawn = Dawn::new(&plan, &all, hall);
        assert!(whole.stays(&dawn));
        let steps = std::iter::from_fn(|| Some(dawn.advance(70))).take(8);
        let steps: Vec<_> = steps.collect();
        assert!(steps[..7].iter().all(Option::is_none));
        assert_eq!(steps[7].as_ref(), Some(&whole));
        // It is another one without a wall.
        all.retain(|p| plan.box_of(p.seat(&plan))[1][0] > 1.);
        assert!(!whole.stays(&Dawn::new(&plan, &all, hall)));
    }
}
