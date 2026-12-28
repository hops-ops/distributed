//! Roofs of four slopes over a square: a rafter up each corner, more between them
//! that end on those, and boards. They meet in the middle around a post, or around
//! a frame that carries a lantern.
use super::roof::{Cover, Slope, DECK};
use super::*;
use std::f32::consts::{FRAC_PI_4, SQRT_2};
use Material::{Oak, Pine, Tile};

/// How wide the rafters are, and the most from one to the next.
const WIDE: i16 = 90;
const APART: i16 = 560;
/// How thick the post in the middle is, and the timbers of a frame there.
const POST: i16 = 130;
pub const CURB: i16 = 90;
/// How thick the lower edge of the timbers is that the rafters lie on.
const EDGE: i16 = 24;
/// Half of the turned end of that post.
const TIP: i16 = 135;
/// What covers the corners: boards, or half pipes with their radius, half of the
/// angle that they span and how thick they are.
const BOARD: i16 = 24;
const PIPE: f32 = 115.;
const AROUND: f32 = 1.15;
const CLAY: f32 = 15.;

/// A turned end of a post, wide enough to cover where the slopes meet.
static FINIAL: [[f32; 2]; 9] = [
    [0., 1.],
    [0.10, 0.92],
    [0.20, 0.42],
    [0.42, 0.34],
    [0.50, 0.62],
    [0.66, 0.78],
    [0.82, 0.62],
    [0.90, 0.28],
    [1., 0.08],
];

pub struct Pyramid {
    /// The middle of the walls below, half of what they measure, and their top.
    pub at: [i16; 2],
    pub half: i16,
    pub top: i16,
    pub rise: f32,
    /// Half of what is left open at the top for a lantern, or 0.
    pub open: i16,
    pub eaves: i16,
    pub timber: i16,
    pub cover: Cover,
}

impl Pyramid {
    fn lean(&self) -> f32 {
        1_f32.hypot(self.rise)
    }

    /// Half of what is left open at the top, or of the post there.
    fn inner(&self) -> i16 {
        self.open.max(POST / 2)
    }

    /// Of a corner, which leans less than the slopes.
    fn hip(&self) -> f32 {
        1_f32.hypot(self.rise / SQRT_2)
    }

    /// How high the undersides of the boards are over the outer faces of the walls.
    fn foot(&self) -> f32 {
        f32::from(self.top + EDGE) + f32::from(self.timber) * self.lean()
    }

    /// The same at a place so far from the middle, square to a wall.
    pub fn level(&self, away: i16) -> f32 {
        self.foot() + self.rise * f32::from(self.half - away)
    }

    /// Below a corner, as far down as the boards reach.
    fn eave(&self) -> i16 {
        self.along(f32::from(self.half) + f32::from(self.eaves) / self.lean()) as i16
    }

    /// Something on the walls, turned to one of them.
    pub fn toward(&self, quarters: f32) -> Frame {
        let half = quarters * FRAC_PI_4;
        Frame {
            at: [self.at[0], self.at[1], 0].map(|v| f32::from(v) * 1e-3),
            turn: [0., 0., half.sin(), half.cos()],
        }
    }

    pub fn slopes(&self) -> Vec<Slope> {
        let on = |side: i16| {
            Frame {
                at: [0., f32::from(-self.half) * 1e-3, self.foot() * 1e-3],
                turn: leans(self.rise),
            }
            .on(&self.toward(f32::from(side)))
        };
        (0..4)
            .map(|side| Slope {
                on: on(side),
                up: f32::from(self.half - self.inner()) * self.lean(),
                over: [-self.half, self.half],
                narrows: 1. / self.lean(),
            })
            .collect()
    }

    /// Up a corner: across it, along it from that of the walls, and out, so far
    /// above the boards.
    fn corner(&self, side: i16, above: f32) -> Frame {
        // It lies further out than what is on the slopes.
        let out = above * self.lean() / self.hip();
        Frame {
            at: [0., 0., out * 1e-3],
            turn: [0., 0., 0., 1.],
        }
        .on(&Frame {
            at: [
                0.,
                -SQRT_2 * f32::from(self.half) * 1e-3,
                self.foot() * 1e-3,
            ],
            turn: leans(self.rise / SQRT_2),
        }
        .on(&self.toward(f32::from(side) + 0.5)))
    }

    /// Where the end of the post in the middle lies on what covers the corners.
    fn tip(&self) -> i16 {
        let covers = f32::from(self.cover.top() + BOARD) * self.lean();
        (self.level(TIP) + covers) as i16
    }

    /// How far up a corner a place is that is so far from the middle, square to a
    /// wall.
    fn along(&self, away: f32) -> f32 {
        let flat = SQRT_2 * (f32::from(self.half) - away);
        flat * self.hip()
    }
}

impl Yard {
    /// The rafters, what they lean on in the middle, and the boards.
    pub fn frame(&mut self, roof: &Pyramid) {
        let slopes = roof.slopes();
        let inner = roof.inner();
        let [x, y] = roof.at;
        let ridge = roof.level(inner) as i16;
        // It sticks out below the rafters.
        let low = ridge - (f32::from(roof.timber) * roof.lean()) as i16 - 60;
        if roof.open > 0 {
            for side in [-1, 1] {
                let at = |v: i16| [v - inner, v + inner];
                let beside = |v: i16| {
                    let a = v + side * (inner - CURB / 2);
                    [a - CURB / 2, a + CURB / 2]
                };
                let (a, b) = (at(x), beside(y));
                self.put(0, [[a[0], b[0], low], [a[1], b[1], ridge]], Oak);
                let (a, b) = (beside(x), [y - inner + CURB, y + inner - CURB]);
                self.put(0, [[a[0], b[0], low], [a[1], b[1], ridge]], Oak);
            }
        } else {
            let lo = [x - inner, y - inner, low];
            self.put(0, [lo, [x + inner, y + inner, roof.tip()]], Oak);
        }
        // They lie on timbers whose tops lean as they do.
        for side in 0..4_i16 {
            for corner in [false, true] {
                let (turn, far, rise, half, from) = if corner {
                    let far = SQRT_2 * f32::from(roof.half);
                    (1.5, far, roof.rise / SQRT_2, WIDE / 2, WIDE / 2)
                } else {
                    let half = roof.half - roof.timber - WIDE / 2;
                    (1., f32::from(roof.half), roof.rise, half, 0)
                };
                let on = self.lattice(roof.toward(f32::from(side) + turn));
                let high = |x: i16| f32::from(EDGE) + rise * f32::from(x);
                let to = from + roof.timber;
                let lo = [from - far as i16, -half, roof.top];
                let hi = [lo[0] + roof.timber, half, roof.top + high(to) as i16];
                self.put(on, [lo, hi], Pine).form = Form::Slope([high(from) / high(to), 1.]);
            }
        }
        // They are let into the wood a little.
        const LET: f32 = 22.;
        let sin = roof.rise / roof.lean();
        for side in 0..4 {
            // Its edges are let into the boards on both sides.
            let below = 0.5 * f32::from(WIDE / 2) * roof.rise / SQRT_2 / roof.lean();
            let on = self.lattice(roof.corner(side, -below));
            let lean = f32::from(roof.timber) * roof.rise / SQRT_2 / roof.hip();
            let end = roof.along(f32::from(inner)) - lean + 2. * LET;
            let deep = f32::from(roof.timber) * roof.lean() / roof.hip();
            let out = below * roof.lean() / roof.hip();
            let lo = [-WIDE / 2, roof.eave() + 60, (out - deep) as i16];
            self.put(on, [lo, [WIDE / 2, end as i16, 0]], Oak);
        }
        // Without a lantern only the corners reach the middle.
        let mut n = (2 * roof.half - 240) / APART;
        if n % 2 != i16::from(roof.open > 0) {
            n += 1;
        }
        let apart = (2 * roof.half - 240) / (n + 1);
        let steps: Vec<_> = (0..n).map(|i| (2 * i + 1 - n) * apart / 2).collect();
        for slope in &slopes {
            let on = self.lattice(slope.on);
            for &x in &steps {
                // Up to the middle, or to the rafter in the corner.
                let away = if x.abs() + WIDE / 2 <= inner {
                    f32::from(inner) + f32::from(roof.timber) * sin
                } else {
                    f32::from(x.abs()) + f32::from(WIDE) * 0.5 * SQRT_2
                };
                let end = (f32::from(roof.half) - away) * roof.lean() + LET;
                let lo = [x - WIDE / 2, 40 - roof.eaves, -roof.timber];
                self.put(on, [lo, [x + WIDE / 2, end as i16, 0]], Oak);
            }
            let rows = self.lengths([-roof.eaves, slope.up as i16], [150, 200], &[], 0);
            for (row, up) in rows.windows(2).enumerate() {
                let [from, to] = slope.span(f32::from(up[0]));
                // Long ones end on the rafters, not all on the same one.
                let mut ends = vec![from];
                if to - from > 3100 {
                    ends.push(steps[steps.len() / 2 - row % 2]);
                }
                ends.push(to);
                for x in ends.windows(2) {
                    let seat =
                        Seat::new([x[0], up[0], 0], [x[1] - x[0], up[1] - up[0], DECK], Pine);
                    // The tiles of the next slope reach over its ends.
                    self.fit(seat.on(on), |[x, y, _]| slope.holds(x.abs() + 12., y));
                }
            }
        }
    }

    /// What keeps the rain out where two slopes meet.
    pub fn corners(&mut self, roof: &Pyramid) {
        let from = roof.eave() - 20;
        let end = roof.along(f32::from(roof.inner())) as i16;
        let above = f32::from(roof.cover.top());
        if roof.cover.what == Tile {
            // Their feet lie on both slopes, bedded in a little.
            let falls = roof.rise / SQRT_2 / roof.hip();
            let wide = PIPE * AROUND.sin();
            let foot = (above - 5.) * roof.lean() / roof.hip() - wide * falls;
            let high = PIPE - (PIPE - CLAY) * AROUND.cos();
            for side in 0..4 {
                let on = self.lattice(roof.corner(side, 0.));
                for y in self.lengths([from, end], [330, 390], &[], 0).windows(2) {
                    let lo = [-wide as i16, y[0], foot as i16];
                    let hi = [wide as i16, y[1], (foot + high) as i16];
                    self.put(on, [lo, hi], Tile).form = Form::Arc {
                        half: AROUND,
                        inner: 1. - CLAY / PIPE,
                        lean: 0.,
                    };
                }
            }
            return;
        }
        // Short boards, those of one side over the edges of the others. Long ones
        // would carry the eaves.
        let turn = (1. / roof.lean()).atan();
        // They lie on the cover, where the slopes meet further out than below it.
        let cos = roof.lean().powi(-2);
        let sin = (1. - cos * cos).sqrt();
        let out = above * sin / (1. + cos);
        let thick = f32::from(BOARD);
        let [edge, lap] = [out - thick * cos / sin, out + thick / sin].map(|v| v.round() as i16);
        for slope in roof.slopes() {
            for (x, way) in [([-edge, 135], -1.), ([-135, lap], 1.)] {
                let half = 0.5 * way * turn;
                let on = self.lattice(
                    Frame {
                        at: [way * f32::from(roof.half) * 1e-3, 0., above * 1e-3],
                        turn: [0., 0., half.sin(), half.cos()],
                    }
                    .on(&slope.on),
                );
                for y in self.lengths([from, end], [260, 360], &[], 0).windows(2) {
                    let lo = [x[0], y[0], 0];
                    self.put(on, [lo, [x[1], y[1], BOARD]], Pine).paint = GREY;
                }
            }
        }
    }

    /// The end of the post in the middle.
    pub fn finial(&mut self, roof: &Pyramid) {
        let [x, y] = roof.at;
        let lo = [x - TIP, y - TIP, roof.tip()];
        let seat = self.put(0, [lo, [x + TIP, y + TIP, roof.tip() + 470]], Oak);
        seat.paint = GREY;
        seat.form = Form::Round {
            profile: &FINIAL,
            flutes: 0,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::V3;
    use super::*;

    /// How far a point is from a board, or how deep in it (mm).
    fn off(board: &Seat, p: V3) -> f32 {
        let [lo, hi] = board.ends().map(|v| v.map(f32::from));
        let beside: V3 = std::array::from_fn(|k| (lo[k] - p[k]).max(p[k] - hi[k]));
        let deep = beside.into_iter().fold(f32::MIN, f32::max);
        let far = beside.map(|v| v.max(0.));
        if deep > 0. {
            far[0].hypot(far[1]).hypot(far[2])
        } else {
            deep
        }
    }

    #[test]
    fn boards_meet_over_the_corners() {
        for (rise, region) in [
            (0.95, Region::Forest),
            (1., Region::Forest),
            (1., Region::Highlands),
            (1.15, Region::Highlands),
        ] {
            let roof = Pyramid {
                at: [1500; 2],
                half: 1500,
                top: 2900,
                rise,
                open: 0,
                eaves: 330,
                timber: 100,
                cover: Cover::flat(region),
            };
            let mut yard = Yard {
                plan: Plan::new(Frame::level([0.; 3])),
                key: 5,
                rolls: 0,
            };
            yard.corners(&roof);
            let Plan { frames, seats, .. } = yard.plan;
            // Those whose edge is on the left are lapped by those of the next slope.
            let (laps, lapped): (Vec<&Seat>, Vec<&Seat>) =
                seats.iter().partition(|s| s.at[0] < -s.size[0] / 2);
            assert!(!laps.is_empty() && !lapped.is_empty());
            for board in laps {
                let [lo, hi] = board.ends();
                let y = f32::from((lo[1] + hi[1]) / 2);
                // Across its underside, up to its end.
                let gaps = (0..=60).map(|i| {
                    let p = [f32::from(hi[0]) - i as f32, y, 0.].map(|v| v * 1e-3);
                    let p = frames[usize::from(board.frame)].place(p);
                    let near = lapped.iter().map(|other| {
                        let p = frames[usize::from(other.frame)].find(p);
                        off(other, p.map(|v| v * 1e3))
                    });
                    near.fold(f32::MAX, f32::min)
                });
                let gap = gaps.fold(f32::MAX, f32::min);
                assert!((-1.5..1.5).contains(&gap), "{rise}: {gap} mm");
            }
        }
    }
}
