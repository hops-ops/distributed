//! What is left of larger buildings: an arch in some of its wall, and columns of a
//! colonnade.
use super::*;
use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_4, PI};
use Material::Limestone;

/// How far the ring stands out from the wall on both sides.
const PROUD: i16 = 30;
/// Height of a course of the stones beside an opening, in cells.
const QUOIN: i16 = 4;
const LONG: Span = [4, 8];
/// The slabs that the ring stands on, in cells.
const IMPOST: i16 = 2;

/// An arch with the wall around it. One side of that is higher than the other, and
/// some of its stones lie in the grass.
pub fn arch(yard: &mut Yard, village: Village) {
    let [long, deep] = village.size;
    let thick = if long > 40 { 8 } else { 5 };
    let y = (deep - thick) / 2;
    let pier = (long / 4).max(5);
    let ring = if long > 40 { 5 } else { 3 };
    let half = (long - 2 * pier) * MM / 2;
    let spring = (((2 * half + 500) / MM).clamp(18, 30) / QUOIN) * QUOIN + FLOOR;
    let middle = long * MM / 2;
    let out = half + ring * MM;
    let crown = spring * MM + IMPOST * MM + out;
    let higher = yard.chance() < 0.5;
    // How high the wall still is at a place along it.
    let bumps = [0; 3].map(|_| yard.chance());
    let left = |x: f32| {
        let along = x / f32::from(2 * middle);
        let along = if higher { 1. - along } else { along };
        let wave = bumps[0] * (9. * along + 6. * bumps[1]).sin();
        let slope = 1.12 - 0.62 * (along - 0.12).max(0.).powf(1.4);
        f32::from(crown) * slope + 170. * wave
    };
    let hub = Frame::level([
        f32::from(middle) * 1e-3,
        0.,
        f32::from((spring + IMPOST) * MM) * 1e-3,
    ]);
    let far = |[x, _, z]: [f32; 3]| {
        let up = z - f32::from((spring + IMPOST) * MM);
        (x - f32::from(middle)).hypot(up)
    };

    let mut z = 0;
    let mut below = [Vec::new(), Vec::new()];
    let mut row = 0;
    while z * MM < crown + 700 {
        let tall = match spring - z {
            ..=0 => yard.roll([2, 4]),
            _ if z < FLOOR => FLOOR,
            _ => QUOIN,
        };
        for (right, below) in below.iter_mut().enumerate() {
            let place = |[a, b]: Span| {
                if right == 1 {
                    [long - b, long - a]
                } else {
                    [a, b]
                }
            };
            let mut to = if z < spring { pier } else { long / 2 };
            if z < spring {
                // Every other one of the cut stones is a long one.
                let wide = if pier < 7 || row % 2 == 1 {
                    pier.min(5)
                } else {
                    3
                };
                let ends = place([pier - wide, pier]);
                let seat = [
                    [ends[0] * MM, y * MM, z * MM],
                    [ends[1] * MM, (y + thick) * MM, (z + tall) * MM],
                ];
                yard.put(0, seat, Limestone);
                to -= wide;
            }
            if to == 0 {
                continue;
            }
            let ends = yard.lengths([0, to], LONG, below, 2);
            for pair in ends.windows(2) {
                let [a, b] = place([pair[0], pair[1]]);
                let top = left(f32::from((a + b) * MM) / 2.);
                if f32::from((z + tall / 2) * MM) > top.max(f32::from(spring * MM)) {
                    continue;
                }
                let seat = Seat::rough([a, y, z], [b - a, thick, tall], stone(village.region));
                yard.fit(seat, |p| z < spring || far(p) > f32::from(out) - 30.);
            }
            *below = ends;
        }
        z += tall;
        row += 1;
        if z == spring {
            for right in 0..2 {
                let [a, b] = if right == 1 {
                    [long - pier, long]
                } else {
                    [0, pier]
                };
                let lip = 60;
                let lo = [a * MM - lip * right, y * MM - PROUD, z * MM];
                let hi = [
                    b * MM + lip * (1 - right),
                    (y + thick) * MM + PROUD,
                    (z + IMPOST) * MM,
                ];
                yard.put(0, [lo, hi], Limestone);
            }
            z += IMPOST;
        }
    }
    let n = 2 * (PI * f32::from(out) / 700.) as u16 + 1;
    let step = PI / f32::from(n);
    let through = [y * MM - PROUD, (y + thick) * MM + PROUD];
    for i in 0..n {
        let turn = 0.5 * (step * (f32::from(i) + 0.5) - 0.5 * PI);
        let on = Frame {
            at: [0.; 3],
            turn: [0., turn.sin(), 0., turn.cos()],
        }
        .on(&hub);
        let on = yard.lattice(on);
        yard.arc(on, 0.5 * step, [half, out], through, Limestone);
    }

    // Some of what fell sank into the grass on both sides.
    let what = stone(village.region);
    let n = long / 12;
    for i in 0..n {
        let size = [yard.roll([4, 6]), yard.roll([3, 4]), yard.roll([4, 5])];
        let x = (f32::from(i) + 0.2 + 0.6 * yard.chance()) / f32::from(n) * f32::from(long);
        let away = f32::from(thick) / 2. + 3.4 + 1.6 * yard.chance();
        let side = if yard.chance() < 0.5 { -1. } else { 1. };
        let at = [x * CELL, (f32::from(deep) / 2. + side * away) * CELL];
        let on = yard.sunk(at);
        yard.add(Seat::rough([-size[0] / 2, -size[1] / 2, 0], size, what).on(on));
    }
}

/// Drums of a column, and how high each is. Every one is thinner than the one below.
pub const DRUMS: usize = 4;
const DRUM_HIGH: i16 = 560;
const COLUMN: i16 = 440;
static SHAFT: [[[f32; 2]; 2]; DRUMS] = {
    let mut all = [[[0., 1.], [1., 1.]]; DRUMS];
    let mut i = 0;
    while i < DRUMS {
        all[i][1][1] = thin(i + 1) / thin(i);
        i += 1;
    }
    all
};
const fn thin(drums: usize) -> f32 {
    let up = drums as f32 / DRUMS as f32;
    1. - 0.12 * up - 0.08 * up * up
}
static CUSHION: [[f32; 2]; 7] = [
    [0., 0.76],
    [0.12, 0.76],
    [0.16, 0.81],
    [0.55, 0.95],
    [0.80, 1.],
    [0.92, 1.],
    [1., 0.96],
];

/// Half as wide as one of the drums of a column that is so wide, and its form.
fn drum(wide: i16, i: usize) -> (i16, Form) {
    let form = Form::Round {
        profile: &SHAFT[i],
        flutes: 20,
    };
    ((f32::from(wide / 2) * thin(i)).round() as i16, form)
}

/// A column of so many whole drums on a place. If those are not all, the next one broke:
/// it still reaches so much higher for each step along x and y.
pub fn column(
    yard: &mut Yard,
    [x, y, foot]: [i16; 3],
    [wide, long]: [i16; 2],
    whole: usize,
    lean: [f32; 2],
    what: Material,
) {
    let level = |i: usize| foot + i as i16 * long;
    for i in 0..=whole.min(DRUMS - 1) {
        let (r, form) = drum(wide, i);
        let seat = Seat::new([x - r, y - r, level(i)], [2 * r, 2 * r, long], what);
        let high = f32::from(level(i)) + 0.5 * f32::from(long);
        let [x, y] = [x, y].map(f32::from);
        yard.fit(seat.form(form), |[a, b, z]| {
            i < whole || z < high + lean[0] * (a - x) + lean[1] * (b - y)
        });
    }
    if whole < DRUMS {
        return;
    }
    let part = wide / 88;
    let r = wide / 2 + 5 * part;
    let [low, plate, top] = [0, 26, 46].map(|up| level(DRUMS) + up * part);
    yard.put(0, [[x - r, y - r, low], [x + r, y + r, plate]], what)
        .form = Form::Round {
        profile: &CUSHION,
        flutes: 0,
    };
    yard.put(0, [[x - r, y - r, plate], [x + r, y + r, top]], what);
}

/// Three columns on two steps. One of them broke, and a drum of it lies before them.
pub fn columns(yard: &mut Yard, village: Village) {
    let [long, deep] = village.size.map(|v| v * MM);
    let low = GRASS + 70;
    let top = GRASS + 250;
    const IN: i16 = 150;
    for (edge, up) in [(0, [0, low]), (IN, [low, top])] {
        // Its joints are not above those of the other.
        let half = deep / 2 + edge / 2;
        let mut below = Vec::new();
        for y in [[edge, half], [half, deep - edge]] {
            let ends = yard.lengths([edge, long - edge], [480, 800], &below, 120);
            for x in ends.windows(2) {
                yard.put(0, [[x[0], y[0], up[0]], [x[1], y[1], up[1]]], Limestone);
            }
            below = ends;
        }
    }
    let y = deep - IN - 70 - COLUMN / 2;
    let end = IN + 70 + COLUMN / 2;
    let mut at = [end, long / 2, long - end];
    if yard.chance() < 0.5 {
        at.reverse();
    }
    let [side, slope] = [yard.chance() - 0.5, 0.5 + 0.4 * yard.chance()];
    for (n, x) in at.into_iter().enumerate() {
        let whole = if n < 2 { DRUMS } else { 1 };
        column(
            yard,
            [x, y, top],
            [COLUMN, DRUM_HIGH],
            whole,
            [slope, side],
            Limestone,
        );
    }
    // What is left of the beams on them.
    let z = top + DRUMS as i16 * DRUM_HIGH + 230;
    let [a, b] = [at[0].min(at[1]), at[0].max(at[1])];
    let lo = [a - COLUMN / 2, y - 200, z];
    let beam = Seat::new(lo, [b - a + COLUMN, 400, 340], Limestone);
    let broken = f32::from(at[1]);
    let way = f32::from(at[2] - at[1]).signum();
    yard.fit(beam, |[x, _, up]| {
        way * (x - broken) < 120. + 0.5 * (up - f32::from(z))
    });
    let (r, form) = drum(COLUMN, 1);
    let turn = 0.5 * (0.5 - yard.chance());
    let lies = Frame {
        at: [0.; 3],
        turn: [FRAC_1_SQRT_2, 0., 0., FRAC_1_SQRT_2],
    }
    .on(&Frame {
        at: [at[2], (IN + y - COLUMN / 2) / 2, top + r - 6].map(|v| f32::from(v) * 1e-3),
        turn: [0., 0., (turn + FRAC_PI_4).sin(), (turn + FRAC_PI_4).cos()],
    });
    let on = yard.lattice(lies);
    let half = DRUM_HIGH / 2;
    yard.put(on, [[-r, -r, -half], [r, r, half]], Limestone)
        .form = form;
}
