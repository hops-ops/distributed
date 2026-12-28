//! Roofs of two slopes: couples of rafters, each with a tie across the walls and a
//! collar near the ridge, boards on them, and on these rows of what keeps the rain
//! out.
use super::*;
use std::f32::consts::FRAC_1_SQRT_2;
use Material::{Limestone, Oak, Pine, Shingle, Slate, Tile};

/// How wide the timbers are, and how many cells a couple takes along the wall.
const WIDE: i16 = 100;
const COUPLE: i16 = 3;
/// The most from one couple to the next, in cells.
const APART: i16 = 11;
/// How thick the boards are, and the one between the two slopes.
pub const DECK: i16 = 22;
const CAP: i16 = 24;
const RIDGE: i16 = 28;

/// Half of the angle that the pipes on a slope span.
const BEND: f32 = 1.2;
/// How far up from the lowest place in one on its back the feet of those over the
/// gaps lie.
const LIFTED: f32 = 6.;
/// The pipes on the ridge: their radius, half of the angle that they span, and
/// how thick they are.
const PIPE: f32 = 135.;
const AROUND: f32 = 1.5;
const CLAY: f32 = 16.;

/// The undersides of the boards on both slopes. The ridge runs along the front.
#[derive(Clone)]
pub struct Roof {
    /// Length and depth of the walls below, and how high they are along the front.
    pub size: [i16; 2],
    pub top: i16,
    /// How far it rises for each metre inward.
    pub rise: f32,
    /// The middle of each couple along the front.
    pub couples: Vec<i16>,
    /// From where to where along the front it is covered.
    pub over: Span,
    /// How far the boards reach out over the walls, down the slope.
    pub eaves: i16,
    /// How deep the rafters are. What ties them is twice that.
    pub timber: i16,
    pub cover: Cover,
}

/// What lies on it in rows, each over the upper edge of the one below.
#[derive(Clone, Copy)]
pub struct Cover {
    pub laid: Laid,
    pub what: Material,
    pub tall: i16,
    /// How much of its height is seen.
    pub shows: i16,
    pub thick: i16,
    pub wide: Span,
}

/// One side of a roof, where the undersides of its boards are.
pub struct Slope {
    /// Along the walls, up from their outer face, and out.
    pub on: Frame,
    /// How far it goes up from there.
    pub up: f32,
    /// From where to where it goes along them.
    pub over: Span,
    /// How much of that it loses on both ends for each metre up.
    pub narrows: f32,
}

impl Slope {
    /// From where to where it goes so far up.
    pub fn span(&self, up: f32) -> Span {
        let less = up * self.narrows;
        [self.over[0] + less as i16, self.over[1] - less as i16]
    }

    pub fn holds(&self, x: f32, up: f32) -> bool {
        let less = up * self.narrows;
        (f32::from(self.over[0]) + less..=f32::from(self.over[1]) - less).contains(&x)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Laid {
    /// Flat, side by side.
    Flat,
    /// Half pipes: some that lie on their backs, and more over the gaps between.
    Pipes,
}

impl Cover {
    /// What each region has that can be cut to fit a corner.
    pub fn flat(region: Region) -> Self {
        let (what, tall, shows, thick, wide) = match region {
            Region::Highlands => (Slate, 420, 180, 7, [180, 330]),
            Region::Forest => (Shingle, 520, 210, 14, [130, 240]),
            Region::Steppe | Region::Meadow => (Tile, 330, 140, 14, [150, 185]),
        };
        Self {
            laid: Laid::Flat,
            what,
            tall,
            shows,
            thick,
            wide,
        }
    }

    /// Radius and height of a half pipe.
    fn pipe(&self) -> [f32; 2] {
        let radius = 0.5 * f32::from(self.wide[0]) / BEND.sin();
        let inner = radius - f32::from(self.thick);
        [radius, radius - inner * BEND.cos()]
    }

    /// How high a row is, square to the boards.
    fn high(&self) -> f32 {
        let thick = f32::from(self.thick);
        match self.laid {
            Laid::Flat => thick,
            Laid::Pipes => thick + LIFTED + self.pipe()[1],
        }
    }

    /// How high the upper face of a row is over the boards below them.
    pub fn top(&self) -> i16 {
        DECK + (self.raised() + self.high()) as i16
    }

    /// How far its lower edge is above the boards.
    fn raised(&self) -> f32 {
        f32::from(self.tall) * f32::from(self.thick) / f32::from(self.shows)
    }
}

impl Roof {
    fn lean(&self) -> f32 {
        1_f32.hypot(self.rise)
    }

    /// From the foot of a slope up to the ridge.
    fn up(&self) -> f32 {
        0.5 * f32::from(self.size[1]) * self.lean()
    }

    /// Something along the front, as it lies on the lattice of a slope. Those run
    /// to the left of who stands before them.
    fn seen(&self, side: usize, [a, b]: Span) -> Span {
        if side == 0 {
            [a, b]
        } else {
            [self.size[0] - b, self.size[0] - a]
        }
    }

    /// The front and the back.
    pub fn slopes(&self) -> [Slope; 2] {
        [0, 1].map(|side| Slope {
            on: self.slope(side),
            up: self.up(),
            over: self.seen(side, self.over),
            narrows: 0.,
        })
    }

    fn slope(&self, side: usize) -> Frame {
        gable(self.size, self.foot(), self.rise)[side]
    }

    /// How high the boards are so far in from the front.
    pub fn level(&self, y: f32) -> f32 {
        self.foot() + self.rise * y.min(f32::from(self.size[1]) - y)
    }

    /// Where the feet of the pipes on the ridge lie on the uppermost rows.
    fn crest(&self) -> f32 {
        let lies = f32::from(DECK) + self.cover.high();
        self.level(0.5 * f32::from(self.size[1])) + lies * self.lean()
            - PIPE * AROUND.sin() * self.rise
    }

    /// Top of the board between the two slopes, which holds those pipes.
    pub fn peak(&self) -> i16 {
        let within = (PIPE - CLAY) * (1. - AROUND.cos());
        (self.crest() + within) as i16 + 2
    }

    /// How high the boards are over the outer face of the front. The rafters just
    /// clear the edge there.
    fn foot(&self) -> f32 {
        f32::from(self.top) + f32::from(self.timber) * self.lean()
    }

    /// How far below the boards a place is, square to them.
    pub fn below(&self, [_, y, z]: [f32; 3]) -> f32 {
        (self.level(y) - z) / self.lean()
    }

    /// What the couples take of the front, in cells.
    pub fn timbers(&self) -> Vec<Span> {
        let cells = self.couples.iter().map(|x| x / MM - COUPLE / 2);
        cells.map(|x| [x, x + COUPLE]).collect()
    }
}

/// The slopes over the front and the back of a rectangle, so high over its outer
/// faces (mm) and so steep: along these, up, and out.
pub fn gable(size: [i16; 2], foot: f32, rise: f32) -> [Frame; 2] {
    let [long, deep] = size.map(|v| f32::from(v) * 1e-3);
    let back = Frame {
        at: [long, deep, 0.],
        turn: [0., 0., 1., 0.],
    };
    [Frame::level([0.; 3]), back].map(|face| {
        Frame {
            at: [0., 0., foot * 1e-3],
            turn: leans(rise),
        }
        .on(&face)
    })
}

/// How deep the rafters have to be for a house so many cells deep. They push more
/// where they lean less.
pub fn timber(deep: i16, rise: f32) -> i16 {
    40 + (f32::from(deep) * (1.1 + 0.45 / rise)) as i16
}

/// The middles of couples between two gables.
pub fn couples(room: Span) -> Vec<i16> {
    let [from, to] = room.map(|x| x / MM);
    // There is room for a stone between the outer ones and the gables.
    let (first, last) = (from + 4, to - 4 - COUPLE);
    let n = (last - first + APART - 1) / APART;
    (0..=n)
        .map(|i| (first + (last - first) * i / n) * MM + COUPLE * MM / 2)
        .collect()
}

impl Yard {
    /// The couples and the boards on them.
    pub fn deck(&mut self, roof: &Roof) -> [u16; 2] {
        let slopes = [0, 1].map(|side| self.lattice(roof.slope(side)));
        let middle = roof.size[1] / 2;
        // Both rafters of a couple are on its outer side, and the timbers between
        // them on the other.
        for &x in &roof.couples {
            let left = x < roof.size[0] / 2;
            let beside = |outer: bool| {
                if outer == left {
                    [x - WIDE, x]
                } else {
                    [x, x + WIDE]
                }
            };
            // They meet in a joint at the ridge.
            let end = roof.up() as i16;
            for (side, on) in slopes.into_iter().enumerate() {
                let [from, to] = roof.seen(side, beside(true));
                let tail = 40 - roof.eaves;
                self.put(on, [[from, tail, -roof.timber], [to, end, 0]], Oak);
            }
            let mut across = |half: i16, low: i16, tall: i16| {
                let [from, to] = beside(false);
                let lo = [from, middle - half, low];
                self.put(0, [lo, [to, middle + half, low + tall]], Oak);
            };
            across(middle, roof.top, 2 * roof.timber);
            // The collar ends within the rafters, above the tie.
            let ridge = roof.level(f32::from(middle)) as i16;
            let low = (ridge - 520).max(roof.top + 2 * roof.timber + 40);
            let half = f32::from(ridge - low - 135) / roof.rise;
            across(half as i16, low, 130);
        }
        let half = 0.5 * f32::from(RIDGE);
        let top = (roof.up() - half * roof.lean()) as i16;
        for (side, on) in slopes.into_iter().enumerate() {
            // The uppermost reaches over the ends of the rafters.
            let mut rows = self.lengths([-roof.eaves, top - 230], [150, 200], &[], 0);
            rows.push(top);
            for (row, up) in rows.windows(2).enumerate() {
                // They end on every other couple.
                let ends = roof.couples.iter().copied().skip(1 + row % 2).step_by(2);
                let ends = ends.filter(|x| roof.over[1] - x > 300);
                let ends: Vec<_> = [roof.over[0]]
                    .into_iter()
                    .chain(ends)
                    .chain([roof.over[1]])
                    .collect();
                for x in ends.windows(2) {
                    let [from, to] = roof.seen(side, [x[0], x[1]]);
                    self.put(on, [[from, up[0], 0], [to, up[1], DECK]], Pine);
                }
            }
        }
        slopes
    }

    /// Rows from the eaves up on each slope. Tells on which lattice the uppermost of
    /// each lies, and how high that is.
    pub fn cover(&mut self, slopes: &[Slope], eaves: i16, cover: &Cover) -> Vec<(u16, i16)> {
        /// Nobody lays what is lower than this.
        const LEAST: i16 = 130;
        let Cover {
            what,
            tall,
            shows,
            thick,
            wide,
            laid,
        } = *cover;
        let raised = cover.raised();
        let first = -eaves - 30;
        let least = LEAST.min(shows);
        let rows = slopes.iter().map(|slope| {
            let top = slope.up as i16;
            // At a corner so little of a tile lies on the boards that it needs more
            // to lie on.
            if slope.narrows > 0. {
                self.fillet(slope, eaves, cover);
            }
            let mut last = (0, 0);
            let lies = |yard: &mut Self, from: i16, tall: i16| {
                let lean = (raised / f32::from(tall)).asin();
                yard.lattice(
                    Frame {
                        at: [
                            0.,
                            f32::from(from) * 1e-3,
                            (f32::from(DECK) + raised) * 1e-3,
                        ],
                        turn: [-(0.5 * lean).sin(), 0., 0., (0.5 * lean).cos()],
                    }
                    .on(&slope.on),
                )
            };
            let whole = lies(self, first, tall);
            let flat = (f32::from(shows).powi(2) - f32::from(thick).powi(2)).sqrt();
            let mut before = Vec::new();
            for row in 0.. {
                let from = first + row * shows;
                let left = top - from;
                if left < least {
                    break;
                }
                // Those along the ridge are shorter, and lean more.
                let (frame, at, tall) = if left < tall {
                    (lies(self, from, left), [0, 0], left)
                } else {
                    (
                        whole,
                        [(f32::from(row) * flat).round() as i16, row * thick],
                        tall,
                    )
                };
                if laid == Laid::Pipes {
                    self.pipes(frame, slope.over, [at[0], at[0] + tall], at[1], cover);
                    continue;
                }
                last = (frame, tall);
                let low = f32::from(from);
                let [a, b] = slope.span(low);
                // One that is cut along a corner is so wide that some of its upper
                // edge is left to nail it by.
                let cut = match (f32::from(tall) * slope.narrows) as i16 {
                    0 => 0,
                    less => less + 150,
                };
                let mut ends = vec![a, b];
                if b - a - 2 * cut >= wide[0] {
                    let between = self.lengths([a + cut, b - cut], wide, &before, 50);
                    ends.splice(1..1, between);
                    ends.dedup();
                }
                for x in ends.windows(2) {
                    let lo = [x[0], at[0], at[1]];
                    let seat = Seat::new(lo, [x[1] - x[0], tall, thick], what).on(frame);
                    let up = |y: f32| low + y - f32::from(lo[1]);
                    self.fit(seat, |[x, y, _]| slope.holds(x, up(y)));
                }
                before = ends;
            }
            last
        });
        rows.collect()
    }

    /// A strip of wood along the eaves, which the lowest row lies on. The others lie
    /// on the one below.
    fn fillet(&mut self, slope: &Slope, eaves: i16, cover: &Cover) {
        const WIDE: i16 = 70;
        let up = f32::from(30 + WIDE / 2) / f32::from(cover.tall);
        let thick = (cover.raised() * (1. - up)) as i16;
        let on = self.lattice(slope.on);
        let ends = self.lengths(slope.span(f32::from(-eaves)), [380, 620], &[], 0);
        for x in ends.windows(2) {
            let size = [x[1] - x[0], WIDE, thick];
            let seat = Seat::new([x[0], -eaves, DECK], size, Pine).paint(GREY);
            self.fit(seat.on(on), |[x, y, _]| slope.holds(x, y));
        }
    }

    /// A row of half pipes: along the eaves from one place to another, and up.
    fn pipes(&mut self, on: u16, over: Span, up: Span, low: i16, cover: &Cover) {
        let [radius, high] = cover.pipe();
        let (half, high) = (cover.wide[0] / 2, high as i16);
        let form = Form::Arc {
            half: BEND,
            inner: 1. - f32::from(cover.thick) / radius,
            lean: 0.,
        };
        // Those on their backs are seen from below.
        let back = Frame {
            at: [0., 0., f32::from(low) * 1e-3],
            turn: [0., 1., 0., 0.],
        };
        let back = back.on(&self.plan.frames[usize::from(on)]);
        self.plan.frames.push(back);
        let back = self.plan.frames.len() as u16 - 1;
        let n = (over[1] - over[0]) / cover.wide[1];
        let at = |i: i16, part: i16| {
            let along = i32::from(over[1] - over[0]) * i32::from(2 * i + part);
            over[0] + (along / i32::from(2 * n)) as i16
        };
        for i in 0..n {
            let x = at(i, 1);
            self.put(
                back,
                [[-x - half, up[0], -high], [-x + half, up[1], 0]],
                Tile,
            )
            .form = form;
        }
        // Their feet are on the others.
        let foot = low + cover.thick + LIFTED as i16;
        for i in 0..=n {
            let x = at(i, 0);
            self.put(
                on,
                [[x - half, up[0], foot], [x + half, up[1], foot + high]],
                Tile,
            )
            .form = form;
        }
    }

    /// Half pipes of clay over the ridge, on a board there.
    pub fn ridge(&mut self, roof: &Roof) {
        let middle = roof.size[1] / 2;
        let sides = [middle - RIDGE / 2, middle + RIDGE / 2];
        let high = roof.peak();
        // It only just touches the boards on both sides, which would push it out.
        let low = roof.level(f32::from(middle)) as i16 + 14;
        for x in self.lengths(roof.over, [1500, 2600], &[], 0).windows(2) {
            self.put(0, [[x[0], sides[0], low], [x[1], sides[1], high]], Pine);
        }
        let on = self.lattice(Frame {
            at: [0., 0.5 * f32::from(roof.size[1]), roof.crest()].map(|v| v * 1e-3),
            // Around is across the ridge, and its axis along that.
            turn: [0., 0., -FRAC_1_SQRT_2, FRAC_1_SQRT_2],
        });
        let half = (PIPE * AROUND.sin()) as i16;
        let high = (PIPE - (PIPE - CLAY) * AROUND.cos()) as i16;
        for x in self.lengths(roof.over, [380, 440], &[], 0).windows(2) {
            let seat = self.put(on, [[-half, x[0], 0], [half, x[1], high]], Tile);
            seat.form = Form::Arc {
                half: AROUND,
                inner: 1. - CLAY / PIPE,
                lean: 0.,
            };
        }
    }

    /// Two boards along the ridge on the uppermost rows, one over the edge of the
    /// other.
    pub fn capped(&mut self, roof: &Roof, rows: Vec<(u16, i16)>) {
        let Cover { thick, .. } = roof.cover;
        for (side, (on, tall)) in rows.into_iter().enumerate() {
            let over = DECK + thick + CAP * side as i16;
            let top = tall + (f32::from(over) * roof.rise) as i16;
            // Long ones would carry the middle of the roof.
            let ends = self.lengths(roof.seen(side, roof.over), [900, 1500], &[], 0);
            for x in ends.windows(2) {
                let lo = [x[0], (tall - 190).max(0), thick];
                self.put(on, [lo, [x[1], top, thick + CAP]], Pine).paint = GREY;
            }
        }
    }

    /// A board under the edge of the roof on both slopes of a gable: from where to
    /// where along the front.
    pub fn verge(&mut self, slopes: [u16; 2], roof: &Roof, across: Span) {
        for (side, on) in slopes.into_iter().enumerate() {
            let [from, to] = roof.seen(side, across);
            let end = (roof.up() - 150. * roof.rise) as i16;
            self.put(on, [[from, -roof.eaves, -150], [to, end, 0]], Pine)
                .paint = GREY;
        }
    }

    /// Slabs that cover a gable which is higher than the roof, from the eaves up
    /// to the stone in the middle.
    pub fn coping(&mut self, slopes: [u16; 2], roof: &Roof, coping: &Coping, across: Span) {
        let half = f32::from(coping.middle) * 0.5;
        let up = 0.5 * f32::from(roof.size[1]) - half;
        let sin = roof.rise / roof.lean();
        let top = (up + f32::from(coping.over) * sin) * roof.lean();
        for (side, on) in slopes.into_iter().enumerate() {
            let across = roof.seen(side, across);
            for u in self
                .lengths([-60, top as i16], [380, 620], &[], 0)
                .windows(2)
            {
                let low = [across[0], u[0], coping.over];
                self.put(
                    on,
                    [low, [across[1], u[1], coping.over + coping.thick]],
                    Limestone,
                );
            }
        }
    }
}

/// The top of such a gable.
pub struct Coping {
    /// How far above the boards its slabs lie, and how thick these are.
    pub over: i16,
    pub thick: i16,
    /// How wide the stone or the stack is that stands on its peak.
    pub middle: i16,
}
