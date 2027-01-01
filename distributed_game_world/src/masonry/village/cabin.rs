//! A log cabin on a footing of rubble, with a chimney of the same stones outside of
//! one gable.
use super::house::{openings, HEAD};
use super::joinery::Place;
use super::roof::{timber, Cover, Laid, Roof};
use super::rubble::{Opening, Rubble, Stack, BREAST};
use super::*;
use std::f32::consts::FRAC_1_SQRT_2;
use Material::{Granite, Oak, Pine, Shingle};

/// How thick the logs are (mm). Each lies a little into the one below.
const LOG: i16 = 236;
/// How many cells each takes, and the walls and their footing.
const RISES: i16 = 3;
const THICK: i16 = 3;
const FOOTING: i16 = 4;
/// How far the logs stick out where the walls cross.
const ENDS: i16 = 190;
/// How far the roof reaches out over a gable without a chimney.
const VERGE: i16 = 280;
const PLANK: i16 = 25;

/// They are thinner toward the top of the tree.
static TRUNK: [[f32; 2]; 2] = [[0., 1.], [1., 0.93]];
static TURNED: [[f32; 2]; 2] = [[0., 0.93], [1., 1.]];

pub fn cabin(yard: &mut Yard, village: Village) {
    let [mut long, deep] = village.size;
    long -= BREAST;
    let hearth = yard.chance() < 0.5;
    if hearth {
        yard.shift(BREAST * MM);
    }
    let size = [long, deep];
    let mm = size.map(|v| v * MM);
    let top = HEAD + RISES;
    let openings = openings(yard, size, THICK);

    yard.rubble(
        &Rubble {
            size,
            thick: FOOTING,
            openings: &[],
            top: FLOOR,
            timbers: &[],
            stone: Granite,
        },
        |_| false,
    );
    logs(yard, size, &openings);
    let place = Place {
        size: mm,
        thick: THICK * MM,
        deep: THICK * MM,
    };
    yard.door(place, &openings[0]);
    for opening in &openings[1..] {
        yard.window(place, opening);
    }
    floor(yard, size);

    // The outer couples stand on the gables.
    let n = (mm[0] - 200) / 720 + 1;
    let couples = (0..=n)
        .map(|i| 100 + (i32::from(mm[0] - 200) * i32::from(i) / i32::from(n)) as i16)
        .collect();
    let roof = Roof {
        size: mm,
        // The timbers are let into the uppermost logs.
        top: top * MM - 45,
        rise: 0.8,
        couples,
        over: if hearth {
            [-60, mm[0] + VERGE]
        } else {
            [-VERGE, mm[0] + 60]
        },
        eaves: 330,
        timber: timber(deep, 0.6),
        cover: Cover {
            laid: Laid::Flat,
            what: Shingle,
            tall: 520,
            shows: 210,
            thick: 14,
            wide: [130, 240],
        },
    };
    let slopes = yard.deck(&roof);
    let rows = yard.cover(&roof.slopes(), roof.eaves, &roof.cover);
    yard.capped(&roof, rows);
    for [from, to] in [
        [roof.over[0], roof.over[0] + 24],
        [roof.over[1] - 24, roof.over[1]],
    ] {
        yard.verge(slopes, &roof, [from, to]);
    }
    for x in [[-PLANK, 0], [mm[0], mm[0] + PLANK]] {
        for y in yard.lengths([0, mm[1]], [150, 210], &[], 0).windows(2) {
            let high = [y[0], y[1]].map(|y| roof.level(f32::from(y)));
            let high = high[0].min(high[1]) as i16 - 10;
            let low = (top - 2 * RISES) * MM + 40;
            yard.put(0, [[x[0], y[0], low], [x[1], y[1], high]], Pine)
                .paint = GREY;
        }
    }
    let stack = Stack {
        middle: deep / 2,
        wide: 18,
        breast: HEAD - 6,
        top: roof.peak() / MM + 9,
        stone: Granite,
    };
    yard.stack(&stack, (!hearth).then_some(long));

    // It reaches into the grooves between the logs.
    let wall = THICK * MM - 50;
    yard.plan.halls.push(Hall {
        frame: 0,
        from: [wall, wall, FLOOR * MM],
        to: [
            mm[0] - wall,
            mm[1] - wall,
            roof.level(f32::from(wall)) as i16,
        ],
        pitch: roof.rise,
        between: None,
        ahead: None,
    });
}

/// Those of the front and the back, and between them those of the gables, half of
/// one higher. Where the walls cross each is let into the others.
fn logs(yard: &mut Yard, size: [i16; 2], openings: &[Opening]) {
    // Their axis is that of the lattice that points up.
    let front = yard.lattice(Frame {
        at: [0.; 3],
        turn: [0., FRAC_1_SQRT_2, 0., FRAC_1_SQRT_2],
    });
    let side = yard.lattice(Frame {
        at: [0.; 3],
        turn: [-FRAC_1_SQRT_2, 0., 0., FRAC_1_SQRT_2],
    });
    let mm = size.map(|v| v * MM);
    let middle = THICK * MM / 2;
    for wall in 0..4 {
        let (along, across) = if wall < 2 { (0, 1) } else { (1, 0) };
        let out = [middle, mm[across] - middle][wall % 2];
        let (first, half) = if wall < 2 {
            (0, 0)
        } else {
            (1, RISES * MM / 2)
        };
        for i in first..HEAD / RISES {
            let low = FLOOR + i * RISES;
            let up = low * MM + RISES * MM / 2 - half;
            // What is left between the openings of this wall.
            let mut from = -yard.roll([ENDS - 40, ENDS + 30]);
            let mut gaps: Vec<_> = openings
                .iter()
                .filter(|o| o.wall == wall && (o.up[0]..o.up[1]).contains(&low))
                .map(|o| o.along.map(|v| v * MM))
                .collect();
            gaps.sort_unstable();
            let end = mm[along] + yard.roll([ENDS - 40, ENDS + 30]);
            gaps.push([end, end]);
            for [gap, after] in gaps {
                let thick = LOG + yard.roll([-8, 8]);
                let (a, b) = (out - thick / 2, -up - thick / 2);
                let (on, lo) = if wall < 2 {
                    (front, [b, a, from])
                } else {
                    (side, [a, b, from])
                };
                let hi = [lo[0] + thick, lo[1] + thick, gap];
                let log = yard.put(on, [lo, hi], Pine);
                log.paint = GREY;
                log.form = Form::Round {
                    profile: if i % 2 == 0 { &TRUNK } else { &TURNED },
                    flutes: 0,
                };
                from = after;
            }
        }
    }
}

/// Boards on joists that lie on the ground.
fn floor(yard: &mut Yard, size: [i16; 2]) {
    let [long, deep] = size.map(|v| (v - FOOTING) * MM);
    let from = FOOTING * MM;
    let level = FLOOR * MM - 30;
    let n = (long - from) / 700 + 1;
    let joists: Vec<_> = (0..=n)
        .map(|i| from + 60 + (i32::from(long - from - 120) * i32::from(i) / i32::from(n)) as i16)
        .collect();
    for x in &joists {
        yard.put(0, [[x - 50, from, 0], [x + 50, deep, level]], Oak);
    }
    let rows = yard.lengths([from, deep], [140, 190], &[], 0);
    for y in rows.windows(2) {
        // The boards end on a joist.
        let joint = joists[usize::from(yard.chance() < 0.5) + joists.len() / 2 - 1];
        for x in [[from, joint], [joint, long]] {
            yard.put(0, [[x[0], y[0], level], [x[1], y[1], level + 30]], Pine)
                .paint = OILED;
        }
    }
}
