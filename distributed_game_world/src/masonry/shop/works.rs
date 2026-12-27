//! What bricklayers and joiners need: walls seen from their front, bricks that
//! are laid around whatever is there already, arches, and frames with panes.
use super::{CORNICE, COURSE, HALF, LONG, PLINTH, QUARTER, THICK, TOP};
use crate::masonry::{roll, Form, Frame, Material, Plan, Seat};
use Material::{Brick, Glass, Limestone};

/// The turn of something that rises by so much for each metre inward.
pub(super) fn leans(rise: f32) -> [f32; 4] {
    let half = 0.5 * rise.atan();
    [half.sin(), 0., 0., half.cos()]
}

/// From 0 to 1, much alike at places closer than `wide` (mm).
fn patches(at: [i16; 2], wide: f32) -> f32 {
    let at = at.map(|v| f32::from(v) / wide);
    let [x, y] = at.map(|v| v.fract() * v.fract() * (3. - 2. * v.fract()));
    let corner = |i, j| roll(wide as u32 + at[0] as u32 + i, at[1] as u32 + j);
    let row = |j| corner(0, j) * (1. - x) + corner(1, j) * x;
    row(0) * (1. - y) + row(1) * y
}

/// Some of the lattice: its lower and its upper corner (mm).
pub(super) type Space = [[i16; 3]; 2];
/// From where to where along one axis (mm).
pub(super) type Span = [i16; 2];

/// The front of a wall: its foot at the left end, as one sees it, by how many
/// quarter turns it looks away from the front of the building, and its length.
#[derive(Clone, Copy, Debug)]
pub(super) struct Face {
    pub at: [i16; 2],
    pub turn: u8,
    pub long: i16,
}

impl Face {
    /// Something on the lattice that is so far along the wall, in from its
    /// front, and up.
    pub fn space(self, along: Span, deep: Span, up: Span) -> Space {
        let [x, y] = self.at;
        let [p, q] = [0, 1].map(|i| {
            let (a, d) = (along[i], deep[i]);
            match self.turn {
                0 => [x + a, y + d],
                1 => [x - d, y + a],
                2 => [x - a, y - d],
                _ => [x + d, y - a],
            }
        });
        let side = |pick: fn(i16, i16) -> i16, z| [pick(p[0], q[0]), pick(p[1], q[1]), z];
        [side(i16::min, up[0]), side(i16::max, up[1])]
    }

    /// The best work is for the street.
    fn bond(self) -> Bond {
        if self.turn == 0 {
            Bond::Flemish
        } else {
            Bond::Garden
        }
    }

    /// The lattice that runs along it, in and up.
    pub fn frame(self) -> Frame {
        let half = std::f32::consts::FRAC_PI_4 * f32::from(self.turn);
        Frame {
            at: [self.at[0], self.at[1], 0].map(|v| f32::from(v) * 1e-3),
            turn: [0., 0., half.sin(), half.cos()],
        }
    }
}

/// How the bricks of a wall overlap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Bond {
    /// Long and short sides take turns in every course.
    Flemish,
    /// Only every so many courses short sides, which tie the wall together.
    Garden,
    /// Only long sides, around half a brick of wall.
    Running,
}

/// From one course of ties to the next.
pub(super) const TIES: i16 = 6;

impl Bond {
    /// Whether a brick ends so many quarters along a course. Courses with an
    /// even number begin with a whole brick at the corner. The others begin
    /// beside the end of the brick that turns the corner there.
    fn ends(self, course: i16, quarters: i16) -> bool {
        let whole = course % 2 == 0;
        match self {
            Self::Flemish if whole => matches!(quarters % 6, 0 | 4),
            Self::Flemish => matches!(quarters % 6, 1 | 3),
            Self::Garden if course % TIES == 1 => quarters % 2 == 1,
            _ => quarters % 4 == if whole { 0 } else { 2 },
        }
    }
}

/// A frame around some panes.
pub(super) struct Sash {
    /// Width of the stiles at its ends, of the rails below and above, and of
    /// the bars.
    pub stile: i16,
    pub rails: Span,
    pub bar: i16,
    /// How many panes there are along it and up.
    pub panes: Span,
    pub fill: Material,
    /// Their thickness.
    pub thin: i16,
    pub paint: u8,
}

/// A building that grows. What comes later makes room for what is there.
pub(super) struct Works {
    pub plan: Plan,
    /// What is taken, by something or by an opening. Bricks are not in it.
    taken: Vec<Space>,
    /// Where rain runs down from a sill.
    pub drips: Vec<Space>,
}

impl Works {
    pub fn new(on: Frame) -> Self {
        Self {
            plan: Plan::new(on),
            taken: Vec::new(),
            drips: Vec::new(),
        }
    }

    /// Lay nothing here.
    pub fn keep(&mut self, space: Space) {
        self.taken.push(space);
    }

    pub fn put(&mut self, space: Space, material: Material) -> &mut Seat {
        self.taken.push(space);
        self.lay(space, material)
    }

    /// A timber with some air beside and above it where it is let into a wall,
    /// which rests on it nowhere.
    pub fn timber(&mut self, [lo, mut hi]: Space, material: Material) {
        let across = usize::from(hi[0] - lo[0] > hi[1] - lo[1]);
        let mut pocket = [lo, hi];
        pocket[0][across] -= 4;
        pocket[1][across] += 4;
        self.keep(pocket);
        hi[2] -= 4;
        self.lay([lo, hi], material);
    }

    /// Something that nothing makes room for: a brick, or what lies on another
    /// lattice.
    pub fn lay(&mut self, [lo, hi]: Space, material: Material) -> &mut Seat {
        let size = std::array::from_fn(|k| hi[k] - lo[k]);
        self.plan.seats.push(Seat::new(lo, size, material));
        self.plan.seats.last_mut().expect("it was just laid")
    }

    /// Another lattice, on that of the building.
    pub fn lattice(&mut self, frame: Frame) -> u16 {
        let frames = &mut self.plan.frames;
        frames.push(frame.on(&frames[0]));
        frames.len() as u16 - 1
    }

    /// What is left of a space along an axis, between all that reaches into it.
    pub fn free(&self, [lo, hi]: Space, axis: usize) -> Vec<Span> {
        let meets = |[from, to]: &&Space| (0..3).all(|k| from[k] < hi[k] && lo[k] < to[k]);
        let mut taken: Vec<Span> = self
            .taken
            .iter()
            .filter(meets)
            .map(|[from, to]| [from[axis], to[axis]])
            .collect();
        taken.sort_unstable();
        let mut from = lo[axis];
        let mut out = Vec::new();
        for [a, b] in taken.into_iter().chain([[hi[axis]; 2]]) {
            if a > from {
                out.push([from, a]);
            }
            from = from.max(b);
        }
        out
    }

    /// Put something into each gap that is left in a space along an axis.
    pub fn fill(&mut self, space: Space, axis: usize, material: Material, paint: u8) {
        for [a, b] in self.free(space, axis) {
            let [mut lo, mut hi] = space;
            (lo[axis], hi[axis]) = (a, b);
            self.put([lo, hi], material).paint = paint;
        }
    }

    /// What is left of some of a wall, along it.
    pub fn gaps(&self, on: Face, reach: Span, deep: Span, up: Span) -> Vec<Span> {
        let axis = usize::from(on.turn % 2);
        let sign = if on.turn < 2 { 1 } else { -1 };
        let gaps = self.free(on.space(reach, deep, up), axis);
        gaps.into_iter()
            .map(|gap| {
                let mut gap = gap.map(|v| sign * (v - on.at[axis]));
                gap.sort_unstable();
                gap
            })
            .collect()
    }

    /// One course of a wall that is a brick thick: how far its outer and its
    /// inner half reach.
    pub fn course(&mut self, on: Face, reach: [Span; 2], course: i16) {
        let bond = on.bond();
        let [outer, inner] = [0, 1].map(|leaf: i16| {
            let deep = [leaf * HALF, (leaf + 1) * HALF];
            self.bricks(on, reach[leaf as usize], deep, bond, course)
        });
        // What is as short as half a brick goes through the wall, if it can.
        let through = |b: &Span, other: &[Span]| b[1] - b[0] <= HALF && other.contains(b);
        let up = [course * COURSE, (course + 1) * COURSE];
        for brick in &outer {
            let deep = if through(brick, &inner) { THICK } else { HALF };
            // Burnt ones were closest to the fire of the kiln, and came from
            // it by the barrow. What is cut to half a brick at an opening is
            // none of them.
            let whole = brick.iter().all(|v| bond.ends(course, v / QUARTER));
            let short = bond == Bond::Flemish && whole && brick[1] - brick[0] == HALF;
            let many = patches([brick[0], up[0]], 1100.) + 0.35 * patches([brick[0], up[0]], 110.);
            let space = on.space(*brick, [0, deep], up);
            let paint = u8::from(short && many > 0.72) + 2 * self.dirt(space);
            self.lay(space, Brick).paint = paint;
        }
        for brick in inner.iter().filter(|b| !through(b, &outer)) {
            self.lay(on.space(*brick, [HALF, THICK], up), Brick);
        }
    }

    /// How black rain and soot left a brick, from 0 to 3: most right below a
    /// sill, some at the foot of a wall and under the eaves.
    fn dirt(&self, [lo, hi]: Space) -> u8 {
        let course = lo[2] / COURSE;
        let below = self.drips.iter().find(|[from, to]| {
            (0..3).all(|k| from[k] <= (lo[k] + hi[k]) / 2 && (lo[k] + hi[k]) / 2 < to[k])
        });
        let sill = below.map_or(0, |[_, to]| 3 - (to[2] / COURSE - 1 - course) / 3);
        let foot = (PLINTH + 5 - course + 1) / 2;
        let eaves = (course - CORNICE + 5) / 2;
        sill.max(foot).max(eaves.min(2)).clamp(0, 3) as u8
    }

    /// One course of a wall that is half a brick thick.
    pub fn leaf(&mut self, on: Face, reach: Span, course: i16) {
        let up = [course * COURSE, (course + 1) * COURSE];
        for brick in self.bricks(on, reach, [0, HALF], Bond::Running, course) {
            self.lay(on.space(brick, [0, HALF], up), Brick);
        }
    }

    /// Where the bricks of half a wall lie in a course, cut to fit between what
    /// is there. A mason keeps slivers away from an edge: half a brick ends
    /// there.
    fn bricks(&self, on: Face, reach: Span, deep: Span, bond: Bond, course: i16) -> Vec<Span> {
        let up = [course * COURSE, (course + 1) * COURSE];
        let mut out = Vec::new();
        for [a, b] in self.gaps(on, reach, deep, up) {
            let ends = |v: &i16| {
                v % QUARTER == 0 && bond.ends(course + i16::from(on.turn % 2), v / QUARTER)
            };
            let mut cuts = vec![a];
            cuts.extend((a + 1..b).filter(ends));
            cuts.push(b);
            // Beside the end of the brick that turns a corner a sliver is right.
            let turns = [HALF, on.long - HALF];
            let whole = |both: i16| both >= HALF + QUARTER;
            let n = cuts.len();
            if n > 2 && b - cuts[n - 2] < HALF && b != turns[1] {
                cuts[n - 2] = if whole(b - cuts[n - 3]) { b - HALF } else { b };
            }
            if n > 2 && cuts[1] - a < HALF && a != turns[0] {
                cuts[1] = if whole(cuts[2] - a) { a + HALF } else { a };
            }
            cuts.dedup();
            out.extend(cuts.windows(2).map(|w| [w[0], w[1]]));
        }
        out
    }

    /// An arch of wedges that all point at one middle. It begins at a level and
    /// ends flat at another one. All of a wall that it leans on is cut as steep
    /// as its first stone.
    pub fn arch(&mut self, on: Face, [from, to]: Span, deep: Span, [foot, top]: Span, key: bool) {
        const RISE: f32 = 1. / 15.;
        /// Width of a brick at its foot (mm).
        const NARROW: f32 = 66.;
        let half = 0.5 * f32::from(to - from);
        let rise = 2. * half * RISE;
        let round = (half * half + rise * rise) / (2. * rise);
        let lean = (half / round).asin();
        let low = f32::from(foot) + rise - round;
        let middle = 0.5 * f32::from(from + to);
        // An odd number of shares. A keystone takes three.
        let shares = 2 * (lean * round / NARROW).round() as i16 + 1;
        let share = 2. * lean / f32::from(shares);
        let first = if key { 2 } else { 1 };
        let sides = (first..=shares / 2).flat_map(|i| [i, -i]);
        for i in sides.chain([0]) {
            let key = key && i == 0;
            let turn = share * f32::from(i);
            let wide = (0.5 * if key { 3. * share } else { share }).tan();
            let (sin, cos) = turn.sin_cos();
            let far = f32::from(top) - low;
            let end = far / (cos + wide * sin.abs());
            let begin = round * (0.5 * share).cos();
            let (begin, end) = if key {
                (begin - 18., far)
            } else {
                (begin, end)
            };
            let size = [2. * wide * end, f32::from(deep[1] - deep[0]), end - begin];
            let mut size = size.map(|v| v.round() as i16);
            let mut at = [-size[0] / 2, deep[0], begin.round() as i16];
            if key {
                at[1] -= 20;
                size[1] += 20;
            }
            let frame = Frame {
                at: [middle * 1e-3, 0., low * 1e-3],
                turn: [0., (0.5 * turn).sin(), 0., (0.5 * turn).cos()],
            };
            let on = self.lattice(frame.on(&on.frame()));
            let seat = Seat::new(at, size, if key { Limestone } else { Brick });
            self.plan
                .seats
                .push(seat.form(Form::Wedge(begin / end)).on(on));
        }
        for up in (foot..top).step_by(COURSE as usize) {
            let up = [up, up + COURSE];
            let wide = half + f32::from(up[1] - foot) * lean.tan();
            let [a, b] = [middle - wide, middle + wide].map(|v| v.round() as i16);
            self.keep(on.space([a, b], deep, up));
        }
    }

    /// Stiles, rails, bars and panes that fill a part of a wall.
    pub fn sash(&mut self, on: Face, along: Span, deep: Span, up: Span, how: &Sash) {
        let wood = |works: &mut Self, along, up| {
            let seat = works.put(on.space(along, deep, up), Material::Pine);
            seat.paint = how.paint;
        };
        let [a, b] = [along[0] + how.stile, along[1] - how.stile];
        let [c, d] = [up[0] + how.rails[0], up[1] - how.rails[1]];
        wood(self, along, [up[0], c]);
        wood(self, along, [d, up[1]]);
        wood(self, [along[0], a], [c, d]);
        wood(self, [b, along[1]], [c, d]);
        // Where a pane begins and ends, of some between two rims.
        let pane = |[from, to]: Span, n: i16, i: i16| {
            let end = |i: i16| {
                let all = i32::from(to - from + how.bar) * i32::from(i) / i32::from(n);
                from + all as i16
            };
            [end(i), end(i + 1) - how.bar]
        };
        let middle = (deep[0] + deep[1] - how.thin) / 2;
        for i in 0..how.panes[0] {
            let across = pane([a, b], how.panes[0], i);
            if across[1] < b {
                wood(self, [across[1], across[1] + how.bar], [c, d]);
            }
            for j in 0..how.panes[1] {
                let high = pane([c, d], how.panes[1], j);
                if high[1] < d {
                    wood(self, across, [high[1], high[1] + how.bar]);
                }
                let space = on.space(across, [middle, middle + how.thin], high);
                let paint = if how.fill == Glass { 0 } else { how.paint };
                self.put(space, how.fill).paint = paint;
            }
        }
    }
}
