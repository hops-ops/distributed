//! Rafters in pairs, battens across them, and slates in rows. Each row covers
//! the one below it, and the end of the one below that.
use super::works::{leans, Face, Space, Span, Works};
use super::{
    cuts, Form, Frame, Material, BACK, BASE, COURSE, DEEP, FRONT, HALF, LONG, QUARTER, STACK,
    THICK, TOP, WHITE,
};
use crate::masonry::{material::PAINTED, DRUM};
use Material::{Iron, Oak, Pine, Slate};

/// It rises by three where it goes in by four.
pub(super) const PITCH: f32 = 0.75;
/// Where the undersides of the rafters cross the tops of the plates.
/// The chimney has pockets for the ties beside it, and so all lie on a course.
const FOOT: [i16; 2] = [HALF, TOP + 2 * COURSE];
/// Heights over the undersides of the rafters: tops of these and of the battens.
const RAFTER: i16 = 112;
/// How wide rafters and ties are. Pegs hold oak that is this thick.
const WIDE: i16 = 112;
/// Ties are wider, or they would roll under the rafter that hangs on their side.
const TIE: i16 = 160;
const BATTEN: i16 = RAFTER + 36;
/// How high over the foot, and how far up the slope, the two sides meet.
const RIDGE: i16 = (DEEP / 2 - FOOT[0]) / 4 * 3;
const SLOPE: i16 = RIDGE / 3 * 5;
/// Where rafters and slates end. Slabs cover what is above.
const APEX: Span = [SLOPE - 8, SLOPE - 42];
/// A slate, how much of it shows, and how thick it is.
const SLATE: Span = [350, 600];
const SHOWS: i16 = 250;
const THIN: i16 = 7;
/// The last rows are shorter, and each ends so far below the next one.
const ROWS: i16 = 12;
const SHORT: i16 = 120;
/// Where the lowest ones end.
const EDGE: i16 = -200;
/// How far the battens, and how far the slates stick out over the gables.
const VERGE: i16 = 40;
const OVER: i16 = VERGE + 45;

/// Pairs of rafters.
const PAIRS: i16 = 8;
/// Slates in a row.
const SLATES: i16 = (LONG + 2 * OVER) / SLATE[0];
/// From one pair of rafters to the next: two slates.
const APART: i16 = 2 * ((LONG + 2 * OVER) / SLATES);

/// Where they lie, from beside one gable to beside the other. The rest lie below
/// the edges of slates, and so none of these twists much where battens end.
fn rafter(i: i16) -> i16 {
    let from = LONG / 2 + (2 * i + 1 - PAIRS) * APART / 2 - WIDE / 2;
    let beside = THICK + 40;
    from.clamp(beside, LONG - beside - WIDE)
}

/// The middle of a tie, and how high its underside lies.
pub(super) fn tie(i: i16) -> [i16; 2] {
    [rafter(i) + WIDE + TIE / 2, FOOT[1]]
}

/// Where the battens of a row end, on a rafter each. In one length they would
/// break where the rafters settle.
fn lengths(row: i16) -> [i16; 4] {
    let [a, b] = [2 + row % 2, 4 + row % 2].map(|i| rafter(i) + WIDE / 2);
    [-VERGE, a, b, LONG + VERGE]
}

/// How far up a row of slates ends.
fn head(row: i16) -> i16 {
    (row * SHOWS + SLATE[1]).min(APEX[1] - EDGE - SHORT * (ROWS - 1 - row))
}

/// How far in from its front the wall may begin that ends at a level, to stay
/// clear of the battens.
pub(super) fn over(level: i16) -> i16 {
    FOOT[0] + (level - FOOT[1] - 100) / 3 * 4
}

/// How high the room below the roof is so far in.
pub(super) fn level(deep: i16) -> i16 {
    FOOT[1] + 80 + (deep - FOOT[0]) / 4 * 3
}

impl Works {
    /// A lattice that lies on a side of the roof: along it, up and out. Slates
    /// lie a little flatter than the rest, each on the one below.
    fn slope(&mut self, on: Face, [up, out]: [f32; 2], flatter: f32) -> u16 {
        let [y, z] = FOOT.map(|v| f32::from(v) * 1e-3);
        let slope = Frame {
            at: [0., y, z],
            turn: leans(PITCH),
        };
        let (sin, cos) = (0.5 * flatter).sin_cos();
        let lies = Frame {
            at: [0., up * 1e-3, out * 1e-3],
            turn: [-sin, 0., 0., cos],
        };
        self.plan.lattice(lies.on(&slope).on(&on.frame()))
    }

    /// Plates on the walls, and beside each pair of rafters what holds it: a tie
    /// from plate to plate, a post on this under either rafter's middle, and a
    /// short tie high up, which carries the ridge. All are pegged to the sides of
    /// the rafters, where they meet over their whole width.
    pub fn timbers(&mut self) {
        for on in [FRONT, BACK] {
            // In one length. Rafters on two would settle apart where these meet.
            // They hold on to the gables, which settle less.
            let deep = [FOOT[0] - QUARTER, THICK];
            self.put(on.space([HALF, LONG - HALF], deep, [TOP, FOOT[1]]), Oak);
        }
        let (middle, top) = (DEEP / 2, FOOT[1] + RAFTER);
        let ridge = FOOT[1] + RIDGE;
        for i in 0..PAIRS {
            let x = [rafter(i) + WIDE, rafter(i) + WIDE + TIE];
            let mut beam = |y: Span, up: Span| {
                self.put([[x[0], y[0], up[0]], [x[1], y[1], up[1]]], Oak);
            };
            if x[0] < STACK[1][0] {
                beam([80, STACK[0][1] + HALF], [FOOT[1], top]);
                beam([STACK[1][1] - HALF, DEEP - 80], [FOOT[1], top]);
            } else {
                beam([80, DEEP - 80], [FOOT[1], top]);
                beam([middle - 300, middle + 300], [ridge - 190, ridge - 78]);
            }
            let y = FOOT[0] + 16 * COURSE;
            for y in [y, DEEP - y - HALF] {
                beam([y, y + HALF], [top, level(FOOT[0] + 16 * COURSE) + 30]);
            }
        }
        let board = [
            [STACK[1][0] + 36, middle - 14, ridge - 78],
            [LONG + VERGE, middle + 14, ridge + 213],
        ];
        self.timber(board, Pine);
    }

    /// A board on the cornice, up to the lowest batten, or light would get in and out
    /// between the rafters. A gutter of iron before it, and a pipe down from one of
    /// its ends.
    pub fn gutters(&mut self) {
        static PIPE: [[f32; 2]; 4] = [[0., 0.8], [0.94, 0.8], [0.95, 1.], [1., 1.]];
        for on in [FRONT, BACK] {
            for x in cuts([2 - VERGE, LONG + VERGE - 2], 1400, 0).windows(2) {
                for (deep, up, what) in [
                    ([-70, -45], [0, 176], Pine),
                    ([-175, -70], [48, 56], Iron),
                    ([-175, -167], [56, 118], Iron),
                ] {
                    let up = up.map(|v| TOP + v);
                    self.put(on.space([x[0], x[1]], deep, up), what).paint = WHITE;
                }
            }
            for i in 0..3 {
                let long = (TOP + 40 - BASE) / 3;
                let from = BASE + 18 + long * i;
                let pipe = on.space([60, 136], [-160, -84], [from, from + long - 10]);
                let pipe = self.put(pipe, Iron);
                (pipe.form, pipe.paint) = (
                    Form::Round {
                        profile: &PIPE,
                        flutes: 0,
                    },
                    PAINTED,
                );
                let holds = [from + long - 440, from + long - 320];
                self.put(on.space([78, 118], [-84, 0], holds), Iron).paint = PAINTED;
            }
        }
    }

    pub fn roof(&mut self) {
        let flatter = (f32::from(THIN) / f32::from(SHOWS)).atan();
        // The upper end of a slate lies on its batten.
        let raised = f32::from(BATTEN) + f32::from(SLATE[1]) * flatter.sin();
        for on in [FRONT, BACK] {
            let slope = self.slope(on, [0.; 2], 0.);
            let slates = self.slope(on, [f32::from(EDGE), raised], flatter);
            let mut lay = |frame: u16, space: Space, what: Material| {
                // It leans away from the stack.
                let foot = if frame == slates {
                    STACK_FOOT + BATTEN / 4 * 3 - EDGE
                } else {
                    STACK_FOOT + space[0][2] / 4 * 3
                };
                for part in around_the_stack(on, space, foot) {
                    self.lay(part, what).frame = frame;
                }
            };
            for i in 0..PAIRS {
                let x = rafter(i);
                lay(slope, [[x, -125, 0], [x + WIDE, APEX[0], RAFTER]], Oak);
            }
            // The lowest batten is higher, or the first slates would tip over it.
            let mut battens = vec![([-125, -75], BATTEN + 8)];
            // Under the head of each row. A short one lies higher there, and the
            // last one holds the ends of the rafters.
            for i in -1..ROWS {
                let on = head(i);
                let top = BATTEN + (i * SHOWS + SLATE[1] - on) / (SHOWS / THIN);
                let wide = if i == ROWS - 1 { 118 } else { 50 };
                battens.push(([EDGE + on - wide, EDGE + on], top));
            }
            // Slabs of slate along the ridge have one of their own.
            battens.push(([APEX[1] + 2, SLOPE + 30], 173));
            for (i, (up, top)) in (0..).zip(battens) {
                for x in lengths(i).windows(2) {
                    lay(slope, [[x[0], up[0], RAFTER], [x[1], up[1], top]], Pine);
                }
            }
            // One more carries those that end at the stack.
            let x = if on.turn == 0 {
                [-VERGE, STACK[1][0]]
            } else {
                [LONG - STACK[1][0], LONG + VERGE]
            };
            lay(
                slope,
                [
                    [x[0], STACK_FOOT - 50, RAFTER],
                    [x[1], STACK_FOOT, BATTEN + 7],
                ],
                Pine,
            );
            let all = LONG + 2 * OVER;
            let n = SLATES;
            for i in -1..ROWS {
                // Short ones lie below the first row.
                let up = if i < 0 {
                    [0, SHOWS]
                } else {
                    [i * SHOWS, head(i)]
                };
                let out = [i * THIN, (i + 1) * THIN];
                // Half a slate further in every second row.
                let end =
                    |k: i16| -OVER + (i32::from(all) * i32::from(k) / i32::from(2 * n)) as i16;
                let shift = i.rem_euclid(2);
                for k in 0..n + shift {
                    let x = [2 * k - shift, 2 * k + 2 - shift].map(|k| end(k.clamp(0, 2 * n)));
                    lay(
                        slates,
                        [[x[0], up[0], out[0]], [x[1], up[1], out[1]]],
                        Slate,
                    );
                }
            }
            for x in cuts([-OVER, LONG + OVER], APART, APART / 2).windows(2) {
                lay(
                    slope,
                    [[x[0], SLOPE - 130, 173], [x[1], SLOPE + 112, 188]],
                    Slate,
                );
            }
            for x in [-VERGE - 25, LONG + VERGE] {
                let board = [[x, EDGE - 10, -70], [x + 25, SLOPE, BATTEN]];
                for part in around_the_stack(on, board, STACK_FOOT) {
                    let board = self.lay(part, Pine);
                    (board.frame, board.paint) = (slope, WHITE);
                }
            }
        }
        // A roll covers where they meet.
        let along = std::f32::consts::FRAC_1_SQRT_2;
        let roll = Frame {
            at: [0, DEEP / 2, FOOT[1] + RIDGE + 248].map(|v| f32::from(v) * 1e-3),
            turn: [0., along, 0., along],
        };
        let on = self.plan.lattice(roll);
        for x in cuts([STACK[1][0] + 12, LONG + OVER], 1200, 0).windows(2) {
            let seat = self.lay([[-35, -35, x[0]], [35, 35, x[1]]], Slate);
            seat.frame = on;
            seat.form = Form::Round {
                profile: &DRUM,
                flutes: 0,
            };
        }
    }
}

/// How far up a slope the stack comes through.
const STACK_FOOT: i16 = (STACK[0][1] - 4 - FOOT[0]) / 4 * 5;

/// What is left of something on a slope beside the stack and below its foot. It
/// comes out of the ridge at one end, and settles on its own.
fn around_the_stack(on: Face, [lo, hi]: Space, foot: i16) -> impl Iterator<Item = Space> {
    let wide = STACK[1][0] + 36;
    let (mut beside, mut below) = ([lo, hi], [lo, hi]);
    if hi[1] > foot {
        below[1][1] = foot;
        if on.turn == 0 {
            beside[0][0] = lo[0].max(wide);
            below[1][0] = hi[0].min(wide);
        } else {
            beside[1][0] = hi[0].min(LONG - wide);
            below[0][0] = lo[0].max(LONG - wide);
        }
    } else {
        below[1][1] = lo[1];
    }
    // Nobody nails up what is shorter than half a slate.
    let whole = move |s: &Space| s[1][1] == hi[1] || s[1][1] - s[0][1] > SLATE[1] / 2;
    let left = move |s: &Space| s[1][0] - s[0][0] > 20 && whole(s);
    [beside, below].into_iter().filter(left)
}
