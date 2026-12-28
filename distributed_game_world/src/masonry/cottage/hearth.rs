//! A chimney of rough stones against the gable at the left, and the fire that
//! burns in it. Lengths of what is of stone are in cells.
use super::*;
use crate::masonry::BURNING;
use Material::{Granite, Iron, Oak, Sandstone};

type Span = [i16; 2];

/// Its stack, along x and along y. It passes between two rafters.
pub const STACK: [Span; 2] = [[THICK, 12], [26, 36]];
/// The breast below it, along y, and the opening in that.
const BREAST: Span = [18, 44];
const OPEN: Span = [23, 39];
/// Top of the opening and of the beam over it.
const HEAD: i16 = 17;
const BEAM: i16 = HEAD + 3;
/// Where it is as narrow as the stack, and where that ends.
const NECK: i16 = LEVELS[4] + 14;
const TOP: i16 = 82;

pub fn chimney(plan: &mut Plan, roll: &mut impl FnMut(i16, i16) -> i16) {
    let mut lay = |[x, y, z]: [Span; 3], material| {
        let all = [x, y, z];
        let seat = Seat::rough(all.map(|s| s[0]), all.map(|s| s[1] - s[0]), material);
        plan.seats.push(seat);
    };
    let [near, face] = STACK[0];
    // The slabs that the fire burns on.
    for y in [[OPEN[0], 28], [28, 34], [34, OPEN[1]]] {
        lay([[near, face], y, [FLOOR, FLOOR + 1]], Granite);
    }
    lay([[face - 3, face], BREAST, [HEAD, BEAM]], Oak);
    let mut z = FLOOR;
    let mut odd = false;
    let mut below = Vec::new();
    while z < TOP {
        let next = [HEAD, BEAM, NECK, TOP].into_iter().find(|&l| l > z);
        let tall = course(next.unwrap_or(TOP) - z, &mut *roll);
        let up = [z, z + tall];
        let mut of = |granite: i16| {
            if roll(0, 9) < granite {
                Granite
            } else {
                Sandstone
            }
        };
        if z < HEAD {
            // Two piers of the largest stones.
            for y in [[BREAST[0], OPEN[0]], [OPEN[1], BREAST[1]]] {
                // One stone spreads what the beam brings.
                if odd || up[1] == HEAD {
                    lay([[near, face], y, up], of(6));
                } else {
                    let part = near + 3;
                    lay([[near, part], y, up], of(2));
                    lay([[part, face], y, up], of(6));
                }
            }
        } else {
            // Around the flue, narrower and narrower up to the stack.
            let part =
                f32::from((NECK - z).clamp(0, NECK - LEVELS[4])) / f32::from(NECK - LEVELS[4]);
            let side = |k: usize| {
                let (wide, narrow) = (f32::from(BREAST[k]), f32::from(STACK[1][k]));
                (narrow + (wide - narrow) * part).round() as i16
            };
            let [a, b] = [side(0), side(1)];
            let thick = 2;
            let beam = z < BEAM;
            // The courses take turns at the corners.
            let (front, deep) = if odd || beam {
                ([a, b], face - if beam { 3 } else { thick })
            } else {
                ([a + thick, b - thick], face)
            };
            for y in [[a, a + thick], [b - thick, b]] {
                lay([[near, deep], y, up], of(4));
            }
            if !beam {
                let mut ends = Vec::new();
                let mut from = front[0];
                while from < front[1] {
                    let mut size = 0;
                    for _ in 0..8 {
                        size = fit(roll(STONE[0], STONE[1] - 1), front[1] - from);
                        let free = |&e: &i16| (e - from - size).abs() > 1;
                        if from + size == front[1] || below.iter().all(free) {
                            break;
                        }
                    }
                    let of = if roll(0, 9) < 3 { Granite } else { Sandstone };
                    lay([[face - thick, face], [from, from + size], up], of);
                    from += size;
                    ends.push(from);
                }
                below = ends;
            }
            // Behind it the gable ends below the roof.
            if z >= NECK {
                lay(
                    [[near, near + thick], [a + thick, b - thick], up],
                    Sandstone,
                );
            }
        }
        odd = !odd;
        z += tall;
    }
    let [a, b] = STACK[1];
    let middle = (a + b) / 2;
    for y in [[a - 1, middle], [middle, b + 1]] {
        lay([[near - 1, face + 1], y, [TOP, TOP + 2]], Granite);
    }
}

/// Logs that burn, pans that hang from the beam beside them, and a pot that hangs over them from a bar in the flue.
pub fn fire(plan: &mut Plan) {
    let mm = |v: i16| v * 70;
    let foot = mm(FLOOR + 1);
    let (x, y) = (mm(THICK) + 240, mm(OPEN[0] + OPEN[1]) / 2);
    let under = plan.spot(0, [x, y, foot], 0.);
    for (dx, turn) in [(-85, 0.08), (75, -0.10)] {
        let on = plan.spot(under, [dx, 0, 0], std::f32::consts::FRAC_PI_2 + turn);
        plan.logs(on, [520, 95], &[1], BURNING);
    }
    for (dy, turn) in [(-120, 0.25), (110, -0.35)] {
        let on = plan.spot(under, [0, dy, 92], turn);
        plan.logs(on, [330, 80], &[1], BURNING);
    }
    let bar = Seat::new(
        [x - 10, mm(OPEN[0]), mm(HEAD) - 60],
        [20, mm(OPEN[1] - OPEN[0]), 20],
        Iron,
    );
    plan.seats.push(bar);
    let hook = plan.spot(0, [x, y, mm(HEAD) - 60], 1.2);
    plan.cauldron(hook, 160, [260, 190]);
    let front = mm(STACK[0][1]);
    for (y, size) in [
        (BREAST[0] * 70 + 130, [230, 300]),
        (BREAST[1] * 70 - 190, [270, 330]),
    ] {
        let nail = plan.spot(0, [front, y, mm(HEAD) + 60], 0.);
        plan.pan(nail, size);
    }
}
