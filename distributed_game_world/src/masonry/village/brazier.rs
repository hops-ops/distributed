//! A fire that somebody keeps: logs in a bowl of iron, on a round pedestal of stone.
use super::{obelisk::steps, *};
use crate::masonry::{material::COALS, BURNING};

/// How far its foundations go down (mm). Some stand on the bank of a stream.
pub const GROUND: i16 = 900;
/// The drums of the shaft, and how high each of them is (mm).
const DRUMS: i16 = 2;
const DRUM: i16 = 465;

static FOOT: [[f32; 2]; 6] = [
    [0., 0.96],
    [0.2, 1.],
    [0.42, 1.],
    [0.6, 0.95],
    [0.66, 0.9],
    [1., 0.86],
];
/// Their edges are worn.
static SHAFT: [[f32; 2]; 4] = [[0., 0.815], [0.03, 0.835], [0.97, 0.835], [1., 0.815]];
static CAP: [[f32; 2]; 7] = [
    [0., 0.84],
    [0.1, 0.87],
    [0.25, 0.87],
    [0.45, 0.92],
    [0.62, 1.],
    [0.9, 1.],
    [1., 0.98],
];
/// It stands on a foot of its own, and its rim is rolled over.
static BOWL: [[f32; 2]; 12] = [
    [0., 0.40],
    [0.07, 0.40],
    [0.12, 0.28],
    [0.24, 0.25],
    [0.33, 0.36],
    [0.45, 0.56],
    [0.6, 0.74],
    [0.75, 0.88],
    [0.9, 0.97],
    [0.95, 1.],
    [0.985, 0.995],
    [1., 0.96],
];

pub fn brazier(yard: &mut Yard, village: Village) {
    let side = village.size[0] * MM;
    let what = dressed(village.region);
    let count = 1 + i16::from(side > 1600);
    let tread = side / (6 + count);
    let wide = side / 2 - count * tread;
    let foot = steps(yard, side, count, [tread, 160], GROUND, what) + 170;
    round(yard, side, wide, [foot - 170, foot], what, &FOOT);
    for i in 0..DRUMS {
        let up = [i, i + 1].map(|i| foot + DRUM * i);
        round(yard, side, wide, up, what, &SHAFT);
    }
    let top = foot + DRUM * DRUMS;
    let cap = top + 230;
    round(yard, side, wide, [top, cap], what, &CAP);
    let wide = wide * 13 / 10;
    let rim = cap + wide * 6 / 7;
    round(yard, side, wide, [cap, rim], Material::Iron, &BOWL).paint = VESSEL | COALS;
    // Two logs lie across three.
    let turn = PI * yard.chance();
    let thick = wide / 5;
    for (z, turn, logs) in [(rim, turn, 3), (rim + thick, turn + 1.4, 2)] {
        let on = yard.plan.spot(0, [side / 2, side / 2, z], turn);
        yard.plan.logs(on, [wide * 3 / 2, thick], &[logs], BURNING);
    }
}

/// Something round over the middle of the plot.
fn round<'a>(
    yard: &'a mut Yard,
    side: i16,
    wide: i16,
    up: Span,
    what: Material,
    profile: &'static [[f32; 2]],
) -> &'a mut Seat {
    let [a, b] = [side / 2 - wide, side / 2 + wide];
    let seat = yard.put(0, [[a, a, up[0]], [b, b, up[1]]], what);
    seat.form = Form::Round { profile, flutes: 0 };
    seat
}
